// SPDX-License-Identifier: Apache-2.0
//! SQL layout and checks in the editors: Reformat Code (Ctrl+Alt+L, ⌥⌘L on
//! macOS) lays out the active SQL file or console, and what the linter
//! finds in every open SQL editor shows in Problems, a click away from the
//! code it is about.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use dataworks_editor::Editor;
use dataworks_sql::lex;
use iced::Task;

use super::{App, Language, Message, TabContent, TabId, console_editor_id, document};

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
        .map(|f| {
            let before = &text[..f.range.start];
            let start = before.chars().count();
            let line_start = before.rfind('\n').map_or(0, |i| i + 1);
            CodeProblem {
                tab,
                range: start..start + text[f.range.clone()].chars().count(),
                line: before.matches('\n').count() + 1,
                column: before[line_start..].chars().count() + 1,
                message: f.message,
            }
        })
        .collect()
}

impl TabContent {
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
    /// Checks the SQL editors whose text changed since they were last
    /// checked, and forgets closed ones.
    pub(super) fn relint(&mut self) {
        let now: HashMap<TabId, (u64, usize)> = self
            .tabs
            .iter()
            .filter_map(|t| {
                let editor = t.content.sql_editor()?;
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
        for tab in &self.tabs {
            if checked.get(&tab.id) != now.get(&tab.id)
                && let Some(editor) = tab.content.sql_editor()
            {
                self.lints.problems.extend(check(tab.id, editor));
            }
        }
        // In tab order, then top to bottom.
        let order: HashMap<TabId, usize> = self
            .tabs
            .iter()
            .enumerate()
            .map(|(i, t)| (t.id, i))
            .collect();
        self.lints
            .problems
            .sort_by_key(|p| (order.get(&p.tab).copied(), p.range.start));
        self.lints.checked = now;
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
        let Some(editor) = tab.content.sql_editor() else {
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
