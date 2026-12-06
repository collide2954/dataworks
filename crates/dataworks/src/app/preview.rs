// SPDX-License-Identifier: Apache-2.0
//! Hover previews: rest the pointer on a data file in the Project tree and
//! a card shows its size, rows, columns and first rows; rest it on an
//! editor tab and the card says what the tab holds. Settings can turn them
//! off (Appearance, Hover previews).
//!
//! A file is read the first time the pointer reaches it, in the
//! background; the card shows what is known until then. A file that
//! changes on disk is read again on the next hover.
//!
//! In a grid, a column header's card summarizes the column (nulls,
//! distinct values, range or most frequent values), profiled the first time
//! the pointer rests on it; a cell whose value is cut off shows it whole.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use std::sync::Arc;

use dataworks_data::{Column, ColumnProfile, Dataset};
use dataworks_ui::grid::Hover;
use iced::Task;

use super::{App, Message, TabId, blocking};

/// How long the pointer rests before a card shows.
pub(crate) const DELAY: Duration = Duration::from_millis(600);

/// Rows a file's card shows.
pub(crate) const ROWS: usize = 3;

/// What a data file holds, for its card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FilePreview {
    /// The file's size on disk.
    pub bytes: u64,
    pub rows: u64,
    pub columns: Vec<Column>,
    /// The first [`ROWS`] rows, as the grid shows them.
    pub head: Vec<Vec<String>>,
}

/// Hover preview events.
#[derive(Debug, Clone)]
pub(crate) enum PreviewEvent {
    /// The pointer reached a data file in the Project tree.
    Hover(PathBuf),
    Loaded(PathBuf, Result<FilePreview, String>),
    /// The pointer moved onto a header or cut-off cell of a grid, or off.
    Grid(TabId, Option<Hover>),
    /// A column of the dataset at an address was profiled.
    Summarized(TabId, usize, usize, Result<ColumnProfile, String>),
}

/// The column summaries of one table's dataset.
#[derive(Debug, Clone, Default)]
pub(crate) struct Summaries {
    columns: HashMap<usize, Result<ColumnProfile, String>>,
    profiling: HashSet<usize>,
}

impl Summaries {
    /// The summary of column `index`, once profiled.
    pub(crate) fn get(&self, index: usize) -> Option<&Result<ColumnProfile, String>> {
        self.columns.get(&index)
    }
}

/// An address naming a dataset, so a summary of one replaced since is
/// dropped.
fn address(dataset: &Arc<Dataset>) -> usize {
    Arc::as_ptr(dataset).addr()
}

/// The previews read so far.
#[derive(Debug, Default)]
pub(crate) struct Previews {
    files: HashMap<PathBuf, Result<FilePreview, String>>,
    reading: HashSet<PathBuf>,
}

impl Previews {
    /// The preview of `path`, once read.
    pub(crate) fn file(&self, path: &Path) -> Option<&Result<FilePreview, String>> {
        self.files.get(path)
    }

    /// Forgets `path`, which changed on disk.
    pub(crate) fn forget(&mut self, path: &Path) {
        self.files.remove(path);
    }
}

/// Reads what the card of the data file at `path` shows.
pub(crate) fn read(path: &Path) -> Result<FilePreview, String> {
    let dataset = Dataset::open(path).map_err(|e| e.to_string())?;
    let page = dataset.page(0, ROWS).map_err(|e| e.to_string())?;
    let head = (0..dataset.row_count().min(ROWS as u64))
        .filter_map(|i| page.row(i))
        .map(|row| {
            row.iter()
                .map(|cell| cell.as_deref().unwrap_or("").to_owned())
                .collect()
        })
        .collect();
    Ok(FilePreview {
        bytes: dataset.byte_size(),
        rows: dataset.row_count(),
        columns: dataset.columns().to_vec(),
        head,
    })
}

impl App {
    pub(super) fn preview_event(&mut self, event: PreviewEvent) -> Task<Message> {
        match event {
            PreviewEvent::Hover(path) => {
                if !self.shown_settings().previews
                    || self.previews.files.contains_key(&path)
                    || !self.previews.reading.insert(path.clone())
                {
                    return Task::none();
                }
                let key = path.clone();
                Task::perform(blocking(move || read(&path)), move |r| {
                    Message::Preview(PreviewEvent::Loaded(key, r))
                })
            }
            PreviewEvent::Loaded(path, result) => {
                self.previews.reading.remove(&path);
                self.previews.files.insert(path, result);
                Task::none()
            }
            PreviewEvent::Grid(id, hover) => self.grid_hover(id, hover),
            PreviewEvent::Summarized(id, column, at, result) => {
                if let Some(t) = self.table_mut(id)
                    && address(&t.dataset) == at
                {
                    t.summaries.profiling.remove(&column);
                    t.summaries.columns.insert(column, result);
                }
                Task::none()
            }
        }
    }

    /// Keeps what the pointer rests on in grid `id`, and profiles a header's
    /// column the first time.
    fn grid_hover(&mut self, id: TabId, hover: Option<Hover>) -> Task<Message> {
        let on = self.shown_settings().previews;
        let Some(t) = self.table_mut(id) else {
            return Task::none();
        };
        t.hover = hover.filter(|_| on);
        let Some(Hover::Header(column)) = t.hover else {
            return Task::none();
        };
        if t.summaries.columns.contains_key(&column) || !t.summaries.profiling.insert(column) {
            return Task::none();
        }
        let ds = Arc::clone(&t.dataset);
        let at = address(&ds);
        Task::perform(
            blocking(move || ds.profile(column).map_err(|e| e.to_string())),
            move |r| Message::Preview(PreviewEvent::Summarized(id, column, at, r)),
        )
    }
}

/// Profiles column `column` of table `id` at once, as a hover would in the
/// background.
#[cfg(test)]
pub(crate) fn summarize_now(app: &mut App, id: TabId, column: usize) {
    let t = app.table(id).expect("a table");
    let at = address(&t.dataset);
    let result = t.dataset.profile(column).map_err(|e| e.to_string());
    let _task = app.update(Message::Preview(PreviewEvent::Summarized(
        id, column, at, result,
    )));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::{app, workspace};
    use crate::args::Args;

    #[test]
    fn reads_a_file_once_until_it_changes() {
        let dir = workspace();
        let path = dir.path().join("t.csv");
        let mut a = app(Args {
            workspace: Some(dir.path().into()),
            ..Args::default()
        });
        let _task = a.update(Message::Preview(PreviewEvent::Hover(path.clone())));
        assert!(a.previews.reading.contains(&path), "reading");
        let again = a.preview_event(PreviewEvent::Hover(path.clone()));
        assert_eq!(again.units(), 0, "one read at a time");
        let preview = read(&path).unwrap();
        assert_eq!(
            preview.head.len(),
            usize::try_from(preview.rows).map_or(ROWS, |n| n.min(ROWS)),
            "first rows"
        );
        assert_eq!(preview.head[0].len(), preview.columns.len(), "every column");
        assert!(preview.bytes > 0, "size");
        let _task = a.update(Message::Preview(PreviewEvent::Loaded(
            path.clone(),
            Ok(preview.clone()),
        )));
        assert_eq!(a.previews.file(&path), Some(&Ok(preview)), "kept");
        assert_eq!(
            a.preview_event(PreviewEvent::Hover(path.clone())).units(),
            0,
            "not read again"
        );
        a.previews.forget(&path);
        assert!(a.previews.file(&path).is_none(), "forgotten");
        assert!(read(&dir.path().join("missing.csv")).is_err(), "missing");
    }

    #[test]
    fn summarizes_columns_under_the_pointer() {
        let dir = workspace();
        let mut a = app(Args {
            workspace: Some(dir.path().into()),
            ..Args::default()
        });
        let id = crate::app::tests::open_now(&mut a, dir.path().join("t.csv"));
        let hover = |a: &mut App, h| a.preview_event(PreviewEvent::Grid(id, h));
        assert_eq!(
            hover(&mut a, Some(Hover::Cell(0, 0))).units(),
            0,
            "cells: nothing to read"
        );
        assert_eq!(a.table(id).unwrap().hover, Some(Hover::Cell(0, 0)), "kept");
        assert_eq!(hover(&mut a, Some(Hover::Header(1))).units(), 1, "profiled");
        assert_eq!(
            hover(&mut a, Some(Hover::Header(1))).units(),
            0,
            "once at a time"
        );
        // A summary of a dataset replaced since is dropped.
        let _task = a.update(Message::Preview(PreviewEvent::Summarized(
            id,
            1,
            0,
            Err("stale".into()),
        )));
        assert!(a.table(id).unwrap().summaries.get(1).is_none(), "stale");
        summarize_now(&mut a, id, 1);
        let summary = a.table(id).unwrap().summaries.get(1).cloned();
        assert!(
            matches!(summary, Some(Ok(ref p)) if p.distinct == Some(7)),
            "{summary:?}"
        );
        assert_eq!(
            hover(&mut a, Some(Hover::Header(1))).units(),
            0,
            "not again"
        );
        let _task = hover(&mut a, None);
        assert_eq!(a.table(id).unwrap().hover, None, "left");
        a.settings.previews = false;
        let _task = hover(&mut a, Some(Hover::Header(0)));
        assert_eq!(a.table(id).unwrap().hover, None, "turned off");
        let _task = a.preview_event(PreviewEvent::Grid(999, None));
    }

    #[test]
    fn can_be_turned_off() {
        let dir = workspace();
        let mut a = app(Args {
            workspace: Some(dir.path().into()),
            ..Args::default()
        });
        a.settings.previews = false;
        let path = dir.path().join("t.csv");
        let _task = a.update(Message::Preview(PreviewEvent::Hover(path)));
        assert!(a.previews.reading.is_empty(), "nothing read");
    }
}
