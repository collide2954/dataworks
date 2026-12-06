// SPDX-License-Identifier: Apache-2.0
//! The app's transitions: overlays arriving, tool windows sliding open.
//!
//! Rather than every place that opens something starting its own
//! animation, [`App::animate_changes`] compares what is shown after each
//! update with what was shown before, so a menu opened by a key, a click or
//! a test arrives the same way.

use std::time::Instant;

use dataworks_ui::motion::{self, Tween};

use super::{App, ease};
use crate::tools::{Side, Tool, ToolWindows};

/// Which overlay is showing; a new one arrives with a transition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Overlay {
    Menu,
    Prompt,
    GoTo,
    Navigate,
    Dialog,
    Help,
}

/// Transitions in flight, and what was shown when they were last checked.
#[derive(Debug, Clone)]
pub(crate) struct Motions {
    /// Search Everywhere appearing, `0..=1`.
    pub popup: Tween,
    /// The overlay arriving, `0..=1`.
    pub overlay: Tween,
    shown_overlay: Option<Overlay>,
    /// Tool windows opening, `0..=1`: left, bottom, right.
    sides: [Tween; 3],
    shown_tools: [Option<Tool>; 3],
    /// The notification balloon, if one is up.
    pub balloon: Option<super::balloon::Balloon>,
    /// When the background work now going on began: the status bar's bar
    /// sweeps from then.
    pub busy_since: Option<Instant>,
}

const SIDES: [Side; 3] = [Side::Left, Side::Bottom, Side::Right];

const fn index(side: Side) -> usize {
    match side {
        Side::Left => 0,
        Side::Bottom => 1,
        Side::Right => 2,
    }
}

impl Motions {
    pub(crate) const fn new(now: Instant, tools: ToolWindows) -> Self {
        Self {
            popup: Tween::settled(1.0, now),
            overlay: Tween::settled(1.0, now),
            shown_overlay: None,
            sides: [
                Tween::settled(1.0, now),
                Tween::settled(1.0, now),
                Tween::settled(1.0, now),
            ],
            shown_tools: [tools.left, tools.bottom, tools.right],
            balloon: None,
            busy_since: None,
        }
    }

    /// Takes `tools` as already open, as when a project's layout is
    /// restored: windows there at start do not slide in.
    pub(crate) const fn open_already(&mut self, tools: ToolWindows) {
        self.shown_tools = [tools.left, tools.bottom, tools.right];
    }

    pub(crate) fn is_animating(&self, now: Instant) -> bool {
        self.popup.is_animating(now)
            || self.overlay.is_animating(now)
            || self.sides.iter().any(|s| s.is_animating(now))
    }
}

impl App {
    /// The overlay on top, if any.
    fn overlay(&self) -> Option<Overlay> {
        if self.menus.open.is_some() {
            Some(Overlay::Menu)
        } else if self.menus.prompt.is_some() {
            Some(Overlay::Prompt)
        } else if self.go_to.is_some() {
            Some(Overlay::GoTo)
        } else if self.nav.popup.is_some() {
            Some(Overlay::Navigate)
        } else if self.dialog.is_some() {
            Some(Overlay::Dialog)
        } else if self.help.is_some() {
            Some(Overlay::Help)
        } else {
            None
        }
    }

    /// Starts the transitions for whatever appeared in the last update.
    pub(super) fn animate_changes(&mut self) {
        let overlay = self.overlay();
        let tools = [self.tools.left, self.tools.bottom, self.tools.right];
        let (motion, m) = (self.motion, &mut self.motions);
        let now = self.now.max(Instant::now());
        if overlay.is_some() && overlay != m.shown_overlay {
            m.overlay = Tween::settled(0.0, now);
            ease(&mut m.overlay, 1.0, now, motion::STANDARD, motion);
        }
        m.shown_overlay = overlay;
        for side in SIDES {
            let i = index(side);
            // Opening a side slides it in; switching what it shows does not.
            if tools[i].is_some() && m.shown_tools[i].is_none() {
                m.sides[i] = Tween::settled(0.0, now);
                ease(&mut m.sides[i], 1.0, now, motion::FAST, motion);
            }
        }
        m.shown_tools = tools;
        if self.motions.is_animating(now) {
            self.now = now;
        }
    }

    /// How far the overlay on top has arrived, `0..=1`.
    pub(crate) fn overlay_shown(&self) -> f32 {
        #[allow(clippy::cast_possible_truncation, reason = "0..=1")]
        let v = self.motions.overlay.value(self.now) as f32;
        v
    }

    /// How far the tool window on `side` has opened, `0..=1`.
    pub(crate) fn side_shown(&self, side: Side) -> f32 {
        #[allow(clippy::cast_possible_truncation, reason = "0..=1")]
        let v = self.motions.sides[index(side)].value(self.now) as f32;
        v
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::app::tests::{app, workspace};
    use crate::app::{MenuEvent, MenuTarget, Message};
    use crate::args::Args;
    use crate::keymap::Command;

    fn moving() -> App {
        let d = workspace();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        a.motion = true;
        a
    }

    #[test]
    fn overlays_and_tool_windows_arrive() {
        let mut a = moving();
        let _task = a.update(Message::Menu(MenuEvent::Open(MenuTarget::Tab(0))));
        assert!(a.overlay_shown() < 0.5, "starts small and clear");
        assert!(a.is_animating(), "frames follow");
        a.now += Duration::from_millis(400);
        assert!((a.overlay_shown() - 1.0).abs() < 1e-6, "lands");

        // Opening the right side slides it in.
        a.tools.right = None;
        let _task = a.update(Message::Menu(MenuEvent::Close));
        let _task = a.update(Message::Command(Command::Tool(Tool::Inspector)));
        assert!(a.tools.right.is_some());
        assert!(a.side_shown(Side::Right) < 0.5, "sliding");
        a.now += Duration::from_millis(400);
        assert!((a.side_shown(Side::Right) - 1.0).abs() < 1e-6, "open");
    }

    #[test]
    fn no_motion_means_no_transition() {
        let mut a = moving();
        a.motion = false;
        let _task = a.update(Message::Menu(MenuEvent::Open(MenuTarget::Tab(0))));
        assert!((a.overlay_shown() - 1.0).abs() < 1e-6, "at once");
        assert!(!a.is_animating());
    }
}
