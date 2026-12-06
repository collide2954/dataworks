// SPDX-License-Identifier: Apache-2.0
//! Point-and-click cleaning: actions on the selected column add steps to
//! the table's list, and the steps compile to one DuckDB query that can be
//! opened as a SQL console.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use dataworks_sql::names::identifier;
use dataworks_sql::recipe::{self, Step, Type};
use iced::Task;

use super::filter::Entry;
use super::{App, Message, TabContent, TabId};
use crate::project::Cleaning;

/// An action in the Clean tool window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    Rename,
    Convert,
    Fill,
    Trim,
    Replace,
    Split,
    RemoveEmpty,
    Remove,
    RemoveDuplicates,
}

impl Action {
    /// The actions on a column, in menu order.
    pub(crate) const COLUMN: [Self; 8] = [
        Self::Rename,
        Self::Convert,
        Self::Fill,
        Self::Trim,
        Self::Replace,
        Self::Split,
        Self::RemoveEmpty,
        Self::Remove,
    ];

    /// The action's name on its button.
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Rename => "Rename",
            Self::Convert => "Convert type",
            Self::Fill => "Fill empty",
            Self::Trim => "Trim spaces",
            Self::Replace => "Replace",
            Self::Split => "Split",
            Self::RemoveEmpty => "Remove empty rows",
            Self::Remove => "Remove column",
            Self::RemoveDuplicates => "Remove duplicate rows",
        }
    }

    /// Whether the action works on text only.
    pub(crate) const fn text_only(self) -> bool {
        matches!(self, Self::Trim | Self::Replace | Self::Split)
    }

    /// The form's fields: label and starting value. Actions without
    /// fields (and Convert, which picks a type) add their step at once.
    fn fields(self, column: &str) -> Vec<(&'static str, String)> {
        match self {
            Self::Rename => vec![("New name", column.to_owned())],
            Self::Fill => vec![("Value", String::new())],
            Self::Replace => vec![("Find", String::new()), ("Replace with", String::new())],
            Self::Split => vec![("Separator", ",".to_owned()), ("Pieces", "2".to_owned())],
            Self::Convert
            | Self::Trim
            | Self::RemoveEmpty
            | Self::Remove
            | Self::RemoveDuplicates => Vec::new(),
        }
    }
}

/// An action waiting for its values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CleanForm {
    pub table: TabId,
    pub column: String,
    pub action: Action,
    /// Field labels and values.
    pub fields: Vec<(&'static str, String)>,
    pub error: Option<String>,
}

/// Clean tool window events.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CleanEvent {
    /// An action button: adds its step, or opens its form.
    Start(Action),
    /// A form field was edited.
    Input(usize, String),
    /// Convert: the type picked.
    Convert(Type),
    /// Enter or Add in the form.
    Submit,
    Cancel,
    /// Turns step `n` of a table on or off.
    Toggle(TabId, usize),
    /// Deletes step `n` of a table.
    Delete(TabId, usize),
    /// Opens the steps and clauses as a new SQL console.
    OpenSql(TabId),
    /// Copies the steps and clauses as SQL.
    CopySql(TabId),
}

/// The highest number of pieces a split can keep.
const MAX_PIECES: u8 = 16;

impl App {
    pub(super) fn clean_event(&mut self, event: CleanEvent) -> Task<Message> {
        match event {
            CleanEvent::Start(action) => self.start_action(action),
            CleanEvent::Input(i, value) => {
                if let Some((_, v)) = self.clean.as_mut().and_then(|f| f.fields.get_mut(i)) {
                    *v = value;
                }
                Task::none()
            }
            CleanEvent::Convert(to) => match self.clean.take() {
                Some(f) => self.add_step(
                    f.table,
                    Step::Convert {
                        column: f.column.clone(),
                        to,
                    },
                    Some(f.column),
                ),
                None => Task::none(),
            },
            CleanEvent::Submit => self.submit_form(),
            CleanEvent::Cancel => {
                self.clean = None;
                Task::none()
            }
            CleanEvent::Toggle(id, n) => {
                match self.table_mut(id).and_then(|t| t.filter.steps.get_mut(n)) {
                    Some(e) => e.on = !e.on,
                    None => return Task::none(),
                }
                self.apply_filter(id)
            }
            CleanEvent::Delete(id, n) => {
                match self.table_mut(id) {
                    Some(t) if n < t.filter.steps.len() => {
                        t.filter.steps.remove(n);
                    }
                    _ => return Task::none(),
                }
                self.apply_filter(id)
            }
            CleanEvent::OpenSql(id) => match self.cleaning_sql(id) {
                Some((name, sql)) => self.run_in_console(&format!("{name} cleaned"), &sql),
                None => Task::none(),
            },
            CleanEvent::CopySql(id) => match self.cleaning_sql(id) {
                Some((_, sql)) => iced::clipboard::write(sql),
                None => Task::none(),
            },
        }
    }

    /// `path` relative to the project folder, where it is inside it.
    fn relative(&self, path: &Path) -> PathBuf {
        self.state_dir
            .parent()
            .and_then(|root| path.strip_prefix(root).ok())
            .map_or_else(|| path.to_path_buf(), Path::to_path_buf)
    }

    /// The steps saved for the file at `path`.
    pub(super) fn saved_steps(&self, path: &Path) -> Vec<Entry> {
        let rel = self.relative(path);
        self.saved
            .cleaning
            .iter()
            .find(|(p, _)| *p == rel)
            .map_or_else(Vec::new, |(_, steps)| {
                steps
                    .iter()
                    .map(|(step, on)| Entry {
                        step: step.clone(),
                        on: *on,
                    })
                    .collect()
            })
    }

    /// Cleaning steps to save: those of open tables, and the saved steps of
    /// files not open, sorted by file.
    pub(super) fn cleaning_state(&self) -> Cleaning {
        let mut open = HashSet::new();
        let mut out = Vec::new();
        for tab in &self.tabs {
            let TabContent::Table(t) = &tab.content else {
                continue;
            };
            let Some(source) = t.filter.source() else {
                continue;
            };
            let rel = self.relative(source);
            open.insert(rel.clone());
            if !t.filter.steps.is_empty() {
                let steps = t
                    .filter
                    .steps
                    .iter()
                    .map(|e| (e.step.clone(), e.on))
                    .collect();
                out.push((rel, steps));
            }
        }
        out.extend(
            self.saved
                .cleaning
                .iter()
                .filter(|(p, _)| !open.contains(p))
                .cloned(),
        );
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    /// Applies restored steps once DuckDB is ready; if it failed, profiles
    /// the selected columns as they are.
    pub(super) fn clean_when_ready(&mut self) -> Task<Message> {
        let failed = self.sql.failed && !self.sql.is_ready();
        if !self.sql.is_ready() && !failed {
            return Task::none();
        }
        let mut tasks = Vec::new();
        for i in 0..self.tabs.len() {
            let id = self.tabs[i].id;
            let selected = match &mut self.tabs[i].content {
                TabContent::Table(t) => {
                    std::mem::take(&mut t.filter.restored).then_some(t.selected)
                }
                _ => None,
            };
            match selected {
                // Without DuckDB the steps cannot apply: profile the file
                // as it is.
                Some(Some(col)) if failed => tasks.push(self.select_column(id, col)),
                Some(_) if !failed => tasks.push(self.apply_filter(id)),
                _ => {}
            }
        }
        Task::batch(tasks)
    }

    /// The table and column the Clean tool window works on.
    pub(crate) fn clean_target(&self) -> Option<(TabId, Option<String>)> {
        let (id, t) = self.inspected()?;
        t.filter.is_available().then(|| {
            let column = t
                .selected
                .and_then(|i| t.dataset.columns().get(i))
                .map(|c| c.name.clone());
            (id, column)
        })
    }

    fn start_action(&mut self, action: Action) -> Task<Message> {
        let Some((id, column)) = self.clean_target() else {
            return Task::none();
        };
        if action == Action::RemoveDuplicates {
            self.clean = None;
            return self.add_step(id, Step::RemoveDuplicates, column);
        }
        let Some(column) = column else {
            return Task::none();
        };
        let step = match action {
            Action::Trim => Step::Trim {
                column: column.clone(),
            },
            Action::RemoveEmpty => Step::RemoveEmpty {
                column: column.clone(),
            },
            Action::Remove => {
                self.clean = None;
                return self.add_step(id, Step::Remove { column }, None);
            }
            _ => {
                self.clean = Some(CleanForm {
                    table: id,
                    fields: action.fields(&column),
                    column,
                    action,
                    error: None,
                });
                return Task::none();
            }
        };
        self.clean = None;
        self.add_step(id, step, Some(column))
    }

    /// Adds the form's step, or says what is wrong with its values.
    fn submit_form(&mut self) -> Task<Message> {
        let Some(mut form) = self.clean.take() else {
            return Task::none();
        };
        let columns: Vec<String> = self.table(form.table).map_or_else(Vec::new, |t| {
            t.dataset.columns().iter().map(|c| c.name.clone()).collect()
        });
        match form_step(&form, &columns) {
            Ok((step, select)) => self.add_step(form.table, step, select),
            Err(e) => {
                form.error = Some(e);
                self.clean = Some(form);
                Task::none()
            }
        }
    }

    /// Appends `step` to table `id` and re-queries it, then selects the
    /// column named `select`.
    fn add_step(&mut self, id: TabId, step: Step, select: Option<String>) -> Task<Message> {
        let Some(t) = self.table_mut(id) else {
            return Task::none();
        };
        t.filter.steps.push(Entry { step, on: true });
        t.filter.select_after = select;
        self.apply_filter(id)
    }

    /// A console name and the SQL for table `id`: its steps over the
    /// table's view, then its clauses.
    pub(crate) fn cleaning_sql(&self, id: TabId) -> Option<(String, String)> {
        let t = self.table(id)?;
        let source = t.filter.source()?;
        let view = self
            .sql
            .views
            .iter()
            .find(|v| v.path == source)
            .map_or_else(
                || identifier(&source.file_stem().unwrap_or_default().to_string_lossy()),
                |v| v.name.clone(),
            );
        let file = source.file_name().unwrap_or_default().to_string_lossy();
        let mut sql = format!(
            "-- {file}, cleaned in DataWorks\n{}",
            recipe::compile(&view, &t.filter.enabled())
        );
        for (keyword, clause) in [
            ("WHERE", &t.filter.condition),
            ("ORDER BY", &t.filter.order),
        ] {
            let clause = clause.trim().trim_end_matches(';').trim();
            if !clause.is_empty() {
                sql = format!("{sql}\n{keyword} {clause}");
            }
        }
        sql.push_str(";\n");
        Some((view, sql))
    }
}

/// The step `form` describes, and the column to select after it, or what
/// is wrong with its values. `columns` are the table's columns now.
fn form_step(form: &CleanForm, columns: &[String]) -> Result<(Step, Option<String>), String> {
    let value = |i: usize| form.fields.get(i).map_or("", |(_, v)| v.as_str());
    let column = form.column.clone();
    match form.action {
        Action::Rename => {
            let to = value(0).trim().to_owned();
            if to.is_empty() {
                return Err("Type a name.".to_owned());
            }
            if to != column && columns.contains(&to) {
                return Err(format!("There is already a column named {to}."));
            }
            Ok((
                Step::Rename {
                    column,
                    to: to.clone(),
                },
                Some(to),
            ))
        }
        Action::Fill => Ok((
            Step::Fill {
                column: column.clone(),
                value: value(0).to_owned(),
            },
            Some(column),
        )),
        Action::Replace => {
            if value(0).is_empty() {
                return Err("Type the text to find.".to_owned());
            }
            Ok((
                Step::Replace {
                    column: column.clone(),
                    find: value(0).to_owned(),
                    with: value(1).to_owned(),
                },
                Some(column),
            ))
        }
        Action::Split => {
            if value(0).is_empty() {
                return Err("Type a separator.".to_owned());
            }
            let parts = value(1)
                .trim()
                .parse::<u8>()
                .ok()
                .filter(|n| (1..=MAX_PIECES).contains(n))
                .ok_or_else(|| format!("Pieces must be a number from 1 to {MAX_PIECES}."))?;
            Ok((
                Step::Split {
                    column: column.clone(),
                    separator: value(0).to_owned(),
                    parts,
                },
                Some(format!("{column}_1")),
            ))
        }
        Action::Convert
        | Action::Trim
        | Action::RemoveEmpty
        | Action::Remove
        | Action::RemoveDuplicates => Err("This action has no values.".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::filter::tests::{finish, ready};

    fn clean(a: &mut App, id: TabId, event: CleanEvent) {
        let _task = a.update(Message::Clean(event));
        finish(a, id);
    }

    fn names(a: &App, id: TabId) -> Vec<String> {
        a.table(id)
            .unwrap()
            .dataset
            .columns()
            .iter()
            .map(|c| c.name.clone())
            .collect()
    }

    fn selected(a: &App, id: TabId) -> Option<String> {
        let t = a.table(id).unwrap();
        t.selected
            .and_then(|i| t.dataset.columns().get(i))
            .map(|c| c.name.clone())
    }

    fn input(a: &mut App, i: usize, v: &str) {
        let _task = a.update(Message::Clean(CleanEvent::Input(i, v.into())));
    }

    #[test]
    fn adds_steps_from_actions_and_forms() {
        let (_d, mut a, id) = ready();
        let _task = a.update(Message::SelectColumn(id, 0));
        assert_eq!(a.clean_target(), Some((id, Some("id".into()))), "target");

        // Rename opens a form with the current name.
        clean(&mut a, id, CleanEvent::Start(Action::Rename));
        let form = a.clean.clone().unwrap();
        assert_eq!(form.fields[0].1, "id", "starts from the name");
        input(&mut a, 0, "g");
        clean(&mut a, id, CleanEvent::Submit);
        assert!(
            a.clean
                .as_ref()
                .unwrap()
                .error
                .as_deref()
                .unwrap()
                .contains("already"),
            "a name in use"
        );
        input(&mut a, 0, " ");
        clean(&mut a, id, CleanEvent::Submit);
        assert!(a.clean.as_ref().unwrap().error.is_some(), "blank name");
        input(&mut a, 0, "key");
        clean(&mut a, id, CleanEvent::Submit);
        assert!(a.clean.is_none(), "form closed");
        assert_eq!(names(&a, id), ["key", "g"], "renamed");
        assert_eq!(selected(&a, id).as_deref(), Some("key"), "still selected");

        // Convert picks a type.
        clean(&mut a, id, CleanEvent::Start(Action::Convert));
        clean(&mut a, id, CleanEvent::Convert(Type::Text));
        assert_eq!(a.table(id).unwrap().filter.steps.len(), 2, "two steps");

        // Duplicates, then a column removed.
        clean(&mut a, id, CleanEvent::Start(Action::RemoveDuplicates));
        let _task = a.update(Message::SelectColumn(id, 1));
        clean(&mut a, id, CleanEvent::Start(Action::Remove));
        assert_eq!(names(&a, id), ["key"], "removed");
        assert_eq!(a.table(id).unwrap().dataset.row_count(), 2_000, "rows kept");

        // Turning a step off brings its column back; deleting removes it.
        clean(&mut a, id, CleanEvent::Toggle(id, 3));
        assert_eq!(names(&a, id), ["key", "g"], "off");
        clean(&mut a, id, CleanEvent::Delete(id, 3));
        assert_eq!(a.table(id).unwrap().filter.steps.len(), 3, "deleted");
        for i in 0..3 {
            clean(&mut a, id, CleanEvent::Delete(id, 0));
            assert_eq!(a.table(id).unwrap().filter.steps.len(), 2 - i, "deleted");
        }
        assert_eq!(names(&a, id), ["id", "g"], "back to the file");
        assert!(!a.table(id).unwrap().filter.is_applied(), "nothing applied");
        clean(&mut a, id, CleanEvent::Delete(id, 9));
        clean(&mut a, id, CleanEvent::Toggle(id, 9));
    }

    #[test]
    fn checks_form_values() {
        let form = |action: Action, fields: &[&'static str]| CleanForm {
            table: 1,
            column: "c".into(),
            action,
            fields: fields.iter().map(|v| ("", (*v).to_owned())).collect(),
            error: None,
        };
        let cols = ["c".to_owned()];
        assert!(
            form_step(&form(Action::Replace, &["", "x"]), &cols).is_err(),
            "find"
        );
        assert!(
            form_step(&form(Action::Split, &["", "2"]), &cols).is_err(),
            "separator"
        );
        for bad in ["0", "17", "x"] {
            assert!(
                form_step(&form(Action::Split, &[",", bad]), &cols).is_err(),
                "{bad}"
            );
        }
        let (step, select) = form_step(&form(Action::Split, &[";", "3"]), &cols).unwrap();
        assert_eq!(
            (step.describe(), select.as_deref()),
            ("Split c on \";\" into 3".to_owned(), Some("c_1")),
            "split"
        );
        let (step, _) = form_step(&form(Action::Fill, &[""]), &cols).unwrap();
        assert_eq!(step.describe(), "Fill empty c with \"\"", "an empty fill");
        let (step, _) = form_step(&form(Action::Replace, &["a", ""]), &cols).unwrap();
        assert_eq!(step.describe(), "Replace \"a\" with \"\" in c", "replace");
        let (step, _) = form_step(&form(Action::Rename, &["c"]), &cols).unwrap();
        assert_eq!(step.describe(), "Rename c to c", "its own name");
        assert!(
            form_step(&form(Action::Trim, &[]), &cols).is_err(),
            "no values"
        );
        assert!(
            Action::Split.text_only() && !Action::Rename.text_only(),
            "text"
        );
        assert_eq!(Action::COLUMN.len(), 8, "column actions");
    }

    #[test]
    fn writes_sql_for_the_steps_and_clauses() {
        let (_d, mut a, id) = ready();
        let _task = a.update(Message::SelectColumn(id, 1));
        clean(&mut a, id, CleanEvent::Start(Action::Trim));
        clean(&mut a, id, CleanEvent::Start(Action::RemoveEmpty));
        clean(&mut a, id, CleanEvent::Start(Action::Fill));
        input(&mut a, 0, "0");
        clean(&mut a, id, CleanEvent::Cancel);
        assert!(a.clean.is_none(), "cancelled");
        let _task = a.update(Message::Filter(crate::app::FilterEvent::Edit(
            id,
            crate::app::FilterField::Condition,
            "g > 2;".into(),
        )));
        let (name, sql) = a.cleaning_sql(id).unwrap();
        assert_eq!(name, "t", "the view");
        assert!(
            sql.starts_with("-- t.csv, cleaned in DataWorks\nWITH\n"),
            "{sql}"
        );
        assert!(
            sql.ends_with("SELECT * FROM non_empty\nWHERE g > 2;\n"),
            "{sql}"
        );

        let tabs = a.tabs.len();
        let _task = a.update(Message::Clean(CleanEvent::OpenSql(id)));
        assert_eq!(a.tabs.len(), tabs + 1, "a console opened");
        assert_eq!(
            a.tabs.last().unwrap().title,
            "t cleaned",
            "named after the table"
        );
        let _task = a.update(Message::Clean(CleanEvent::CopySql(id)));
        let _task = a.update(Message::Clean(CleanEvent::OpenSql(999)));
        let _task = a.update(Message::Clean(CleanEvent::Submit));
        let _task = a.update(Message::Clean(CleanEvent::Convert(Type::Date)));
        let _task = a.update(Message::Clean(CleanEvent::Input(0, "x".into())));
    }

    #[test]
    fn keeps_steps_with_the_project() {
        use crate::app::tests::{app, open_now};
        use crate::app::{SqlEvent, start, state_dir};
        use crate::args::Args;
        use crate::project::ProjectState;

        let (d, mut a, id) = ready();
        let _task = a.update(Message::SelectColumn(id, 0));
        clean(&mut a, id, CleanEvent::Start(Action::RemoveEmpty));
        let saved = vec![(
            PathBuf::from("t.csv"),
            vec![(
                Step::RemoveEmpty {
                    column: "id".into(),
                },
                true,
            )],
        )];
        assert_eq!(a.cleaning_state(), saved, "an open table's steps");
        a.saved.cleaning = vec![(PathBuf::from("gone.csv"), saved[0].1.clone())];
        let _task = a.update(Message::CloseTab(id));
        assert_eq!(
            a.cleaning_state(),
            a.saved.cleaning,
            "closed files keep their saved steps"
        );

        // A new session applies them once DuckDB has started.
        let dir = state_dir(Some(d.path()));
        ProjectState {
            cleaning: saved,
            ..ProjectState::default()
        }
        .save(&dir)
        .unwrap();
        let mut b = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        let csv = d.path().join("t.csv");
        let id = open_now(&mut b, csv.clone());
        let f = &b.table(id).unwrap().filter;
        assert!(
            f.restored && f.steps.len() == 1 && !f.running,
            "waits for DuckDB"
        );
        let task = b.update(Message::SelectColumn(id, 0));
        assert_eq!(task.units(), 0, "the profile waits for the steps too");
        assert_eq!(
            b.table(id).unwrap().selected,
            Some(0),
            "selected all the same"
        );

        // Without DuckDB, the file is profiled as it is.
        let mut bare = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        let other = open_now(&mut bare, csv.clone());
        let _task = bare.update(Message::SelectColumn(other, 0));
        let task = bare.update(Message::Sql(SqlEvent::Started(Err("no engine".into()))));
        assert!(task.units() > 0, "profiled");
        assert!(
            !bare.table(other).unwrap().filter.restored,
            "no longer waiting"
        );

        let started = start(&dir, &[csv]);
        let _task = b.update(Message::Sql(SqlEvent::Started(started)));
        assert!(b.table(id).unwrap().filter.running, "applied once ready");
        finish(&mut b, id);
        let f = &b.table(id).unwrap().filter;
        assert!(f.is_applied() && !f.restored, "applied once");
    }

    #[test]
    fn needs_a_table_and_a_column() {
        let (_d, mut a, id) = ready();
        clean(&mut a, id, CleanEvent::Start(Action::Trim));
        assert!(a.table(id).unwrap().filter.steps.is_empty(), "no column");
        clean(&mut a, id, CleanEvent::Start(Action::RemoveDuplicates));
        assert_eq!(a.table(id).unwrap().filter.steps.len(), 1, "whole rows");
        let _task = a.update(Message::CloseTab(id));
        assert_eq!(a.clean_target(), None, "no table");
        let _task = a.update(Message::Clean(CleanEvent::Start(Action::Trim)));
    }
}
