// SPDX-License-Identifier: Apache-2.0
//! Quick Documentation in Python and R files (Ctrl+Q): the IDE sends the
//! file's text and the caret to the language's console (DWP `inspect`),
//! whose agent answers with what the name there is: a function's signature
//! and help page, or a value's type, size and columns.

use dataworks_editor::Action;
use dataworks_protocol::{Capability, Documentation, Message as Dwp, RequestId};
use iced::Task;

use super::{App, Lang, Message, SessionStatus, TabId};

/// The Quick Documentation card of a document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Card {
    /// What the agent found.
    pub doc: Option<Documentation>,
    /// Shown when there is no documentation: why.
    pub hint: Option<String>,
    /// Where the name starts: line, and characters into the line.
    pub line: usize,
    pub column: usize,
}

/// A documentation request in flight.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Inspecting {
    id: RequestId,
    tab: TabId,
    /// The caret when asked: a reply for another caret is out of date.
    caret: usize,
}

/// Whether editor `action` leaves the card open: only work the editor does
/// on its own, and scrolling, which moves the card with its line.
const fn keeps_card(action: &Action) -> bool {
    matches!(
        action,
        Action::Parse | Action::Scroll(_) | Action::ScrollColumns(_)
    )
}

impl App {
    /// Ctrl+Q: asks the console of document `id`'s language what the name
    /// at the caret is; without one, says how to start it.
    pub(super) fn quick_doc(&mut self, id: TabId) -> Task<Message> {
        // Asking again replaces the card shown.
        self.close_quick_doc(id);
        let Some(doc) = self.document(id) else {
            return Task::none();
        };
        let Some(lang) = Lang::of(doc.language) else {
            return Task::none();
        };
        let code = doc.editor.text();
        let caret = doc.editor.caret_byte();
        let ready = self
            .consoles
            .get(lang)
            .is_some_and(|s| s.status == SessionStatus::Ready && s.can(Capability::Inspect));
        let (true, Ok(cursor), Some(s)) = (
            ready,
            u32::try_from(caret),
            self.consoles.slot(lang).as_mut(),
        ) else {
            let hint = format!(
                "Documentation comes from the {} Console: run a cell to start it",
                lang.name()
            );
            self.show_card(id, caret, None, Some(hint));
            return self.maybe_capture();
        };
        let rid = s.id();
        s.inspecting = Some(Inspecting {
            id: rid,
            tab: id,
            caret,
        });
        s.send(Dwp::Inspect {
            id: rid,
            code,
            cursor,
        });
        Task::none()
    }

    /// Escape: hides document `id`'s card.
    pub(super) fn hide_quick_doc(&mut self, id: TabId) -> Task<Message> {
        self.close_quick_doc(id);
        Task::none()
    }

    /// Hides document `id`'s card, and forgets a request for it.
    pub(super) fn close_quick_doc(&mut self, id: TabId) {
        if let Some(doc) = self.document_mut(id) {
            doc.quick_doc = None;
        }
        for s in self.consoles.iter_mut() {
            if s.inspecting.is_some_and(|a| a.tab == id) {
                s.inspecting = None;
            }
        }
    }

    /// Typing, moving the caret or clicking in document `id` hides its card.
    pub(super) fn quick_doc_after(&mut self, id: TabId, action: &Action) {
        let open = self.document(id).is_some_and(|d| d.quick_doc.is_some())
            || self
                .consoles
                .iter()
                .any(|s| s.inspecting.is_some_and(|a| a.tab == id));
        if open && !keeps_card(action) {
            self.close_quick_doc(id);
        }
    }

    /// Shows what the agent of `lang` found, if it answers the latest
    /// request and the caret has not moved since. Returns whether it did.
    pub(super) fn inspection_received(
        &mut self,
        lang: Lang,
        id: RequestId,
        doc: Option<Documentation>,
    ) -> bool {
        let Some(s) = self.consoles.slot(lang).as_mut() else {
            return false;
        };
        let Some(asked) = s.inspecting.filter(|a| a.id == id) else {
            return false;
        };
        s.inspecting = None;
        let Some(current) = self.document(asked.tab) else {
            return false;
        };
        if current.editor.caret_byte() != asked.caret {
            return false;
        }
        let text = current.editor.text();
        if let Some(doc) = doc {
            let start = doc.range.start as usize;
            let at = if start <= asked.caret && text.is_char_boundary(start) {
                start
            } else {
                asked.caret
            };
            self.show_card(asked.tab, at, Some(doc), None);
        } else {
            let hint = Some("No documentation found".to_owned());
            self.show_card(asked.tab, asked.caret, None, hint);
        }
        true
    }

    fn show_card(
        &mut self,
        id: TabId,
        at: usize,
        doc: Option<Documentation>,
        hint: Option<String>,
    ) {
        let Some(d) = self.document_mut(id) else {
            return;
        };
        let (line, column) = super::complete::place(&d.editor.text(), at);
        d.quick_doc = Some(Card {
            doc,
            hint,
            line,
            column,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::console::tests::{Agent, project_with_python};

    fn card(a: &App, id: TabId) -> Option<Card> {
        a.document(id).and_then(|d| d.quick_doc.clone())
    }

    fn answered(a: &App) -> bool {
        a.consoles
            .python
            .as_ref()
            .is_some_and(|s| s.inspecting.is_none())
    }

    #[test]
    fn documents_names_from_the_running_console() {
        let Some((d, mut a)) = project_with_python() else {
            return;
        };
        let file = d.path().join("a.py");
        let code = "def area(w, h=2):\n    '''Area of a rectangle.'''\n    return w * h\n";
        std::fs::write(&file, format!("{code}area(3)")).unwrap();
        let id = crate::app::tests::open_now(&mut a, file.clone());
        let caret = |a: &mut App, at: usize| {
            if let Some(doc) = a.document_mut(id) {
                doc.editor.select(at..at);
            }
        };
        caret(&mut a, code.len() + 2);

        // Without a console, Ctrl+Q says where documentation comes from.
        let _task = a.update(Message::QuickDoc(id));
        let hint = card(&a, id).expect("a hint");
        assert!(hint.hint.unwrap().contains("Python Console"), "names it");
        let _task = a.update(Message::CloseQuickDoc(id));
        assert!(card(&a, id).is_none(), "Escape hides it");

        let run = format!("{code}n = 1");
        let _task = a.run_code(Lang::Python, run, Some(&file), 0, "a.py".into());
        let mut agent = Agent::spawn(&a);
        agent.until(&mut a, |a| {
            a.consoles.python.as_ref().is_some_and(|s| {
                s.can(Capability::Inspect) && !s.is_busy() && !s.variables.is_empty()
            })
        });

        let _task = a.update(Message::QuickDoc(id));
        agent.until(&mut a, answered);
        let shown = card(&a, id).expect("a card");
        let doc = shown.doc.expect("documentation");
        assert_eq!(doc.definition, "area(w, h=2)");
        assert_eq!(doc.summary, "Area of a rectangle.");
        assert_eq!((shown.line, shown.column), (3, 0), "at the name's start");

        // Scrolling keeps it; moving the caret hides it.
        let _task = a.update(Message::Edit(id, Action::Scroll(1)));
        assert!(card(&a, id).is_some(), "kept on scroll");
        let _task = a.update(Message::Edit(
            id,
            Action::Move(dataworks_editor::Motion::Left, false),
        ));
        assert!(card(&a, id).is_none(), "hidden by the caret moving");

        // A name the session does not know.
        caret(&mut a, 0);
        let _task = a.update(Message::QuickDoc(id));
        agent.until(&mut a, answered);
        assert_eq!(
            card(&a, id).and_then(|c| c.hint).as_deref(),
            Some("No documentation found"),
            "`def` is no name"
        );

        // A reply for a caret that has moved since is dropped.
        caret(&mut a, code.len() + 1);
        let _task = a.update(Message::QuickDoc(id));
        caret(&mut a, code.len() + 3);
        agent.until(&mut a, answered);
        assert!(card(&a, id).is_none(), "out of date");
    }
}
