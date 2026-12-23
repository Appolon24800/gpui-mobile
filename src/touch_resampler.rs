//! Finds where each finger was at the time a frame is drawn for.
//!
//! A touch panel reports on its own clock, and each report reaches the loop
//! through another thread, within a millisecond of the moment a frame begins.
//! A loop that hands reports on as they arrive draws some frames with none and
//! the next with two, so content under a steady finger stands still and then
//! jumps twice as far, at a full frame rate.
//!
//! Android's own views avoid that by asking, once a frame, where the finger was
//! a fixed time before the frame. This is the same calculation, with the same
//! constants, as `InputConsumer::resampleTouchState` in AOSP (Apache-2.0), for
//! a loop that draws on a thread of its own and so gets the reports as they
//! come: [`TouchResampler::report`] keeps them and [`TouchResampler::frame`]
//! answers with one position a finger. A finger that lands or lifts is not
//! moved to a frame, only the movement between the two is.
//!
//! Main thread only, like everything in GPUI.

use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

/// How far before the frame the fingers are looked up. Late enough that most
/// frames find a report on both sides, so little has to be predicted.
pub(crate) const LATENCY: Duration = Duration::from_millis(5);
/// Two reports closer together than this say nothing about the speed.
const MIN_APART: Duration = Duration::from_millis(2);
/// Two reports further apart than this are two movements, not one. A finger
/// that has sent nothing for as long has come to rest.
const MAX_APART: Duration = Duration::from_millis(20);
/// The furthest a position is predicted past the last report.
const MAX_PREDICTION: Duration = Duration::from_millis(8);
/// The reports kept per finger: two frames of a panel that reports 480 times a
/// second, on a display that draws 120.
const KEPT: usize = 8;

/// Where a finger was, in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Report {
    pub(crate) time: Instant,
    pub(crate) x: f32,
    pub(crate) y: f32,
}

struct Finger {
    id: i32,
    /// Oldest first, never empty.
    reports: VecDeque<Report>,
    /// What the loop was last told, with the time it was looked up for.
    told: Report,
}

/// The fingers on the panel and their latest reports.
#[derive(Default)]
pub(crate) struct TouchResampler {
    fingers: Vec<Finger>,
}

impl TouchResampler {
    /// A finger landed.
    pub(crate) fn land(&mut self, id: i32, report: Report) {
        self.fingers.retain(|finger| finger.id != id);
        self.fingers.push(Finger {
            id,
            reports: VecDeque::from([report]),
            told: report,
        });
    }

    /// A finger moved. Its position reaches the loop with a later
    /// [`frame`](Self::frame).
    pub(crate) fn report(&mut self, id: i32, report: Report) {
        let Some(finger) = self.fingers.iter_mut().find(|finger| finger.id == id) else {
            return;
        };
        if report.time < finger.newest().time {
            return;
        }
        if finger.reports.len() == KEPT {
            finger.reports.pop_front();
        }
        finger.reports.push_back(report);
    }

    /// A finger lifted or was taken away. Answers with its last report when no
    /// frame has shown that yet, so its speed is measured up to the end.
    pub(crate) fn lift(&mut self, id: i32) -> Option<Report> {
        let at = self.fingers.iter().position(|finger| finger.id == id)?;
        let finger = self.fingers.remove(at);
        let newest = finger.newest();
        (newest.time > finger.told.time).then_some(newest)
    }

    /// Where the fingers that moved are in the frame drawn for `frame_time`.
    pub(crate) fn frame(&mut self, frame_time: Instant) -> Vec<(i32, Report)> {
        let Some(at) = frame_time.checked_sub(LATENCY) else {
            return Vec::new();
        };
        self.fingers
            .iter_mut()
            .filter_map(|finger| finger.look_up(at).map(|report| (finger.id, report)))
            .collect()
    }

    /// Whether a finger has moved further than the loop was told, so another
    /// frame is needed even if no report follows.
    pub(crate) fn is_behind(&self) -> bool {
        self.fingers.iter().any(|finger| {
            let newest = finger.newest();
            (finger.told.x, finger.told.y) != (newest.x, newest.y)
        })
    }
}

impl Finger {
    fn newest(&self) -> Report {
        *self.reports.back().expect("a finger has landed")
    }

    /// The position at `at`, when it differs from what the loop was last told.
    fn look_up(&mut self, at: Instant) -> Option<Report> {
        if at <= self.told.time {
            return None;
        }
        let (x, y) = self.position(at);
        if (x, y) == (self.told.x, self.told.y) {
            return None;
        }
        self.told = Report { time: at, x, y };
        Some(self.told)
    }

    fn position(&self, at: Instant) -> (f32, f32) {
        let newest = self.newest();
        let after = self.reports.iter().position(|report| report.time > at);
        let (from, to, at) = match after {
            // Between two reports.
            Some(after) if after > 0 => (self.reports[after - 1], self.reports[after], at),
            // Before the finger landed.
            Some(_) => {
                let landed = self.reports[0];
                return (landed.x, landed.y);
            }
            // Past the last report: predict, but never for longer than half the
            // time the last two were apart.
            None => {
                let rested = at.duration_since(newest.time) > MAX_APART;
                let Some(before) = self.reports.iter().rev().nth(1).filter(|_| !rested) else {
                    return (newest.x, newest.y);
                };
                let apart = newest.time.duration_since(before.time);
                if !(MIN_APART..=MAX_APART).contains(&apart) {
                    return (newest.x, newest.y);
                }
                let limit = newest.time + (apart / 2).min(MAX_PREDICTION);
                (*before, newest, at.min(limit))
            }
        };
        let apart = to.time.duration_since(from.time).as_secs_f32();
        if apart <= 0. {
            return (to.x, to.y);
        }
        let part = at.duration_since(from.time).as_secs_f32() / apart;
        (
            from.x + (to.x - from.x) * part,
            from.y + (to.y - from.y) * part,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: Duration = Duration::from_nanos(8_333_333);

    fn report(time: Instant, y: f32) -> Report {
        Report { time, x: 0., y }
    }

    /// The steps the content takes, a frame each, under a finger that moves
    /// 2 px a millisecond on a panel that reports `every` so often and whose
    /// reports take `delay` ms to arrive.
    fn steps(every: Duration, delay: impl Fn(usize) -> f32) -> Vec<f32> {
        let start = Instant::now();
        let mut resampler = TouchResampler::default();
        resampler.land(1, report(start, 0.));
        let mut arriving = (1..60)
            .map(|n| {
                let time = start + every * n as u32;
                let moved = time.duration_since(start).as_secs_f32() * 2000.;
                let arrives = time + Duration::from_secs_f32(delay(n) / 1000.);
                (arrives, report(time, moved))
            })
            .peekable();
        let mut shown = 0.;
        let mut steps = Vec::new();
        for n in 1..20 {
            let frame_time = start + FRAME * n;
            // The frame begins a little after the refresh, by a varying time.
            let begins = frame_time + Duration::from_micros(300 + 500 * u64::from(n % 3));
            while let Some((_, moved)) = arriving.next_if(|(arrives, _)| *arrives <= begins) {
                resampler.report(1, moved);
            }
            let moved = resampler.frame(frame_time).first().map(|(_, at)| at.y);
            steps.push(moved.map_or(0., |y| y - std::mem::replace(&mut shown, y)));
        }
        steps
    }

    #[test]
    fn a_steady_finger_moves_the_content_by_equal_steps() {
        let expected = FRAME.as_secs_f32() * 2000.;
        for (hertz, delay) in [(240, 2.), (240, 3.), (120, 1.), (180, 3.)] {
            let every = Duration::from_secs(1) / hertz;
            // Delivery wavers by up to a millisecond, as the thread that carries it wakes.
            let steps = steps(every, |n| delay + (n % 4) as f32 * 0.25);
            for step in &steps[3..] {
                assert!(
                    (step - expected).abs() < expected * 0.12,
                    "{hertz} Hz, {delay} ms late: {steps:?}"
                );
            }
        }
    }

    #[test]
    fn a_finger_that_rests_ends_up_where_it_is() {
        let start = Instant::now();
        let mut resampler = TouchResampler::default();
        resampler.land(1, report(start, 0.));
        for n in 1..=4u32 {
            let time = start + Duration::from_millis(4) * n;
            resampler.report(1, report(time, 10. * n as f32));
        }
        let mut frame_time = start + Duration::from_millis(16);
        let mut last = 0.;
        let mut frames = 0;
        while resampler.is_behind() {
            for (_, at) in resampler.frame(frame_time) {
                last = at.y;
            }
            frame_time += FRAME;
            frames += 1;
            assert!(frames < 10, "still behind after {frames} frames");
        }
        assert_eq!(last, 40.);
        assert!(
            resampler.frame(frame_time).is_empty(),
            "nothing moved since"
        );
    }

    #[test]
    fn a_lift_hands_on_only_what_no_frame_has_shown() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut resampler = TouchResampler::default();
        resampler.land(1, report(start, 0.));
        resampler.report(1, report(at(4), 10.));
        resampler.report(1, report(at(8), 20.));
        assert_eq!(resampler.frame(at(11)).len(), 1);
        assert_eq!(resampler.lift(1), Some(report(at(8), 20.)));
        assert_eq!(resampler.lift(1), None, "the finger is gone");

        resampler.land(2, report(at(20), 0.));
        assert_eq!(resampler.lift(2), None, "a tap never moved");
    }

    #[test]
    fn fingers_do_not_share_their_reports() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut resampler = TouchResampler::default();
        resampler.land(1, report(start, 0.));
        resampler.land(2, report(start, 100.));
        resampler.report(1, report(at(10), 10.));
        resampler.report(2, report(at(10), 80.));
        let moved = resampler.frame(at(10));
        assert_eq!(moved.len(), 2);
        assert!((moved[0].1.y - 5.).abs() < 0.01, "{moved:?}");
        assert!((moved[1].1.y - 90.).abs() < 0.01, "{moved:?}");
    }
}
