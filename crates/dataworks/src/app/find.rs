// SPDX-License-Identifier: Apache-2.0
//! Find in the active file (Ctrl+F, ⌘F on macOS): a bar over the editor
//! counts the matches as you type; Enter or F3 (⌘G) selects the next one,
//! Shift+Enter or Shift+F3 (⇧⌘G) the previous one. Matching ignores ASCII
//! case.

use iced::Task;
use iced::widget::Id;

use super::{App, Message, TabContent, TabId, document};

/// The input of the find bar.
pub(crate) const FIND_INPUT: Id = Id::new("find-in-file");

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
}

/// Find events.
#[derive(Debug, Clone)]
pub(crate) enum FindEvent {
    /// Open the bar (or focus it) for the active file.
    Open,
    Input(String),
    Next,
    Previous,
    Close,
}

/// Every non-overlapping match of `query` in `text`, ignoring ASCII case.
pub(crate) fn find_all(text: &str, query: &str) -> Vec<Match> {
    if query.is_empty() {
        return Vec::new();
    }
    let needle = query.to_ascii_lowercase();
    let mut out = Vec::new();
    for (line, content) in text.lines().enumerate() {
        let hay = content.to_ascii_lowercase();
        let mut from = 0;
        while let Some(i) = hay[from..].find(&needle) {
            let start = from + i;
            let end = start + needle.len();
            out.push(Match { line, start, end });
            from = end;
        }
    }
    out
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
                TabContent::Document(doc) => (Some(t.id), find_all(&doc.text(), &find.query)),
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
        let found = find_all(text, "fare");
        let at: Vec<(usize, usize)> = found.iter().map(|m| (m.line, m.start)).collect();
        assert_eq!(at, [(0, 0), (0, 5), (2, 0), (2, 4)], "case ignored");
        assert!(find_all(text, "").is_empty(), "empty query");
        assert_eq!(find_all("aaa", "aa").len(), 1, "non-overlapping");
        assert_eq!(find_all("é x é", "é").len(), 2, "non-ASCII");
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
            iced::widget::text_editor::Action::Edit(iced::widget::text_editor::Edit::Insert('y')),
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
}
