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
//! Between frames the loop blocks on the looper until something wakes it:
//! input and lifecycle commands through their own wake, main-thread tasks
//! through the dispatcher's, a due frame through the vsync thread's (all by
//! `ALooper_wake`). Nothing polls on a timer, so an idle window costs no
//! wake-up at all, in the foreground as in the background; [`poll_timeout`]
//! only shortens the wait for a delayed dispatcher task or for the clock
//! fallback.
//!
//! The choreographer lives on its own thread rather than the loop's looper
//! because `android-activity` treats every looper source it did not register
//! as an error (`Spurious ALOOPER_POLL_CALLBACK`, logged on each delivery —
//! at 60 Hz that is a logcat flood); a plain `ALooper_wake` is the one signal
//! it accepts silently. The hop costs a few microseconds per frame.
//!
//! The pacing itself lives in the platform-neutral, unit-tested
//! [`FramePacer`]; this module is the thread-local instance plus the vsync
//! thread and `ALooper` glue around it. The pacer paces to the display's
//! refresh interval, which the vsync thread reads from the choreographer;
//! without a choreographer (no looper available to the vsync thread) it
//! spaces frames by a 60 Hz clock.

use std::{
    cell::RefCell,
    ptr,
    sync::{
        atomic::{AtomicBool, AtomicPtr, Ordering},
        mpsc, OnceLock,
    },
    time::{Duration, Instant},
};

use crate::frame_pacer::FramePacer;

/// The refresh interval the pacer assumes when the system does not report
/// one: a frame slower than this stops waiting for vsyncs, and the clock
/// fallback spaces frames by it.
const DEFAULT_REFRESH_INTERVAL: Duration = Duration::from_micros(16_667);

thread_local! {
    /// The loop thread's pacer, installed by [`install`].
    static PACER: RefCell<Option<FramePacer>> = const { RefCell::new(None) };
}

/// The loop thread's `ALooper`, for [`wake`] from other threads.
static MAIN_LOOPER: AtomicPtr<ndk_sys::ALooper> = AtomicPtr::new(ptr::null_mut());

/// The vsync thread's `ALooper`; null while it has no choreographer.
static VSYNC_LOOPER: AtomicPtr<ndk_sys::ALooper> = AtomicPtr::new(ptr::null_mut());

/// What the vsync thread found once it started: `None` without a
/// choreographer, otherwise the display's refresh interval, when the system
/// reports one.
static VSYNC_THREAD: OnceLock<Option<Vsync>> = OnceLock::new();

/// The vsync source the process uses.
#[derive(Clone, Copy)]
struct Vsync {
    /// The display's refresh interval; `None` when the system reports none,
    /// so the pacer assumes [`DEFAULT_REFRESH_INTERVAL`].
    interval: Option<Duration>,
}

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

    let vsync = *VSYNC_THREAD.get_or_init(spawn_vsync_thread);
    PACER.with(|slot| {
        if slot.borrow().is_some() {
            return;
        }
        let pacer = match vsync {
            Some(vsync) => FramePacer::with_vsync(
                Box::new(|| {
                    POST_REQUESTED.store(true, Ordering::Release);
                    wake_looper(&VSYNC_LOOPER);
                }),
                vsync.interval.unwrap_or(DEFAULT_REFRESH_INTERVAL),
            ),
            None => {
                log::warn!("frame_source: no AChoreographer available; pacing by clock");
                FramePacer::with_clock(DEFAULT_REFRESH_INTERVAL)
            }
        };
        *slot.borrow_mut() = Some(pacer);
    });
}

/// Starts the vsync thread and waits until it reports what it found: a
/// choreographer with the display's refresh interval, or neither.
fn spawn_vsync_thread() -> Option<Vsync> {
    let (ready_tx, ready_rx) = mpsc::channel();
    let spawned = std::thread::Builder::new()
        .name("gpui-vsync".into())
        .spawn(move || vsync_thread(ready_tx));
    match spawned {
        Ok(_) => ready_rx.recv().ok().flatten(),
        Err(err) => {
            log::warn!("frame_source: could not spawn the vsync thread: {err}");
            None
        }
    }
}

fn vsync_thread(ready: mpsc::Sender<Option<Vsync>>) {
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
        let _ = ready.send(None);
        return;
    }
    VSYNC_LOOPER.store(looper, Ordering::Release);
    // SAFETY: the choreographer belongs to this thread, which outlives every pacer.
    let interval = unsafe { display_refresh_interval(choreographer) };
    log::info!(
        "frame_source: AChoreographer paces frames, refresh interval {}",
        interval.map_or_else(
            || "unreported".to_string(),
            |interval| format!("{interval:?}")
        ),
    );
    let _ = ready.send(Some(Vsync { interval }));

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

/// The refresh interval the choreographer paces: from
/// `AChoreographer_getFrameInterval` (API 33) or `AChoreographer_getRefreshRate`
/// (API 29). Both are resolved with `dlsym` through [`super::window`]: linking
/// them directly would keep the shared library from loading on older systems,
/// before any of our code runs. `None` when neither exists or reports a usable
/// value.
///
/// # Safety
///
/// `choreographer` must be a live `AChoreographer`.
unsafe fn display_refresh_interval(
    choreographer: *mut ndk_sys::AChoreographer,
) -> Option<Duration> {
    type GetFrameInterval = unsafe extern "C" fn(*mut ndk_sys::AChoreographer) -> i64;
    type GetRefreshRate = unsafe extern "C" fn(*mut ndk_sys::AChoreographer) -> f32;
    let load = super::window::load_libandroid_symbol;
    // SAFETY: both symbols take the choreographer this thread owns, as the
    // function requires, and each has the type it is read as.
    unsafe {
        let symbol = load(b"AChoreographer_getFrameInterval\0");
        if !symbol.is_null() {
            let get_frame_interval: GetFrameInterval = std::mem::transmute(symbol);
            let nanos = get_frame_interval(choreographer);
            if nanos > 0 {
                return Some(Duration::from_nanos(nanos as u64));
            }
        }
        let symbol = load(b"AChoreographer_getRefreshRate\0");
        if symbol.is_null() {
            return None;
        }
        let get_refresh_rate: GetRefreshRate = std::mem::transmute(symbol);
        let hertz = get_refresh_rate(choreographer);
        (hertz.is_finite() && hertz > 0.0).then(|| Duration::from_secs_f64(1.0 / f64::from(hertz)))
    }
}

unsafe extern "C" fn on_vsync(
    _frame_time_nanos: std::os::raw::c_long,
    _data: *mut std::ffi::c_void,
) {
    FRAME_DUE.store(true, Ordering::Release);
    wake_looper(&MAIN_LOOPER);
}

fn wake_looper(looper: &AtomicPtr<ndk_sys::ALooper>) {
    let looper = looper.load(Ordering::Acquire);
    if !looper.is_null() {
        // SAFETY: `ALooper_wake` is documented as safe to call from any thread.
        unsafe { ndk_sys::ALooper_wake(looper) };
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

/// How long the loop may block on its looper: `None`, until something wakes
/// it, when nothing is scheduled; zero with a frame due; otherwise until the
/// next delayed dispatcher task or the fallback frame. `can_draw` is whether
/// the loop would take a frame right now; while the window is inactive a due
/// frame stays owed but does not shorten the wait.
///
/// Blocking without a limit is safe because every source of work wakes the
/// looper: commands and keyboard input through [`wake`], main-thread and
/// delayed dispatcher tasks through the dispatcher, a due frame through the
/// vsync thread. An idle app, in the foreground as in the background, costs
/// no wake-up.
pub(crate) fn poll_timeout(next_delayed_task: Option<Instant>, can_draw: bool) -> Option<Duration> {
    let now = Instant::now();
    let mut timeout = next_delayed_task.map(|due| due.saturating_duration_since(now));
    if can_draw {
        let frame = with_pacer(|pacer| pacer.poll_timeout(now)).flatten();
        if let Some(frame) = frame {
            timeout = Some(match timeout {
                Some(until_task) => until_task.min(frame),
                None => frame,
            });
        }
    }
    // The loops hand this to `ALooper_pollOnce` in whole milliseconds; round
    // up so a sub-millisecond remainder does not become a zero-timeout spin.
    timeout.map(|timeout| Duration::from_millis(timeout.as_micros().div_ceil(1000) as u64))
}

/// Wakes the loop from any thread so it notices work that arrived outside
/// the looper's file descriptors (`TEXT_INPUT_DIRTY`, [`schedule_frame`]
/// from another thread). A no-op before [`install`].
pub(crate) fn wake() {
    wake_looper(&MAIN_LOOPER);
}
