// SPDX-License-Identifier: Apache-2.0
//! The WHERE / ORDER BY bar over every grid, as in DataGrip: clauses typed
//! above a table re-query its file through DuckDB.

use std::path::PathBuf;
use std::sync::Arc;

use dataworks_data::Dataset;
use dataworks_sql::Outcome;
use dataworks_sql::names::quote_identifier;
use dataworks_ui::grid::{self, Metrics, SortOrder, View};
use dataworks_ui::motion::Tween;
use iced::Task;

use super::{App, Message, Opened, TabId, blocking, load};

/// One of the bar's two fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FilterField {
    /// The `WHERE` clause.
    Condition,
    /// The `ORDER BY` clause.
    Order,
}

/// Filter bar events.
#[derive(Debug, Clone)]
pub(crate) enum FilterEvent {
    /// A field was edited.
    Edit(TabId, FilterField, String),
    /// Enter in either field: query the file with the clauses.
    Apply(TabId),
    /// A header's sort control: ascending, descending, then unsorted.
    Sort(TabId, usize),
    /// The filtered rows (or an error).
    Done(TabId, Result<Opened, String>),
}

/// A table's filter: what is typed, and what the shown rows reflect.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Filter {
    pub condition: String,
    pub order: String,
    /// The column sorted from its header, if the order came from one.
    pub sort: Option<(usize, SortOrder)>,
    pub running: bool,
    pub error: Option<String>,
    /// The clauses behind the rows shown.
    applied: (String, String),
    /// The file the filter reads; tables without one cannot be filtered.
    source: Option<PathBuf>,
    /// Rows in the unfiltered file.
    pub total: u64,
}

impl Filter {
    /// A filter over `dataset`, nothing applied.
    pub(crate) fn over(dataset: &Dataset) -> Self {
        Self {
            source: dataset.path().map(PathBuf::from),
            total: dataset.row_count(),
            ..Self::default()
        }
    }

    /// Whether the table has a file to filter.
    pub(crate) const fn is_available(&self) -> bool {
        self.source.is_some()
    }

    /// Whether the rows shown are filtered or sorted.
    pub(crate) fn is_applied(&self) -> bool {
        !self.applied.0.trim().is_empty() || !self.applied.1.trim().is_empty()
    }
}

impl App {
    pub(super) fn filter_event(&mut self, event: FilterEvent) -> Task<Message> {
        match event {
            FilterEvent::Edit(id, field, text) => {
                if let Some(t) = self.table_mut(id) {
                    match field {
                        FilterField::Condition => t.filter.condition = text,
                        FilterField::Order => {
                            t.filter.order = text;
                            t.filter.sort = None;
                        }
                    }
                }
                Task::none()
            }
            FilterEvent::Apply(id) => self.apply_filter(id),
            FilterEvent::Sort(id, col) => {
                let Some(t) = self.table_mut(id) else {
                    return Task::none();
                };
                let Some(name) = t.dataset.columns().get(col).map(|c| c.name.clone()) else {
                    return Task::none();
                };
                let next = match t.filter.sort {
                    Some((c, SortOrder::Ascending)) if c == col => Some(SortOrder::Descending),
                    Some((c, SortOrder::Descending)) if c == col => None,
                    _ => Some(SortOrder::Ascending),
                };
                t.filter.sort = next.map(|d| (col, d));
                t.filter.order = match next {
                    Some(SortOrder::Ascending) => quote_identifier(&name),
                    Some(SortOrder::Descending) => format!("{} DESC", quote_identifier(&name)),
                    None => String::new(),
                };
                self.apply_filter(id)
            }
            FilterEvent::Done(id, result) => self.filtered(id, result),
        }
    }

    /// Re-queries table `id`'s file with its clauses. Blank clauses reopen
    /// the file itself, without DuckDB.
    fn apply_filter(&mut self, id: TabId) -> Task<Message> {
        let engine = self.sql.engine();
        let why = self.sql.unavailable();
        let Some(t) = self.table_mut(id) else {
            return Task::none();
        };
        let Some(source) = t.filter.source.clone() else {
            return Task::none();
        };
        let (condition, order) = (t.filter.condition.clone(), t.filter.order.clone());
        t.filter.error = None;
        let done = move |r| Message::Filter(FilterEvent::Done(id, r));
        if condition.trim().is_empty() && order.trim().is_empty() {
            t.filter.running = true;
            return Task::perform(blocking(move || load(&source)), done);
        }
        let Some(engine) = engine else {
            t.filter.error = Some(why.to_owned());
            return Task::none();
        };
        t.filter.running = true;
        Task::perform(
            blocking(move || {
                let run = engine
                    .lock()
                    .map_err(|_| {
                        "The SQL engine stopped after an earlier error. Restart DataWorks."
                            .to_owned()
                    })?
                    .filter(&source, &condition, &order)
                    .map_err(|e| e.to_string())?;
                match run.outcome {
                    Outcome::Rows { path, .. } => load(&path),
                    Outcome::Changed(_) => Err("The filter did not return a table.".to_owned()),
                }
            }),
            done,
        )
    }

    /// Shows filtered rows in table `id`, keeping its columns and selection.
    fn filtered(&mut self, id: TabId, result: Result<Opened, String>) -> Task<Message> {
        let now = self.now;
        let Some(t) = self.table_mut(id) else {
            return Task::none();
        };
        t.filter.running = false;
        let (dataset, page) = match result {
            Ok(Opened::Table { dataset, page, .. }) => (dataset, page),
            Ok(Opened::Text(_)) => {
                t.filter.error = Some("The filter did not return a table.".to_owned());
                return self.maybe_capture();
            }
            Err(e) => {
                t.filter.error = Some(e);
                return self.maybe_capture();
            }
        };
        t.filter.applied = (t.filter.condition.clone(), t.filter.order.clone());
        let same_columns = t
            .dataset
            .columns()
            .iter()
            .map(|c| &c.name)
            .eq(dataset.columns().iter().map(|c| &c.name));
        if !same_columns {
            t.widths = grid::auto_widths(dataset.columns(), &page, Metrics::default());
            t.selected = None;
            t.filter.sort = None;
        }
        t.dataset = Arc::clone(&dataset);
        t.page = page;
        t.view = View::default();
        t.scroll = Tween::settled(0.0, now);
        t.profile = None;
        match t.selected {
            Some(col) => self.select_column(id, col),
            None => self.maybe_capture(),
        }
    }

    /// Applies the `--where` clause to the table in focus once both it and
    /// DuckDB are ready.
    pub(super) fn filter_when_ready(&mut self) -> Task<Message> {
        if self.pending_filter.is_none() || !self.sql.is_ready() {
            return Task::none();
        }
        let Some(id) = self.active.filter(|id| self.table(*id).is_some()) else {
            return Task::none();
        };
        let condition = self.pending_filter.take().unwrap_or_default();
        if let Some(t) = self.table_mut(id) {
            t.filter.condition = condition;
        }
        self.apply_filter(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::{app, open_now, workspace};
    use crate::app::{SqlEvent, start, state_dir};
    use crate::args::Args;

    /// An app over the test workspace with `t.csv` open and DuckDB ready.
    fn ready() -> (tempfile::TempDir, App, TabId) {
        let d = workspace();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        let started = start(&state_dir(Some(d.path())), &[d.path().join("t.csv")]);
        let _task = a.update(Message::Sql(SqlEvent::Started(started)));
        let id = open_now(&mut a, d.path().join("t.csv"));
        (d, a, id)
    }

    #[test]
    fn applies_the_where_flag_once_ready() {
        let d = workspace();
        let csv = d.path().join("t.csv");
        // The table opens first, then DuckDB starts.
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            filter: Some("g = 3".into()),
            ..Args::default()
        });
        let id = open_now(&mut a, csv.clone());
        assert_eq!(
            a.table(id).unwrap().filter.condition,
            "",
            "waits for DuckDB"
        );
        let started = start(&state_dir(Some(d.path())), std::slice::from_ref(&csv));
        let _task = a.update(Message::Sql(SqlEvent::Started(started)));
        let f = &a.table(id).unwrap().filter;
        assert!(f.running && f.condition == "g = 3", "applied once ready");
        assert!(a.pending_filter.is_none(), "applied once");

        // DuckDB starts first, then the table opens.
        let mut b = app(Args {
            workspace: Some(d.path().into()),
            filter: Some("g = 1".into()),
            ..Args::default()
        });
        let started = start(&state_dir(Some(d.path())), std::slice::from_ref(&csv));
        let _task = b.update(Message::Sql(SqlEvent::Started(started)));
        assert!(b.pending_filter.is_some(), "waits for a table");
        let id = open_now(&mut b, csv);
        assert_eq!(b.table(id).unwrap().filter.condition, "g = 1", "applied");
    }

    fn edit(a: &mut App, id: TabId, field: FilterField, text: &str) {
        let _task = a.update(Message::Filter(FilterEvent::Edit(id, field, text.into())));
    }

    /// Applies table `id`'s filter the way the app would, synchronously.
    fn apply(a: &mut App, id: TabId) {
        let filter = a.table(id).unwrap().filter.clone();
        let _task = a.update(Message::Filter(FilterEvent::Apply(id)));
        let Some(source) = filter.source.clone() else {
            return;
        };
        let result = if filter.condition.trim().is_empty() && filter.order.trim().is_empty() {
            load(&source)
        } else {
            match a.sql.engine() {
                Some(engine) => {
                    let run =
                        engine
                            .lock()
                            .unwrap()
                            .filter(&source, &filter.condition, &filter.order);
                    match run.map(|r| r.outcome) {
                        Ok(Outcome::Rows { path, .. }) => load(&path),
                        Ok(Outcome::Changed(_)) => Err("no rows".into()),
                        Err(e) => Err(e.to_string()),
                    }
                }
                None => return,
            }
        };
        let _task = a.update(Message::Filter(FilterEvent::Done(id, result)));
    }

    fn rows(a: &App, id: TabId) -> u64 {
        a.table(id).unwrap().dataset.row_count()
    }

    #[test]
    fn filters_and_sorts_a_file() {
        let (_d, mut a, id) = ready();
        assert_eq!(rows(&a, id), 2_000, "everything");
        let filter = &a.table(id).unwrap().filter;
        assert!(
            filter.is_available() && !filter.is_applied(),
            "nothing applied"
        );
        assert_eq!(filter.total, 2_000, "total remembered");

        let _task = a.update(Message::SelectColumn(id, 1));
        edit(&mut a, id, FilterField::Condition, "g = 3");
        edit(&mut a, id, FilterField::Order, "id DESC");
        apply(&mut a, id);
        let t = a.table(id).unwrap();
        assert_eq!(t.dataset.row_count(), 286, "filtered rows");
        assert!(t.filter.is_applied() && !t.filter.running, "applied");
        assert_eq!(t.selected, Some(1), "selection kept");
        assert_eq!(
            t.page.rows[0][0].as_deref(),
            Some("1998"),
            "sorted descending"
        );
        assert_eq!(t.filter.total, 2_000, "total unchanged");

        // Header sort: ascending, descending, unsorted.
        let _task = a.update(Message::Filter(FilterEvent::Sort(id, 0)));
        assert_eq!(a.table(id).unwrap().filter.order, "\"id\"", "ascending");
        assert_eq!(
            a.table(id).unwrap().filter.sort,
            Some((0, SortOrder::Ascending)),
            "from the header"
        );
        let _task = a.update(Message::Filter(FilterEvent::Sort(id, 0)));
        assert_eq!(
            a.table(id).unwrap().filter.order,
            "\"id\" DESC",
            "descending"
        );
        let _task = a.update(Message::Filter(FilterEvent::Sort(id, 0)));
        assert_eq!(a.table(id).unwrap().filter.order, "", "unsorted");
        let _task = a.update(Message::Filter(FilterEvent::Sort(id, 1)));
        edit(&mut a, id, FilterField::Order, "g");
        assert_eq!(
            a.table(id).unwrap().filter.sort,
            None,
            "typing replaces a header sort"
        );
        let _task = a.update(Message::Filter(FilterEvent::Sort(id, 99)));

        // Clearing both clauses shows the file again.
        edit(&mut a, id, FilterField::Condition, " ");
        edit(&mut a, id, FilterField::Order, "");
        apply(&mut a, id);
        assert_eq!(rows(&a, id), 2_000, "unfiltered");
        assert!(!a.table(id).unwrap().filter.is_applied(), "nothing applied");
    }

    #[test]
    fn reports_problems() {
        let (_d, mut a, id) = ready();
        edit(&mut a, id, FilterField::Condition, "nope > 1");
        apply(&mut a, id);
        let f = &a.table(id).unwrap().filter;
        assert!(
            f.error.as_deref().is_some_and(|e| e.contains("nope")),
            "error shown: {f:?}"
        );
        assert_eq!(rows(&a, id), 2_000, "rows unchanged");

        let _task = a.update(Message::Filter(FilterEvent::Done(
            id,
            Ok(Opened::Text(Arc::from("x"))),
        )));
        assert!(a.table(id).unwrap().filter.error.is_some(), "text rejected");

        // A query with other columns resets widths and selection.
        let _task = a.update(Message::SelectColumn(id, 1));
        let other = Dataset::from_frame(
            "other",
            dataworks_data::polars::df!("z" => [1_i64]).unwrap(),
        )
        .unwrap();
        let page = other.page(0, 10).unwrap();
        let _task = a.update(Message::Filter(FilterEvent::Done(
            id,
            Ok(Opened::Table {
                dataset: Arc::new(other),
                page,
                elapsed: std::time::Duration::ZERO,
            }),
        )));
        let t = a.table(id).unwrap();
        assert_eq!((t.widths.len(), t.selected), (1, None), "new columns");

        // Without DuckDB, clauses cannot run.
        let d = workspace();
        let mut cold = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        let id = open_now(&mut cold, d.path().join("t.csv"));
        edit(&mut cold, id, FilterField::Condition, "g = 1");
        let _task = cold.update(Message::Filter(FilterEvent::Apply(id)));
        let f = &cold.table(id).unwrap().filter;
        assert!(
            f.error.as_deref().is_some_and(|e| e.contains("starting")) && !f.running,
            "explains the wait"
        );
        let _task = cold.update(Message::Filter(FilterEvent::Apply(999)));
        let _task = cold.update(Message::Filter(FilterEvent::Done(999, Err("x".into()))));
        edit(&mut cold, 999, FilterField::Order, "x");
    }

    #[test]
    fn tables_without_files_cannot_be_filtered() {
        let ds = Dataset::from_frame("mem", dataworks_data::polars::df!("a" => [1_i64]).unwrap())
            .unwrap();
        let f = Filter::over(&ds);
        assert!(!f.is_available(), "no file");
    }
}
