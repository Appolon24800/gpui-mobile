//! Tells Android how much work the frames are, so the CPU runs as fast as they
//! need and no faster.
//!
//! The kernel guesses a thread's speed from its past load. A thread that draws
//! for a third of each refresh and sleeps for the rest looks lightly loaded, and
//! ends up on a small or slow core exactly when a page starts to move. Android's
//! own renderer corrects that through a performance hint session, and a loop that
//! draws by itself has to do the same.
//!
//! The functions are resolved at runtime, because they came with Android 13 and
//! linking them would keep the library from loading on anything older. On a
//! device whose power service takes no hints there is no session, and nothing
//! here does any work.

use std::{ffi::c_void, ptr::NonNull, time::Duration};

type GetManager = unsafe extern "C" fn() -> *mut c_void;
type CreateSession = unsafe extern "C" fn(*mut c_void, *const i32, usize, i64) -> *mut c_void;
type SetDuration = unsafe extern "C" fn(*mut c_void, i64) -> i32;
type CloseSession = unsafe extern "C" fn(*mut c_void);

/// The share of a refresh the CPU may take, in percent. What is left is for the
/// GPU. Android's own renderer aims for the same.
const CPU_SHARE: u32 = 70;

/// The hint session of the thread that made it.
pub(crate) struct FrameHint {
    /// `None` until the refresh interval is known.
    session: Option<Session>,
    /// This device takes no hints, or refused a session.
    unsupported: bool,
}

struct Session {
    raw: NonNull<c_void>,
    target: Duration,
    set_target: SetDuration,
    report: SetDuration,
    close: CloseSession,
}

impl FrameHint {
    pub(crate) fn new() -> Self {
        Self {
            session: None,
            unsupported: false,
        }
    }

    /// Runs `frame`, which draws one frame on this thread, and reports how long
    /// it kept the CPU. Time spent waiting, for the GPU say, is not counted: a
    /// faster CPU would not shorten it.
    pub(crate) fn measure(&mut self, interval: Option<Duration>, frame: impl FnOnce()) {
        let Some(interval) = interval.filter(|_| !self.unsupported) else {
            return frame();
        };
        let target = interval * CPU_SHARE / 100;
        if self.session.is_none() {
            self.session = Session::create(target);
            self.unsupported = self.session.is_none();
        }
        let Some(session) = &mut self.session else {
            return frame();
        };
        session.aim(target);
        let before = cpu_time();
        frame();
        let status = session.report(cpu_time().saturating_sub(before));
        if status != 0 {
            // The power service went away. Drawing goes on as if there were none.
            log::warn!("frame_hint: a report failed with status {status}, no more hints");
            self.session = None;
            self.unsupported = true;
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: nothing uses the session after this.
        unsafe { (self.close)(self.raw.as_ptr()) };
    }
}

impl Session {
    fn create(target: Duration) -> Option<Self> {
        // SAFETY: the types are those of `android/performance_hint.h`.
        unsafe {
            let manager: GetManager = std::mem::transmute(symbol(c"APerformanceHint_getManager")?);
            let create: CreateSession =
                std::mem::transmute(symbol(c"APerformanceHint_createSession")?);
            let set_target: SetDuration =
                std::mem::transmute(symbol(c"APerformanceHint_updateTargetWorkDuration")?);
            let report: SetDuration =
                std::mem::transmute(symbol(c"APerformanceHint_reportActualWorkDuration")?);
            let close: CloseSession =
                std::mem::transmute(symbol(c"APerformanceHint_closeSession")?);
            let manager = NonNull::new(manager())?;
            let thread = libc::gettid();
            let raw = NonNull::new(create(manager.as_ptr(), &thread, 1, nanos(target)))?;
            log::info!("frame_hint: session for {target:?} a frame");
            Some(Self {
                raw,
                target,
                set_target,
                report,
                close,
            })
        }
    }

    /// Follows the display's refresh rate. The interval is measured, so small
    /// differences mean nothing.
    fn aim(&mut self, target: Duration) {
        if self.target.abs_diff(target) < Duration::from_micros(200) {
            return;
        }
        self.target = target;
        // SAFETY: the session is live, and this thread is the only one that uses it.
        unsafe { (self.set_target)(self.raw.as_ptr(), nanos(target)) };
    }

    /// Answers with zero, or with the error.
    fn report(&self, work: Duration) -> i32 {
        // Android refuses a duration of zero.
        // SAFETY: as in `aim`.
        unsafe { (self.report)(self.raw.as_ptr(), nanos(work).max(1)) }
    }
}

fn nanos(duration: Duration) -> i64 {
    duration.as_nanos() as i64
}

fn symbol(name: &std::ffi::CStr) -> Option<*mut c_void> {
    // SAFETY: a lookup by a C string.
    let symbol = unsafe { libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr()) };
    (!symbol.is_null()).then_some(symbol)
}

/// How long this thread has run on a core.
fn cpu_time() -> Duration {
    let mut time = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `time` is valid for writes, and the call cannot fail for this clock.
    unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut time) };
    Duration::new(time.tv_sec as u64, time.tv_nsec as u32)
}
