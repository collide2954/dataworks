// SPDX-License-Identifier: Apache-2.0
//! Hover previews: rest the pointer on a data file in the Project tree and
//! a card shows its size, rows, columns and first rows; rest it on an
//! editor tab and the card says what the tab holds. Settings can turn them
//! off (Appearance, Hover previews).
//!
//! A file is read the first time the pointer reaches it, in the
//! background; the card shows what is known until then. A file that
//! changes on disk is read again on the next hover.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use dataworks_data::{Column, Dataset};
use iced::Task;

use super::{App, Message, blocking};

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
        }
    }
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
