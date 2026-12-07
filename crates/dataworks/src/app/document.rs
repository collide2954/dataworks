// SPDX-License-Identifier: Apache-2.0
//! Text files open as editable documents. They are saved the JetBrains
//! way, with no Save prompt: changes are written in the background every
//! few seconds, when the tab closes, and on any command (Save All,
//! Ctrl+S / ⌘S, among them). A file changed on disk reloads unless it has
//! edits not yet written, which are kept.

use std::path::{Path, PathBuf};

pub(crate) use dataworks_editor::Language;
use dataworks_editor::{Action, Editor};
use iced::Task;

use super::{App, Level, Message, TabContent, TabId};

/// The language of the file at `path`, by extension.
pub(crate) fn language_of(path: &Path) -> Language {
    Language::from_extension(&path.extension().map_or_default(|e| e.to_string_lossy()))
}

/// A line and column, 0-based.
#[cfg(test)]
pub(crate) type LineColumn = (usize, usize);

/// An open text file.
#[derive(Debug, Clone)]
pub(crate) struct Document {
    pub editor: Editor,
    pub language: Language,
    /// The text as last read from or written to the file.
    pub saved: String,
    /// Whether the text may differ from `saved`.
    pub dirty: bool,
    /// Whether the file uses Windows line endings, kept when saving.
    crlf: bool,
    /// The lines `# %%` cells start on, for Python files.
    pub cells: Vec<usize>,
    /// The editor revision `cells` was found at.
    cells_at: Option<u64>,
    /// Completions from the language's console, under the caret.
    pub completion: Option<super::complete::Popup>,
    /// The Quick Documentation card, from the console (Ctrl+Q).
    pub quick_doc: Option<super::quick_doc::Card>,
}

/// The widget id of the editor showing tab `id`, for focusing it.
pub(crate) fn editor_id(id: TabId) -> iced::widget::Id {
    iced::widget::Id::from(format!("document-{id}"))
}

/// What the status bar says after the caret position: the selection's
/// size, JetBrains style ("12 chars, 1 line break"), or how many carets
/// there are.
pub(crate) fn selection_summary(editor: &Editor) -> Option<String> {
    let carets = editor.selections().len();
    if carets > 1 {
        return Some(format!("{carets} carets"));
    }
    let range = editor.selections().primary().range();
    if range.is_empty() {
        return None;
    }
    let text = editor.rope().slice(range);
    let chars = text.len_chars();
    let breaks = text.len_lines() - 1;
    let plural =
        |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    let mut out = plural(chars, "char", "chars");
    if breaks > 0 {
        out = format!("{out}, {}", plural(breaks, "line break", "line breaks"));
    }
    Some(out)
}

impl Document {
    /// The caret's line and column, 1-based, the column in characters.
    pub(crate) fn position(&self) -> (usize, usize) {
        let (line, column) = self
            .editor
            .line_column(self.editor.selections().primary().head);
        (line + 1, column + 1)
    }

    /// The index of 1-based `line`, clamped to the text.
    fn line_index(&self, line: usize) -> usize {
        line.saturating_sub(1).min(self.editor.line_count() - 1)
    }

    /// Moves the caret to `line` and, if given, `column` (both 1-based,
    /// counted in characters, clamped to the text).
    pub(crate) fn go_to(&mut self, line: usize, column: Option<usize>) {
        let at = self.editor.position(
            self.line_index(line),
            column.map_or(0, |c| c.saturating_sub(1)),
        );
        self.editor.select(at..at);
    }

    /// The character position of byte `byte` of line `line` (0-based).
    pub(crate) fn char_at(&self, line: usize, byte: usize) -> usize {
        let text = self.editor.line(line);
        let column = text.get(..byte).map_or(0, |s| s.chars().count());
        self.editor.position(line, column)
    }

    /// Selects bytes `start..end` of line `line` (0-based), the caret at
    /// the end.
    pub(crate) fn select(&mut self, line: usize, start: usize, end: usize) {
        let range = self.char_at(line, start)..self.char_at(line, end);
        self.editor.select(range);
    }

    /// The caret's line and column and the selection's other end, if any,
    /// all 0-based, columns in characters.
    #[cfg(test)]
    pub(crate) fn cursor(&self) -> (LineColumn, Option<LineColumn>) {
        let s = self.editor.selections().primary();
        let head = self.editor.line_column(s.head);
        (
            head,
            (!s.is_empty()).then(|| self.editor.line_column(s.anchor)),
        )
    }

    /// Selects line `line` (1-based, clamped to the text), the caret at its
    /// start.
    pub(crate) fn select_line(&mut self, line: usize) {
        let index = self.line_index(line);
        let start = self.editor.position(index, 0);
        let end = self.editor.position(index, usize::MAX);
        self.editor.select(end..start);
    }

    /// A document holding the text read from `path`.
    pub(crate) fn new(path: &Path, text: &str) -> Self {
        let language = language_of(path);
        Self {
            editor: Editor::new(text, language),
            language,
            saved: text.to_owned(),
            dirty: false,
            crlf: text.contains("\r\n"),
            cells: Vec::new(),
            cells_at: None,
            completion: None,
            quick_doc: None,
        }
    }

    /// Finds the cells again if the text changed since they were found.
    pub(crate) fn refresh_cells(&mut self) {
        let revision = self.editor.revision();
        if super::Lang::of(self.language).is_none() || self.cells_at == Some(revision) {
            return;
        }
        self.cells = dataworks_editor::cell_markers(self.editor.rope());
        self.cells_at = Some(revision);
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

    /// Applies an editor action, noting edits. Returns whether the text
    /// changed.
    pub(crate) fn perform(&mut self, action: Action) -> bool {
        let changed = self.editor.apply(action);
        self.dirty |= changed;
        changed
    }
}

impl App {
    /// Applies an editor action to document tab `id`.
    pub(super) fn edit(&mut self, id: TabId, action: Action) -> Task<Message> {
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id)
            && let TabContent::Document(doc) = &mut tab.content
            && doc.perform(action)
        {
            self.refresh_matches();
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
            let line = format!("{} changed on disk. Your edits were kept.", tab.title);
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

    use dataworks_editor::Motion;

    use super::*;
    use crate::app::tests::app;
    use crate::args::Args;

    fn type_text(a: &mut App, id: TabId, s: &str) {
        for c in s.chars() {
            let _task = a.update(Message::Edit(id, Action::Insert(c.to_string())));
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
        assert_eq!(language_of(Path::new("a/B.PY")), Language::Python, "py");
        assert_eq!(language_of(Path::new("q.sql")), Language::Sql, "sql");
        assert_eq!(language_of(Path::new("README")), Language::Plain, "none");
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
        d.perform(Action::Move(Motion::DocumentEnd, false));
        assert!(!d.dirty, "moving is not editing");
        d.perform(Action::Insert("c".into()));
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
        let _task = a.edit(999, Action::Insert("z".into()));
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
            a.log.last().unwrap().text.contains("Your edits were kept"),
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
