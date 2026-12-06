// SPDX-License-Identifier: Apache-2.0
//! The Switcher, as in JetBrains IDEs: Ctrl+Tab shows the tool windows and
//! the open tabs, the most recently used first, with the one before the
//! current tab chosen. Tab and Shift+Tab (or the arrows) move through the
//! list while Ctrl is held; letting go of Ctrl switches. Left and Right
//! move between tool windows and tabs, Enter switches and Escape closes.

use iced::Task;

use super::{App, Message, TabId};
use crate::keymap::{Chord, KeyCode};
use crate::tools::Tool;

/// A column of the Switcher.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Column {
    Tools,
    Tabs,
}

/// The open Switcher.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Switcher {
    pub column: Column,
    pub selected: usize,
}

/// Something done in the Switcher.
#[derive(Debug, Clone, Copy)]
pub(crate) enum SwitcherEvent {
    /// A row was clicked.
    Pick(Column, usize),
    /// Ctrl went up.
    Release,
    /// A click outside it.
    Close,
}

/// The tool windows the Switcher lists, in order.
pub(crate) const TOOLS: [Tool; 13] = Tool::ALL;

impl App {
    /// The open tabs, the most recently used first.
    pub(crate) fn recent_tabs(&self) -> Vec<TabId> {
        let mut ids: Vec<TabId> = self
            .keys
            .mru
            .iter()
            .copied()
            .filter(|id| self.tabs.iter().any(|t| t.id == *id))
            .collect();
        let rest: Vec<TabId> = self
            .tabs
            .iter()
            .map(|t| t.id)
            .filter(|id| !ids.contains(id))
            .collect();
        ids.extend(rest);
        ids
    }

    /// Notes the active tab as the latest used.
    pub(super) fn note_active(&mut self) {
        let Some(id) = self.active else {
            return;
        };
        if self.keys.mru.first() != Some(&id) {
            self.keys.mru.retain(|t| *t != id);
            self.keys.mru.insert(0, id);
        }
        let tabs = &self.tabs;
        self.keys.mru.retain(|id| tabs.iter().any(|t| t.id == *id));
    }

    /// Opens the Switcher on the tab before the current one, or on the
    /// last tab when going `back`.
    pub(super) fn open_switcher(&mut self, back: bool) -> Task<Message> {
        let tabs = self.recent_tabs().len();
        self.keys.switcher = Some(match tabs {
            0 => Switcher {
                column: Column::Tools,
                selected: 0,
            },
            _ if back => Switcher {
                column: Column::Tabs,
                selected: tabs - 1,
            },
            _ => Switcher {
                column: Column::Tabs,
                selected: usize::from(tabs > 1),
            },
        });
        // Nothing else should take the keys while it is open.
        iced::widget::operation::focus(super::focus::TREE)
    }

    fn column_len(&self, column: Column) -> usize {
        match column {
            Column::Tools => TOOLS.len(),
            Column::Tabs => self.recent_tabs().len(),
        }
    }

    /// Keys while the Switcher is open; it takes them all.
    pub(super) fn switcher_key(&mut self, chord: Chord) -> Task<Message> {
        let Some(mut s) = self.keys.switcher else {
            return Task::none();
        };
        let len = self.column_len(s.column);
        let down = |s: &mut Switcher| s.selected = (s.selected + 1) % len.max(1);
        let up = |s: &mut Switcher| s.selected = (s.selected + len.max(1) - 1) % len.max(1);
        match chord.key {
            KeyCode::Tab if chord.shift => up(&mut s),
            KeyCode::Tab | KeyCode::Down => down(&mut s),
            KeyCode::Up => up(&mut s),
            KeyCode::Left | KeyCode::Right => {
                let column = if s.column == Column::Tools {
                    Column::Tabs
                } else {
                    Column::Tools
                };
                let len = self.column_len(column);
                if len > 0 {
                    s = Switcher {
                        column,
                        selected: s.selected.min(len - 1),
                    };
                }
            }
            KeyCode::Enter => return self.switch_to(s),
            KeyCode::Escape => {
                self.keys.switcher = None;
                return self.return_to_editor();
            }
            _ => {}
        }
        self.keys.switcher = Some(s);
        Task::none()
    }

    pub(super) fn switcher_event(&mut self, event: SwitcherEvent) -> Task<Message> {
        match (event, self.keys.switcher) {
            (SwitcherEvent::Pick(column, selected), _) => {
                self.switch_to(Switcher { column, selected })
            }
            (SwitcherEvent::Release, Some(s)) => self.switch_to(s),
            (SwitcherEvent::Release, None) => Task::none(),
            (SwitcherEvent::Close, _) => {
                self.keys.switcher = None;
                self.return_to_editor()
            }
        }
    }

    /// Closes the Switcher and goes to the row chosen.
    fn switch_to(&mut self, s: Switcher) -> Task<Message> {
        self.keys.switcher = None;
        match s.column {
            Column::Tools => match TOOLS.get(s.selected) {
                Some(&tool) => {
                    // Shown and focused, never hidden.
                    self.keys.focus = None;
                    self.tool_shortcut(tool)
                }
                None => Task::none(),
            },
            Column::Tabs => match self.recent_tabs().get(s.selected) {
                Some(&id) => {
                    self.active = Some(id);
                    let page = self.ensure_page(id);
                    Task::batch([page, self.return_to_editor()])
                }
                None => self.return_to_editor(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use iced::keyboard::Modifiers;
    use iced::keyboard::key::Named;

    use super::*;
    use crate::app::tests::{app, open_now, press, workspace};
    use crate::args::Args;

    fn three() -> (tempfile::TempDir, App, [TabId; 3]) {
        let d = workspace();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            chrome: Some(dataworks_platform::Platform::Linux),
            ..Args::default()
        });
        let ids = ["a.py", "b.py", "c.py"].map(|n| {
            let p = d.path().join(n);
            std::fs::write(&p, "x = 1\n").unwrap();
            open_now(&mut a, p)
        });
        (d, a, ids)
    }

    fn ctrl_tab(a: &mut App, shift: bool) {
        let mods = if shift {
            Modifiers::CTRL | Modifiers::SHIFT
        } else {
            Modifiers::CTRL
        };
        let _task = a.update(press(
            iced::keyboard::Key::Named(Named::Tab),
            iced::keyboard::key::Physical::Unidentified(
                iced::keyboard::key::NativeCode::Unidentified,
            ),
            mods,
        ));
    }

    fn release(a: &mut App) {
        let _task = a.update(Message::Switcher(SwitcherEvent::Release));
    }

    #[test]
    fn ctrl_tab_goes_back_to_the_last_tab() {
        let (_d, mut a, [ta, tb, tc]) = three();
        assert_eq!(a.recent_tabs(), vec![tc, tb, ta], "latest first");
        ctrl_tab(&mut a, false);
        assert_eq!(
            a.keys.switcher,
            Some(Switcher {
                column: Column::Tabs,
                selected: 1
            }),
            "the tab before"
        );
        release(&mut a);
        assert_eq!(a.active, Some(tb));
        assert!(a.keys.switcher.is_none(), "closed");
        ctrl_tab(&mut a, false);
        release(&mut a);
        assert_eq!(a.active, Some(tc), "flips between the last two");
    }

    #[test]
    fn tab_and_arrows_move_while_ctrl_is_held() {
        let (_d, mut a, [ta, _, tc]) = three();
        ctrl_tab(&mut a, false);
        ctrl_tab(&mut a, false);
        assert_eq!(a.keys.switcher.unwrap().selected, 2, "on to the oldest");
        ctrl_tab(&mut a, false);
        assert_eq!(a.keys.switcher.unwrap().selected, 0, "wraps");
        ctrl_tab(&mut a, true);
        assert_eq!(a.keys.switcher.unwrap().selected, 2, "and back");
        let _task = a.update(crate::app::tests::named(Named::ArrowLeft));
        assert_eq!(a.keys.switcher.unwrap().column, Column::Tools);
        let _task = a.update(crate::app::tests::named(Named::ArrowRight));
        let _task = a.update(crate::app::tests::named(Named::Enter));
        assert_eq!(a.active, Some(ta));
        ctrl_tab(&mut a, true);
        assert_eq!(
            a.keys.switcher.unwrap().selected,
            2,
            "Ctrl+Shift+Tab: the oldest"
        );
        let _task = a.update(crate::app::tests::named(Named::Escape));
        assert!(a.keys.switcher.is_none());
        assert_eq!(a.active, Some(ta), "Escape changes nothing");
        let _ = tc;
    }

    #[test]
    fn picks_tool_windows() {
        let (_d, mut a, _) = three();
        ctrl_tab(&mut a, false);
        let python = TOOLS.iter().position(|t| *t == Tool::Python).unwrap();
        let _task = a.update(Message::Switcher(SwitcherEvent::Pick(
            Column::Tools,
            python,
        )));
        assert!(a.tools.is_open(Tool::Python), "shown");
        assert_eq!(a.keys.focus, Some(Tool::Python), "and focused");
        release(&mut a);
        assert!(a.tools.is_open(Tool::Python), "a late release does nothing");
    }

    #[test]
    fn opens_on_tool_windows_without_tabs() {
        let mut a = app(Args::default());
        let _task = a.update(Message::Command(crate::keymap::Command::Switcher));
        assert_eq!(a.keys.switcher.unwrap().column, Column::Tools);
    }
}
