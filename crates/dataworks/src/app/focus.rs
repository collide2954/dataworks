// SPDX-License-Identifier: Apache-2.0
//! Keyboard focus outside the editor, as in JetBrains IDEs. A tool
//! window's shortcut (Alt+1, ⌘1 on macOS) shows the window and moves the
//! focus into it; pressed again while the focus is there, it hides the
//! window. Escape goes back to the editor, and Shift+Escape hides the
//! window as it goes.
//!
//! With the focus in the Project tree, the arrows move the selection, Left
//! collapses a folder or goes to its parent, Right expands a folder or goes
//! into it, and Enter opens the file in the editor. Typing searches the
//! rows shown (speed search): the selection jumps to the first match, the
//! arrows go from match to match, and Escape ends the search.

use std::path::{Path, PathBuf};

use iced::Task;
use iced::keyboard::Key;
use iced::widget::Id;
use iced::widget::scrollable::AbsoluteOffset;

use super::menu::Prompt;
use super::{App, KeyPress, MenuEvent, Message, TabContent, TabId, console_editor_id, document};
use crate::keymap::{Chord, KeyCode, TreeKey};
use crate::tools::Tool;

/// The Project tree's list.
pub(crate) const TREE: Id = Id::new("project-tree");
/// Height of a tree row and the gap below it, as the view lays them out.
pub(crate) const TREE_ROW: f32 = 26.0;
pub(crate) const TREE_GAP: f32 = 1.0;
/// Rows Page Up and Page Down move by.
const PAGE: usize = 10;
/// The tree's height before it has reported one: most of a laptop screen.
const GUESSED_HEIGHT: f32 = 560.0;

/// Where the keyboard is.
#[derive(Debug, Clone, Default)]
pub(crate) struct KeyState {
    /// The tool window with the keyboard focus; `None` for the editor.
    pub focus: Option<Tool>,
    /// The Project tree's selection and speed search.
    pub tree: TreeKeys,
    /// A tab opened from the tree with Enter, to focus once loaded.
    pub(super) on_load: Option<TabId>,
    /// The Switcher (Ctrl+Tab), when open.
    pub switcher: Option<super::Switcher>,
    /// Tabs, the most recently active first.
    pub(super) mru: Vec<TabId>,
}

/// The Project tree's keyboard and pointer state.
#[derive(Debug, Clone, Default)]
pub(crate) struct TreeKeys {
    /// The selected row.
    pub selected: Option<PathBuf>,
    /// The row under the pointer.
    pub(super) hover: Option<PathBuf>,
    /// A press on a row, and the drag it may become.
    pub(super) drag: Option<super::treedrag::TreeDrag>,
    /// What speed search is looking for; empty when it is off.
    pub search: String,
    /// The list's scroll offset and height, as it last reported them.
    offset: f32,
    height: Option<f32>,
}

/// A row of the Project tree, the root first.
#[derive(Debug, Clone, Copy)]
pub(crate) struct TreeRow<'a> {
    pub path: &'a Path,
    pub name: &'a str,
    pub depth: usize,
    pub is_dir: bool,
}

/// Where `query` is in `name`, ignoring case, as a byte range of `name`.
pub(crate) fn speed_match(name: &str, query: &str) -> Option<std::ops::Range<usize>> {
    if query.is_empty() {
        return None;
    }
    let lower = name.to_lowercase();
    // Lowercasing can change byte lengths outside ASCII; then match nothing
    // rather than mark the wrong letters.
    if lower.len() != name.len() {
        return None;
    }
    let start = lower.find(&query.to_lowercase())?;
    Some(start..start + query.len())
}

impl App {
    /// The rows the Project tree shows.
    pub(crate) fn tree_rows(&self) -> Vec<TreeRow<'_>> {
        let mut rows = Vec::new();
        let open = match &self.explorer.root {
            Some(root) => {
                rows.push(TreeRow {
                    path: root,
                    name: self.explorer.root_name(),
                    depth: 0,
                    is_dir: true,
                });
                self.explorer.is_expanded(root)
            }
            None => true,
        };
        if open {
            rows.extend(self.explorer.visible("").into_iter().map(|n| TreeRow {
                path: &n.path,
                name: &n.name,
                depth: n.depth + 1,
                is_dir: n.is_dir,
            }));
        }
        rows
    }

    /// Whether the Project tree has the keyboard.
    pub(crate) fn tree_focused(&self) -> bool {
        self.keys.focus == Some(Tool::Project) && self.tools.is_open(Tool::Project)
    }

    /// A tool window's shortcut: show it and focus it, or hide it when it
    /// already has the focus.
    pub(super) fn tool_shortcut(&mut self, tool: Tool) -> Task<Message> {
        if self.tools.is_open(tool) && self.keys.focus == Some(tool) {
            self.tools.toggle(tool);
            return self.return_to_editor();
        }
        self.tools.show(tool);
        self.focus_tool(tool)
    }

    /// Moves the focus into `tool`.
    fn focus_tool(&mut self, tool: Tool) -> Task<Message> {
        self.keys.focus = Some(tool);
        if tool == Tool::Project {
            let shown = |p: &Path| self.tree_rows().iter().any(|r| r.path == p);
            if !self.keys.tree.selected.as_deref().is_some_and(shown) {
                let active = self.active_tab().map(|t| t.path.clone());
                self.keys.tree.selected = active
                    .filter(|p| shown(p))
                    .or_else(|| self.tree_rows().first().map(|r| r.path.to_path_buf()));
            }
            self.keys.tree.search.clear();
        }
        // Focusing an id no widget has takes the focus from them all, so
        // the editor stops taking the keys.
        iced::widget::operation::focus(TREE)
    }

    /// Moves the focus back to the active editor.
    pub(super) fn return_to_editor(&mut self) -> Task<Message> {
        self.keys.focus = None;
        self.keys.tree.search.clear();
        match self.active_tab() {
            Some(tab) => match &tab.content {
                TabContent::Document(_) => {
                    iced::widget::operation::focus(document::editor_id(tab.id))
                }
                TabContent::Console(_) => iced::widget::operation::focus(console_editor_id(tab.id)),
                _ => Task::none(),
            },
            None => Task::none(),
        }
    }

    /// Notes where the focus went for a click or a key a widget took.
    pub(super) fn follow_focus(&mut self, message: &Message) {
        use dataworks_editor::Action;
        match message {
            Message::Edit(_, Action::Click { .. })
            | Message::Sql(super::SqlEvent::Edit(_, Action::Click { .. })) => {
                self.keys.focus = None;
                self.keys.tree.search.clear();
            }
            Message::ToggleFolder(path) | Message::Tab(super::TabEvent::TreeClick(path))
                if self.tree_rows().iter().any(|r| r.path == path) =>
            {
                self.keys.focus = Some(Tool::Project);
                self.keys.tree.selected = Some(path.clone());
                self.keys.tree.search.clear();
            }
            // A text field or editor has the keys.
            Message::Key(press)
                if press.captured
                    && !press.modifiers.control()
                    && self.keys.focus == Some(Tool::Project) =>
            {
                self.keys.focus = None;
                self.keys.tree.search.clear();
            }
            _ => {}
        }
    }

    /// Escape, Shift+Escape and the tree's keys while a tool window has the
    /// focus, and otherwise a grid's current cell keys. `None` lets the
    /// keymap have the key.
    pub(super) fn focus_key(
        &mut self,
        press: &KeyPress,
        chord: Option<Chord>,
    ) -> Option<Task<Message>> {
        let Some(tool) = self.keys.focus else {
            return chord.and_then(|c| self.grid_key(c));
        };
        if self.tree_focused()
            && let Some(task) = self.tree_key(press, chord)
        {
            return Some(task);
        }
        let chord = chord?;
        if chord.key != KeyCode::Escape || chord.ctrl || chord.alt || chord.logo {
            return None;
        }
        if chord.shift && self.tools.is_open(tool) {
            self.tools.toggle(tool);
        }
        Some(self.return_to_editor())
    }

    /// The Project tree's keys.
    fn tree_key(&mut self, press: &KeyPress, chord: Option<Chord>) -> Option<Task<Message>> {
        let searching = !self.keys.tree.search.is_empty();
        let file_key = chord.and_then(|c| TreeKey::of(c, self.platform()));
        // Backspace edits a speed search before it deletes on macOS.
        if let Some(k) =
            file_key.filter(|_| !searching || chord.is_some_and(|c| c.key != KeyCode::Backspace))
        {
            return Some(self.tree_file_key(k));
        }
        let plain = chord.is_none_or(|c| !c.ctrl && !c.alt && !c.logo);
        if !plain {
            return None;
        }
        let key = chord.map(|c| c.key);
        match key {
            Some(KeyCode::Up) => self.tree_step(-1, 1),
            Some(KeyCode::Down) => self.tree_step(1, 1),
            Some(KeyCode::PageUp) => self.tree_step(-1, PAGE),
            Some(KeyCode::PageDown) => self.tree_step(1, PAGE),
            Some(KeyCode::Home) => self.tree_step(-1, usize::MAX),
            Some(KeyCode::End) => self.tree_step(1, usize::MAX),
            Some(KeyCode::Left) => self.tree_left(),
            Some(KeyCode::Right) => self.tree_right(),
            Some(KeyCode::Enter) => return Some(self.tree_enter()),
            Some(KeyCode::Escape) if searching => self.keys.tree.search.clear(),
            Some(KeyCode::Backspace) if searching => {
                self.keys.tree.search.pop();
                self.seek(0);
            }
            Some(KeyCode::Escape | KeyCode::Tab | KeyCode::Shift | KeyCode::F(_)) => return None,
            _ => {
                let Key::Character(typed) = &press.key else {
                    return None;
                };
                if typed.chars().any(char::is_control) {
                    return None;
                }
                self.keys.tree.search.push_str(typed);
                self.seek(0);
            }
        }
        Some(self.reveal())
    }

    /// Does what a tree key asks to the selected file or folder; the
    /// project's own folder cannot be renamed or deleted.
    fn tree_file_key(&mut self, key: TreeKey) -> Task<Message> {
        let Some(path) = self.keys.tree.selected.clone() else {
            return Task::none();
        };
        let is_root = self.explorer.root.as_deref() == Some(path.as_path());
        let event = match key {
            TreeKey::CopyPath => MenuEvent::CopyPath(path),
            _ if is_root => return Task::none(),
            TreeKey::CopyRelativePath => MenuEvent::CopyRelativePath(path),
            TreeKey::Rename => MenuEvent::Ask(Prompt::Rename(path)),
            TreeKey::Delete => MenuEvent::Ask(Prompt::Delete(path)),
        };
        self.update(Message::Menu(event))
    }

    /// The selected row's index among `rows`.
    fn selected_index(&self, rows: &[TreeRow<'_>]) -> Option<usize> {
        let selected = self.keys.tree.selected.as_deref()?;
        rows.iter().position(|r| r.path == selected)
    }

    /// Moves the selection `by` rows (or matches while searching) toward
    /// `dir`, stopping at the ends.
    fn tree_step(&mut self, dir: isize, by: usize) {
        let rows = self.tree_rows();
        let Some(last) = rows.len().checked_sub(1) else {
            return;
        };
        let search = self.keys.tree.search.as_str();
        let candidates: Vec<usize> = (0..rows.len())
            .filter(|&i| search.is_empty() || speed_match(rows[i].name, search).is_some())
            .collect();
        let Some(&first) = candidates.first() else {
            return;
        };
        let target = match self.selected_index(&rows) {
            None => first,
            Some(at) if dir < 0 => {
                let before: Vec<usize> = candidates.iter().copied().filter(|&i| i < at).collect();
                let back = by.min(before.len());
                if back == 0 {
                    at
                } else {
                    before[before.len() - back]
                }
            }
            Some(at) => {
                let after: Vec<usize> = candidates.iter().copied().filter(|&i| i > at).collect();
                let ahead = by.min(after.len());
                if ahead == 0 { at } else { after[ahead - 1] }
            }
        };
        self.keys.tree.selected = Some(rows[target.min(last)].path.to_path_buf());
    }

    /// Selects the first row at or after the selection, `skip` rows on,
    /// that speed search matches; with no match there, the first match.
    fn seek(&mut self, skip: usize) {
        let rows = self.tree_rows();
        let start = self.selected_index(&rows).unwrap_or(0) + skip;
        let search = self.keys.tree.search.as_str();
        let hit = (start..rows.len())
            .chain(0..start.min(rows.len()))
            .find(|&i| speed_match(rows[i].name, search).is_some());
        if let Some(i) = hit {
            self.keys.tree.selected = Some(rows[i].path.to_path_buf());
        }
    }

    /// Left: collapses an open folder, or goes to the row's folder.
    fn tree_left(&mut self) {
        let rows = self.tree_rows();
        let Some(at) = self.selected_index(&rows) else {
            return self.tree_step(1, 1);
        };
        let row = rows[at];
        if row.is_dir && self.explorer.is_expanded(row.path) {
            let path = row.path.to_path_buf();
            self.explorer.toggle(&path);
            return;
        }
        let parent = rows[..at].iter().rev().find(|r| r.depth < row.depth);
        if let Some(parent) = parent {
            self.keys.tree.selected = Some(parent.path.to_path_buf());
        }
    }

    /// Right: expands a closed folder, or goes to an open folder's first
    /// row.
    fn tree_right(&mut self) {
        let rows = self.tree_rows();
        let Some(at) = self.selected_index(&rows) else {
            return self.tree_step(1, 1);
        };
        let row = rows[at];
        if !row.is_dir {
            return;
        }
        if !self.explorer.is_expanded(row.path) {
            let path = row.path.to_path_buf();
            self.explorer.toggle(&path);
            return;
        }
        if let Some(child) = rows.get(at + 1).filter(|r| r.depth > row.depth) {
            self.keys.tree.selected = Some(child.path.to_path_buf());
        }
    }

    /// Enter: opens a folder or closes it; opens a file in its own tab and
    /// moves the focus to it.
    fn tree_enter(&mut self) -> Task<Message> {
        let rows = self.tree_rows();
        let Some(at) = self.selected_index(&rows) else {
            return Task::none();
        };
        let row = rows[at];
        let path = row.path.to_path_buf();
        if row.is_dir {
            self.explorer.toggle(&path);
            return self.reveal();
        }
        let open = self.open_kept(path);
        let focus = self.return_to_editor();
        self.keys.on_load = self.active.filter(|&id| self.is_loading(id));
        Task::batch([open, focus])
    }

    fn is_loading(&self, id: TabId) -> bool {
        self.tabs
            .iter()
            .any(|t| t.id == id && matches!(t.content, TabContent::Loading))
    }

    /// Focuses tab `id`'s editor once its file has loaded, if Enter in the
    /// tree opened it.
    pub(super) fn focus_loaded(&mut self, id: TabId) -> Task<Message> {
        if self.keys.on_load != Some(id) || self.is_loading(id) {
            return Task::none();
        }
        self.keys.on_load = None;
        if self.keys.focus.is_some() || self.active != Some(id) {
            return Task::none();
        }
        self.return_to_editor()
    }

    /// The tree's list scrolled.
    pub(super) fn tree_scrolled(&mut self, offset: f32, height: f32) {
        self.keys.tree.offset = offset;
        self.keys.tree.height = Some(height);
    }

    /// Scrolls the tree so the selected row shows.
    fn reveal(&self) -> Task<Message> {
        let rows = self.tree_rows();
        let Some(at) = self.selected_index(&rows) else {
            return Task::none();
        };
        #[allow(clippy::cast_precision_loss, reason = "row counts are far below 2^23")]
        let top = at as f32 * (TREE_ROW + TREE_GAP);
        let height = self.keys.tree.height.unwrap_or(GUESSED_HEIGHT);
        let y = if top < self.keys.tree.offset {
            top
        } else if top + TREE_ROW > self.keys.tree.offset + height {
            top + TREE_ROW - height
        } else {
            return Task::none();
        };
        iced::widget::operation::scroll_to(
            TREE,
            AbsoluteOffset {
                x: None,
                y: Some(y.max(0.0)),
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use iced::keyboard::key::Named;

    use super::*;
    use crate::app::tests::{app, named, typed};
    use crate::args::Args;
    use crate::keymap::Command;

    /// A project: `data/` holding `taxi.csv` and `zones.csv`, `analysis/`
    /// holding `fares.py`, and `README.md`.
    fn project() -> (tempfile::TempDir, App) {
        let d = tempfile::tempdir().unwrap();
        for (dir, file) in [
            ("data", "taxi.csv"),
            ("data", "zones.csv"),
            ("analysis", "fares.py"),
        ] {
            fs::create_dir_all(d.path().join(dir)).unwrap();
            fs::write(d.path().join(dir).join(file), "a\n1\n").unwrap();
        }
        fs::write(d.path().join("README.md"), "# Taxi\n").unwrap();
        let a = app(Args {
            workspace: Some(d.path().into()),
            chrome: Some(dataworks_platform::Platform::Linux),
            ..Args::default()
        });
        (d, a)
    }

    fn selected(a: &App) -> String {
        a.keys
            .tree
            .selected
            .as_deref()
            .and_then(Path::file_name)
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
    }

    fn press(a: &mut App, key: Named) {
        let _task = a.update(named(key));
    }

    fn alt_1(a: &mut App) {
        let _task = a.update(Message::Key(crate::app::tests::chord_press('1', true)));
    }

    #[test]
    fn tool_shortcuts_focus_then_hide() {
        let (_d, mut a) = project();
        assert!(a.tools.is_open(Tool::Project), "open at start");
        alt_1(&mut a);
        assert!(a.tree_focused(), "focused, not hidden");
        alt_1(&mut a);
        assert!(!a.tools.is_open(Tool::Project), "hidden the second time");
        assert_eq!(a.keys.focus, None, "back to the editor");
        alt_1(&mut a);
        assert!(a.tree_focused(), "shown and focused");
        press(&mut a, Named::Escape);
        assert!(a.tools.is_open(Tool::Project), "Escape keeps it open");
        assert_eq!(a.keys.focus, None, "and goes to the editor");
        let _task = a.update(Message::Command(Command::Tool(Tool::Project)));
        assert!(
            !a.tools.is_open(Tool::Project),
            "a stripe click just toggles"
        );
    }

    #[test]
    fn shift_escape_hides_the_focused_window() {
        let (_d, mut a) = project();
        alt_1(&mut a);
        let _task = a.update(crate::app::tests::shifted(Named::Escape));
        assert!(!a.tools.is_open(Tool::Project), "hidden");
        assert_eq!(a.keys.focus, None);
    }

    #[test]
    fn arrows_walk_the_tree() {
        let (_d, mut a) = project();
        alt_1(&mut a);
        let root = a.tree_rows()[0].path.to_path_buf();
        assert_eq!(
            a.keys.tree.selected.as_deref(),
            Some(root.as_path()),
            "root first"
        );
        press(&mut a, Named::ArrowDown);
        assert_eq!(selected(&a), "analysis");
        press(&mut a, Named::ArrowRight);
        assert!(a.explorer.is_expanded(&root.join("analysis")), "expanded");
        press(&mut a, Named::ArrowRight);
        assert_eq!(selected(&a), "fares.py", "into the folder");
        press(&mut a, Named::ArrowLeft);
        assert_eq!(selected(&a), "analysis", "up to the folder");
        press(&mut a, Named::ArrowLeft);
        assert!(!a.explorer.is_expanded(&root.join("analysis")), "collapsed");
        press(&mut a, Named::End);
        assert_eq!(selected(&a), "README.md", "the last row");
        press(&mut a, Named::ArrowDown);
        assert_eq!(selected(&a), "README.md", "stays at the end");
        press(&mut a, Named::Home);
        assert_eq!(a.keys.tree.selected.as_deref(), Some(root.as_path()));
        press(&mut a, Named::ArrowUp);
        assert_eq!(
            a.keys.tree.selected.as_deref(),
            Some(root.as_path()),
            "stays at the top"
        );
    }

    #[test]
    fn speed_search_jumps_between_matches() {
        let (_d, mut a) = project();
        alt_1(&mut a);
        press(&mut a, Named::ArrowDown);
        press(&mut a, Named::ArrowDown);
        press(&mut a, Named::ArrowRight);
        for c in ["c", "s", "v"] {
            let _task = a.update(typed(c));
        }
        assert_eq!(a.keys.tree.search, "csv");
        assert_eq!(selected(&a), "taxi.csv", "the first match");
        press(&mut a, Named::ArrowDown);
        assert_eq!(selected(&a), "zones.csv", "the next match");
        press(&mut a, Named::ArrowDown);
        assert_eq!(selected(&a), "zones.csv", "no more matches");
        press(&mut a, Named::ArrowUp);
        assert_eq!(selected(&a), "taxi.csv");
        press(&mut a, Named::Backspace);
        assert_eq!(a.keys.tree.search, "cs");
        press(&mut a, Named::Escape);
        assert!(a.keys.tree.search.is_empty(), "the search ends");
        assert!(a.tree_focused(), "the focus stays");
        assert_eq!(speed_match("Taxi.CSV", "csv"), Some(5..8));
        assert_eq!(speed_match("taxi", ""), None);
    }

    #[test]
    fn file_keys_act_on_the_selected_row() {
        let (d, mut a) = project();
        alt_1(&mut a);
        press(&mut a, Named::End);
        let readme = d.path().join("README.md");
        let asked = |a: &App| a.menus.prompt.as_ref().map(|p| p.prompt.clone());
        press(&mut a, Named::Delete);
        assert_eq!(asked(&a), Some(Prompt::Delete(readme.clone())));
        let _task = a.update(Message::Prompt(crate::app::PromptEvent::Cancel));
        let _task = a.update(crate::app::tests::shifted(Named::F6));
        assert_eq!(asked(&a), Some(Prompt::Rename(readme)));
        let _task = a.update(Message::Prompt(crate::app::PromptEvent::Cancel));
        // The project's own folder stays put.
        press(&mut a, Named::Home);
        press(&mut a, Named::Delete);
        assert_eq!(asked(&a), None);
        assert!(a.tree_focused(), "the keys stay in the tree");
    }

    #[test]
    fn enter_opens_and_focuses_the_editor() {
        let (_d, mut a) = project();
        alt_1(&mut a);
        press(&mut a, Named::End);
        press(&mut a, Named::Enter);
        let tab = a.active_tab().expect("opened");
        assert_eq!(tab.title, "README.md");
        assert!(!tab.preview, "kept, not a preview");
        assert_eq!(a.keys.focus, None, "the editor has the focus");
        assert!(a.keys.on_load.is_some(), "focused again once loaded");
    }

    #[test]
    fn a_click_selects_a_folder_and_a_double_click_opens_it() {
        let (d, mut a) = project();
        let data = d.path().join("data");
        assert!(
            a.explorer.is_expanded(&data),
            "top-level folders start open"
        );
        let click = |a: &mut App| {
            let _task = a.update(Message::Tab(crate::app::TabEvent::TreeClick(data.clone())));
        };
        click(&mut a);
        assert!(a.explorer.is_expanded(&data), "one click only selects");
        assert_eq!(selected(&a), "data");
        assert!(a.tabs.is_empty(), "and opens nothing");
        click(&mut a);
        assert!(!a.explorer.is_expanded(&data), "a double click closes it");
        let _task = a.update(Message::ToggleFolder(data.clone()));
        assert!(a.explorer.is_expanded(&data), "the chevron opens it");
    }

    #[test]
    fn clicks_move_the_focus() {
        let (d, mut a) = project();
        let readme = d.path().join("README.md");
        let _task = a.update(Message::Tab(crate::app::TabEvent::TreeClick(
            readme.clone(),
        )));
        assert!(a.tree_focused(), "a tree click focuses the tree");
        assert_eq!(a.keys.tree.selected.as_deref(), Some(readme.as_path()));
        let id = a.active.unwrap();
        let _task = a.update(Message::Edit(
            id,
            dataworks_editor::Action::Click {
                row: 0,
                column: 0,
                kind: dataworks_editor::Click::Caret,
                extend: false,
                add: false,
            },
        ));
        assert_eq!(a.keys.focus, None, "an editor click takes it back");
    }
}
