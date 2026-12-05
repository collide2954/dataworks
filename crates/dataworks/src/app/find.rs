// SPDX-License-Identifier: Apache-2.0
//! Find in the active file (Ctrl+F, ⌘F on macOS): a bar over the editor
//! counts the matches as you type; Enter or F3 (⌘G) selects the next one,
//! Shift+Enter or Shift+F3 (⇧⌘G) the previous one. Matching ignores ASCII
//! case unless Match Case (Aa, Alt+C) is on. Replace (Ctrl+R, ⌘R) adds a second row that replaces the selected
//! match, or every match at once.

use std::sync::Arc;

use iced::Task;
use iced::widget::Id;
use iced::widget::text_editor::{Action, Edit};

use super::{App, Message, TabContent, TabId, document};

/// The input of the find bar.
pub(crate) const FIND_INPUT: Id = Id::new("find-in-file");

/// The input of the replace row.
pub(crate) const REPLACE_INPUT: Id = Id::new("replace-in-file");

/// A match: line, and the byte range within it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Match {
    pub line: usize,
    pub start: usize,
    pub end: usize,
}

/// The find bar.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Find {
    pub query: String,
    /// Matches in the tab they were found in.
    pub matches: Vec<Match>,
    pub tab: Option<TabId>,
    /// The selected match, once one is.
    pub current: Option<usize>,
    /// The replacement, while the replace row is shown.
    pub replace: Option<String>,
    /// Whether matches must have the query's case.
    pub match_case: bool,
}

/// Find events.
#[derive(Debug, Clone)]
pub(crate) enum FindEvent {
    /// Open the bar (or focus it) for the active file.
    Open,
    Input(String),
    Next,
    Previous,
    /// Open the bar with its replace row.
    OpenReplace,
    ReplaceInput(String),
    /// Replace the selected match and select the next one.
    Replace,
    ReplaceAll,
    /// Turn Match Case on or off.
    ToggleCase,
    Close,
}

/// `s` for matching: as is with `match_case`, else ASCII lower case (which
/// keeps byte offsets).
fn fold(s: &str, match_case: bool) -> std::borrow::Cow<'_, str> {
    if match_case {
        s.into()
    } else {
        s.to_ascii_lowercase().into()
    }
}

/// Every non-overlapping match of `query` in `text`, ignoring ASCII case
/// unless `match_case`.
pub(crate) fn find_all(text: &str, query: &str, match_case: bool) -> Vec<Match> {
    if query.is_empty() {
        return Vec::new();
    }
    let needle = fold(query, match_case);
    let mut out = Vec::new();
    for (line, content) in text.lines().enumerate() {
        let hay = fold(content, match_case);
        let mut from = 0;
        while let Some(i) = hay[from..].find(needle.as_ref()) {
            let start = from + i;
            let end = start + needle.len();
            out.push(Match { line, start, end });
            from = end;
        }
    }
    out
}

/// `text` with every match of `query` replaced by `with`, and how many
/// there were.
pub(crate) fn replace_all_in(
    text: &str,
    query: &str,
    with: &str,
    match_case: bool,
) -> (String, usize) {
    if query.is_empty() {
        return (text.to_owned(), 0);
    }
    let hay = fold(text, match_case);
    let needle = fold(query, match_case);
    let mut out = String::with_capacity(text.len());
    let (mut from, mut count) = (0, 0);
    while let Some(i) = hay[from..].find(needle.as_ref()) {
        out.push_str(&text[from..from + i]);
        out.push_str(with);
        from += i + needle.len();
        count += 1;
    }
    out.push_str(&text[from..]);
    (out, count)
}

/// Where the cursor ends up after `with` is typed at `line`, `column`.
fn after(line: usize, column: usize, with: &str) -> (usize, usize) {
    match with.rsplit_once('\n') {
        Some((before, last)) => (line + before.matches('\n').count() + 1, last.len()),
        None => (line, column + with.len()),
    }
}

impl App {
    pub(super) fn find_event(&mut self, event: FindEvent) -> Task<Message> {
        match event {
            FindEvent::Open => {
                if !self.active_is_document() {
                    return Task::none();
                }
                let find = self.find.get_or_insert_with(Find::default);
                find.tab = None;
                self.refresh_matches();
                iced::widget::operation::focus(FIND_INPUT)
            }
            FindEvent::Input(query) => {
                if let Some(find) = &mut self.find {
                    find.query = query;
                    find.current = None;
                }
                self.refresh_matches();
                Task::none()
            }
            FindEvent::Next => self.step(true),
            FindEvent::Previous => self.step(false),
            FindEvent::OpenReplace => {
                if !self.active_is_document() {
                    return Task::none();
                }
                let find = self.find.get_or_insert_with(Find::default);
                find.tab = None;
                find.replace.get_or_insert_with(String::new);
                self.refresh_matches();
                let field = if self.find.as_ref().is_some_and(|f| f.query.is_empty()) {
                    FIND_INPUT
                } else {
                    REPLACE_INPUT
                };
                iced::widget::operation::focus(field)
            }
            FindEvent::ReplaceInput(with) => {
                if let Some(find) = &mut self.find {
                    find.replace = Some(with);
                }
                Task::none()
            }
            FindEvent::Replace => self.replace_current(),
            FindEvent::ToggleCase => {
                if let Some(find) = &mut self.find {
                    find.match_case = !find.match_case;
                }
                self.refresh_matches();
                Task::none()
            }
            FindEvent::ReplaceAll => self.replace_all(),
            FindEvent::Close => {
                self.find = None;
                match self.active {
                    Some(id) if self.active_is_document() => {
                        iced::widget::operation::focus(document::editor_id(id))
                    }
                    _ => Task::none(),
                }
            }
        }
    }

    fn active_is_document(&self) -> bool {
        self.active_tab()
            .is_some_and(|t| matches!(t.content, TabContent::Document(_)))
    }

    /// Finds the query in the active document again (after typing, an
    /// edit, or a tab switch).
    pub(super) fn refresh_matches(&mut self) {
        let Some(find) = &self.find else {
            return;
        };
        let (tab, matches) = match self.active_tab() {
            Some(t) => match &t.content {
                TabContent::Document(doc) => (
                    Some(t.id),
                    find_all(&doc.text(), &find.query, find.match_case),
                ),
                _ => (Some(t.id), Vec::new()),
            },
            None => (None, Vec::new()),
        };
        if let Some(find) = &mut self.find {
            if find.tab != tab || find.matches != matches {
                find.current = None;
            }
            find.tab = tab;
            find.matches = matches;
        }
    }

    /// Selects the next (or previous) match after the cursor, wrapping
    /// around, and focuses the editor so the selection shows.
    fn step(&mut self, forward: bool) -> Task<Message> {
        if self.find.as_ref().is_none_or(|f| f.tab != self.active) {
            self.refresh_matches();
        }
        let Some(find) = &mut self.find else {
            return Task::none();
        };
        let count = find.matches.len();
        if count == 0 {
            return Task::none();
        }
        let index = match find.current {
            Some(i) if forward => (i + 1) % count,
            Some(i) => (i + count - 1) % count,
            None if forward => 0,
            None => count - 1,
        };
        find.current = Some(index);
        let m = find.matches[index];
        let Some(tab) = self.active.and_then(|id| self.tab_mut(id)) else {
            return Task::none();
        };
        let TabContent::Document(doc) = &mut tab.content else {
            return Task::none();
        };
        doc.select(m.line, m.start, m.end);
        iced::widget::operation::focus(document::editor_id(tab.id))
    }

    /// Replaces the selected match, then selects the next one. With none
    /// selected, selects the first.
    fn replace_current(&mut self) -> Task<Message> {
        if self.find.as_ref().is_some_and(|f| f.tab != self.active) {
            self.refresh_matches();
        }
        let Some(find) = &self.find else {
            return Task::none();
        };
        let with = find.replace.clone().unwrap_or_default();
        let Some(m) = find.current.and_then(|i| find.matches.get(i).copied()) else {
            return self.step(true);
        };
        let Some(doc) = self.active_document() else {
            return Task::none();
        };
        doc.select(m.line, m.start, m.end);
        doc.perform(Action::Edit(Edit::Paste(Arc::new(with.clone()))));
        self.refresh_matches();
        let next = after(m.line, m.start, &with);
        let Some(find) = &mut self.find else {
            return Task::none();
        };
        let count = find.matches.len();
        if count == 0 {
            return Task::none();
        }
        let index = find
            .matches
            .iter()
            .position(|x| (x.line, x.start) >= next)
            .unwrap_or(0);
        find.current = Some((index + count - 1) % count);
        self.step(true)
    }

    /// Replaces every match in the active file.
    fn replace_all(&mut self) -> Task<Message> {
        let Some(find) = &self.find else {
            return Task::none();
        };
        let (query, with, case) = (
            find.query.clone(),
            find.replace.clone().unwrap_or_default(),
            find.match_case,
        );
        let Some(doc) = self.active_document() else {
            return Task::none();
        };
        let (text, count) = replace_all_in(&doc.editor.text(), &query, &with, case);
        if count > 0 {
            let line = doc.editor.cursor().position.line;
            doc.perform(Action::SelectAll);
            doc.perform(Action::Edit(Edit::Paste(Arc::new(text))));
            doc.go_to(line + 1, None);
        }
        self.refresh_matches();
        Task::none()
    }

    fn active_document(&mut self) -> Option<&mut document::Document> {
        let tab = self.active.and_then(|id| self.tab_mut(id))?;
        match &mut tab.content {
            TabContent::Document(doc) => Some(doc),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::app::tests::{app, named, open_now, press};
    use crate::args::Args;
    use crate::keymap::Command;

    #[test]
    fn finds_every_match() {
        let text = "Fare fare\nno\r\nFAREfare";
        let found = find_all(text, "fare", false);
        let at: Vec<(usize, usize)> = found.iter().map(|m| (m.line, m.start)).collect();
        assert_eq!(at, [(0, 0), (0, 5), (2, 0), (2, 4)], "case ignored");
        assert!(find_all(text, "", false).is_empty(), "empty query");
        assert_eq!(find_all(text, "Fare", true).len(), 1, "case matched");
        assert_eq!(find_all("aaa", "aa", false).len(), 1, "non-overlapping");
        assert_eq!(find_all("é x é", "é", false).len(), 2, "non-ASCII");
    }

    #[test]
    fn steps_through_matches() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("a.py");
        fs::write(&file, "x = 1\ny = x\nprint(x)\n").unwrap();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        let _task = a.update(Message::Command(Command::Find));
        assert!(a.find.is_none(), "no file open");
        let _task = a.update(Message::Find(FindEvent::Next));
        open_now(&mut a, file);
        let _task = a.update(Message::Command(Command::Find));
        let _task = a.update(Message::Find(FindEvent::Input("X".into())));
        assert_eq!(a.find.as_ref().unwrap().matches.len(), 3, "counted");
        let _task = a.update(Message::Find(FindEvent::ToggleCase));
        assert!(a.find.as_ref().unwrap().matches.is_empty(), "no capital X");
        let alt_c = press(
            iced::keyboard::Key::Character("c".into()),
            iced::keyboard::key::Physical::Code(iced::keyboard::key::Code::KeyC),
            iced::keyboard::Modifiers::ALT,
        );
        let _task = a.update(alt_c);
        assert_eq!(
            a.find.as_ref().unwrap().matches.len(),
            3,
            "Alt+C: case ignored again"
        );
        let selected = |a: &App| match &a.active_tab().unwrap().content {
            TabContent::Document(doc) => {
                let c = doc.editor.cursor();
                (c.position.line, c.selection.map(|s| s.column))
            }
            _ => unreachable!("a document"),
        };
        let _task = a.update(Message::Find(FindEvent::Next));
        assert_eq!(selected(&a), (0, Some(0)), "first");
        let _task = a.update(Message::Command(Command::FindNext));
        assert_eq!(selected(&a), (1, Some(4)), "second");
        let _task = a.update(Message::Command(Command::FindPrevious));
        let _task = a.update(Message::Find(FindEvent::Previous));
        assert_eq!(selected(&a), (2, Some(6)), "wrapped back to the last");
        let _task = a.update(Message::Find(FindEvent::Next));
        assert_eq!(a.find.as_ref().unwrap().current, Some(0), "wrapped forward");
        let shift_enter = press(
            iced::keyboard::Key::Named(iced::keyboard::key::Named::Enter),
            iced::keyboard::key::Physical::Code(iced::keyboard::key::Code::Enter),
            iced::keyboard::Modifiers::SHIFT,
        );
        let _task = a.update(shift_enter);
        assert_eq!(
            a.find.as_ref().unwrap().current,
            Some(2),
            "Shift+Enter goes back"
        );
        let _task = a.update(Message::Find(FindEvent::Next));

        // Edits find again; the selection restarts.
        let _task = a.update(Message::Edit(
            a.active.unwrap(),
            Action::Edit(Edit::Insert('y')),
        ));
        let find = a.find.as_ref().unwrap();
        assert_eq!(find.matches.len(), 2, "the selected x was replaced");
        assert_eq!(find.current, None, "selection restarts");
        let _task = a.update(Message::Find(FindEvent::Input("zzz".into())));
        let _task = a.update(Message::Find(FindEvent::Next));
        assert_eq!(a.find.as_ref().unwrap().current, None, "nothing to select");
        let _task = a.update(named(iced::keyboard::key::Named::Escape));
        assert!(a.find.is_none(), "Escape closes it");
        let _task = a.update(Message::Find(FindEvent::Input("x".into())));
        assert!(a.find.is_none(), "input without the bar is ignored");
        let _task = a.update(Message::Find(FindEvent::Close));
    }

    #[test]
    fn replaces_text() {
        assert_eq!(
            replace_all_in("Fare fare\nFARE", "fare", "tip", false),
            ("tip tip\ntip".to_owned(), 3),
            "case ignored"
        );
        assert_eq!(
            replace_all_in("Fare fare", "fare", "tip", true),
            ("Fare tip".to_owned(), 1),
            "case matched"
        );
        assert_eq!(
            replace_all_in("abc", "", "x", false),
            ("abc".to_owned(), 0),
            "empty"
        );
        assert_eq!(after(2, 3, "ab"), (2, 5), "same line");
        assert_eq!(after(2, 3, "a\nb\ncd"), (4, 2), "new lines");
    }

    #[test]
    fn replaces_matches() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("a.py");
        fs::write(&file, "x = 1\ny = x\nprint(x)\n").unwrap();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        let _task = a.update(Message::Command(Command::Replace));
        assert!(a.find.is_none(), "no file open");
        let _task = a.update(Message::Find(FindEvent::Replace));
        let _task = a.update(Message::Find(FindEvent::ReplaceAll));
        open_now(&mut a, file);
        let text = |a: &App| match &a.active_tab().unwrap().content {
            TabContent::Document(doc) => doc.text(),
            _ => unreachable!("a document"),
        };
        let _task = a.update(Message::Command(Command::Replace));
        assert_eq!(
            a.find.as_ref().unwrap().replace.as_deref(),
            Some(""),
            "replace row shown"
        );
        let _task = a.update(Message::Find(FindEvent::Input("x".into())));
        let _task = a.update(Message::Find(FindEvent::ReplaceInput("xx".into())));
        let _task = a.update(Message::Find(FindEvent::Replace));
        assert_eq!(a.find.as_ref().unwrap().current, Some(0), "first selected");
        assert_eq!(text(&a), "x = 1\ny = x\nprint(x)\n", "nothing replaced yet");
        let _task = a.update(Message::Find(FindEvent::Replace));
        assert_eq!(text(&a), "xx = 1\ny = x\nprint(x)\n", "first replaced");
        let find = a.find.as_ref().unwrap();
        assert_eq!(
            find.matches[find.current.unwrap()].line,
            1,
            "the next match is selected, not the replacement"
        );
        let _task = a.update(Message::Command(Command::Replace));
        let _task = a.update(Message::Find(FindEvent::ReplaceInput("z".into())));
        let _task = a.update(Message::Find(FindEvent::ReplaceAll));
        assert_eq!(text(&a), "zz = 1\ny = z\nprint(z)\n", "all replaced");
        assert!(a.find.as_ref().unwrap().matches.is_empty(), "none left");
        let _task = a.update(Message::Find(FindEvent::Replace));
        let _task = a.update(Message::Find(FindEvent::Input("z".into())));
        let _task = a.update(Message::Find(FindEvent::ReplaceInput(String::new())));
        let _task = a.update(Message::Find(FindEvent::Next));
        let _task = a.update(Message::Find(FindEvent::Next));
        let _task = a.update(Message::Find(FindEvent::Next));
        let _task = a.update(Message::Find(FindEvent::Next));
        let _task = a.update(Message::Find(FindEvent::Replace));
        assert_eq!(text(&a), "zz = 1\ny = z\nprint()\n", "last replaced");
        assert_eq!(
            a.find.as_ref().unwrap().current,
            Some(0),
            "wrapped to the first"
        );
        let _task = a.update(Message::Find(FindEvent::Close));
        let _task = a.update(Message::Find(FindEvent::ReplaceInput("q".into())));
        assert!(a.find.is_none(), "ignored without the bar");
    }
}
