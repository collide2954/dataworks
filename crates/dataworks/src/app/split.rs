// SPDX-License-Identifier: Apache-2.0
//! The split editor, as JetBrains IDEs split it: two tab groups side by side
//! or one above the other. A tab moves to the other group with Split and
//! Move Right or Down, Move to Opposite Group, or by dragging it onto the
//! editor's right or bottom edge or onto the other group's tabs. Clicking a
//! group gives it the focus; closing a group's last tab ends the split.

use iced::Task;

use super::{App, Message, SqlEvent, TabId};

/// Which side of a split editor a tab is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Group {
    /// The left or top group, and the only one when the editor is whole.
    #[default]
    First,
    /// The right or bottom group.
    Second,
}

impl Group {
    /// The other group.
    pub(crate) const fn opposite(self) -> Self {
        match self {
            Self::First => Self::Second,
            Self::Second => Self::First,
        }
    }
}

/// Where the second group is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SplitAxis {
    Right,
    Down,
}

/// A split editor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Split {
    pub axis: SplitAxis,
    /// The first group's share of the editor, `MIN_RATIO..=MAX_RATIO`.
    pub ratio: f32,
    /// The tab shown in the group without the focus.
    pub other: Option<TabId>,
}

/// The smallest and largest share of the editor either group takes.
const MIN_RATIO: f32 = 0.15;
const MAX_RATIO: f32 = 0.85;

/// Dragging over the editor and its divider.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum SplitEvent {
    /// The pointer moved onto the editor's right or bottom edge while a
    /// tab is dragged: dropping it there splits the editor that way.
    Enter(SplitAxis),
    /// The pointer left that edge.
    Leave(SplitAxis),
    /// The divider moved this fraction of the editor since the press.
    Divider(f32),
    DividerDone,
}

impl App {
    /// The group with the focus: the active tab's.
    pub(crate) fn focus_group(&self) -> Group {
        self.active_tab().map_or(Group::First, |t| t.group)
    }

    /// The tab group `group` shows.
    pub(crate) fn shown_in(&self, group: Group) -> Option<TabId> {
        if group == self.focus_group() {
            self.active
        } else {
            self.editors.split.and_then(|s| s.other)
        }
    }

    pub(super) fn split_event(&mut self, event: SplitEvent) -> Task<Message> {
        match event {
            SplitEvent::Enter(axis) => {
                if self.editors.drag.is_some() && self.editors.split.is_none() {
                    self.editors.zone = Some(axis);
                }
            }
            SplitEvent::Leave(axis) => {
                if self.editors.zone == Some(axis) {
                    self.editors.zone = None;
                }
            }
            SplitEvent::Divider(moved) => {
                if let Some(split) = &mut self.editors.split {
                    let start = *self.editors.divider.get_or_insert(split.ratio);
                    split.ratio = (start + moved).clamp(MIN_RATIO, MAX_RATIO);
                }
            }
            SplitEvent::DividerDone => self.editors.divider = None,
        }
        Task::none()
    }

    /// Moves tab `id` into a new group to the right or below. A group's
    /// only tab stays where it is: there would be nothing left beside it.
    /// With the editor split already, moves it to the other group.
    pub(super) fn split_move(&mut self, id: TabId, axis: SplitAxis) {
        if let Some(split) = &mut self.editors.split {
            split.axis = axis;
            self.move_to_opposite(id);
            return;
        }
        let Some(tab) = self.tabs.iter().find(|t| t.id == id) else {
            return;
        };
        if self.tabs.iter().filter(|t| t.group == tab.group).count() < 2 {
            self.notice = Some("Open another tab to split the editor".to_owned());
            return;
        }
        // What stays showing where it was: the active tab, or the moved
        // tab's neighbor when it was the active one.
        let stays = if self.active == Some(id) {
            let i = self.tabs.iter().position(|t| t.id == id).unwrap_or(0);
            self.tabs[..i]
                .last()
                .or_else(|| self.tabs.get(i + 1))
                .map(|t| t.id)
        } else {
            self.active
        };
        self.editors.split = Some(Split {
            axis,
            ratio: 0.5,
            other: None,
        });
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) {
            tab.group = Group::Second;
        }
        self.active = Some(id);
        self.settle_split(stays);
    }

    /// Runs one of the split commands on the active tab.
    pub(super) fn split_command(&mut self, command: crate::keymap::Command) {
        use crate::keymap::Command;
        let Some(id) = self.active else {
            return;
        };
        match command {
            Command::SplitRight => self.split_move(id, SplitAxis::Right),
            Command::SplitDown => self.split_move(id, SplitAxis::Down),
            Command::MoveToOppositeGroup => self.move_to_opposite(id),
            _ => self.unsplit(),
        }
    }

    /// Moves tab `id` to the other group and gives it the focus.
    pub(super) fn move_to_opposite(&mut self, id: TabId) {
        if self.editors.split.is_none() {
            return;
        }
        let before = self.active;
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) {
            tab.group = tab.group.opposite();
        }
        self.active = Some(id);
        self.settle_split(before.filter(|b| *b != id));
    }

    /// Puts every tab back in one group.
    pub(super) fn unsplit(&mut self) {
        for tab in &mut self.tabs {
            tab.group = Group::First;
        }
        self.editors.split = None;
    }

    /// Keeps the split consistent after an update: the focus moving to the
    /// other group leaves `before` showing in the one it left; a group
    /// without tabs ends the split.
    pub(super) fn settle_split(&mut self, before: Option<TabId>) {
        let Some(mut split) = self.editors.split else {
            return;
        };
        let group_of = |id: Option<TabId>| {
            id.and_then(|id| self.tabs.iter().find(|t| t.id == id))
                .map(|t| t.group)
        };
        let has = |g| self.tabs.iter().any(|t| t.group == g);
        if !has(Group::First) || !has(Group::Second) {
            if group_of(self.active).is_none() {
                self.active = split.other.filter(|o| group_of(Some(*o)).is_some());
            }
            self.unsplit();
            return;
        }
        if group_of(self.active).is_none() {
            self.active = split.other.take();
        }
        let focus = group_of(self.active).unwrap_or(Group::First);
        if let Some(b) = group_of(before)
            && b != focus
        {
            split.other = before;
        }
        if group_of(split.other) != Some(focus.opposite()) {
            split.other = self
                .tabs
                .iter()
                .find(|t| t.group == focus.opposite())
                .map(|t| t.id);
        }
        self.editors.split = Some(split);
    }

    /// The split as the project saves it.
    pub(super) fn saved_split(&self) -> Option<crate::project::SavedSplit> {
        let split = self.editors.split?;
        Some(crate::project::SavedSplit {
            down: split.axis == SplitAxis::Down,
            ratio: split.ratio,
            second: (0..self.tabs.len())
                .filter(|i| self.tabs[*i].group == Group::Second)
                .collect(),
        })
    }

    /// Splits the editor as `saved`, the reopened tabs being `ids` in the
    /// order they were saved.
    pub(super) fn restore_split(
        &mut self,
        saved: &crate::project::SavedSplit,
        ids: &[Option<TabId>],
    ) {
        for i in &saved.second {
            if let Some(Some(id)) = ids.get(*i)
                && let Some(tab) = self.tabs.iter_mut().find(|t| t.id == *id)
            {
                tab.group = Group::Second;
            }
        }
        self.editors.split = Some(Split {
            axis: if saved.down {
                SplitAxis::Down
            } else {
                SplitAxis::Right
            },
            ratio: saved.ratio,
            other: None,
        });
        self.settle_split(None);
    }

    /// A click in the editor of a tab in the group without the focus gives
    /// that group the focus.
    pub(super) fn focus_clicked(&mut self, message: &Message) {
        use dataworks_editor::Action;
        let id = match message {
            Message::Edit(id, Action::Click { .. })
            | Message::Sql(SqlEvent::Edit(id, Action::Click { .. }))
            | Message::SelectColumn(id, _) => *id,
            _ => return,
        };
        if self.editors.split.is_some() && self.tabs.iter().any(|t| t.id == id) {
            self.active = Some(id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::TabEvent;
    use crate::app::tests::{app, workspace};
    use crate::args::Args;
    use crate::keymap::Command;
    use std::path::PathBuf;

    fn three_open() -> (tempfile::TempDir, App, [TabId; 3]) {
        let d = workspace();
        let paths: Vec<PathBuf> = ["a.py", "b.py", "c.py"]
            .iter()
            .map(|n| {
                let p = d.path().join(n);
                std::fs::write(&p, format!("# {n}\n")).unwrap();
                p
            })
            .collect();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        for p in paths {
            let _task = a.update(Message::Open(p));
        }
        let ids = [a.tabs[0].id, a.tabs[1].id, a.tabs[2].id];
        (d, a, ids)
    }

    fn groups(a: &App) -> Vec<Group> {
        a.tabs.iter().map(|t| t.group).collect()
    }

    #[test]
    fn split_and_move_then_focus_follows_clicks() {
        use Group::{First, Second};
        let (_d, mut a, [ta, tb, tc]) = three_open();
        assert_eq!(a.active, Some(tc));
        let _task = a.update(Message::Command(Command::SplitRight));
        assert_eq!(groups(&a), [First, First, Second]);
        let split = a.editors.split.unwrap();
        assert_eq!(split.axis, SplitAxis::Right);
        assert_eq!(
            (a.active, split.other),
            (Some(tc), Some(tb)),
            "b stays beside c"
        );
        assert_eq!(a.shown_in(First), Some(tb));
        assert_eq!(a.shown_in(Second), Some(tc));

        // A click in the other group's editor moves the focus there.
        let click = dataworks_editor::Action::Click {
            row: 0,
            column: 0,
            kind: dataworks_editor::Click::Caret,
            extend: false,
            add: false,
        };
        let _task = a.update(Message::Edit(tb, click));
        assert_eq!(a.active, Some(tb));
        assert_eq!(a.editors.split.unwrap().other, Some(tc));
        // Selecting a tab of the same group keeps the other side as it is.
        let _task = a.update(Message::Tab(TabEvent::Press(ta)));
        let _task = a.update(Message::Tab(TabEvent::Release));
        assert_eq!(
            (a.active, a.editors.split.unwrap().other),
            (Some(ta), Some(tc))
        );
        // Opening a file opens it in the group with the focus.
        assert_eq!(a.focus_group(), First);

        // Closing the second group's only tab ends the split.
        let _task = a.update(Message::CloseTab(tc));
        assert!(a.editors.split.is_none());
        assert_eq!(groups(&a), [First, First]);
        assert_eq!(a.active, Some(ta));
    }

    #[test]
    fn a_lone_tab_does_not_split_and_groups_merge() {
        let (_d, mut a, [ta, tb, tc]) = three_open();
        let _task = a.update(Message::CloseTab(tb));
        let _task = a.update(Message::CloseTab(tc));
        let _task = a.update(Message::Command(Command::SplitDown));
        assert!(
            a.editors.split.is_none() && a.notice.is_some(),
            "nothing to put beside it"
        );
        let (_d, mut a, [ta2, _, tc2]) = three_open();
        let _ = ta;
        let _task = a.update(Message::Command(Command::SplitDown));
        assert_eq!(a.editors.split.unwrap().axis, SplitAxis::Down);
        let _task = a.update(Message::Tab(TabEvent::Press(ta2)));
        let _task = a.update(Message::Command(Command::MoveToOppositeGroup));
        assert_eq!(a.tabs[0].group, Group::Second);
        assert_eq!(
            a.editors.split.unwrap().other,
            a.tabs
                .iter()
                .find(|t| t.group == Group::First)
                .map(|t| t.id)
        );
        let _task = a.update(Message::Command(Command::Unsplit));
        assert!(a.editors.split.is_none());
        assert!(a.tabs.iter().all(|t| t.group == Group::First));
        assert!(a.tabs.iter().any(|t| t.id == tc2));
    }

    #[test]
    fn dragging_a_tab_to_an_edge_splits() {
        let (_d, mut a, [ta, tb, _tc]) = three_open();
        let enter = |z| Message::Tab(TabEvent::Split(SplitEvent::Enter(z)));
        let leave = |z| Message::Tab(TabEvent::Split(SplitEvent::Leave(z)));
        let _task = a.update(enter(SplitAxis::Right));
        assert!(a.editors.zone.is_none(), "no drag, no zone");
        let _task = a.update(Message::Tab(TabEvent::Press(ta)));
        let _task = a.update(enter(SplitAxis::Down));
        assert_eq!(a.editors.zone, Some(SplitAxis::Down));
        let _task = a.update(enter(SplitAxis::Right));
        let _task = a.update(leave(SplitAxis::Down));
        assert_eq!(
            a.editors.zone,
            Some(SplitAxis::Right),
            "leaving the other edge"
        );
        let _task = a.update(leave(SplitAxis::Right));
        assert!(a.editors.zone.is_none());
        let _task = a.update(enter(SplitAxis::Right));
        let _task = a.update(Message::Tab(TabEvent::Release));
        assert!(a.editors.zone.is_none() && !a.dragging_tab());
        assert_eq!(a.tabs[0].group, Group::Second, "dropped on the right edge");
        assert_eq!(a.active, Some(ta));

        // Dragging onto a tab of the other group moves it there.
        let _task = a.update(Message::Tab(TabEvent::Press(tb)));
        let _task = a.update(Message::Tab(TabEvent::Enter(ta)));
        let _task = a.update(Message::Tab(TabEvent::Release));
        let tab_b = a.tabs.iter().find(|t| t.id == tb).unwrap();
        assert_eq!(tab_b.group, Group::Second);

        // The divider moves within limits.
        let ratio = |a: &App| a.editors.split.unwrap().ratio;
        let divider = |f| Message::Tab(TabEvent::Split(SplitEvent::Divider(f)));
        let _task = a.update(divider(0.1));
        assert!((ratio(&a) - 0.6).abs() < 1e-6);
        let _task = a.update(divider(0.2));
        assert!(
            (ratio(&a) - 0.7).abs() < 1e-6,
            "from where the press started"
        );
        let _task = a.update(Message::Tab(TabEvent::Split(SplitEvent::DividerDone)));
        let _task = a.update(divider(-0.9));
        assert!((ratio(&a) - MIN_RATIO).abs() < 1e-6);
    }

    #[test]
    fn the_split_comes_back_with_the_project() {
        let (d, a, _ids) = three_open();
        drop(a);
        crate::project::ProjectState {
            tabs: vec!["a.py".into(), "b.py".into(), "c.py".into()],
            active: Some(0),
            split: Some(crate::project::SavedSplit {
                down: true,
                ratio: 0.3,
                second: vec![2],
            }),
            ..crate::project::ProjectState::default()
        }
        .save(&crate::app::state_dir(Some(d.path())))
        .unwrap();
        let b = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        assert_eq!(groups(&b), [Group::First, Group::First, Group::Second]);
        let split = b.editors.split.unwrap();
        assert_eq!(split.axis, SplitAxis::Down);
        assert!((split.ratio - 0.3).abs() < 1e-6);
        assert_eq!(b.active, Some(b.tabs[0].id));
        assert_eq!(split.other, Some(b.tabs[2].id));
        assert_eq!(b.saved_split().unwrap().second, vec![2], "saved again");
    }
}
