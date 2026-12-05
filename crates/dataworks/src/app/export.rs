// SPDX-License-Identifier: Apache-2.0
//! Export a table (a query result or an open file) to CSV or Parquet:
//! the system save panel picks the file, and its extension the format.
//! Or copy its first rows to the clipboard as tab-separated text, which
//! pastes into spreadsheets as cells.

use std::path::PathBuf;
use std::sync::Arc;

use dataworks_data::Dataset;
use iced::Task;

use super::{App, Level, Message, TabId, blocking};
use crate::view::thousands;

/// Export events.
#[derive(Debug, Clone)]
pub(crate) enum ExportEvent {
    /// Ask where to export table `id`.
    Start(TabId),
    /// Write table `id` to the chosen file, if one was.
    To(TabId, Option<PathBuf>),
    /// The rows written and where, or why not.
    Done(Result<(PathBuf, u64), String>),
    /// Copy table `id` to the clipboard as tab-separated text.
    Copy(TabId),
    /// The text to copy, its rows and the table's, or why not.
    Copied(Result<(String, u64, u64), String>),
}

/// Rows copied to the clipboard at most.
pub(crate) const COPY_LIMIT: usize = 10_000;

/// The first `limit` rows of `dataset` as tab-separated text with a header
/// row, and how many rows that is. Tabs and line breaks inside values
/// become spaces; nulls are empty.
pub(crate) fn tsv(dataset: &Dataset, limit: usize) -> Result<(String, usize), String> {
    let clean = |s: &str| s.replace(['\t', '\n', '\r'], " ");
    let rows = usize::try_from(dataset.row_count())
        .unwrap_or(usize::MAX)
        .min(limit);
    let page = dataset.page(0, rows).map_err(|e| e.to_string())?;
    let header: Vec<String> = dataset.columns().iter().map(|c| clean(&c.name)).collect();
    let mut out = header.join("\t");
    for row in &page.rows {
        out.push('\n');
        let cells: Vec<String> = row
            .iter()
            .map(|c| c.as_deref().map_or_else(String::new, clean))
            .collect();
        out.push_str(&cells.join("\t"));
    }
    out.push('\n');
    Ok((out, page.rows.len()))
}

/// The file name a table exports to by default: its tab title as CSV.
fn suggested_name(title: &str) -> String {
    let stem: String = title
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let stem = stem.trim_matches('_');
    format!("{}.csv", if stem.is_empty() { "result" } else { stem })
}

impl App {
    pub(super) fn export_event(&mut self, event: ExportEvent) -> Task<Message> {
        match event {
            ExportEvent::Start(id) => {
                let Some(title) = self.tab(id).map(|t| t.title.clone()) else {
                    return Task::none();
                };
                let filters = vec![
                    ("CSV".to_owned(), "csv".to_owned()),
                    ("Parquet".to_owned(), "parquet".to_owned()),
                ];
                Task::perform(
                    dataworks_platform::save_file(
                        "Export".to_owned(),
                        self.explorer.root.clone(),
                        suggested_name(&title),
                        filters,
                    ),
                    move |path| Message::Export(ExportEvent::To(id, path)),
                )
            }
            ExportEvent::To(id, Some(path)) => {
                let Some(dataset) = self.table(id).map(|t| Arc::clone(&t.dataset)) else {
                    return Task::none();
                };
                Task::perform(
                    blocking(move || {
                        dataset
                            .export(&path)
                            .map(|()| (path, dataset.row_count()))
                            .map_err(|e| e.to_string())
                    }),
                    |done| Message::Export(ExportEvent::Done(done)),
                )
            }
            ExportEvent::To(_, None) => Task::none(),
            ExportEvent::Done(Ok((path, rows))) => {
                self.log(
                    Level::Info,
                    format!("Exported {} to {}", rows_of(rows), path.display()),
                );
                Task::none()
            }
            ExportEvent::Done(Err(e)) => {
                self.log(Level::Error, format!("Export failed: {e}"));
                Task::none()
            }
            ExportEvent::Copy(id) => {
                let Some(dataset) = self.table(id).map(|t| Arc::clone(&t.dataset)) else {
                    return Task::none();
                };
                Task::perform(
                    blocking(move || {
                        let (text, rows) = tsv(&dataset, COPY_LIMIT)?;
                        Ok((text, rows as u64, dataset.row_count()))
                    }),
                    |copied| Message::Export(ExportEvent::Copied(copied)),
                )
            }
            ExportEvent::Copied(Ok((text, rows, total))) => {
                let of = if rows < total {
                    format!(" (the first of {})", thousands(total))
                } else {
                    String::new()
                };
                self.log(
                    Level::Info,
                    format!("Copied {}{of} as tab-separated text", rows_of(rows)),
                );
                iced::clipboard::write(text)
            }
            ExportEvent::Copied(Err(e)) => {
                self.log(Level::Error, format!("Copy failed: {e}"));
                Task::none()
            }
        }
    }
}

/// "1 row" or "12 rows".
fn rows_of(n: u64) -> String {
    crate::view::count(n, "row", "rows")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::app;
    use crate::args::Args;

    #[test]
    fn suggests_names() {
        assert_eq!(suggested_name("Result 1"), "Result_1.csv", "spaces");
        assert_eq!(suggested_name("trips.parquet"), "trips_parquet.csv", "dots");
        assert_eq!(suggested_name("  "), "result.csv", "nothing usable");
    }

    #[test]
    fn copies_tab_separated_text() {
        use dataworks_data::polars::prelude::*;
        let df = df!("a b" => ["x\ty", "z"], "n" => [Some(1_i64), None]).unwrap();
        let ds = Dataset::from_frame("r", df).unwrap();
        assert_eq!(
            tsv(&ds, 10).unwrap(),
            ("a b\tn\nx y\t1\nz\t\n".to_owned(), 2),
            "header, cleaned values, empty nulls"
        );
        assert_eq!(tsv(&ds, 1).unwrap().1, 1, "limited");
    }

    #[test]
    fn exports_results() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("t.csv");
        std::fs::write(&src, "k,v\na,1\nb,2\n").unwrap();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        crate::app::tests::open_now(&mut a, src);
        let id = a.active.unwrap();
        let _task = a.update(Message::Export(ExportEvent::Start(id)));
        let _task = a.update(Message::Export(ExportEvent::Start(999)));
        let _task = a.update(Message::Export(ExportEvent::To(id, None)));
        let _task = a.update(Message::Export(ExportEvent::To(999, Some("x.csv".into()))));
        let out = d.path().join("out.parquet");
        let _task = a.update(Message::Export(ExportEvent::To(id, Some(out.clone()))));
        let _task = a.update(Message::Export(ExportEvent::Done(Ok((out, 2)))));
        assert!(
            a.log.last().unwrap().text.contains("Exported 2 rows"),
            "logged"
        );
        let _task = a.update(Message::Export(ExportEvent::Done(Err("disk full".into()))));
        assert!(a.notice.as_deref().unwrap().contains("disk full"), "shown");
        let _task = a.update(Message::Export(ExportEvent::Copy(id)));
        let copied = tsv(&a.table(id).unwrap().dataset, COPY_LIMIT).map(|(t, n)| (t, n as u64, 2));
        let _task = a.update(Message::Export(ExportEvent::Copied(copied)));
        assert!(
            a.log.last().unwrap().text.starts_with("Copied 2 rows as"),
            "{}",
            a.log.last().unwrap().text
        );
        let _task = a.update(Message::Export(ExportEvent::Copied(Ok((
            String::new(),
            1,
            5,
        )))));
        assert!(
            a.log.last().unwrap().text.contains("the first of 5"),
            "partial"
        );
        let _task = a.update(Message::Export(ExportEvent::Copied(Err("gone".into()))));
        assert!(a.notice.as_deref().unwrap().contains("gone"), "failed");
        let _task = a.update(Message::Export(ExportEvent::Copy(999)));
    }
}
