// SPDX-License-Identifier: Apache-2.0
//! Go to Line:Column (Ctrl+G, ⌘L on macOS), JetBrains style: a small box
//! takes `line` or `line:column` and moves the active file's cursor there.

use iced::Task;
use iced::widget::Id;

use super::{App, Message, TabContent, document};

/// The input of the Go to Line box.
pub(crate) const GO_TO_INPUT: Id = Id::new("go-to-line");

/// Go to Line events.
#[derive(Debug, Clone)]
pub(crate) enum GoToEvent {
    /// Open the box for the active file.
    Open,
    Input(String),
    /// Go, and close the box.
    Submit,
    Close,
}

/// `line` or `line:column`, both 1-based.
pub(crate) fn parse_position(text: &str) -> Option<(usize, Option<usize>)> {
    let positive = |s: &str| s.trim().parse().ok().filter(|n: &usize| *n > 0);
    match text.split_once(':') {
        Some((line, column)) => Some((positive(line)?, Some(positive(column)?))),
        None => Some((positive(text)?, None)),
    }
}

impl App {
    pub(super) fn go_to_event(&mut self, event: GoToEvent) -> Task<Message> {
        match event {
            GoToEvent::Open => {
                let is_document = self
                    .active_tab()
                    .is_some_and(|t| matches!(t.content, TabContent::Document(_)));
                if !is_document {
                    return Task::none();
                }
                self.go_to = Some(String::new());
                iced::widget::operation::focus(GO_TO_INPUT)
            }
            GoToEvent::Input(text) => {
                if let Some(input) = &mut self.go_to {
                    *input = text;
                }
                Task::none()
            }
            GoToEvent::Submit => {
                let Some((line, column)) = self.go_to.as_deref().and_then(parse_position) else {
                    return Task::none();
                };
                self.go_to = None;
                let Some(tab) = self.active.and_then(|id| self.tab_mut(id)) else {
                    return Task::none();
                };
                let TabContent::Document(doc) = &mut tab.content else {
                    return Task::none();
                };
                doc.go_to(line, column);
                iced::widget::operation::focus(document::editor_id(tab.id))
            }
            GoToEvent::Close => {
                self.go_to = None;
                Task::none()
            }
        }
    }

    /// The active document's cursor line and its line count, for the box's
    /// hint.
    pub(crate) fn cursor_line(&self) -> Option<(usize, usize)> {
        match &self.active_tab()?.content {
            TabContent::Document(doc) => Some((
                doc.editor.cursor().position.line + 1,
                doc.editor.line_count(),
            )),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::app::tests::{app, named, open_now};
    use crate::args::Args;
    use crate::keymap::Command;

    #[test]
    fn parses_positions() {
        assert_eq!(parse_position("12"), Some((12, None)), "line");
        assert_eq!(parse_position(" 3:7 "), Some((3, Some(7))), "line:column");
        for bad in ["", "0", "x", "3:", ":4", "3:0", "-1"] {
            assert_eq!(parse_position(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn moves_the_cursor() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("a.py");
        fs::write(&file, "one\ntwo\nthrée\n").unwrap();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        let _task = a.update(Message::Command(Command::GoToLine));
        assert!(a.go_to.is_none(), "no file open");
        open_now(&mut a, file);
        assert_eq!(a.cursor_line(), Some((1, 4)), "first of four lines");
        let _task = a.update(Message::Command(Command::GoToLine));
        assert_eq!(a.go_to.as_deref(), Some(""), "open");
        let _task = a.update(Message::GoTo(GoToEvent::Input("x".into())));
        let _task = a.update(Message::GoTo(GoToEvent::Submit));
        assert_eq!(a.go_to.as_deref(), Some("x"), "invalid input keeps it open");
        let _task = a.update(Message::GoTo(GoToEvent::Input("3:3".into())));
        let _task = a.update(Message::GoTo(GoToEvent::Submit));
        assert!(a.go_to.is_none(), "closed");
        let TabContent::Document(doc) = &a.active_tab().unwrap().content else {
            unreachable!("a document");
        };
        let c = doc.editor.cursor();
        assert_eq!(
            (c.position.line, c.position.column),
            (2, 2),
            "line 3, column 3"
        );
        assert_eq!(doc.position(), (3, 3), "as the status bar shows it");
        let _task = a.update(Message::GoTo(GoToEvent::Open));
        let _task = a.update(Message::GoTo(GoToEvent::Input("3:5".into())));
        let _task = a.update(Message::GoTo(GoToEvent::Submit));
        let TabContent::Document(doc) = &a.active_tab().unwrap().content else {
            unreachable!("a document");
        };
        assert_eq!(
            doc.editor.cursor().position.column,
            5,
            "a byte offset past é"
        );
        assert_eq!(doc.position(), (3, 5), "counted in characters");
        assert_eq!(c.selection, None, "a caret");
        let _task = a.update(Message::GoTo(GoToEvent::Open));
        let _task = a.update(Message::GoTo(GoToEvent::Close));
        assert!(a.go_to.is_none(), "closed again");
        let _task = a.update(Message::GoTo(GoToEvent::Open));
        let _task = a.update(named(iced::keyboard::key::Named::Escape));
        assert!(a.go_to.is_none(), "Escape closes it");
        let _task = a.update(Message::GoTo(GoToEvent::Input("9".into())));
        assert!(a.go_to.is_none(), "input without the box is ignored");
    }
}
