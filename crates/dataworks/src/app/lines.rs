// SPDX-License-Identifier: Apache-2.0
//! Line edits, JetBrains style: Comment with Line Comment (Ctrl+/, ⌘/ on
//! macOS) and Duplicate Line or Selection (Ctrl+D, ⌘D). Both work on every
//! line the cursor or selection touches, as do Move Line Up and Down
//! (Alt+Shift+↑/↓, ⌥⇧↑/↓).

use std::sync::Arc;

use iced::Task;
use iced::widget::text_editor::{Action, Cursor, Edit, Position};

use super::{App, Document, Language, Message, TabContent, document};

/// A line edit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LineEdit {
    Comment,
    Duplicate,
    MoveUp,
    MoveDown,
}

/// The line comment marker of `language`.
const fn marker(language: Language) -> Option<&'static str> {
    match language {
        Language::Python => Some("#"),
        Language::Sql => Some("--"),
        Language::Plain => None,
    }
}

/// `lines` commented with `marker` at their common indentation, or
/// uncommented when every non-blank line already is.
pub(crate) fn toggle_comment(lines: &[String], marker: &str) -> Vec<String> {
    let code = || lines.iter().filter(|l| !l.trim().is_empty());
    let commented = code().count() > 0 && code().all(|l| l.trim_start().starts_with(marker));
    if commented {
        return lines
            .iter()
            .map(|l| {
                let indent = l.len() - l.trim_start().len();
                let rest = l[indent..]
                    .strip_prefix(marker)
                    .unwrap_or_else(|| &l[indent..]);
                let rest = rest.strip_prefix(' ').unwrap_or(rest);
                format!("{}{rest}", &l[..indent])
            })
            .collect();
    }
    let indent = code()
        .map(|l| l.len() - l.trim_start().len())
        .min()
        .unwrap_or(0);
    lines
        .iter()
        .map(|l| {
            if l.trim().is_empty() && code().count() > 0 {
                l.clone()
            } else {
                let at = indent.min(l.len());
                format!("{}{marker} {}", &l[..at], &l[at..])
            }
        })
        .collect()
}

impl Document {
    /// The lines the cursor or selection covers: first, last (0-based).
    fn covered(&self) -> (usize, usize) {
        let c = self.editor.cursor();
        let other = c.selection.unwrap_or(c.position);
        let key = |p: Position| (p.line, p.column);
        let (start, end) = if key(other) < key(c.position) {
            (other, c.position)
        } else {
            (c.position, other)
        };
        // A selection ending at the start of a line leaves that line out.
        let last = if end.column == 0 && end.line > start.line {
            end.line - 1
        } else {
            end.line
        };
        (start.line, last)
    }

    fn line_text(&self, line: usize) -> String {
        self.editor
            .line(line)
            .map_or_else(String::new, |l| l.text.into_owned())
    }

    /// Replaces lines `first..=last` with `lines`.
    fn replace_lines(&mut self, first: usize, last: usize, lines: &[String]) {
        let end = self.line_text(last).len();
        self.place(Cursor {
            position: Position {
                line: last,
                column: end,
            },
            selection: Some(Position {
                line: first,
                column: 0,
            }),
        });
        self.perform(Action::Edit(Edit::Paste(Arc::new(lines.join("\n")))));
    }

    /// Comments or uncomments the covered lines. A caret moves to the next
    /// line; a selection keeps covering the same lines.
    pub(crate) fn comment(&mut self) {
        let Some(marker) = marker(self.language) else {
            return;
        };
        let c = self.editor.cursor();
        let (first, last) = self.covered();
        let lines: Vec<String> = (first..=last).map(|i| self.line_text(i)).collect();
        let changed = toggle_comment(&lines, marker);
        self.replace_lines(first, last, &changed);
        let position = if c.selection.is_none() {
            let line = (last + 1).min(self.editor.line_count().saturating_sub(1));
            let len = self.line_text(line).len();
            Position {
                line,
                column: c.position.column.min(len),
            }
        } else {
            Position {
                line: last,
                column: changed.last().map_or(0, String::len),
            }
        };
        let selection = c.selection.map(|_| Position {
            line: first,
            column: 0,
        });
        self.place(Cursor {
            position,
            selection,
        });
    }

    /// Duplicates the covered lines below themselves, moving the cursor (or
    /// selection) to the copy.
    pub(crate) fn duplicate(&mut self) {
        let c = self.editor.cursor();
        let (first, last) = self.covered();
        let block: Vec<String> = (first..=last).map(|i| self.line_text(i)).collect();
        let end = block.last().map_or(0, String::len);
        self.place(Cursor {
            position: Position {
                line: last,
                column: end,
            },
            selection: None,
        });
        self.perform(Action::Edit(Edit::Paste(Arc::new(format!(
            "\n{}",
            block.join("\n")
        )))));
        let shift = last - first + 1;
        let moved = |p: Position| Position {
            line: p.line + shift,
            column: p.column,
        };
        self.place(Cursor {
            position: moved(c.position),
            selection: c.selection.map(moved),
        });
    }
}

impl Document {
    /// Swaps the covered lines with the line above (or below), keeping the
    /// cursor and selection on them.
    pub(crate) fn move_lines(&mut self, up: bool) {
        let c = self.editor.cursor();
        let (first, last) = self.covered();
        if (up && first == 0) || (!up && last + 1 >= self.editor.line_count()) {
            return;
        }
        let (from, to) = if up {
            (first - 1, last)
        } else {
            (first, last + 1)
        };
        let mut lines: Vec<String> = (from..=to).map(|i| self.line_text(i)).collect();
        if up {
            lines.rotate_left(1);
        } else {
            lines.rotate_right(1);
        }
        self.replace_lines(from, to, &lines);
        let moved = |p: Position| Position {
            line: if up { p.line - 1 } else { p.line + 1 },
            column: p.column,
        };
        self.place(Cursor {
            position: moved(c.position),
            selection: c.selection.map(moved),
        });
    }
}

impl App {
    /// Applies `edit` to the active file.
    pub(super) fn edit_lines(&mut self, edit: LineEdit) -> Task<Message> {
        let Some(tab) = self.active.and_then(|id| self.tab_mut(id)) else {
            return Task::none();
        };
        let id = tab.id;
        let TabContent::Document(doc) = &mut tab.content else {
            return Task::none();
        };
        match edit {
            LineEdit::Comment => doc.comment(),
            LineEdit::Duplicate => doc.duplicate(),
            LineEdit::MoveUp => doc.move_lines(true),
            LineEdit::MoveDown => doc.move_lines(false),
        }
        self.refresh_matches();
        iced::widget::operation::focus(document::editor_id(id))
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::app::tests::{app, open_now};
    use crate::args::Args;
    use crate::keymap::Command;

    fn strings(lines: &[&str]) -> Vec<String> {
        lines.iter().map(|&l| l.to_owned()).collect()
    }

    #[test]
    fn toggles_comments() {
        let code = strings(&["def f():", "    return 1", "", "  x"]);
        let on = toggle_comment(&code, "#");
        assert_eq!(
            on,
            strings(&["# def f():", "#     return 1", "", "#   x"]),
            "at the common indentation; blank lines kept"
        );
        assert_eq!(toggle_comment(&on, "#"), code, "and back");
        let indented = strings(&["    a", "    b"]);
        assert_eq!(
            toggle_comment(&indented, "--"),
            strings(&["    -- a", "    -- b"]),
            "after the indentation"
        );
        let mixed = strings(&["-- a", "b"]);
        assert_eq!(
            toggle_comment(&mixed, "--"),
            strings(&["-- -- a", "-- b"]),
            "comments unless all are"
        );
        assert_eq!(
            toggle_comment(&strings(&["#x"]), "#"),
            strings(&["x"]),
            "no space"
        );
        assert_eq!(
            toggle_comment(&strings(&[""]), "#"),
            strings(&["# "]),
            "a blank line alone"
        );
    }

    fn text(a: &App) -> String {
        match &a.active_tab().unwrap().content {
            TabContent::Document(doc) => doc.text(),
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

    fn at(line: usize, column: usize) -> Position {
        Position { line, column }
    }

    #[test]
    fn comments_and_duplicates_lines() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("a.py");
        fs::write(&file, "x = 1\ny = 2\nz = 3\n").unwrap();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        let _task = a.update(Message::Command(Command::CommentLine));
        open_now(&mut a, file);

        let _task = a.update(Message::Command(Command::CommentLine));
        assert_eq!(text(&a), "# x = 1\ny = 2\nz = 3\n", "first line");
        assert_eq!(
            doc(&mut a).editor.cursor().position.line,
            1,
            "caret moved down"
        );

        doc(&mut a).place(Cursor {
            position: at(2, 0),
            selection: Some(at(0, 2)),
        });
        assert_eq!(
            doc(&mut a).selection_summary().as_deref(),
            Some("12 chars, 2 line breaks"),
            "the status bar's selection size"
        );
        let _task = a.update(Message::Command(Command::CommentLine));
        assert_eq!(text(&a), "# # x = 1\n# y = 2\nz = 3\n", "selected lines");
        assert_eq!(
            doc(&mut a).editor.cursor().selection,
            Some(at(0, 0)),
            "still selected"
        );
        let _task = a.update(Message::Command(Command::CommentLine));
        assert_eq!(text(&a), "# x = 1\ny = 2\nz = 3\n", "uncommented");

        doc(&mut a).place(Cursor {
            position: at(1, 3),
            selection: None,
        });
        let _task = a.update(Message::Command(Command::DuplicateLine));
        assert_eq!(text(&a), "# x = 1\ny = 2\ny = 2\nz = 3\n", "duplicated");
        assert_eq!(
            doc(&mut a).editor.cursor().position,
            at(2, 3),
            "on the copy"
        );

        doc(&mut a).place(Cursor {
            position: at(1, 5),
            selection: Some(at(0, 0)),
        });
        let _task = a.update(Message::Command(Command::DuplicateLine));
        assert_eq!(
            text(&a),
            "# x = 1\ny = 2\n# x = 1\ny = 2\ny = 2\nz = 3\n",
            "selection duplicated"
        );
        assert_eq!(
            doc(&mut a).editor.cursor().selection,
            Some(at(2, 0)),
            "the copy selected"
        );
    }

    #[test]
    fn moves_lines() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("a.sql");
        fs::write(&file, "a\nb\nc").unwrap();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        open_now(&mut a, file);
        let _task = a.update(Message::Command(Command::MoveLineUp));
        assert_eq!(text(&a), "a\nb\nc", "already first");
        let _task = a.update(Message::Command(Command::MoveLineDown));
        assert_eq!(text(&a), "b\na\nc", "down");
        assert_eq!(doc(&mut a).editor.cursor().position, at(1, 0), "follows");
        let _task = a.update(Message::Command(Command::MoveLineDown));
        let _task = a.update(Message::Command(Command::MoveLineDown));
        assert_eq!(text(&a), "b\nc\na", "already last");
        doc(&mut a).place(Cursor {
            position: at(2, 1),
            selection: Some(at(1, 0)),
        });
        let _task = a.update(Message::Command(Command::MoveLineUp));
        assert_eq!(text(&a), "c\na\nb", "a selection moves whole");
        assert_eq!(
            doc(&mut a).editor.cursor().selection,
            Some(at(0, 0)),
            "still selected"
        );
        let _task = a.update(Message::Command(Command::CommentLine));
        assert_eq!(text(&a), "-- c\n-- a\nb", "SQL comments");
    }

    #[test]
    fn plain_text_has_no_comments() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("notes.txt");
        fs::write(&file, "a\n").unwrap();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        open_now(&mut a, file);
        let _task = a.update(Message::Command(Command::CommentLine));
        assert_eq!(text(&a), "a\n", "unchanged");
        let _task = a.update(Message::Command(Command::DuplicateLine));
        assert_eq!(text(&a), "a\na\n", "duplicated");
        assert_eq!(doc(&mut a).selection_summary(), None, "no selection");
        doc(&mut a).place(Cursor {
            position: at(0, 1),
            selection: Some(at(0, 0)),
        });
        assert_eq!(
            doc(&mut a).selection_summary().as_deref(),
            Some("1 char"),
            "singular"
        );
        doc(&mut a).place(Cursor {
            position: at(1, 0),
            selection: Some(at(0, 1)),
        });
        assert_eq!(
            doc(&mut a).selection_summary().as_deref(),
            Some("1 char, 1 line break"),
            "a line break alone"
        );
    }
}
