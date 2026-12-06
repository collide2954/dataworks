// SPDX-License-Identifier: Apache-2.0
//! Balloons: a new notification shows for a few seconds in the window's
//! bottom-right corner, sliding in and out, as in JetBrains IDEs. It stays
//! in the Notifications tool window after the balloon goes.

use std::time::{Duration, Instant};

use dataworks_ui::motion::{self, Tween};
use iced::Task;

use super::{App, Level, Message, Notification, ease};
use crate::keymap::Command;
use crate::tools::Tool;

/// How long an information balloon stays.
const STAY: Duration = Duration::from_secs(8);
/// How long a warning or error stays: long enough to read twice.
const STAY_PROBLEM: Duration = Duration::from_secs(12);

/// How often the clock checks whether a balloon has stayed long enough.
pub(crate) const TICK: Duration = Duration::from_millis(250);

/// The balloon on screen.
#[derive(Debug, Clone)]
pub(crate) struct Balloon {
    pub note: Notification,
    since: Instant,
    /// Sliding in to `1`, out to `0`.
    shown: Tween,
    leaving: bool,
}

/// What the balloon was asked to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum BalloonEvent {
    /// Its close button.
    Close,
    /// Its action: runs the notification's command.
    Act(Command),
}

impl App {
    /// Shows a balloon for a notification added in the last update, unless
    /// screenshots are being taken or the Notifications tool window, which
    /// lists it already, is open.
    pub(crate) fn announce(&mut self, before: usize) {
        if self.notifications.len() <= before || self.screenshot.is_some() {
            return;
        }
        if self.tools.is_open(Tool::Notifications) {
            return;
        }
        let Some(note) = self.notifications.last().cloned() else {
            return;
        };
        let now = self.now.max(Instant::now());
        let mut shown = Tween::settled(0.0, now);
        ease(&mut shown, 1.0, now, motion::STANDARD, self.motion);
        self.motions.balloon = Some(Balloon {
            note,
            since: now,
            shown,
            leaving: false,
        });
        self.now = now;
    }

    /// Notifications shown in their open tool window have been read; the
    /// stripe's dot is for the rest.
    pub(super) fn mark_read(&mut self) {
        if self.tools.is_open(Tool::Notifications)
            || self.notifications.len() < self.read_notifications
        {
            self.read_notifications = self.notifications.len();
        }
    }

    /// Sends the balloon off once it has stayed long enough, and drops it
    /// once it has gone.
    pub(super) fn balloon_tick(&mut self, now: Instant) {
        let Some(b) = &mut self.motions.balloon else {
            return;
        };
        let stay = if b.note.level == Level::Info {
            STAY
        } else {
            STAY_PROBLEM
        };
        if !b.leaving && now.saturating_duration_since(b.since) >= stay {
            self.leave(now);
        } else if b.leaving && !b.shown.is_animating(now) {
            self.motions.balloon = None;
        }
    }

    fn leave(&mut self, now: Instant) {
        let motion = self.motion;
        if let Some(b) = &mut self.motions.balloon {
            if motion {
                b.leaving = true;
                ease(&mut b.shown, 0.0, now, motion::STANDARD, motion);
                self.now = now;
            } else {
                self.motions.balloon = None;
            }
        }
    }

    pub(super) fn balloon_event(&mut self, event: BalloonEvent) -> Task<Message> {
        let now = self.now.max(Instant::now());
        self.leave(now);
        match event {
            BalloonEvent::Close => Task::none(),
            BalloonEvent::Act(command) => self.command(command),
        }
    }

    /// How far the balloon has slid in, `0..=1`.
    pub(crate) fn balloon_shown(&self) -> f32 {
        #[allow(clippy::cast_possible_truncation, reason = "0..=1")]
        self.motions
            .balloon
            .as_ref()
            .map_or(0.0, |b| b.shown.value(self.now) as f32)
    }

    /// Whether the balloon is moving, so frames are needed.
    pub(super) fn balloon_moving(&self) -> bool {
        self.motions
            .balloon
            .as_ref()
            .is_some_and(|b| b.shown.is_animating(self.now))
    }

    /// Whether a clock is needed to send the balloon off or hide the
    /// zoom hint.
    pub(crate) fn wants_ticks(&self) -> bool {
        self.motions.balloon.is_some() || self.zoom_wants_ticks()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::{app, workspace};
    use crate::args::Args;

    fn note(level: Level) -> Notification {
        Notification {
            level,
            title: "Export finished".to_owned(),
            body: "Wrote 12 rows".to_owned(),
            action: Some(("Show", Command::Help)),
        }
    }

    #[test]
    fn new_notifications_slide_in_then_go() {
        let d = workspace();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        assert!(a.motion, "motion outside screenshots");
        let _task = a.update(Message::DismissNotification(99));
        assert!(
            a.motions.balloon.is_none(),
            "startup notifications stay quiet"
        );

        let before = a.notifications.len();
        a.notifications.push(note(Level::Info));
        a.announce(before);
        assert!(a.balloon_shown() < 0.5 && a.balloon_moving(), "slides in");
        let t0 = a.now;
        let _task = a.update(Message::Frame(t0 + motion::STANDARD));
        assert!((a.balloon_shown() - 1.0).abs() < 1e-6, "in place");
        assert!(a.wants_ticks() && !a.balloon_moving(), "only a clock now");

        let _task = a.update(Message::Frame(t0 + STAY));
        assert!(a.balloon_moving(), "leaving");
        let _task = a.update(Message::Frame(t0 + STAY + motion::STANDARD));
        assert!(a.motions.balloon.is_none() && !a.wants_ticks(), "gone");
        assert_eq!(a.notifications.len(), before + 1, "still listed");
    }

    #[test]
    fn the_tool_window_marks_notifications_read() {
        let d = workspace();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        let unread = |a: &App| a.notifications.len() > a.read_notifications;
        a.notifications.push(note(Level::Info));
        let _task = a.update(Message::Frame(a.now));
        assert!(unread(&a), "a dot on the stripe");
        let _task = a.update(Message::Command(Command::Tool(Tool::Notifications)));
        assert!(!unread(&a), "read once shown");
        a.notifications.push(note(Level::Info));
        let _task = a.update(Message::Frame(a.now));
        assert!(!unread(&a), "read as it arrives");
        let _task = a.update(Message::Command(Command::Tool(Tool::Notifications)));
        a.notifications.clear();
        let _task = a.update(Message::Frame(a.now));
        a.notifications.push(note(Level::Info));
        let _task = a.update(Message::Frame(a.now));
        assert!(unread(&a), "new after a clear");
    }

    #[test]
    fn balloons_close_act_and_respect_the_tool_window() {
        let d = workspace();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        a.motion = false;
        let before = a.notifications.len();
        a.notifications.push(note(Level::Error));
        a.announce(before);
        assert!((a.balloon_shown() - 1.0).abs() < 1e-6, "no motion: at once");
        let _task = a.update(Message::Balloon(BalloonEvent::Close));
        assert!(a.motions.balloon.is_none(), "closed");

        a.notifications.push(note(Level::Error));
        a.announce(before + 1);
        let _task = a.update(Message::Balloon(BalloonEvent::Act(Command::Help)));
        assert!(
            a.motions.balloon.is_none() && a.help.is_some(),
            "ran its command"
        );

        a.tools.show(Tool::Notifications);
        a.notifications.push(note(Level::Warning));
        a.announce(before + 2);
        assert!(
            a.motions.balloon.is_none(),
            "already listed in the open tool window"
        );
    }
}
