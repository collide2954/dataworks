// SPDX-License-Identifier: Apache-2.0
//! SQL layout and checks in the editors: Reformat Code (Ctrl+Alt+L, ⌥⌘L on
//! macOS) lays out the active SQL file or console, and what the linter
//! finds in every open SQL editor shows in Problems, a click away from the
//! code it is about. Python and R files are checked by their language's
//! console while it runs (DWP `diagnose`), with the language's own parser.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use dataworks_editor::Editor;
use dataworks_protocol::{Capability, Diagnostic, Message as Dwp, RequestId};
use dataworks_sql::lex;
use iced::Task;

use super::{
    App, Lang, Language, Message, SessionStatus, TabContent, TabId, console_editor_id, document,
};

/// SQL above this size is not checked as it is typed.
pub(super) const MAX_BYTES: usize = 1 << 20;

/// Something the linter found in an open SQL editor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CodeProblem {
    pub tab: TabId,
    /// Characters of the editor's text.
    pub range: Range<usize>,
    /// Where it starts, 1-based.
    pub line: usize,
    pub column: usize,
    pub message: String,
}

/// The findings of the open SQL editors, kept up to date with their text.
#[derive(Debug, Default)]
pub(crate) struct Lints {
    /// The text each tab was checked at: its revision and line count.
    checked: HashMap<TabId, (u64, usize)>,
    pub problems: Vec<CodeProblem>,
    /// Files whose findings Problems shows folded away.
    pub folded: HashSet<TabId>,
}

/// The findings in `editor`'s text, for tab `tab`.
fn check(tab: TabId, editor: &Editor) -> Vec<CodeProblem> {
    let text = editor.text();
    if text.len() > MAX_BYTES {
        return Vec::new();
    }
    lex::lint(&text)
        .into_iter()
        .map(|f| problem(tab, &text, f.range, f.message))
        .collect()
}

/// A finding at bytes `range` of `text`, for tab `tab`.
fn problem(tab: TabId, text: &str, range: Range<usize>, message: String) -> CodeProblem {
    let before = &text[..range.start];
    let start = before.chars().count();
    let line_start = before.rfind('\n').map_or(0, |i| i + 1);
    CodeProblem {
        tab,
        range: start..start + text[range].chars().count(),
        line: before.matches('\n').count() + 1,
        column: before[line_start..].chars().count() + 1,
        message,
    }
}

/// The finding an agent reported, if its range lies on characters of `text`.
fn reported(tab: TabId, text: &str, d: Diagnostic) -> Option<CodeProblem> {
    let start = usize::try_from(d.range.start).ok()?;
    let end = usize::try_from(d.range.end)
        .ok()?
        .max(start)
        .min(text.len());
    let start = start.min(end);
    (text.is_char_boundary(start) && text.is_char_boundary(end))
        .then(|| problem(tab, text, start..end, d.message))
}

impl TabContent {
    /// The code editor this tab shows, if it shows one.
    pub(super) fn code_editor(&self) -> Option<&Editor> {
        match self {
            Self::Document(doc) => Some(&doc.editor),
            Self::Console(console) => Some(&console.editor),
            _ => None,
        }
    }

    /// The Python or R file this tab shows, and its language.
    fn console_file(&self) -> Option<(Lang, &Editor)> {
        match self {
            Self::Document(doc) => Lang::of(doc.language).map(|lang| (lang, &doc.editor)),
            _ => None,
        }
    }

    /// The SQL editor this tab shows, if it shows one.
    pub(super) fn sql_editor(&self) -> Option<&Editor> {
        match self {
            Self::Document(doc) if doc.language == Language::Sql => Some(&doc.editor),
            Self::Console(console) => Some(&console.editor),
            _ => None,
        }
    }
}

impl App {
    /// Whether the console of `lang` is running and checks code.
    fn checks(&self, lang: Lang) -> bool {
        self.consoles
            .get(lang)
            .is_some_and(|s| s.status == SessionStatus::Ready && s.can(Capability::Diagnostics))
    }

    /// Checks the SQL editors whose text changed since they were last
    /// checked, asks the consoles to check Python and R files that changed,
    /// and forgets closed ones (and files whose console has stopped).
    pub(super) fn relint(&mut self) {
        let now: HashMap<TabId, (u64, usize)> = self
            .tabs
            .iter()
            .filter_map(|t| {
                let editor = t.content.sql_editor().or_else(|| {
                    t.content
                        .console_file()
                        .filter(|(lang, _)| self.checks(*lang))
                        .map(|(_, e)| e)
                })?;
                Some((t.id, (editor.revision(), editor.line_count())))
            })
            .collect();
        if now == self.lints.checked {
            return;
        }
        let checked = std::mem::take(&mut self.lints.checked);
        self.lints.problems.retain(|p| {
            now.get(&p.tab)
                .is_some_and(|n| checked.get(&p.tab) == Some(n))
        });
        let mut ask = Vec::new();
        for tab in &self.tabs {
            if checked.get(&tab.id) == now.get(&tab.id) || !now.contains_key(&tab.id) {
                continue;
            }
            if let Some(editor) = tab.content.sql_editor() {
                self.lints.problems.extend(check(tab.id, editor));
            } else if let Some((lang, editor)) = tab.content.console_file() {
                let code = editor.text();
                if code.len() <= MAX_BYTES {
                    ask.push((lang, tab.id, editor.revision(), code));
                }
            }
        }
        for (lang, tab, revision, code) in ask {
            if let Some(s) = self.consoles.slot(lang).as_mut() {
                let id = s.id();
                s.checking.insert(id, (tab, revision));
                s.send(Dwp::Diagnose { id, code });
            }
        }
        self.sort_problems();
        self.lints.checked = now;
    }

    /// Problems in tab order, then top to bottom.
    fn sort_problems(&mut self) {
        let order: HashMap<TabId, usize> = self
            .tabs
            .iter()
            .enumerate()
            .map(|(i, t)| (t.id, i))
            .collect();
        self.lints
            .problems
            .sort_by_key(|p| (order.get(&p.tab).copied(), p.range.start));
    }

    /// Shows what the console of `lang` found in the file it was asked to
    /// check, unless the file changed since.
    pub(super) fn diagnostics_received(
        &mut self,
        lang: Lang,
        id: RequestId,
        items: Vec<Diagnostic>,
    ) {
        let Some((tab, revision)) = self
            .consoles
            .slot(lang)
            .as_mut()
            .and_then(|s| s.checking.remove(&id))
        else {
            return;
        };
        let Some(editor) = self
            .tabs
            .iter()
            .find(|t| t.id == tab)
            .and_then(|t| t.content.console_file())
            .map(|(_, e)| e)
            .filter(|e| e.revision() == revision)
        else {
            return;
        };
        let text = editor.text();
        let found: Vec<CodeProblem> = items
            .into_iter()
            .filter_map(|d| reported(tab, &text, d))
            .collect();
        self.lints.problems.retain(|p| p.tab != tab);
        self.lints.problems.extend(found);
        self.sort_problems();
    }

    /// Lays out the active SQL file or console (Reformat Code).
    pub(super) fn reformat(&mut self) -> Task<Message> {
        let Some(tab) = self.active.and_then(|id| self.tab_mut(id)) else {
            return Task::none();
        };
        let id = tab.id;
        let (changed, focus) = match &mut tab.content {
            TabContent::Document(doc) if doc.language == Language::Sql => {
                let formatted = lex::format(&doc.editor.text());
                let changed = doc.editor.reformat(&formatted);
                doc.dirty |= changed;
                (changed, document::editor_id(id))
            }
            TabContent::Console(console) => {
                let formatted = lex::format(&console.editor.text());
                let changed = console.editor.reformat(&formatted);
                console.dirty |= changed;
                console.completion = None;
                (changed, console_editor_id(id))
            }
            _ => return Task::none(),
        };
        if changed {
            self.refresh_matches();
        }
        iced::widget::operation::focus(focus)
    }

    /// Folds or unfolds a file's findings in Problems.
    pub(super) fn fold_problems(&mut self, tab: TabId) -> Task<Message> {
        if !self.lints.folded.remove(&tab) {
            self.lints.folded.insert(tab);
        }
        Task::none()
    }

    /// The problems found in tab `tab`, top to bottom.
    pub(crate) fn problems_in(&self, tab: TabId) -> impl Iterator<Item = &CodeProblem> {
        self.lints.problems.iter().filter(move |p| p.tab == tab)
    }

    /// Selects the active editor's next problem after the selection, or
    /// the one before it, going round at the ends (Next Highlighted Error).
    pub(super) fn next_problem(&mut self, forward: bool) -> Task<Message> {
        let Some(tab) = self.active_tab() else {
            return Task::none();
        };
        let Some(editor) = tab.content.code_editor() else {
            return Task::none();
        };
        let at = editor.selections().primary().range().start;
        let ranges: Vec<Range<usize>> = self.problems_in(tab.id).map(|p| p.range.clone()).collect();
        let pick = if forward {
            ranges
                .iter()
                .find(|r| r.start > at)
                .or_else(|| ranges.first())
        } else {
            ranges
                .iter()
                .rev()
                .find(|r| r.start < at)
                .or_else(|| ranges.last())
        };
        match pick.cloned() {
            Some(range) => self.show_problem(tab.id, range),
            None => Task::none(),
        }
    }

    /// Shows a problem's code: its tab, with the code selected.
    pub(super) fn show_problem(&mut self, tab: TabId, range: Range<usize>) -> Task<Message> {
        let Some(t) = self.tab_mut(tab) else {
            return Task::none();
        };
        let focus = match &mut t.content {
            TabContent::Document(doc) => {
                doc.editor.select(range);
                document::editor_id(tab)
            }
            TabContent::Console(console) => {
                console.editor.select(range);
                console_editor_id(tab)
            }
            _ => return Task::none(),
        };
        self.active = Some(tab);
        iced::widget::operation::focus(focus)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::app::tests::{app, open_now};
    use crate::args::Args;
    use crate::keymap::Command;

    fn console_text(a: &App) -> String {
        match &a.active_tab().unwrap().content {
            TabContent::Console(c) => c.editor.text(),
            TabContent::Document(d) => d.editor.text(),
            _ => unreachable!("an editor"),
        }
    }

    #[test]
    fn reformats_sql_consoles_and_files() {
        let d = tempfile::tempdir().unwrap();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        let _task = a.named_console("console", "select a,b from t");
        let _task = a.update(Message::Command(Command::ReformatCode));
        assert_eq!(console_text(&a), "SELECT\n    a,\n    b\nFROM t", "console");
        let file = d.path().join("q.sql");
        fs::write(&file, "select 1\n").unwrap();
        open_now(&mut a, file);
        let _task = a.update(Message::Command(Command::ReformatCode));
        assert_eq!(console_text(&a), "SELECT 1\n", "file");
        let py = d.path().join("a.py");
        fs::write(&py, "x  =  1\n").unwrap();
        open_now(&mut a, py);
        let _task = a.update(Message::Command(Command::ReformatCode));
        assert_eq!(console_text(&a), "x  =  1\n", "not SQL: left alone");
    }

    #[test]
    fn consoles_check_their_files() {
        use crate::app::console::tests::{Agent, project_with_python};
        use dataworks_editor::Action;
        let Some((d, mut a)) = project_with_python() else {
            return;
        };
        let file = d.path().join("a.py");
        fs::write(&file, "x = 1\ny = )\n").unwrap();
        let id = open_now(&mut a, file.clone());
        assert_eq!(a.problems_in(id).count(), 0, "no console, no check");
        let _task = a.run_code(Lang::Python, "z = 2".into(), Some(&file), 0, "a.py".into());
        let mut agent = Agent::spawn(&a);
        let found = |a: &App| a.problems_in(id).count() > 0;
        agent.until(&mut a, found);
        let p: Vec<_> = a.problems_in(id).cloned().collect();
        assert_eq!(p.len(), 1, "{p:?}");
        assert_eq!((p[0].line, p[0].column), (2, 5), "at the parenthesis");
        assert_eq!(p[0].range.len(), 1, "one character");
        assert!(p[0].message.contains(')'), "{}", p[0].message);
        assert!(
            a.consoles.python.as_ref().unwrap().checking.is_empty(),
            "answered"
        );

        // F2 goes to it.
        let _task = a.update(Message::Command(Command::NextProblem));
        let TabContent::Document(doc) = &a.active_tab().unwrap().content else {
            unreachable!("a document");
        };
        assert_eq!(
            doc.editor.selections().primary().range(),
            p[0].range,
            "selected"
        );

        // Fixed: checked again, and the finding goes.
        let _task = a.update(Message::Edit(id, Action::Delete));
        let _task = a.update(Message::Edit(id, Action::Insert("2".into())));
        agent.until(&mut a, |a| {
            a.consoles
                .python
                .as_ref()
                .is_some_and(|s| s.checking.is_empty())
        });
        assert_eq!(a.problems_in(id).count(), 0, "fixed");

        // The console gone, its files are not checked.
        let _task = a.update(Message::Edit(id, Action::Insert(")".into())));
        a.consoles.python = None;
        let _task = a.update(Message::Command(Command::FindAction));
        assert_eq!(a.problems_in(id).count(), 0, "nothing stale");
    }

    #[test]
    fn lints_open_sql_editors() {
        let d = tempfile::tempdir().unwrap();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        let before = a.problem_count();
        let _task = a.named_console("console", "SELECT 1;\nSELECT * FROM t WHERE x = NULL");
        let _task = a.update(Message::Command(Command::FindAction));
        let p = a.lints.problems.clone();
        assert_eq!(p.len(), 1, "{p:?}");
        assert_eq!((p[0].line, p[0].column), (2, 25), "where");
        assert_eq!(p[0].range.len(), "= NULL".len(), "what");
        assert_eq!(a.problem_count(), before + 1, "counted");
        // Fixed, then shown: the finding goes.
        let tab = p[0].tab;
        let _task = a.update(Message::FoldProblems(tab));
        assert!(a.lints.folded.contains(&tab), "folded");
        let _task = a.update(Message::FoldProblems(tab));
        assert!(a.lints.folded.is_empty(), "and back");
        let _task = a.update(Message::ShowProblem(tab, p[0].range.clone()));
        assert_eq!(a.active, Some(tab), "its tab");
        let console = a.tab_mut(tab).unwrap();
        let TabContent::Console(c) = &mut console.content else {
            unreachable!("a console")
        };
        assert_eq!(c.editor.selected_text(), "= NULL", "selected");
        c.perform(dataworks_editor::Action::Insert("IS NULL".into()));
        let _task = a.update(Message::Command(Command::FindAction));
        assert!(a.lints.problems.is_empty(), "fixed");
        let _task = a.update(Message::CloseTab(tab));
        assert!(a.lints.checked.is_empty(), "closed tabs forgotten");
        let _task = a.update(Message::ShowProblem(tab, 0..1));
    }

    #[test]
    fn jumps_between_problems() {
        let d = tempfile::tempdir().unwrap();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        let _task = a.update(Message::Command(Command::NextProblem));
        let _task = a.named_console("console", "SELECT 1 WHERE a = NULL\nAND b = NULL");
        let _task = a.update(Message::Command(Command::FindAction));
        let tab = a.active.unwrap();
        let starts: Vec<usize> = a.problems_in(tab).map(|p| p.range.start).collect();
        assert_eq!(starts.len(), 2, "two findings");
        let at = |a: &App| {
            a.active_tab()
                .and_then(|t| t.content.sql_editor())
                .map(|e| e.selections().primary().range().start)
        };
        let _task = a.update(Message::Command(Command::NextProblem));
        assert_eq!(at(&a), Some(starts[0]), "the first after the top");
        let _task = a.update(Message::Command(Command::NextProblem));
        assert_eq!(at(&a), Some(starts[1]), "the next");
        let _task = a.update(Message::Command(Command::NextProblem));
        assert_eq!(at(&a), Some(starts[0]), "round to the first");
        let _task = a.update(Message::Command(Command::PreviousProblem));
        assert_eq!(at(&a), Some(starts[1]), "round to the last");
        let _task = a.update(Message::Command(Command::PreviousProblem));
        assert_eq!(at(&a), Some(starts[0]), "the one before");
        let py = d.path().join("a.py");
        fs::write(&py, "x = 1\n").unwrap();
        open_now(&mut a, py);
        let _task = a.update(Message::Command(Command::NextProblem));
        let _task = a.named_console("clean", "SELECT 1");
        let _task = a.update(Message::Command(Command::NextProblem));
    }
}
