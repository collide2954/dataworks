// SPDX-License-Identifier: Apache-2.0
//! Editor zoom: Ctrl+wheel (Cmd+wheel on macOS) over an editor, or Increase
//! / Decrease / Reset Font Size, changes the font size of every editor for
//! the session. A small hint in the editor's corner says the new size for a
//! moment and offers to reset it, as in JetBrains IDEs.

use std::time::{Duration, Instant};

use dataworks_ui::code::Metrics;
use dataworks_ui::fonts;

use iced::Task;

use super::{App, Message};

/// The default editor font size.
pub(crate) const DEFAULT: f32 = fonts::BODY;
/// The smallest and largest sizes zoom reaches.
const MIN: f32 = 8.0;
const MAX: f32 = 36.0;
/// How long the hint stays after the last change.
const HINT: Duration = Duration::from_secs(2);

/// The editors' zoom.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Zoom {
    /// The font size, in whole points.
    size: f32,
    /// Wheel notches not yet a whole point (trackpads).
    partial: f32,
    /// When the size last changed, while the hint shows.
    hint: Option<Instant>,
}

impl Default for Zoom {
    fn default() -> Self {
        Self {
            size: DEFAULT,
            partial: 0.0,
            hint: None,
        }
    }
}

impl Zoom {
    /// The editor font size.
    pub(crate) const fn size(&self) -> f32 {
        self.size
    }

    /// The editor's grid at this size.
    pub(crate) fn metrics(&self) -> Metrics {
        Metrics {
            size: self.size,
            line_height: (self.size * 1.6).round(),
            ..Metrics::default()
        }
    }

    /// Sets the size, kept whole and in range; returns whether it changed.
    fn set(&mut self, size: f32, now: Instant) -> bool {
        let size = size.round().clamp(MIN, MAX);
        let changed = (size - self.size).abs() > f32::EPSILON;
        self.size = size;
        self.hint = Some(now);
        changed
    }

    /// Whether the hint shows at `now`.
    pub(crate) fn hint_shown(&self, now: Instant) -> bool {
        self.hint
            .is_some_and(|at| now.saturating_duration_since(at) < HINT)
    }
}

impl App {
    /// Zooms by `notches` of the wheel, one point per notch.
    pub(super) fn zoom_by(&mut self, notches: f32) -> Task<Message> {
        let now = self.tick();
        self.zoom.partial += notches;
        let whole = self.zoom.partial.trunc();
        self.zoom.partial -= whole;
        if whole != 0.0 {
            self.zoom.set(self.zoom.size + whole, now);
        }
        Task::none()
    }

    /// Zooms by whole `points`, for a command.
    pub(super) fn zoom_points(&mut self, points: f32) -> Task<Message> {
        let now = self.tick();
        self.zoom.partial = 0.0;
        self.zoom.set(self.zoom.size + points, now);
        Task::none()
    }

    /// Sets the editor font size, as the zoom hint's Reset does.
    pub(super) fn zoom_to(&mut self, size: f32) {
        let now = self.tick();
        self.zoom.partial = 0.0;
        self.zoom.set(size, now);
    }

    /// Hides the hint once it has stayed long enough.
    pub(super) fn zoom_tick(&mut self, now: Instant) {
        if self.zoom.hint.is_some() && !self.zoom.hint_shown(now) {
            self.zoom.hint = None;
        }
    }

    /// Whether a clock is needed to hide the hint.
    pub(super) const fn zoom_wants_ticks(&self) -> bool {
        self.zoom.hint.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::app;
    use crate::args::Args;
    use crate::keymap::Command;

    #[test]
    fn zooms_in_whole_points_within_limits() {
        let mut a = app(Args::default());
        assert!((a.zoom.size() - DEFAULT).abs() < f32::EPSILON);
        let _task = a.update(Message::Zoom(1.0));
        assert!((a.zoom.size() - 14.0).abs() < f32::EPSILON);
        assert!((a.zoom.metrics().line_height - 22.0).abs() < f32::EPSILON);
        let _task = a.update(Message::Zoom(-0.4));
        let _task = a.update(Message::Zoom(-0.4));
        assert!(
            (a.zoom.size() - 14.0).abs() < f32::EPSILON,
            "not a point yet"
        );
        let _task = a.update(Message::Zoom(-0.4));
        assert!(
            (a.zoom.size() - 13.0).abs() < f32::EPSILON,
            "a trackpad adds up"
        );
        let _task = a.update(Message::Zoom(100.0));
        assert!((a.zoom.size() - MAX).abs() < f32::EPSILON);
        let _task = a.update(Message::Command(Command::DecreaseFontSize));
        assert!((a.zoom.size() - (MAX - 1.0)).abs() < f32::EPSILON);
        let _task = a.update(Message::Command(Command::ResetFontSize));
        assert!((a.zoom.size() - DEFAULT).abs() < f32::EPSILON);
        let _task = a.update(Message::Command(Command::IncreaseFontSize));
        assert!((a.zoom.size() - (DEFAULT + 1.0)).abs() < f32::EPSILON);
    }

    #[test]
    fn the_hint_shows_for_a_moment() {
        let mut a = app(Args::default());
        assert!(!a.zoom_wants_ticks());
        let _task = a.update(Message::Zoom(1.0));
        let t0 = a.now;
        assert!(a.zoom.hint_shown(t0) && a.zoom_wants_ticks() && a.wants_ticks());
        let _task = a.update(Message::Frame(t0 + Duration::from_secs(1)));
        assert!(a.zoom.hint_shown(a.now), "still there");
        let _task = a.update(Message::Frame(t0 + HINT));
        assert!(!a.zoom_wants_ticks() && !a.wants_ticks(), "gone");
    }
}
