//! Frame demand gated to a vsync source, for hosts that run their own loop
//! (the Android loops in `android::jni` and `android::host`).
//!
//! [`frame_demand::FrameDemand`](crate::frame_demand::FrameDemand) is the
//! shape for a host whose frame source ticks by itself (a `CADisplayLink`):
//! demand resumes the source, the source ticks until a tick finds no demand.
//! A loop that polls an `ALooper` has no source of its own; it wants to know
//! *when* to draw. `FramePacer` answers that: demand posts one vsync callback
//! (`AChoreographer` on Android), the callback marks a frame as due, and the
//! loop draws exactly one frame per marked vsync. Demand raised while a
//! callback is posted or a frame is already due is folded into it, so a
//! window that is notified fifty times between two vsyncs still draws once.
//!
//! Waiting for a vsync only makes sense while the loop keeps up with them.
//! Once the previous frame took a whole interval or longer, the vsync it
//! would wait for has already passed, and waiting for the next one only
//! delays the frame (and the input batched behind it — GPUI stamps touches
//! when they are dispatched, and a gap over 40 ms between samples kills a
//! fling). Such demand is served at once; a loop that is behind draws
//! back-to-back, exactly as it did before pacing, and returns to vsync
//! pacing as soon as a frame fits the interval again. The first frame after
//! an idle period is served at once for the same reason. The interval is the
//! display's own, which a vsync source measures: pacing a 120 Hz display by
//! 60 Hz holds every frame a little over 8 ms long until every other vsync.
//!
//! Without a vsync source (no looper on the thread, tests) the pacer falls
//! back to a wall clock: demand becomes due one frame interval after the
//! previous frame, and [`poll_timeout`](Self::poll_timeout) tells the loop
//! how long it may sleep before then.
//!
//! Main thread only, like everything in GPUI.

use std::{
    cell::Cell,
    time::{Duration, Instant},
};

/// The refresh intervals a measurement is taken for, 500 Hz down to 20 Hz.
/// Anything else was not two consecutive vsyncs.
const REFRESH_RANGE: std::ops::RangeInclusive<Duration> =
    Duration::from_millis(2)..=Duration::from_millis(50);

/// How long after a vsync the refreshes that follow it can be counted from it. The interval is
/// measured to a few microseconds, which adds up.
const MAX_EXTRAPOLATION: Duration = Duration::from_millis(100);

/// Posts one vsync callback that will call [`FramePacer::on_vsync`].
pub(crate) type PostVsync = Box<dyn Fn()>;

/// The refresh interval two consecutive vsyncs were `apart`, in nanoseconds,
/// when that is one a display has.
pub(crate) fn measured_interval(apart: i64) -> Option<Duration> {
    let interval = Duration::from_nanos(apart.max(0) as u64);
    REFRESH_RANGE.contains(&interval).then_some(interval)
}

/// The latest refresh at `now` on a display that refreshed at `vsync` and does so every
/// `interval`. After an idle time that would only be a guess, so `now` itself is the answer.
pub(crate) fn latest_refresh(vsync: Instant, interval: Duration, now: Instant) -> Instant {
    let since = now.saturating_duration_since(vsync);
    if since > MAX_EXTRAPOLATION {
        return now;
    }
    let refreshes = since.as_nanos() / interval.as_nanos().max(1);
    vsync + interval * refreshes as u32
}

/// The furthest a refresh begins from the middle of the millisecond Android names it by, with some
/// room for how exactly the interval is known.
const NAMED_WITHIN: Duration = Duration::from_micros(800);

/// The refresh that began in the millisecond around `told`, on a display that refreshed at `vsync`
/// and does so every `interval`. `told` itself when none did, as when the display has just changed
/// its rate or a vsync was missed as the interval was measured.
pub(crate) fn refresh_named(vsync: Instant, interval: Duration, told: Instant) -> Instant {
    let apart = |a: Instant, b: Instant| a.max(b) - a.min(b);
    let since = apart(told, vsync);
    if since > MAX_EXTRAPOLATION {
        return told;
    }
    let refreshes = (since + interval / 2).as_nanos() / interval.as_nanos().max(1);
    let away = interval * refreshes as u32;
    let refresh = match told >= vsync {
        true => vsync.checked_add(away),
        false => vsync.checked_sub(away),
    };
    refresh
        .filter(|refresh| apart(*refresh, told) <= NAMED_WITHIN)
        .unwrap_or(told)
}

pub(crate) struct FramePacer {
    /// `None` paces by wall clock at `interval`.
    post_vsync: Option<PostVsync>,
    /// The display's refresh interval: how long a frame may take before the
    /// next one stops waiting for a vsync, and the spacing of the fallback
    /// clock. The vsync source measures it as the display changes its rate.
    interval: Cell<Duration>,
    /// A vsync callback is posted and has not fired yet.
    posted: Cell<bool>,
    /// A vsync fired (or the fallback clock ran out) and the frame it owes has
    /// not been taken yet.
    due: Cell<bool>,
    /// Fallback only: demand is waiting for this instant.
    fallback_due_at: Cell<Option<Instant>>,
    /// Fallback only: when the previous frame was taken, to space the next.
    last_frame_at: Cell<Option<Instant>>,
}

impl FramePacer {
    /// A pacer driven by a vsync source: `post_vsync` posts one callback that
    /// must end in [`on_vsync`](Self::on_vsync). `interval` is the display's
    /// refresh interval.
    pub(crate) fn with_vsync(post_vsync: PostVsync, interval: Duration) -> Self {
        Self {
            post_vsync: Some(post_vsync),
            interval: Cell::new(interval),
            posted: Cell::new(false),
            due: Cell::new(false),
            fallback_due_at: Cell::new(None),
            last_frame_at: Cell::new(None),
        }
    }

    /// A pacer without a vsync source, spacing frames `interval` apart.
    pub(crate) fn with_clock(interval: Duration) -> Self {
        Self {
            post_vsync: None,
            interval: Cell::new(interval),
            posted: Cell::new(false),
            due: Cell::new(false),
            fallback_due_at: Cell::new(None),
            last_frame_at: Cell::new(None),
        }
    }

    /// Sets the display's refresh interval, which the vsync source measures
    /// because a display changes its rate to save power. A shorter interval
    /// from here on lets frames it had been waiting for start at once.
    pub(crate) fn set_interval(&self, interval: Duration) {
        self.interval.set(interval);
    }

    /// Records demand for a frame. The first demand since the last frame
    /// posts a vsync callback; later ones ride on it. Demand that arrives an
    /// interval or more after the last frame began is due at once (see the
    /// module docs).
    pub(crate) fn schedule(&self, now: Instant) {
        if self.posted.get() || self.due.get() || self.fallback_due_at.get().is_some() {
            return;
        }
        let interval_elapsed = self
            .last_frame_at
            .get()
            .is_none_or(|last| now.duration_since(last) >= self.interval.get());
        match &self.post_vsync {
            Some(_) if interval_elapsed => self.due.set(true),
            Some(post) => {
                self.posted.set(true);
                post();
            }
            None => {
                let earliest = self
                    .last_frame_at
                    .get()
                    .map_or(now, |last| last + self.interval.get());
                self.fallback_due_at.set(Some(earliest.max(now)));
            }
        }
    }

    /// The posted vsync callback fired: the frame it owes is now due.
    pub(crate) fn on_vsync(&self) {
        self.posted.set(false);
        self.due.set(true);
    }

    /// Takes the due frame, if any. The loop draws when this returns `true`
    /// and only then; a frame left untaken (window inactive) stays due.
    pub(crate) fn take_frame(&self, now: Instant) -> bool {
        if self.due.replace(false) {
            self.last_frame_at.set(Some(now));
            return true;
        }
        match self.fallback_due_at.get() {
            Some(due_at) if due_at <= now => {
                self.fallback_due_at.set(None);
                self.last_frame_at.set(Some(now));
                true
            }
            _ => false,
        }
    }

    /// Whether a frame is wanted: posted, due, or waiting on the fallback
    /// clock.
    #[cfg(test)]
    fn has_demand(&self) -> bool {
        self.posted.get() || self.due.get() || self.fallback_due_at.get().is_some()
    }

    /// Forgets a posted callback (the vsync source may have been paused
    /// while the app was in the background) and posts afresh so demand that
    /// piled up meanwhile is served. A stale callback that fires later marks
    /// one extra frame due, which GPUI answers with a no-op when nothing is
    /// dirty.
    pub(crate) fn resume(&self, now: Instant) {
        self.posted.set(false);
        self.schedule(now);
    }

    /// How long the loop may block before it has something to do: zero while
    /// a frame is due, the time until the fallback frame otherwise, and
    /// `None` when only the vsync callback (delivered through the looper) or
    /// an unrelated wakeup can bring work.
    pub(crate) fn poll_timeout(&self, now: Instant) -> Option<Duration> {
        if self.due.get() {
            return Some(Duration::ZERO);
        }
        self.fallback_due_at
            .get()
            .map(|due_at| due_at.saturating_duration_since(now))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, rc::Rc};

    const INTERVAL: Duration = Duration::from_millis(16);

    /// A vsync pacer that has just drawn a frame at `now`, so the next
    /// demand is inside the interval and waits for a vsync.
    fn vsync_pacer_after_frame(now: Instant) -> (FramePacer, Rc<Cell<u32>>) {
        let posts = Rc::new(Cell::new(0));
        let counter = Rc::clone(&posts);
        let pacer =
            FramePacer::with_vsync(Box::new(move || counter.set(counter.get() + 1)), INTERVAL);
        pacer.schedule(now);
        assert!(pacer.take_frame(now), "the first frame is served at once");
        (pacer, posts)
    }

    #[test]
    fn a_frame_belongs_to_the_refresh_it_begins_in() {
        let vsync = Instant::now();
        let at = |ms: u64| latest_refresh(vsync, INTERVAL, vsync + Duration::from_millis(ms));
        assert_eq!(at(0), vsync);
        assert_eq!(at(15), vsync);
        assert_eq!(at(16), vsync + INTERVAL);
        assert_eq!(at(40), vsync + INTERVAL * 2);
        let idle = vsync + Duration::from_secs(3);
        assert_eq!(latest_refresh(vsync, INTERVAL, idle), idle);
    }

    #[test]
    fn a_refresh_no_interval_leads_to_is_taken_as_told() {
        let vsync = Instant::now();
        // The interval measured over a vsync that was missed is twice as long.
        let interval = Duration::from_nanos(16_666_667);
        let told = vsync + Duration::from_micros(8_500);
        assert_eq!(refresh_named(vsync, interval, told), told);
        let next = vsync + Duration::from_micros(16_500);
        assert_eq!(refresh_named(vsync, interval, next), vsync + interval);
    }

    #[test]
    fn a_refresh_is_found_from_a_time_in_whole_milliseconds() {
        let start = Instant::now();
        // An interval measured a little short or long moves every refresh worked out from it.
        for (interval, off) in [(8_333_333, 0), (8_333_333, 2_000), (8_331_333, 0)] {
            let every = Duration::from_nanos(8_333_333);
            let vsync = start + every * 12;
            for n in 0..24u32 {
                let refresh = start + every * n + Duration::from_nanos(off);
                let nanos = refresh.duration_since(start).as_nanos() as u64;
                // The middle of the millisecond the refresh began in.
                let told = start + Duration::from_nanos(nanos / 1_000_000 * 1_000_000 + 500_000);
                let found = refresh_named(vsync, Duration::from_nanos(interval), told);
                let apart = found.max(refresh) - found.min(refresh);
                assert!(
                    apart < Duration::from_micros(50),
                    "refresh {n}: {apart:?} off"
                );
            }
        }
    }

    #[test]
    fn first_frame_does_not_wait_for_a_vsync() {
        let posts = Rc::new(Cell::new(0));
        let counter = Rc::clone(&posts);
        let pacer =
            FramePacer::with_vsync(Box::new(move || counter.set(counter.get() + 1)), INTERVAL);
        let now = Instant::now();

        pacer.schedule(now);

        assert_eq!(posts.get(), 0);
        assert_eq!(pacer.poll_timeout(now), Some(Duration::ZERO));
        assert!(pacer.take_frame(now));
    }

    #[test]
    fn demand_posts_one_callback_until_it_fires() {
        let now = Instant::now();
        let (pacer, posts) = vsync_pacer_after_frame(now);
        let now = now + Duration::from_millis(1);

        pacer.schedule(now);
        pacer.schedule(now);
        pacer.schedule(now);

        assert_eq!(posts.get(), 1);
        assert!(pacer.has_demand());
        assert!(!pacer.take_frame(now), "nothing is due before the vsync");
        assert_eq!(
            pacer.poll_timeout(now),
            None,
            "the looper delivers the vsync"
        );
    }

    #[test]
    fn vsync_makes_one_frame_due_and_the_next_demand_posts_again() {
        let now = Instant::now();
        let (pacer, posts) = vsync_pacer_after_frame(now);
        let now = now + Duration::from_millis(1);

        pacer.schedule(now);
        pacer.on_vsync();
        assert_eq!(pacer.poll_timeout(now), Some(Duration::ZERO));
        assert!(pacer.take_frame(now));
        assert!(!pacer.take_frame(now), "a vsync owes exactly one frame");
        assert!(!pacer.has_demand());

        pacer.schedule(now + Duration::from_millis(1));
        assert_eq!(posts.get(), 2);
    }

    #[test]
    fn demand_while_a_frame_is_due_does_not_post() {
        let now = Instant::now();
        let (pacer, posts) = vsync_pacer_after_frame(now);
        let now = now + Duration::from_millis(1);

        pacer.schedule(now);
        pacer.on_vsync();
        pacer.schedule(now);

        assert_eq!(posts.get(), 1);
        assert!(pacer.take_frame(now));
        assert!(!pacer.take_frame(now));
    }

    #[test]
    fn a_frame_that_overran_the_interval_is_served_at_once() {
        let now = Instant::now();
        let (pacer, posts) = vsync_pacer_after_frame(now);

        // The frame taken at `now` took 40 ms; the vsync it would wait for
        // has passed, so the demand it re-raised is due right away.
        let later = now + Duration::from_millis(40);
        pacer.schedule(later);

        assert_eq!(posts.get(), 0);
        assert_eq!(pacer.poll_timeout(later), Some(Duration::ZERO));
        assert!(pacer.take_frame(later));

        // Back within the interval: vsync pacing again.
        pacer.schedule(later + Duration::from_millis(5));
        assert_eq!(posts.get(), 1);
    }

    #[test]
    fn untaken_frame_stays_due_for_an_inactive_window() {
        let now = Instant::now();
        let (pacer, _posts) = vsync_pacer_after_frame(now);
        let now = now + Duration::from_millis(1);

        pacer.schedule(now);
        pacer.on_vsync();
        // The loop skips drawing while inactive …
        assert!(pacer.has_demand());
        // … and draws the owed frame once it is active again.
        assert!(pacer.take_frame(now + Duration::from_secs(5)));
    }

    #[test]
    fn resume_reposts_a_callback_that_may_never_fire() {
        let now = Instant::now();
        let (pacer, posts) = vsync_pacer_after_frame(now);
        let now = now + Duration::from_millis(1);

        pacer.schedule(now);
        assert_eq!(posts.get(), 1);

        pacer.resume(now);
        assert_eq!(posts.get(), 2);

        // The stale callback and the fresh one both fire: still one frame.
        pacer.on_vsync();
        pacer.on_vsync();
        assert!(pacer.take_frame(now));
        assert!(!pacer.take_frame(now));
    }

    #[test]
    fn a_measured_interval_decides_what_overran() {
        let now = Instant::now();
        let (pacer, posts) = vsync_pacer_after_frame(now);
        // The display turned out to run twice as fast as the pacer assumed.
        pacer.set_interval(INTERVAL / 2);

        // A frame as long as half the assumed interval overran a whole one of
        // the display's, so the demand it raised is due at once.
        let later = now + INTERVAL / 2;
        pacer.schedule(later);
        assert_eq!(posts.get(), 0);
        assert!(pacer.take_frame(later));

        // A frame inside the measured interval still waits for a vsync.
        pacer.schedule(later + Duration::from_millis(4));
        assert_eq!(posts.get(), 1);
    }

    #[test]
    fn an_interval_is_read_for_the_rates_a_display_has() {
        let hertz = |rate: i64| 1_000_000_000 / rate;
        assert_eq!(
            measured_interval(hertz(120)),
            Some(Duration::from_nanos(8_333_333))
        );
        assert_eq!(
            measured_interval(hertz(60)),
            Some(Duration::from_nanos(16_666_666))
        );
        assert_eq!(measured_interval(1_000), None, "far too short");
        assert_eq!(measured_interval(-8_333_333), None, "backwards in time");
    }

    #[test]
    fn clock_fallback_spaces_frames_by_the_interval() {
        let pacer = FramePacer::with_clock(INTERVAL);
        let t0 = Instant::now();

        pacer.schedule(t0);
        assert_eq!(pacer.poll_timeout(t0), Some(Duration::ZERO));
        assert!(pacer.take_frame(t0), "the first frame is due at once");

        pacer.schedule(t0 + Duration::from_millis(1));
        assert_eq!(
            pacer.poll_timeout(t0 + Duration::from_millis(1)),
            Some(Duration::from_millis(15))
        );
        assert!(!pacer.take_frame(t0 + Duration::from_millis(10)));
        assert!(pacer.take_frame(t0 + INTERVAL));
        assert!(!pacer.has_demand());
    }

    #[test]
    fn clock_fallback_folds_demand_into_the_pending_frame() {
        let pacer = FramePacer::with_clock(INTERVAL);
        let t0 = Instant::now();

        pacer.schedule(t0);
        pacer.schedule(t0 + Duration::from_millis(5));
        assert!(pacer.take_frame(t0 + Duration::from_millis(5)));
        assert!(!pacer.take_frame(t0 + Duration::from_millis(5)));
    }
}
