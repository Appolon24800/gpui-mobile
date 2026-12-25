//! Vsync-paced, demand-driven frames for the Android loops.
//!
//! Both loops — [`jni::run_event_loop`](super::jni::run_event_loop) over
//! `android-activity` and the [`host`](super::host) render thread — used to
//! call [`AndroidWindow::request_frame`](super::window::AndroidWindow::request_frame)
//! on every iteration and pace themselves with a sleep, leaving the frame rate
//! to the swapchain: with `Mailbox` presentation a scrolling window was drawn
//! as fast as the CPU could lay it out, most of those frames were dropped by
//! the compositor, and an idle window still cost a wakeup every 500 µs.
//!
//! Now the loop draws only when GPUI asked for a frame *and* a vsync has
//! passed since:
//!
//! 1. GPUI raises demand through `PlatformWindow::frame_waker` /
//!    `schedule_frame` (both forwarded here by `AndroidPlatformWindow`), a
//!    surface swap or a resume raise it through [`resume`], and software
//!    keyboard input raises it from the UI thread through [`wake`].
//! 2. The first demand since the last frame asks the vsync thread to post
//!    one `AChoreographer` frame callback. When it fires, the vsync thread
//!    marks a frame due and wakes the loop's `ALooper`.
//! 3. The loop takes the due frame with [`take_frame`] and ticks GPUI once.
//!    A frame that left the window dirty (an animation, a fling) re-raises
//!    demand from inside the tick, which posts the next callback.
//!
//! Between frames the loop blocks on the looper for as long as
//! [`poll_timeout`] allows; input and lifecycle commands reach the looper
//! through their own file descriptors and main-thread tasks wake it with
//! `ALooper_wake`, so nothing is missed while it sleeps.
//!
//! The choreographer lives on its own thread rather than the loop's looper
//! because `android-activity` treats every looper source it did not register
//! as an error (`Spurious ALOOPER_POLL_CALLBACK`, logged on each delivery —
//! at 60 Hz that is a logcat flood); a plain `ALooper_wake` is the one signal
//! it accepts silently. The hop costs a few microseconds per frame.
//!
//! The pacing itself lives in the platform-neutral, unit-tested
//! [`FramePacer`]; this module is the thread-local instance plus the vsync
//! thread and `ALooper` glue around it. Without a choreographer (no looper
//! available to the vsync thread) the pacer spaces frames by a 60 Hz clock.
//!
//! With one, the vsync thread measures the display's refresh interval: every
//! so often a callback has the next one measured too, and the frame times of
//! the two are one interval apart. The pacer waits for a vsync only
//! while a frame fits in that interval, so on a 120 Hz display a frame a
//! little over 8 ms long starts at once instead of waiting for every other
//! vsync, which read as 60 Hz.

use std::{
    cell::{Cell, RefCell},
    ffi::c_void,
    os::raw::c_long,
    ptr,
    sync::{
        atomic::{AtomicBool, AtomicPtr, AtomicU64, Ordering},
        mpsc, Mutex, OnceLock,
    },
    time::{Duration, Instant},
};

use crate::frame_pacer::{latest_refresh, measured_interval, FramePacer};

/// Longest the loop blocks with nothing due; a missed wakeup costs at most
/// this much latency instead of a frozen app.
const IDLE_POLL_CAP: Duration = Duration::from_secs(1);

/// The refresh interval the pacer assumes until the vsync thread has measured
/// the display's: a frame slower than this stops waiting for vsyncs, and the
/// clock fallback spaces frames by it. 60 Hz is the common case.
const REFRESH_INTERVAL: Duration = Duration::from_micros(16_667);
/// How long a measurement holds for. A display changes its refresh rate to
/// save power, between gestures and once a hand has rested a while.
const MEASURE_EVERY: Duration = Duration::from_millis(250);

/// The refresh interval the vsync thread last measured between two consecutive
/// vsyncs, in nanoseconds. Zero until then.
static REFRESH_NANOS: AtomicU64 = AtomicU64::new(0);

/// When the last vsync the choreographer reported was, once one has been.
static LAST_VSYNC: Mutex<Option<Instant>> = Mutex::new(None);

/// The choreographer, which only its own thread may post a callback to.
static CHOREOGRAPHER: AtomicPtr<ndk_sys::AChoreographer> = AtomicPtr::new(ptr::null_mut());

thread_local! {
    /// When the vsync thread last asked for the next vsync to measure the interval.
    static MEASURED: Cell<Option<Instant>> = const { Cell::new(None) };
    /// The frame time the callback in flight measures the interval from.
    static MEASURED_FROM: Cell<Option<c_long>> = const { Cell::new(None) };
}

thread_local! {
    /// The loop thread's pacer, installed by [`install`].
    static PACER: RefCell<Option<FramePacer>> = const { RefCell::new(None) };
}

/// The loop thread's `ALooper`, for [`wake`] from other threads.
static MAIN_LOOPER: AtomicPtr<ndk_sys::ALooper> = AtomicPtr::new(ptr::null_mut());

/// The vsync thread's `ALooper`; null while it has no choreographer.
static VSYNC_LOOPER: AtomicPtr<ndk_sys::ALooper> = AtomicPtr::new(ptr::null_mut());

/// The vsync thread, spawned once per process; `true` if it found a
/// choreographer.
static VSYNC_THREAD: OnceLock<bool> = OnceLock::new();

/// The loop asked the vsync thread to post a frame callback.
static POST_REQUESTED: AtomicBool = AtomicBool::new(false);

/// A frame callback fired and its frame has not been handed to the pacer yet.
static FRAME_DUE: AtomicBool = AtomicBool::new(false);

/// Demand raised from a thread that is not the loop thread; the loop turns it
/// into [`schedule_frame`] on its next iteration.
static OFF_THREAD_DEMAND: AtomicBool = AtomicBool::new(false);

/// Installs the pacer on the calling thread, which must own an `ALooper`
/// (`android-activity`'s native thread, or the host render thread after
/// `ALooper_prepare`). Idempotent; spawns the vsync thread on first use.
pub(crate) fn install() {
    // SAFETY: plain query of the calling thread's looper.
    let looper = unsafe { ndk_sys::ALooper_forThread() };
    MAIN_LOOPER.store(looper, Ordering::Release);

    let has_choreographer = *VSYNC_THREAD.get_or_init(spawn_vsync_thread);
    PACER.with(|slot| {
        if slot.borrow().is_some() {
            return;
        }
        let pacer = if has_choreographer {
            FramePacer::with_vsync(
                Box::new(|| {
                    POST_REQUESTED.store(true, Ordering::Release);
                    wake_looper(&VSYNC_LOOPER);
                }),
                REFRESH_INTERVAL,
            )
        } else {
            log::warn!("frame_source: no AChoreographer available; pacing by clock");
            FramePacer::with_clock(REFRESH_INTERVAL)
        };
        *slot.borrow_mut() = Some(pacer);
    });
}

/// Starts the vsync thread and waits until it reports whether it has a
/// choreographer, so the caller can pick the pacer to match.
fn spawn_vsync_thread() -> bool {
    let (ready_tx, ready_rx) = mpsc::channel();
    let spawned = std::thread::Builder::new()
        .name("gpui-vsync".into())
        .spawn(move || vsync_thread(ready_tx));
    match spawned {
        Ok(_) => ready_rx.recv().unwrap_or(false),
        Err(err) => {
            log::warn!("frame_source: could not spawn the vsync thread: {err}");
            false
        }
    }
}

fn vsync_thread(ready: mpsc::Sender<bool>) {
    // SAFETY: called once on this fresh thread; `AChoreographer_getInstance`
    // needs the looper to exist first and returns null otherwise.
    let (looper, choreographer) = unsafe {
        let looper = ndk_sys::ALooper_prepare(0);
        let choreographer = if looper.is_null() {
            ptr::null_mut()
        } else {
            ndk_sys::AChoreographer_getInstance()
        };
        (looper, choreographer)
    };
    if choreographer.is_null() {
        let _ = ready.send(false);
        return;
    }
    VSYNC_LOOPER.store(looper, Ordering::Release);
    CHOREOGRAPHER.store(choreographer, Ordering::Release);
    let _ = ready.send(true);

    loop {
        if POST_REQUESTED.swap(false, Ordering::AcqRel) {
            // SAFETY: the choreographer belongs to this thread and lives as
            // long as it; the callback takes no data pointer.
            unsafe {
                ndk_sys::AChoreographer_postFrameCallback(
                    choreographer,
                    Some(on_vsync),
                    ptr::null_mut(),
                )
            };
        }
        // Returns on the frame callback (delivered through this looper) and on
        // a wake from `POST_REQUESTED`.
        // SAFETY: called only from the thread that owns this looper.
        unsafe { ndk_sys::ALooper_pollOnce(-1, ptr::null_mut(), ptr::null_mut(), ptr::null_mut()) };
    }
}

unsafe extern "C" fn on_vsync(frame_time_nanos: c_long, _data: *mut c_void) {
    let vsync = super::event_instant(frame_time_nanos as i64);
    *LAST_VSYNC.lock().expect("poisoned") = Some(vsync);
    FRAME_DUE.store(true, Ordering::Release);
    wake_looper(&MAIN_LOOPER);
    measure_refresh_rate(frame_time_nanos);
}

/// Has the next vsync measure the interval, when the last measurement is
/// stale. Both are consecutive vsyncs then, so their frame times are one
/// refresh interval apart, whatever rate the display has settled on. Runs on
/// the vsync thread.
fn measure_refresh_rate(frame_time_nanos: c_long) {
    let now = Instant::now();
    // Only advance the sample time when requesting a measurement. Updating it
    // on every callback would never sample again during continuous animation.
    if MEASURED
        .with(Cell::get)
        .is_some_and(|last| now.duration_since(last) < MEASURE_EVERY)
    {
        return;
    }
    MEASURED.with(|measured| measured.set(Some(now)));
    MEASURED_FROM.with(|from| from.set(Some(frame_time_nanos)));
    let choreographer = CHOREOGRAPHER.load(Ordering::Acquire);
    // SAFETY: the choreographer belongs to this thread and lives as long as
    // it; the callback takes no data pointer.
    unsafe {
        ndk_sys::AChoreographer_postFrameCallback(choreographer, Some(on_measured), ptr::null_mut())
    };
}

unsafe extern "C" fn on_measured(frame_time_nanos: c_long, _data: *mut c_void) {
    let Some(from) = MEASURED_FROM.with(Cell::take) else {
        return;
    };
    // A 32-bit ABI carries the frame time in a `long` that wraps. The
    // difference of two of them survives that.
    if let Some(interval) = measured_interval(frame_time_nanos.wrapping_sub(from) as i64) {
        REFRESH_NANOS.store(interval.as_nanos() as u64, Ordering::Release);
    }
}

fn wake_looper(looper: &AtomicPtr<ndk_sys::ALooper>) {
    let looper = looper.load(Ordering::Acquire);
    if !looper.is_null() {
        // SAFETY: `ALooper_wake` is documented as safe to call from any thread.
        unsafe { ndk_sys::ALooper_wake(looper) };
    }
}

/// Latest measured refresh interval, shared by GPUI and the frame pacer.
pub(crate) fn refresh_interval() -> Option<Duration> {
    let nanos = REFRESH_NANOS.load(Ordering::Acquire);
    (nanos != 0).then(|| Duration::from_nanos(nanos))
}

/// The refresh a frame that begins now is drawn for: the latest vsync, whether the choreographer
/// was asked about it or not. `None` before it has reported any.
pub(crate) fn frame_time() -> Option<Instant> {
    let vsync = (*LAST_VSYNC.lock().expect("poisoned"))?;
    Some(latest_refresh(vsync, refresh_interval()?, Instant::now()))
}

/// The refresh Android tells the time of only to the `millis`econd it began in, as its animation
/// clock does.
pub(crate) fn refresh_in(millis: i64) -> Instant {
    let middle = millis.saturating_mul(1_000_000).saturating_add(500_000);
    let told = super::event_instant(middle);
    let vsync = *LAST_VSYNC.lock().expect("poisoned");
    match vsync.zip(refresh_interval()) {
        Some((vsync, interval)) => crate::frame_pacer::refresh_named(vsync, interval, told),
        None => told,
    }
}

/// Runs `f` on the loop thread's pacer after handing it any vsync the vsync
/// thread reported since the last call.
fn with_pacer<R>(f: impl FnOnce(&FramePacer) -> R) -> Option<R> {
    PACER.with(|slot| {
        let slot = slot.borrow();
        let pacer = slot.as_ref()?;
        if FRAME_DUE.swap(false, Ordering::AcqRel) {
            pacer.on_vsync();
        }
        if let Some(measured) = refresh_interval() {
            pacer.set_interval(measured);
        }
        Some(f(pacer))
    })
}

/// Asks for a frame at the next vsync. On the loop thread this posts the
/// callback (once); from any other thread it records the demand and wakes the
/// loop so it can post.
pub(crate) fn schedule_frame() {
    if with_pacer(|pacer| pacer.schedule(Instant::now())).is_none() {
        OFF_THREAD_DEMAND.store(true, Ordering::Release);
        wake();
    }
}

/// Re-posts the vsync callback after a surface swap or a resume: a callback
/// posted before the app went to the background may never fire.
pub(crate) fn resume() {
    if with_pacer(|pacer| pacer.resume(Instant::now())).is_none() {
        schedule_frame();
    }
}

/// Whether the loop should tick GPUI now. Call once per loop iteration,
/// only while the window can draw; a frame left untaken stays due.
pub(crate) fn take_frame() -> bool {
    if OFF_THREAD_DEMAND.swap(false, Ordering::AcqRel) {
        schedule_frame();
    }
    with_pacer(|pacer| pacer.take_frame(Instant::now())).unwrap_or(false)
}

/// How long the loop may block on its looper: zero with a frame due, up to
/// the next delayed dispatcher task or the fallback frame otherwise, and
/// never more than [`IDLE_POLL_CAP`]. `can_draw` is whether the loop would
/// take a frame right now; while the window is inactive a due frame stays
/// owed but must not keep the loop awake.
pub(crate) fn poll_timeout(next_delayed_task: Option<Instant>, can_draw: bool) -> Duration {
    let now = Instant::now();
    let mut timeout = IDLE_POLL_CAP;
    if let Some(due) = next_delayed_task {
        timeout = timeout.min(due.saturating_duration_since(now));
    }
    if can_draw {
        if let Some(Some(frame)) = with_pacer(|pacer| pacer.poll_timeout(now)) {
            timeout = timeout.min(frame);
        }
    }
    // The loops hand this to `ALooper_pollOnce` in whole milliseconds; round
    // up so a sub-millisecond remainder does not become a zero-timeout spin.
    Duration::from_millis(timeout.as_micros().div_ceil(1000) as u64)
}

/// Wakes the loop from any thread so it notices work that arrived outside
/// the looper's file descriptors (`TEXT_INPUT_DIRTY`, [`schedule_frame`]
/// from another thread). A no-op before [`install`].
pub(crate) fn wake() {
    wake_looper(&MAIN_LOOPER);
}
