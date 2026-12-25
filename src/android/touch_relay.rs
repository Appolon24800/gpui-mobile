//! Android touches on their way to GPUI.
//!
//! A finger that lands or lifts reaches GPUI at once. Its movement waits for
//! the next frame, which gets the position the finger had a fixed time before
//! the refresh it is drawn for (see [`TouchResampler`]).

use std::{collections::HashMap, time::Instant};

use gpui::{point, px, TouchEvent, TouchId, TouchPhase};

use super::TouchPoint;
use crate::{
    fling_guard::FlingGuard,
    touch_resampler::{Report, TouchResampler, LATENCY},
};

/// The contacts of one window.
pub(crate) struct TouchRelay {
    next_id: u64,
    /// Android reuses a pointer ID once its finger lifted. GPUI wants each contact named once.
    contacts: HashMap<i32, TouchId>,
    resampler: TouchResampler,
    /// Keeps a contact that stops a fling from inheriting its axis.
    fling_guard: FlingGuard,
}

impl TouchRelay {
    pub(crate) fn new() -> Self {
        Self {
            next_id: 0,
            contacts: HashMap::new(),
            resampler: TouchResampler::default(),
            fling_guard: FlingGuard::new(),
        }
    }

    /// Takes in one pointer of a `MotionEvent`. `scale` is the window's.
    pub(crate) fn handle(
        &mut self,
        touch: &TouchPoint,
        scale: f32,
        emit: &mut dyn FnMut(TouchEvent),
    ) {
        let report = Report {
            time: touch.time,
            x: touch.x,
            y: touch.y,
        };
        let phase = match touch.action {
            0 => TouchPhase::Started,
            1 => TouchPhase::Ended,
            2 => return self.resampler.report(touch.id, report),
            3 => TouchPhase::Cancelled,
            _ => return,
        };
        if phase == TouchPhase::Started {
            let id = self.allocate();
            self.contacts.insert(touch.id, id);
            self.resampler.land(touch.id, report);
            return self.emit(id, phase, report, scale, emit);
        }
        let Some(id) = self.contacts.remove(&touch.id) else {
            return;
        };
        let unshown = self.resampler.lift(touch.id);
        if let Some(unshown) = unshown.filter(|_| phase == TouchPhase::Ended) {
            self.emit(id, TouchPhase::Moved, unshown, scale, emit);
        }
        self.emit(id, phase, report, scale, emit);
    }

    /// Moves the contacts to where they are in the frame drawn for `frame_time`.
    pub(crate) fn frame(
        &mut self,
        frame_time: Instant,
        scale: f32,
        emit: &mut dyn FnMut(TouchEvent),
    ) {
        for (pointer, report) in self.resampler.frame(frame_time) {
            if let Some(id) = self.contacts.get(&pointer).copied() {
                self.emit(id, TouchPhase::Moved, report, scale, emit);
            }
        }
    }

    /// Whether a contact has moved further than the last frame showed.
    pub(crate) fn is_behind(&self) -> bool {
        self.resampler.is_behind()
    }

    fn allocate(&mut self) -> TouchId {
        let id = TouchId(self.next_id);
        self.next_id = self.next_id.checked_add(1).expect("touch ID exhausted");
        id
    }

    fn emit(
        &mut self,
        id: TouchId,
        phase: TouchPhase,
        report: Report,
        scale: f32,
        emit: &mut dyn FnMut(TouchEvent),
    ) {
        let event = TouchEvent {
            id,
            phase,
            position: point(px(report.x / scale), px(report.y / scale)),
            predicted_position: None,
            // A frame shows where the finger was that long before it, so that is the frame a
            // report belongs to. A fling then carries on where the last drawn position left off.
            time: Some(report.time + LATENCY),
            force: None,
            timestamp: None,
        };
        let next_id = &mut self.next_id;
        self.fling_guard.relay(
            event,
            || {
                let id = TouchId(*next_id);
                *next_id = next_id.checked_add(1).expect("touch ID exhausted");
                id
            },
            emit,
        );
    }
}
