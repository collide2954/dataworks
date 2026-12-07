// SPDX-License-Identifier: Apache-2.0
//! Completion in Python and R files from the language's console: the IDE
//! sends the file's text and the caret to the agent (DWP `complete`) and
//! shows the candidates it answers, which know the session's values, such
//! as the columns of a data frame after `trips$`.

use std::ops::Range;

use dataworks_editor::Action;
use dataworks_protocol::{
    Capability, CompletionItem, CompletionKind, Message as Dwp, RequestId, TextRange,
};
use iced::Task;

use super::{App, Completing, Lang, Message, SessionStatus, TabContent, TabId};

/// The completion popup of a document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Popup {
    /// The candidates, best first; empty when only `hint` shows.
    pub items: Vec<CompletionItem>,
    pub selected: usize,
    /// Shown in place of candidates: why there are none.
    pub hint: Option<String>,
    /// The bytes of the word being replaced; it ends at the caret.
    start: usize,
    /// Where the word starts: line, and characters into the line.
    pub line: usize,
    pub column: usize,
}

impl Popup {
    /// A popup of `items` for the word at `line`, `column`, for view tests.
    #[cfg(test)]
    pub(crate) fn of(items: Vec<CompletionItem>, line: usize, column: usize) -> Self {
        Self {
            items,
            selected: 0,
            hint: None,
            start: 0,
            line,
            column,
        }
    }
}

/// A completion request in flight.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Asked {
    id: RequestId,
    tab: TabId,
    /// The caret when asked: a reply for another caret is out of date.
    caret: usize,
    /// Asked for with Ctrl+Space, so an empty answer says so.
    explicit: bool,
}

/// What typing `action` does to completion in a file of `lang`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum After {
    /// Ask again for the word as it now reads.
    Refine,
    /// Ask for the first time: a `$`, `@` or `.` was typed.
    Open,
    /// Hide the popup.
    Close,
    /// Leave it as it is.
    Keep,
}

fn after(action: &Action, lang: Lang, open: bool) -> After {
    match action {
        Action::Parse => After::Keep,
        Action::Insert(s) => {
            let mut chars = s.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) if c.is_alphanumeric() || c == '_' => {
                    if open {
                        After::Refine
                    } else {
                        After::Close
                    }
                }
                (Some('.'), None) if lang == Lang::R && open => After::Refine,
                (Some('$' | '@'), None) if lang == Lang::R => After::Open,
                (Some('.'), None) if lang == Lang::Python => After::Open,
                _ => After::Close,
            }
        }
        Action::Backspace if open => After::Refine,
        _ => After::Close,
    }
}

/// The icon-free, one-letter-free label of a kind: shown faint after the
/// candidate when the agent gave no type.
pub(crate) const fn kind_name(kind: CompletionKind) -> &'static str {
    match kind {
        CompletionKind::Variable => "variable",
        CompletionKind::Function => "function",
        CompletionKind::Method => "method",
        CompletionKind::Module => "module",
        CompletionKind::Class => "class",
        CompletionKind::Column => "column",
        CompletionKind::Keyword => "keyword",
        CompletionKind::Parameter => "argument",
        CompletionKind::Other => "",
    }
}

impl App {
    /// Applies an editor action to document tab `id` and updates its
    /// completion: typing a name refines it, `$` or `.` opens it, anything
    /// else hides it.
    pub(super) fn edit_document(&mut self, id: TabId, action: Action) -> Task<Message> {
        self.quick_doc_after(id, &action);
        let Some((lang, shown)) = self
            .document(id)
            .and_then(|doc| Lang::of(doc.language).map(|lang| (lang, doc.completion.is_some())))
        else {
            return self.edit(id, action);
        };
        // A reply on its way counts as open: typing on refines it.
        let open = shown
            || self
                .consoles
                .iter()
                .any(|s| s.asked.is_some_and(|a| a.tab == id));
        let quote = matches!(&action, Action::Insert(s) if s == "\"" || s == "'");
        let mut next = after(&action, lang, open);
        let task = self.edit(id, action);
        // A quote after `[` starts a key: `frame["` lists the columns.
        if quote && self.document(id).is_some_and(opens_key) {
            next = After::Open;
        }
        match next {
            After::Keep => {}
            After::Close => self.close_completion(id),
            After::Open => self.ask_completions(id, false),
            After::Refine => {
                self.narrow_completion(id);
                self.ask_completions(id, false);
            }
        }
        task
    }

    /// Acts on document `id`'s completion popup.
    pub(super) fn complete_document(&mut self, id: TabId, action: Completing) -> Task<Message> {
        if action == Completing::Open {
            self.ask_completions(id, true);
            return Task::none();
        }
        let Some(popup) = self.document_mut(id).and_then(|d| d.completion.as_mut()) else {
            return Task::none();
        };
        let n = popup.items.len().max(1);
        match action {
            Completing::Open => {}
            Completing::Up => popup.selected = (popup.selected + n - 1) % n,
            Completing::Down => popup.selected = (popup.selected + 1) % n,
            Completing::Accept => {
                let i = popup.selected;
                self.accept_completion(id, i);
            }
            Completing::Pick(i) => self.accept_completion(id, i),
            Completing::Close => self.close_completion(id),
        }
        Task::none()
    }

    fn close_completion(&mut self, id: TabId) {
        if let Some(doc) = self.document_mut(id) {
            doc.completion = None;
        }
        for s in self.consoles.iter_mut() {
            if s.asked.is_some_and(|a| a.tab == id) {
                s.asked = None;
            }
        }
    }

    /// Keeps only the candidates that still match the word typed, while
    /// the agent is asked again.
    fn narrow_completion(&mut self, id: TabId) {
        let Some(doc) = self.document_mut(id) else {
            return;
        };
        let caret = doc.editor.caret_byte();
        let text = doc.editor.text();
        let Some(popup) = doc.completion.as_mut() else {
            return;
        };
        let Some(typed) = text.get(popup.start..caret) else {
            doc.completion = None;
            return;
        };
        let typed = typed.to_lowercase();
        popup
            .items
            .retain(|i| i.label.to_lowercase().starts_with(&typed));
        popup.selected = 0;
        if popup.items.is_empty() {
            doc.completion = None;
        }
    }

    /// Sends document `id`'s text and caret to its language's console;
    /// without one, an explicit request says how to start it.
    fn ask_completions(&mut self, id: TabId, explicit: bool) {
        let Some(doc) = self.document(id) else {
            return;
        };
        let Some(lang) = Lang::of(doc.language) else {
            return;
        };
        if doc.editor.selections().len() != 1 {
            return;
        }
        let code = doc.editor.text();
        let caret = doc.editor.caret_byte();
        let ready = self
            .consoles
            .get(lang)
            .filter(|s| s.status == SessionStatus::Ready && s.can(Capability::Complete));
        if ready.is_none() {
            if explicit {
                let hint = format!(
                    "Completion comes from the {} Console: run a cell to start it",
                    lang.name()
                );
                self.show_hint(id, caret, hint);
            }
            return;
        }
        let (Ok(cursor), Some(s)) = (u32::try_from(caret), self.consoles.slot(lang).as_mut())
        else {
            return;
        };
        let rid = s.id();
        s.asked = Some(Asked {
            id: rid,
            tab: id,
            caret,
            explicit,
        });
        s.send(Dwp::Complete {
            id: rid,
            code,
            cursor,
        });
    }

    fn show_hint(&mut self, id: TabId, caret: usize, hint: String) {
        let Some(doc) = self.document_mut(id) else {
            return;
        };
        let (line, column) = place(&doc.editor.text(), caret);
        doc.completion = Some(Popup {
            items: Vec::new(),
            selected: 0,
            hint: Some(hint),
            start: caret,
            line,
            column,
        });
    }

    /// `--type`: types the text asked for at the end of the active file,
    /// whose run is over.
    pub(super) fn type_pending(&mut self) -> Task<Message> {
        let Some(typing) = self.pending_type.take() else {
            return Task::none();
        };
        let Some(id) = self.active_tab().map(|t| t.id) else {
            return Task::none();
        };
        if let Some(doc) = self.document_mut(id) {
            let end = doc.editor.rope().len_chars();
            doc.editor.select(end..end);
        }
        let mut tasks: Vec<_> = typing
            .text
            .chars()
            .map(|c| self.edit_document(id, Action::Insert(c.to_string())))
            .collect();
        if typing.then_document {
            tasks.push(self.quick_doc(id));
        }
        Task::batch(tasks)
    }

    /// Shows the candidates the agent of `lang` sent, if they answer the
    /// latest request and the caret has not moved since. Returns whether
    /// they answered it.
    pub(super) fn completions_received(
        &mut self,
        lang: Lang,
        id: RequestId,
        replace: TextRange,
        items: Vec<CompletionItem>,
    ) -> bool {
        let Some(s) = self.consoles.slot(lang).as_mut() else {
            return false;
        };
        let Some(asked) = s.asked.filter(|a| a.id == id) else {
            return false;
        };
        s.asked = None;
        let Some(doc) = self.document_mut(asked.tab) else {
            return false;
        };
        let text = doc.editor.text();
        let start = replace.start as usize;
        let current = doc.editor.caret_byte() == asked.caret
            && start <= asked.caret
            && text.is_char_boundary(start);
        if !current {
            return false;
        }
        if items.is_empty() {
            if asked.explicit {
                let (line, column) = place(&text, start);
                doc.completion = Some(Popup {
                    items,
                    selected: 0,
                    hint: Some("No suggestions".to_owned()),
                    start,
                    line,
                    column,
                });
            } else {
                doc.completion = None;
            }
            return true;
        }
        let (line, column) = place(&text, start);
        doc.completion = Some(Popup {
            items,
            selected: 0,
            hint: None,
            start,
            line,
            column,
        });
        true
    }

    /// Replaces the word being typed with candidate `index`.
    fn accept_completion(&mut self, id: TabId, index: usize) {
        let Some(doc) = self.document_mut(id) else {
            return;
        };
        let Some(popup) = doc.completion.take() else {
            return;
        };
        let Some(item) = popup.items.get(index) else {
            return;
        };
        let caret = doc.editor.caret_byte();
        let bytes: Range<usize> = popup.start..caret;
        if bytes.start > bytes.end || !doc.editor.text().is_char_boundary(bytes.start) {
            return;
        }
        let rope = doc.editor.rope();
        let chars = rope.byte_to_char(bytes.start)..rope.byte_to_char(bytes.end);
        let insert = item
            .insert_text
            .as_deref()
            .unwrap_or(&item.label)
            .to_owned();
        doc.editor.replace(chars, &insert);
        doc.dirty = true;
        self.refresh_matches();
    }

    /// The document open in tab `id`.
    pub(crate) fn document(&self, id: TabId) -> Option<&super::Document> {
        self.tabs
            .iter()
            .find(|t| t.id == id)
            .and_then(|t| match &t.content {
                TabContent::Document(doc) => Some(&**doc),
                _ => None,
            })
    }

    pub(super) fn document_mut(&mut self, id: TabId) -> Option<&mut super::Document> {
        self.tabs
            .iter_mut()
            .find(|t| t.id == id)
            .and_then(|t| match &mut t.content {
                TabContent::Document(doc) => Some(&mut **doc),
                _ => None,
            })
    }
}

/// Whether the caret of `doc` follows `["` or `['`, the start of a key.
fn opens_key(doc: &super::Document) -> bool {
    let caret = doc.editor.caret_byte();
    let text = doc.editor.text();
    text.get(..caret)
        .is_some_and(|before| before.ends_with("[\"") || before.ends_with("['"))
}

/// The line of byte `at` in `text`, and its column in characters.
pub(super) fn place(text: &str, at: usize) -> (usize, usize) {
    let before = text.get(..at).unwrap_or(text);
    let line_start = before.rfind('\n').map_or(0, |i| i + 1);
    (
        before.matches('\n').count(),
        before[line_start..].chars().count(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::console::tests::{Agent, project_with_python};

    fn type_text(a: &mut App, id: TabId, text: &str) {
        for c in text.chars() {
            let _task = a.update(Message::Edit(id, Action::Insert(c.to_string())));
        }
    }

    fn typing(text: &str) -> crate::args::Typing {
        crate::args::Typing {
            text: text.into(),
            then_document: false,
        }
    }

    fn popup(a: &App, id: TabId) -> Option<Popup> {
        a.document(id).and_then(|d| d.completion.clone())
    }

    fn answered(a: &App) -> bool {
        a.consoles
            .python
            .as_ref()
            .is_some_and(|s| s.asked.is_none())
    }

    #[test]
    fn completes_from_the_running_console() {
        let Some((d, mut a)) = project_with_python() else {
            return;
        };
        let file = d.path().join("a.py");
        std::fs::write(&file, "").unwrap();
        let id = crate::app::tests::open_now(&mut a, file.clone());

        // Without a console, Ctrl+Space says where completion comes from.
        let _task = a.update(Message::CompleteDocument(id, Completing::Open));
        let hint = popup(&a, id).expect("a hint");
        assert!(hint.items.is_empty(), "no candidates");
        assert!(hint.hint.unwrap().contains("Python Console"), "names it");
        let _task = a.update(Message::CompleteDocument(id, Completing::Close));
        assert!(popup(&a, id).is_none(), "Escape hides it");

        // As `--type` does: typed once the run is over.
        a.pending_type = Some(typing("os.p"));
        let _task = a.run_code(
            Lang::Python,
            "import os\ntrips = {'fare': 1}".into(),
            Some(&file),
            0,
            "a.py".into(),
        );
        let mut agent = Agent::spawn(&a);
        agent.until(&mut a, |a| {
            a.consoles
                .python
                .as_ref()
                .is_some_and(|s| !s.is_busy() && !s.variables.is_empty())
        });
        let s = a.consoles.python.as_ref().unwrap();
        assert!(s.can(Capability::Complete), "declared");

        // A dot asks; each letter after it narrows the list and asks again.
        agent.until(&mut a, answered);
        assert_eq!(a.document(id).unwrap().editor.text(), "os.p", "typed");
        let wide = popup(&a, id).expect("candidates").items.len();
        type_text(&mut a, id, "a");
        let narrowed = popup(&a, id).expect("narrowed at once").items.len();
        assert!(narrowed <= wide, "{narrowed} of {wide}");
        agent.until(&mut a, answered);
        let p = popup(&a, id).expect("candidates");
        assert!(p.hint.is_none(), "{p:?}");
        assert!(
            p.items
                .iter()
                .all(|i| i.label.to_lowercase().starts_with("pa")),
            "{p:?}"
        );
        assert_eq!((p.line, p.column), (0, 3), "under the word after the dot");
        let path = p.items.iter().position(|i| i.label == "path").unwrap();
        assert_eq!(p.items[path].kind, CompletionKind::Module, "os.path");
        let _task = a.update(Message::CompleteDocument(id, Completing::Down));
        assert_eq!(popup(&a, id).unwrap().selected, 1 % p.items.len());
        let _task = a.update(Message::CompleteDocument(id, Completing::Pick(path)));
        assert_eq!(
            a.document(id).unwrap().editor.text(),
            "os.path",
            "the word replaced"
        );
        assert!(popup(&a, id).is_none(), "accepting hides it");

        // A name of the session, asked for explicitly.
        type_text(&mut a, id, "\ntri");
        let _task = a.update(Message::CompleteDocument(id, Completing::Open));
        agent.until(&mut a, answered);
        let p = popup(&a, id).expect("candidates");
        assert_eq!(p.items[0].label, "trips", "{p:?}");
        let _task = a.update(Message::CompleteDocument(id, Completing::Accept));
        assert_eq!(a.document(id).unwrap().editor.text(), "os.path\ntrips");

        // A quote after `[` lists the keys.
        type_text(&mut a, id, "[\"");
        agent.until(&mut a, answered);
        let p = popup(&a, id).expect("keys");
        assert_eq!(p.items[0].label, "fare", "{p:?}");
        let _task = a.update(Message::CompleteDocument(id, Completing::Close));
        let end = a.document(id).unwrap().editor.rope().len_chars();
        if let Some(doc) = a.document_mut(id) {
            doc.editor.select(end..end);
        }

        // Nothing to offer: said when asked, silent when typing.
        type_text(&mut a, id, " zzq");
        let _task = a.update(Message::CompleteDocument(id, Completing::Open));
        agent.until(&mut a, answered);
        let p = popup(&a, id).expect("a hint");
        assert_eq!(p.hint.as_deref(), Some("No suggestions"));
        type_text(&mut a, id, " ");
        assert!(popup(&a, id).is_none(), "a space hides it");
    }

    #[test]
    fn typing_decides_what_completion_does() {
        let ins = |s: &str| Action::Insert(s.to_owned());
        assert_eq!(after(&ins("$"), Lang::R, false), After::Open);
        assert_eq!(after(&ins("@"), Lang::R, true), After::Open);
        assert_eq!(after(&ins("."), Lang::Python, false), After::Open);
        assert_eq!(after(&ins("."), Lang::R, true), After::Refine, "R names");
        assert_eq!(after(&ins("."), Lang::R, false), After::Close);
        assert_eq!(after(&ins("$"), Lang::Python, true), After::Close);
        assert_eq!(after(&ins("a"), Lang::R, true), After::Refine);
        assert_eq!(after(&ins("a"), Lang::R, false), After::Close);
        assert_eq!(after(&ins("ab"), Lang::R, true), After::Close, "a paste");
        assert_eq!(after(&ins(" "), Lang::R, true), After::Close);
        assert_eq!(after(&Action::Backspace, Lang::R, true), After::Refine);
        assert_eq!(after(&Action::Backspace, Lang::R, false), After::Close);
        assert_eq!(after(&Action::Parse, Lang::R, true), After::Keep);
    }

    #[test]
    fn places_words_by_line_and_character() {
        assert_eq!(place("ab\nü€x", 8), (1, 2));
        assert_eq!(place("abc", 1), (0, 1));
        assert_eq!(place("abc", 99), (0, 3), "past the end");
    }

    #[test]
    fn names_every_kind() {
        assert_eq!(kind_name(CompletionKind::Column), "column");
        assert_eq!(kind_name(CompletionKind::Parameter), "argument");
        assert_eq!(kind_name(CompletionKind::Other), "");
    }
}
