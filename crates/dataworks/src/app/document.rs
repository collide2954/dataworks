// SPDX-License-Identifier: Apache-2.0
//! Text files open as editable documents. They are saved the JetBrains
//! way, with no Save prompt: changes are written in the background every
//! few seconds, when the tab closes, and on any command (Save All,
//! Ctrl+S / ⌘S, among them). A file changed on disk reloads unless it has
//! edits not yet written, which are kept.

use std::path::{Path, PathBuf};

use iced::Task;
use iced::widget::text_editor::{self, Action};

use super::{App, Level, Message, TabContent, TabId};

/// How a document is highlighted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Language {
    Python,
    Sql,
    Plain,
}

impl Language {
    /// The language of the file at `path`, by extension.
    pub(crate) fn of(path: &Path) -> Self {
        let ext = path
            .extension()
            .map_or_default(|e| e.to_string_lossy().to_lowercase());
        match ext.as_str() {
            "py" | "pyi" | "pyw" => Self::Python,
            "sql" => Self::Sql,
            _ => Self::Plain,
        }
    }
}

/// An open text file.
#[derive(Debug, Clone)]
pub(crate) struct Document {
    pub editor: text_editor::Content,
    pub language: Language,
    /// The text as last read from or written to the file.
    pub saved: String,
    /// Whether the text may differ from `saved`.
    pub dirty: bool,
    /// Whether the file uses Windows line endings, kept when saving.
    crlf: bool,
    pub(super) history: super::history::History,
}

/// The widget id of the editor showing tab `id`, for focusing it.
pub(crate) fn editor_id(id: TabId) -> iced::widget::Id {
    iced::widget::Id::from(format!("document-{id}"))
}

impl Document {
    /// The cursor's line and column, 1-based, the column in characters.
    pub(crate) fn position(&self) -> (usize, usize) {
        let at = self.editor.cursor().position;
        let column = self.editor.line(at.line).map_or(0, |l| {
            l.text
                .get(..at.column)
                .map_or(at.column, |s| s.chars().count())
        });
        (at.line + 1, column + 1)
    }

    /// What the status bar says after the cursor position: the selection's
    /// size, JetBrains style ("12 chars, 1 line break"), if any.
    pub(crate) fn selection_summary(&self) -> Option<String> {
        let text = self.editor.selection().filter(|s| !s.is_empty())?;
        let chars = text.chars().count();
        let breaks = text.matches('\n').count();
        let plural =
            |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
        let mut out = plural(chars, "char", "chars");
        if breaks > 0 {
            out = format!("{out}, {}", plural(breaks, "line break", "line breaks"));
        }
        Some(out)
    }

    /// The index of 1-based `line`, clamped to the text.
    fn line_index(&self, line: usize) -> usize {
        line.saturating_sub(1)
            .min(self.editor.line_count().saturating_sub(1))
    }

    /// Moves the cursor to `line` and, if given, `column` (both 1-based,
    /// counted in characters, clamped to the text).
    pub(crate) fn go_to(&mut self, line: usize, column: Option<usize>) {
        let index = self.line_index(line);
        let text = self
            .editor
            .line(index)
            .map_or_default(|l| l.text.into_owned());
        let column = column.map_or(0, |c| {
            text.char_indices()
                .nth(c.saturating_sub(1))
                .map_or(text.len(), |(i, _)| i)
        });
        self.place(text_editor::Cursor {
            position: text_editor::Position {
                line: index,
                column,
            },
            selection: None,
        });
    }

    /// Moves the cursor. Unlike `Content::move_to`, a cursor without a
    /// selection clears the one there was.
    pub(crate) fn place(&mut self, cursor: text_editor::Cursor) {
        self.history.typing = false;
        if cursor.selection.is_none() {
            self.editor
                .perform(Action::Move(text_editor::Motion::DocumentStart));
        }
        self.editor.move_to(cursor);
    }

    /// Selects bytes `start..end` of line `line` (0-based), the cursor at
    /// the end.
    pub(crate) fn select(&mut self, line: usize, start: usize, end: usize) {
        let at = |column| text_editor::Position { line, column };
        self.place(text_editor::Cursor {
            position: at(end),
            selection: Some(at(start)),
        });
    }

    /// Selects line `line` (1-based, clamped to the text), moving the
    /// cursor to its start.
    pub(crate) fn select_line(&mut self, line: usize) {
        let index = self.line_index(line);
        let end = self.editor.line(index).map_or(0, |l| l.text.len());
        let at = |column| text_editor::Position {
            line: index,
            column,
        };
        self.place(text_editor::Cursor {
            position: at(0),
            selection: Some(at(end)),
        });
    }

    /// A document holding the text read from `path`.
    pub(crate) fn new(path: &Path, text: &str) -> Self {
        Self {
            editor: text_editor::Content::with_text(text),
            language: Language::of(path),
            saved: text.to_owned(),
            dirty: false,
            crlf: text.contains("\r\n"),
            history: super::history::History::default(),
        }
    }

    /// The text to write, with the file's own line endings.
    pub(crate) fn text(&self) -> String {
        let text = self.editor.text();
        if self.crlf {
            text.replace("\r\n", "\n").replace('\n', "\r\n")
        } else {
            text
        }
    }

    /// The line ending the file uses, for the status bar.
    pub(crate) const fn line_ending(&self) -> &'static str {
        if self.crlf { "CRLF" } else { "LF" }
    }

    /// Whether there are edits not yet written.
    pub(crate) fn has_edits(&self) -> bool {
        self.dirty && self.text() != self.saved
    }

    /// Applies an editor action, noting edits.
    pub(crate) fn perform(&mut self, action: Action) {
        if action.is_edit() {
            let typing =
                matches!(&action, Action::Edit(text_editor::Edit::Insert(c)) if !c.is_whitespace());
            self.record(typing);
            self.dirty = true;
        } else if !matches!(action, Action::Scroll { .. }) {
            self.history.typing = false;
        }
        self.editor.perform(action);
    }
}

impl App {
    /// Applies an editor action to document tab `id`.
    pub(super) fn edit(&mut self, id: TabId, action: Action) -> Task<Message> {
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id)
            && let TabContent::Document(doc) = &mut tab.content
        {
            let edits = action.is_edit();
            doc.perform(action);
            if edits {
                self.refresh_matches();
            }
        }
        Task::none()
    }

    /// Text read from disk for tab `id`, which already holds a document:
    /// reloads it, unless it is what was last written or edits are pending.
    /// Returns whether the tab's content was handled.
    pub(super) fn reload_document(&mut self, id: TabId, text: &str) -> bool {
        let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) else {
            return false;
        };
        let TabContent::Document(doc) = &mut tab.content else {
            return false;
        };
        if text == doc.saved {
            return true;
        }
        if doc.has_edits() {
            let line = format!("{} changed on disk; keeping your edits", tab.title);
            self.log(Level::Warning, line);
            return true;
        }
        **doc = Document::new(&tab.path, text);
        let line = format!("Reloaded {}", tab.title);
        self.log(Level::Info, line);
        true
    }

    /// Documents with edits not yet written, marked written.
    pub(super) fn unsaved_documents(&mut self) -> Vec<(PathBuf, String)> {
        let mut out = std::mem::take(&mut self.closed_documents);
        for tab in &mut self.tabs {
            if let TabContent::Document(doc) = &mut tab.content
                && std::mem::take(&mut doc.dirty)
            {
                let text = doc.text();
                if text != doc.saved {
                    doc.saved.clone_from(&text);
                    out.push((tab.path.clone(), text));
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use iced::widget::text_editor::Edit;

    use super::*;
    use crate::app::tests::app;
    use crate::args::Args;

    fn type_text(a: &mut App, id: TabId, s: &str) {
        for c in s.chars() {
            let _task = a.update(Message::Edit(id, Action::Edit(Edit::Insert(c))));
        }
    }

    fn doc(a: &App, id: TabId) -> &Document {
        match &a.tabs.iter().find(|t| t.id == id).unwrap().content {
            TabContent::Document(d) => d,
            other => panic!("not a document: {other:?}"),
        }
    }

    #[test]
    fn knows_languages() {
        assert_eq!(Language::of(Path::new("a/B.PY")), Language::Python, "py");
        assert_eq!(Language::of(Path::new("q.sql")), Language::Sql, "sql");
        assert_eq!(Language::of(Path::new("README")), Language::Plain, "none");
    }

    #[test]
    fn keeps_line_endings() {
        let mut d = Document::new(Path::new("x.txt"), "a\r\nb\r\n");
        assert_eq!(d.text(), "a\r\nb\r\n", "round trip");
        assert_eq!(d.line_ending(), "CRLF", "windows");
        assert_eq!(
            Document::new(Path::new("y"), "a\n").line_ending(),
            "LF",
            "unix"
        );
        assert!(!d.has_edits(), "clean");
        d.perform(Action::Move(text_editor::Motion::DocumentEnd));
        assert!(!d.dirty, "moving is not editing");
        d.perform(Action::Edit(Edit::Insert('c')));
        assert_eq!(d.text(), "a\r\nb\r\nc", "edited");
        assert!(d.has_edits(), "edits");
    }

    #[test]
    fn edits_save_and_reload() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("fare.py");
        fs::write(&file, "x = 1\n").unwrap();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        let _task = a.update(Message::Open(file.clone()));
        let id = a.active.unwrap();
        let _task = a.update(Message::Opened(id, super::super::load(&file)));
        assert_eq!(doc(&a, id).language, Language::Python, "python");
        assert_eq!(doc(&a, id).editor.text(), "x = 1\n", "read");

        type_text(&mut a, id, "y");
        assert!(doc(&a, id).has_edits(), "edited");
        let _task = a.edit(999, Action::Edit(Edit::Insert('z')));
        assert_eq!(a.unsaved_documents().len(), 1, "one file to write");
        assert!(a.unsaved_documents().is_empty(), "then none");
        assert_eq!(doc(&a, id).saved, "yx = 1\n", "marked written");

        assert!(a.reload_document(id, "yx = 1\n"), "our own write");
        assert!(a.reload_document(id, "z = 2\n"), "changed elsewhere");
        assert_eq!(doc(&a, id).editor.text(), "z = 2\n", "reloaded");
        type_text(&mut a, id, "#");
        assert!(a.reload_document(id, "w = 3\n"), "handled");
        assert_eq!(doc(&a, id).editor.text(), "#z = 2\n", "edits kept");
        assert!(
            a.log.last().unwrap().text.contains("keeping your edits"),
            "and said so"
        );
        assert!(!a.reload_document(999, ""), "no such tab");

        let written = vec![(file.clone(), crate::explorer::Stamp::of(&file))];
        let _task = a.update(Message::Saved(Ok(written)));
        a.close_tab(id);
        assert!(a.tabs.is_empty(), "closed");
        assert_eq!(
            a.unsaved_documents(),
            [(file, "#z = 2\n".to_owned())],
            "written on close"
        );
    }
}
