// SPDX-License-Identifier: Apache-2.0
//! Editor tab handling, as in JetBrains IDEs: dragging tabs into a new
//! order, pinned tabs, the preview tab a single click in the Project tree
//! opens, and double-clicking a tab to give the editor the whole window.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use iced::Task;

use super::{App, Message, TabContent, TabId};
use crate::keymap::Command;

/// Two clicks on the same tree row this close together are a double click.
const DOUBLE_CLICK: Duration = Duration::from_millis(500);

/// What a tab, or a file in the Project tree, was asked to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TabEvent {
    /// A left press on a tab: selects it and starts dragging it.
    Press(TabId),
    /// The pointer moved onto a tab: a dragged tab moves to its place.
    Enter(TabId),
    /// The left button went up: a drag ends.
    Release,
    /// Keeps a preview tab, or hides every tool window.
    DoubleClick(TabId),
    Pin(TabId),
    Unpin(TabId),
    /// Close All but Pinned.
    CloseUnpinned,
    /// A click on a file in the Project tree: opens it in the preview tab,
    /// or, the second click of a double click, keeps it.
    TreeClick(PathBuf),
}

/// Pointer gestures on tabs and tree rows in progress.
#[derive(Debug, Clone, Default)]
pub(crate) struct Gestures {
    /// The tab being dragged.
    pub drag: Option<TabId>,
    /// The tree row last clicked, and when.
    tree_click: Option<(PathBuf, Instant)>,
}

impl App {
    pub(super) fn tab_event(&mut self, event: TabEvent) -> Task<Message> {
        match event {
            TabEvent::Press(id) => {
                self.gestures.drag = Some(id);
                self.active = Some(id);
                self.ensure_page(id)
            }
            TabEvent::Enter(id) => {
                if let Some(dragged) = self.gestures.drag {
                    self.move_tab(dragged, id);
                }
                Task::none()
            }
            TabEvent::Release => {
                self.gestures.drag = None;
                Task::none()
            }
            TabEvent::DoubleClick(id) => match self.tabs.iter_mut().find(|t| t.id == id) {
                Some(tab) if tab.preview => {
                    tab.preview = false;
                    Task::none()
                }
                Some(_) => self.command(Command::HideAllTools),
                None => Task::none(),
            },
            TabEvent::Pin(id) => {
                self.pin(id, true);
                Task::none()
            }
            TabEvent::Unpin(id) => {
                self.pin(id, false);
                Task::none()
            }
            TabEvent::CloseUnpinned => {
                let ids: Vec<TabId> = self
                    .tabs
                    .iter()
                    .filter(|t| !t.pinned)
                    .map(|t| t.id)
                    .collect();
                for id in ids {
                    self.close_tab(id);
                }
                Task::none()
            }
            TabEvent::TreeClick(path) => {
                let now = Instant::now();
                let double = self.gestures.tree_click.as_ref().is_some_and(|(p, at)| {
                    *p == path && now.saturating_duration_since(*at) < DOUBLE_CLICK
                });
                self.gestures.tree_click = (!double).then(|| (path.clone(), now));
                if double {
                    self.open_kept(path)
                } else {
                    self.open_preview(path)
                }
            }
        }
    }

    /// Whether a tab is being dragged, so button releases are listened for.
    pub(crate) const fn dragging_tab(&self) -> bool {
        self.gestures.drag.is_some()
    }

    /// Moves tab `from` to where tab `to` is; pinned tabs stay in front of
    /// the others.
    pub(super) fn move_tab(&mut self, from: TabId, to: TabId) {
        let at = |id| self.tabs.iter().position(|t| t.id == id);
        let (Some(i), Some(j)) = (at(from), at(to)) else {
            return;
        };
        if i == j || self.tabs[i].pinned != self.tabs[j].pinned {
            return;
        }
        let tab = self.tabs.remove(i);
        self.tabs.insert(j, tab);
    }

    /// Pins or unpins tab `id`, moving it to the end of the pinned tabs or
    /// the start of the others.
    fn pin(&mut self, id: TabId, pinned: bool) {
        let Some(i) = self.tabs.iter().position(|t| t.id == id) else {
            return;
        };
        let mut tab = self.tabs.remove(i);
        tab.pinned = pinned;
        tab.preview = false;
        let at = self.tabs.iter().take_while(|t| t.pinned).count();
        self.tabs.insert(at, tab);
    }

    /// Opens `path` in the preview tab, replacing the file it shows, unless
    /// it is open already.
    fn open_preview(&mut self, path: PathBuf) -> Task<Message> {
        if self.tabs.iter().any(|t| t.path == path) || super::is_database(&path) {
            return self.open(path);
        }
        let slot = self.tabs.iter().position(|t| t.preview);
        if let Some(i) = slot {
            let old = self.tabs.remove(i);
            if self.active == Some(old.id) {
                self.active = None;
            }
        }
        let task = self.open(path);
        let Some(id) = self.active else {
            return task;
        };
        if let Some(n) = self.tabs.iter().position(|t| t.id == id) {
            let mut tab = self.tabs.remove(n);
            tab.preview = true;
            self.tabs.insert(slot.unwrap_or(n), tab);
        }
        task
    }

    /// Opens `path` in a tab that stays: a preview tab showing it is kept.
    fn open_kept(&mut self, path: PathBuf) -> Task<Message> {
        let task = self.open(path.clone());
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.path == path) {
            tab.preview = false;
        }
        task
    }

    /// Keeps a preview tab once its document is edited.
    pub(super) fn keep_edited_previews(&mut self) {
        for tab in &mut self.tabs {
            if tab.preview && matches!(&tab.content, TabContent::Document(d) if d.dirty) {
                tab.preview = false;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::{app, workspace};
    use crate::args::Args;

    fn three_files() -> (tempfile::TempDir, App, [PathBuf; 3]) {
        let d = workspace();
        let paths = ["a.py", "b.py", "c.py"].map(|n| {
            let p = d.path().join(n);
            std::fs::write(&p, format!("# {n}\n")).unwrap();
            p
        });
        let a = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        (d, a, paths)
    }

    fn titles(a: &App) -> Vec<&str> {
        a.tabs.iter().map(|t| t.title.as_str()).collect()
    }

    #[test]
    fn dragging_a_tab_moves_it() {
        let (_d, mut a, [pa, pb, pc]) = three_files();
        for p in [&pa, &pb, &pc] {
            let _task = a.update(Message::Open(p.clone()));
        }
        let ids: Vec<TabId> = a.tabs.iter().map(|t| t.id).collect();
        let _task = a.update(Message::Tab(TabEvent::Enter(ids[2])));
        assert_eq!(titles(&a), ["a.py", "b.py", "c.py"], "no drag, no move");
        let _task = a.update(Message::Tab(TabEvent::Press(ids[0])));
        assert!(a.dragging_tab() && a.active == Some(ids[0]));
        let _task = a.update(Message::Tab(TabEvent::Enter(ids[1])));
        assert_eq!(titles(&a), ["b.py", "a.py", "c.py"]);
        let _task = a.update(Message::Tab(TabEvent::Enter(ids[2])));
        assert_eq!(titles(&a), ["b.py", "c.py", "a.py"]);
        let _task = a.update(Message::Tab(TabEvent::Enter(ids[1])));
        assert_eq!(titles(&a), ["a.py", "b.py", "c.py"], "and back");
        let _task = a.update(Message::Tab(TabEvent::Release));
        assert!(!a.dragging_tab());
        let _task = a.update(Message::Tab(TabEvent::Enter(ids[2])));
        assert_eq!(titles(&a), ["a.py", "b.py", "c.py"], "released");
    }

    #[test]
    fn pinned_tabs_stay_in_front_and_open() {
        let (_d, mut a, [pa, pb, pc]) = three_files();
        for p in [&pa, &pb, &pc] {
            let _task = a.update(Message::Open(p.clone()));
        }
        let ids: Vec<TabId> = a.tabs.iter().map(|t| t.id).collect();
        let _task = a.update(Message::Tab(TabEvent::Pin(ids[2])));
        assert_eq!(titles(&a), ["c.py", "a.py", "b.py"]);
        assert!(a.tabs[0].pinned);
        // A pinned tab is not dragged among the others.
        let _task = a.update(Message::Tab(TabEvent::Press(ids[2])));
        let _task = a.update(Message::Tab(TabEvent::Enter(ids[1])));
        assert_eq!(titles(&a), ["c.py", "a.py", "b.py"]);
        let _task = a.update(Message::Tab(TabEvent::Release));
        let _task = a.update(Message::Tab(TabEvent::CloseUnpinned));
        assert_eq!(titles(&a), ["c.py"], "Close All but Pinned");
        let _task = a.update(Message::Tab(TabEvent::Unpin(ids[2])));
        assert!(!a.tabs[0].pinned);
    }

    #[test]
    fn tree_clicks_open_one_preview_tab() {
        let (_d, mut a, [pa, pb, pc]) = three_files();
        let _task = a.update(Message::Open(pc));
        let _task = a.update(Message::Tab(TabEvent::TreeClick(pa.clone())));
        assert_eq!(titles(&a), ["c.py", "a.py"]);
        assert!(a.tabs[1].preview && !a.tabs[0].preview);
        let _task = a.update(Message::Tab(TabEvent::TreeClick(pb.clone())));
        assert_eq!(titles(&a), ["c.py", "b.py"], "replaced");
        assert!(
            a.active_tab()
                .is_some_and(|t| t.preview && t.title == "b.py")
        );
        // A second click soon after keeps it.
        let _task = a.update(Message::Tab(TabEvent::TreeClick(pb)));
        assert!(!a.tabs[1].preview, "double click");
        let _task = a.update(Message::Tab(TabEvent::TreeClick(pa)));
        assert_eq!(titles(&a), ["c.py", "b.py", "a.py"], "a new preview");
        // Double-clicking the tab keeps it too; then it maximizes.
        let id = a.tabs[2].id;
        let _task = a.update(Message::Tab(TabEvent::DoubleClick(id)));
        assert!(!a.tabs[2].preview);
        assert!(a.tools.left.is_some());
        let _task = a.update(Message::Tab(TabEvent::DoubleClick(id)));
        assert!(a.tools.left.is_none(), "every tool window hidden");
        let _task = a.update(Message::Tab(TabEvent::DoubleClick(id)));
        assert!(a.tools.left.is_some(), "and back");
    }

    #[test]
    fn editing_keeps_a_preview_tab() {
        let (_d, mut a, [pa, ..]) = three_files();
        let _task = a.update(Message::Tab(TabEvent::TreeClick(pa.clone())));
        let id = a.active.unwrap();
        let _task = a.update(Message::Opened(id, crate::app::load(&pa)));
        assert!(a.tabs[0].preview);
        let _task = a.update(Message::Edit(
            id,
            dataworks_editor::Action::Insert("x".into()),
        ));
        assert!(!a.tabs[0].preview, "edited");
    }

    #[test]
    fn pins_come_back_with_the_project() {
        let (d, a, _paths) = three_files();
        drop(a);
        crate::project::ProjectState {
            tabs: vec!["a.py".into(), "b.py".into()],
            pinned: vec![1],
            ..crate::project::ProjectState::default()
        }
        .save(&crate::app::state_dir(Some(d.path())))
        .unwrap();
        let b = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        let pinned: Vec<(&str, bool)> = b
            .tabs
            .iter()
            .map(|t| (t.title.as_str(), t.pinned))
            .collect();
        assert_eq!(pinned, [("a.py", false), ("b.py", true)]);
        assert_eq!(b.tab_state().2, vec![1], "and are saved again");
    }
}
