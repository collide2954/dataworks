// SPDX-License-Identifier: Apache-2.0
//! Export a table (a query result or an open file) to CSV or Parquet:
//! the system save panel picks the file, and its extension the format.

use std::path::PathBuf;
use std::sync::Arc;

use iced::Task;

use super::{App, Level, Message, TabId};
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
                    async move {
                        dataset
                            .export(&path)
                            .map(|()| (path, dataset.row_count()))
                            .map_err(|e| e.to_string())
                    },
                    |done| Message::Export(ExportEvent::Done(done)),
                )
            }
            ExportEvent::To(_, None) => Task::none(),
            ExportEvent::Done(Ok((path, rows))) => {
                self.log(
                    Level::Info,
                    format!("Exported {} rows to {}", thousands(rows), path.display()),
                );
                Task::none()
            }
            ExportEvent::Done(Err(e)) => {
                self.log(Level::Error, format!("Export failed: {e}"));
                Task::none()
            }
        }
    }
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
    }
}
