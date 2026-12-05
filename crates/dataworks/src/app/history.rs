// SPDX-License-Identifier: Apache-2.0
//! Undo and Redo for documents (Ctrl+Z and Ctrl+Shift+Z, ⌘Z and ⇧⌘Z on
//! macOS). Each edit records the text and cursor before it; a run of
//! typed word characters, or of deletes, is one step, broken by anything
//! else or a cursor move.

use iced::Task;
use iced::widget::text_editor::{Action, Content, Cursor, Edit};

use super::{App, Document, Message, TabContent, document};

/// Steps kept per document; the oldest go first.
const LIMIT: usize = 500;

/// Text kept per document's undo steps, in bytes: big files keep fewer.
const BYTE_LIMIT: usize = 64 << 20;

/// A document's text and cursor at one point.
#[derive(Debug, Clone, PartialEq)]
struct Snapshot {
    text: String,
    cursor: Cursor,
}

/// A document's undo and redo stacks.
#[derive(Debug, Clone, Default)]
pub(crate) struct History {
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    /// The kind of run the last edit was part of, which the next edit of
    /// the same kind joins.
    pub typing: Option<Run>,
}

/// Edits that group into one undo step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Run {
    /// Typing word characters.
    Word,
    /// Backspace or Delete.
    Delete,
}

impl Run {
    /// The run `action` continues, if any.
    pub(crate) fn of(action: &Action) -> Option<Self> {
        match action {
            Action::Edit(Edit::Insert(c)) if !c.is_whitespace() => Some(Self::Word),
            Action::Edit(Edit::Backspace | Edit::Delete) => Some(Self::Delete),
            _ => None,
        }
    }
}

/// Drops the oldest steps until at most `steps` remain holding at most
/// `bytes` of text, always keeping the newest.
fn trim(undo: &mut Vec<Snapshot>, steps: usize, bytes: usize) {
    let mut held: usize = undo.iter().map(|s| s.text.len()).sum();
    let mut drop = 0;
    while undo.len() - drop > steps.max(1) || (held > bytes && undo.len() - drop > 1) {
        held -= undo[drop].text.len();
        drop += 1;
    }
    undo.drain(..drop);
}

impl Document {
    fn snapshot(&self) -> Snapshot {
        Snapshot {
            text: self.editor.text(),
            cursor: self.editor.cursor(),
        }
    }

    /// Records the state before an edit, unless it continues the run of
    /// the edit before it.
    pub(super) fn record(&mut self, run: Option<Run>) {
        if run.is_none() || run != self.history.typing {
            let now = self.snapshot();
            let undo = &mut self.history.undo;
            undo.push(now);
            trim(undo, LIMIT, BYTE_LIMIT);
            self.history.redo.clear();
        }
        self.history.typing = run;
    }

    fn restore(&mut self, to: Snapshot) {
        self.editor = Content::with_text(&to.text);
        self.place(to.cursor);
        self.dirty = true;
        self.history.typing = None;
    }

    /// Steps back (or forward, for `redo`). Returns whether anything
    /// changed.
    pub(crate) fn step_history(&mut self, redo: bool) -> bool {
        let from = if redo {
            &mut self.history.redo
        } else {
            &mut self.history.undo
        };
        let Some(to) = from.pop() else {
            return false;
        };
        let now = self.snapshot();
        if redo {
            self.history.undo.push(now);
        } else {
            self.history.redo.push(now);
        }
        self.restore(to);
        true
    }
}

impl App {
    /// Undoes (or redoes) an edit in the active file.
    pub(super) fn undo(&mut self, redo: bool) -> Task<Message> {
        let Some(tab) = self.active.and_then(|id| self.tab_mut(id)) else {
            return Task::none();
        };
        let id = tab.id;
        let TabContent::Document(doc) = &mut tab.content else {
            return Task::none();
        };
        if !doc.step_history(redo) {
            return Task::none();
        }
        self.refresh_matches();
        iced::widget::operation::focus(document::editor_id(id))
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use iced::widget::text_editor::Motion;

    use super::*;
    use crate::app::tests::{app, open_now};
    use crate::args::Args;
    use crate::keymap::Command;

    fn text(a: &App) -> String {
        match &a.active_tab().unwrap().content {
            TabContent::Document(doc) => doc.text(),
            _ => unreachable!("a document"),
        }
    }

    #[test]
    fn undoes_and_redoes() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("a.py");
        fs::write(&file, "x\n").unwrap();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        let _task = a.update(Message::Command(Command::Undo));
        open_now(&mut a, file);
        let id = a.active.unwrap();
        let _task = a.update(Message::Command(Command::Undo));
        assert_eq!(text(&a), "x\n", "nothing to undo");
        let edit = |a: &mut App, action| {
            let _task = a.update(Message::Edit(id, action));
        };
        for c in "ab cd".chars() {
            edit(&mut a, Action::Edit(Edit::Insert(c)));
        }
        edit(&mut a, Action::Move(Motion::Right));
        edit(&mut a, Action::Edit(Edit::Insert('e')));
        assert_eq!(text(&a), "ab cdxe\n", "typed");

        let _task = a.update(Message::Command(Command::Undo));
        assert_eq!(text(&a), "ab cdx\n", "the move broke the run");
        let _task = a.update(Message::Command(Command::Undo));
        assert_eq!(text(&a), "ab x\n", "a word at a time");
        let _task = a.update(Message::Command(Command::Undo));
        let _task = a.update(Message::Command(Command::Undo));
        assert_eq!(text(&a), "x\n", "back to the start");
        let _task = a.update(Message::Command(Command::Undo));
        assert_eq!(text(&a), "x\n", "no further");

        let _task = a.update(Message::Command(Command::Redo));
        assert_eq!(text(&a), "abx\n", "redone");
        let _task = a.update(Message::Command(Command::Redo));
        let _task = a.update(Message::Command(Command::Redo));
        assert_eq!(text(&a), "ab cdx\n", "redone again");
        edit(&mut a, Action::Edit(Edit::Backspace));
        let _task = a.update(Message::Command(Command::Redo));
        assert_eq!(text(&a), "ab cd\n", "a new edit drops the redo steps");
        edit(&mut a, Action::Edit(Edit::Backspace));
        edit(&mut a, Action::Edit(Edit::Backspace));
        assert_eq!(text(&a), "ab \n", "deleted");
        let _task = a.update(Message::Command(Command::Undo));
        assert_eq!(
            text(&a),
            "ab cdx\n",
            "a run of deletes is one step (the redo changed nothing)"
        );
        let _task = a.update(Message::Command(Command::CommentLine));
        let _task = a.update(Message::Command(Command::Undo));
        assert_eq!(text(&a), "ab cdx\n", "line edits too");
    }

    #[test]
    fn keeps_a_bounded_history() {
        let mut doc = Document::new(std::path::Path::new("a.py"), "");
        for _ in 0..LIMIT + 10 {
            doc.perform(Action::Edit(Edit::Insert(' ')));
        }
        assert_eq!(doc.history.undo.len(), LIMIT, "oldest dropped");

        let step = |text: &str| Snapshot {
            text: text.to_owned(),
            cursor: doc.editor.cursor(),
        };
        let mut undo = vec![step("aaaa"), step("bb"), step("cc"), step("dddddd")];
        trim(&mut undo, 10, 9);
        assert_eq!(undo, [step("cc"), step("dddddd")], "bytes bound it");
        trim(&mut undo, 10, 1);
        assert_eq!(undo, [step("dddddd")], "the newest always stays");
        trim(&mut undo, 0, 100);
        assert_eq!(undo.len(), 1, "even with no steps allowed");
    }
}
