// SPDX-License-Identifier: Apache-2.0
//! Editing commands from the app's keymap, JetBrains style: Undo and Redo
//! (Ctrl+Z and Ctrl+Shift+Z, ⌘Z and ⇧⌘Z on macOS), Comment with Line
//! Comment (Ctrl+/, ⌘/), Duplicate Line or Selection (Ctrl+D, ⌘D) and
//! Move Line Up and Down (Alt+Shift+↑/↓, ⌥⇧↑/↓), and Extend and Shrink
//! Selection (Ctrl+W and Ctrl+Shift+W, ⌥↑ and ⌥↓). They act on the active
//! file or console, on every line each caret or selection touches; the
//! editor itself does the work.

use dataworks_editor::Action;
use iced::Task;

use super::{App, Message, TabContent, console_editor_id, document};

/// An editing command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LineEdit {
    Undo,
    Redo,
    Comment,
    Duplicate,
    MoveUp,
    MoveDown,
    Extend,
    Shrink,
}

impl LineEdit {
    /// The editor action doing it.
    const fn action(self) -> Action {
        match self {
            Self::Undo => Action::Undo,
            Self::Redo => Action::Redo,
            Self::Comment => Action::ToggleComment,
            Self::Duplicate => Action::Duplicate,
            Self::MoveUp => Action::MoveLines { down: false },
            Self::MoveDown => Action::MoveLines { down: true },
            Self::Extend => Action::ExtendSelection,
            Self::Shrink => Action::ShrinkSelection,
        }
    }
}

impl App {
    /// Applies `edit` to the active file or console, then focuses it.
    pub(super) fn edit_lines(&mut self, edit: LineEdit) -> Task<Message> {
        let Some(tab) = self.active.and_then(|id| self.tab_mut(id)) else {
            return Task::none();
        };
        let id = tab.id;
        let (changed, focus) = match &mut tab.content {
            TabContent::Document(doc) => (doc.perform(edit.action()), document::editor_id(id)),
            TabContent::Console(console) => (console.perform(edit.action()), console_editor_id(id)),
            _ => return Task::none(),
        };
        if changed {
            self.refresh_matches();
        }
        self.keys.focus = None;
        iced::widget::operation::focus(focus)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use dataworks_editor::Motion;

    use super::*;
    use crate::app::tests::{app, open_now};
    use crate::app::{Document, SqlEvent};
    use crate::args::Args;
    use crate::keymap::Command;

    fn text(a: &App) -> String {
        match &a.active_tab().unwrap().content {
            TabContent::Document(doc) => doc.text(),
            TabContent::Console(c) => c.editor.text(),
            _ => unreachable!("a document"),
        }
    }

    fn doc(a: &mut App) -> &mut Document {
        let id = a.active.unwrap();
        match &mut a.tab_mut(id).unwrap().content {
            TabContent::Document(doc) => doc,
            _ => unreachable!("a document"),
        }
    }

    fn open(a: &mut App, name: &str, text: &str) -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join(name);
        fs::write(&file, text).unwrap();
        *a = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        let _task = a.update(Message::Command(Command::CommentLine));
        open_now(a, file);
        d
    }

    fn run(a: &mut App, command: Command) {
        let _task = a.update(Message::Command(command));
    }

    #[test]
    fn comments_duplicates_and_moves_lines() {
        let mut a = app(Args::default());
        let _d = open(&mut a, "a.py", "x = 1\ny = 2\nz = 3\n");
        run(&mut a, Command::CommentLine);
        assert_eq!(text(&a), "# x = 1\ny = 2\nz = 3\n", "first line");
        assert_eq!(
            doc(&mut a).position(),
            (2, 3),
            "caret moved down, past the marker"
        );
        run(&mut a, Command::DuplicateLine);
        assert_eq!(text(&a), "# x = 1\ny = 2\ny = 2\nz = 3\n", "duplicated");
        assert_eq!(doc(&mut a).position(), (3, 3), "on the copy");
        run(&mut a, Command::MoveLineUp);
        run(&mut a, Command::MoveLineUp);
        assert_eq!(text(&a), "y = 2\n# x = 1\ny = 2\nz = 3\n", "moved up");
        run(&mut a, Command::MoveLineDown);
        assert_eq!(text(&a), "# x = 1\ny = 2\ny = 2\nz = 3\n", "and down");
        assert_eq!(doc(&mut a).position(), (2, 3), "the caret follows");
    }

    #[test]
    fn extends_and_shrinks_the_selection() {
        let mut a = app(Args::default());
        let _d = open(&mut a, "a.py", "print(len(trips))\n");
        let selected = |a: &mut App| doc(a).editor.selected_text();
        for _ in 0..7 {
            let _task = a.update(Message::Edit(
                a.active.unwrap(),
                Action::Move(Motion::Right, false),
            ));
        }
        run(&mut a, Command::ExtendSelection);
        assert_eq!(selected(&mut a), "len");
        run(&mut a, Command::ExtendSelection);
        assert_eq!(selected(&mut a), "len(trips)");
        run(&mut a, Command::ShrinkSelection);
        assert_eq!(selected(&mut a), "len");
    }

    #[test]
    fn undoes_and_redoes() {
        let mut a = app(Args::default());
        run(&mut a, Command::Undo);
        let _d = open(&mut a, "a.sql", "a\n");
        let id = a.active.unwrap();
        run(&mut a, Command::Undo);
        assert_eq!(text(&a), "a\n", "nothing to undo");
        for c in ["b", "c", " ", "d"] {
            let _task = a.update(Message::Edit(id, Action::Insert(c.into())));
        }
        let _task = a.update(Message::Edit(id, Action::Move(Motion::Right, false)));
        run(&mut a, Command::CommentLine);
        assert_eq!(text(&a), "-- bc da\n", "typed and commented");
        run(&mut a, Command::Undo);
        assert_eq!(text(&a), "bc da\n", "the comment");
        run(&mut a, Command::Undo);
        assert_eq!(text(&a), "bc a\n", "the last word");
        run(&mut a, Command::Redo);
        assert_eq!(text(&a), "bc da\n", "redone");
    }

    #[test]
    fn work_in_consoles_but_not_tables() {
        let mut a = app(Args::default());
        let _d = open(&mut a, "t.csv", "a\n1\n");
        run(&mut a, Command::DuplicateLine);
        let _task = a.update(Message::Command(Command::NewConsole));
        let id = a.active.unwrap();
        let _task = a.update(Message::Sql(SqlEvent::Edit(id, Action::SelectAll)));
        let _task = a.update(Message::Sql(SqlEvent::Edit(
            id,
            Action::Insert("SELECT 1".into()),
        )));
        run(&mut a, Command::CommentLine);
        assert_eq!(text(&a), "-- SELECT 1", "commented");
        run(&mut a, Command::Undo);
        assert_eq!(text(&a), "SELECT 1", "undone");
    }
}
