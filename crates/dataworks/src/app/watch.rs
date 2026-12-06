// SPDX-License-Identifier: Apache-2.0
//! Keeping the project in step with its folder, which other programs change
//! too. A light scan runs every couple of seconds on a background thread (the
//! tree is capped at a few thousand entries, so a scan is a few stat calls),
//! and only what changed is reloaded: the tree, open tabs, the search index
//! and the SQL views. Polling, unlike OS file events, behaves the same on
//! every platform and on network drives.

use std::time::Duration;

use dataworks_sql::names::is_database;
use iced::Task;

use super::{App, IndexedFile, Level, Message, TabContent, blocking, load};
use crate::explorer::{self, Explorer, Stamp, Stamps};

/// How often the folder is scanned.
pub(crate) const POLL: Duration = Duration::from_secs(2);

/// A scan of the project folder.
#[derive(Debug, Clone)]
pub(crate) struct Scan {
    explorer: Explorer,
    stamps: Stamps,
}

/// Watching the project folder.
#[derive(Debug, Clone)]
pub(crate) enum WatchEvent {
    /// Time to scan again.
    Poll,
    /// A scan finished.
    Scanned(Box<Scan>),
    /// A scan stopped short.
    Failed(String),
}

/// What the last scan saw, and whether one is running.
#[derive(Debug, Default)]
pub(super) struct Watcher {
    stamps: Stamps,
    scanning: bool,
}

impl Watcher {
    /// Records that `path` was written by the app, so the next scan does
    /// not report it as changed. Files outside the project are ignored.
    pub(super) fn wrote(&mut self, path: &std::path::Path, stamp: Stamp) {
        if let Some(s) = self.stamps.get_mut(path) {
            *s = stamp;
        }
    }

    pub(super) const fn new(stamps: Stamps) -> Self {
        Self {
            stamps,
            scanning: false,
        }
    }
}

/// The files of `explorer`, for Search Everywhere.
pub(super) fn indexed_files(explorer: &Explorer) -> Vec<IndexedFile> {
    explorer
        .files()
        .map(|n| IndexedFile {
            path: n.path.clone(),
            name: n.name.clone(),
            relative: explorer.relative(n.path.parent().unwrap_or(&n.path)),
        })
        .collect()
}

impl App {
    /// Whether the project folder is watched: a project is open and the
    /// window is not capturing a screenshot, which must not change.
    pub(crate) const fn is_watching(&self) -> bool {
        self.explorer.root.is_some() && self.welcome.is_none() && self.screenshot.is_none()
    }

    pub(super) fn watch_event(&mut self, event: WatchEvent) -> Task<Message> {
        match event {
            WatchEvent::Poll => self.poll(),
            WatchEvent::Scanned(scan) => self.rescanned(*scan),
            WatchEvent::Failed(e) => {
                self.watcher.scanning = false;
                self.log(Level::Error, format!("Scanning the project failed: {e}"));
                Task::none()
            }
        }
    }

    /// Scans the folder in the background, unless a scan is running.
    pub(super) fn poll(&mut self) -> Task<Message> {
        let Some(root) = self.explorer.root.clone() else {
            return Task::none();
        };
        if self.watcher.scanning || !self.is_watching() {
            return Task::none();
        }
        self.watcher.scanning = true;
        Task::perform(
            blocking(move || {
                let explorer = Explorer::scan(&root);
                let stamps = explorer.stamps();
                Ok(Box::new(Scan { explorer, stamps }))
            }),
            |r| Message::Watch(r.map_or_else(WatchEvent::Failed, WatchEvent::Scanned)),
        )
    }

    /// Applies a scan: what changed since the last one is reloaded.
    fn rescanned(&mut self, scan: Scan) -> Task<Message> {
        self.watcher.scanning = false;
        if scan.explorer.root != self.explorer.root {
            return Task::none();
        }
        if self.explorer.refresh(scan.explorer) {
            self.files = indexed_files(&self.explorer);
        }
        let (changed, removed) = explorer::changes(&self.watcher.stamps, &scan.stamps);
        self.watcher.stamps = scan.stamps;
        for path in changed.iter().chain(&removed) {
            self.previews.forget(path);
        }
        if changed.is_empty() && removed.is_empty() {
            return Task::none();
        }
        let count = changed.len() + removed.len();
        self.log(
            Level::Info,
            format!(
                "{count} file{} changed on disk",
                if count == 1 { "" } else { "s" }
            ),
        );
        let mut tasks: Vec<Task<Message>> = self
            .tabs
            .iter()
            .filter(|t| {
                changed.contains(&t.path)
                    && matches!(
                        t.content,
                        TabContent::Table(_) | TabContent::Document(_) | TabContent::Failed(_)
                    )
            })
            .map(|t| {
                let (id, path) = (t.id, t.path.clone());
                Task::perform(blocking(move || load(&path)), move |r| {
                    Message::Opened(id, r)
                })
            })
            .collect();
        let pixi = |p: &std::path::PathBuf| {
            p.parent() == self.explorer.root.as_deref()
                && p.file_name()
                    .is_some_and(|n| n == "pixi.toml" || n == dataworks_env::LOCK_FILE)
        };
        if changed.iter().chain(&removed).any(pixi) {
            tasks.push(self.reload_pixi());
        }
        let is_data = |p: &std::path::PathBuf| {
            dataworks_data::Format::from_path(p).is_some() || is_database(p)
        };
        if changed.iter().chain(&removed).any(is_data) {
            tasks.push(self.index_columns());
            tasks.push(self.resync_sql(changed));
        }
        Task::batch(tasks)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::fs;
    use std::path::PathBuf;

    use super::*;
    use crate::app::sql::{SqlEvent, resync, start, state_dir};
    use crate::app::tests::{app, open_now, workspace};
    use crate::args::Args;

    /// Scans now, as the poll would in the background.
    fn rescan(a: &mut App) -> Task<Message> {
        let explorer = Explorer::scan(a.explorer.root.as_deref().unwrap());
        let stamps = explorer.stamps();
        a.update(Message::Watch(WatchEvent::Scanned(Box::new(Scan {
            explorer,
            stamps,
        }))))
    }

    fn views(a: &App) -> Vec<&str> {
        a.sql.views.iter().map(|v| v.name.as_str()).collect()
    }

    #[test]
    fn changes_on_disk_reach_the_project() {
        let d = workspace();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        assert!(a.is_watching(), "a project is watched");
        let files = a.data_files();
        let started = start(&state_dir(Some(d.path())), &files);
        let _task = a.update(Message::Sql(SqlEvent::Started(started)));
        assert_eq!(views(&a), ["t"], "one view");
        let table = open_now(&mut a, d.path().join("t.csv"));

        let _task = a.update(Message::Watch(WatchEvent::Poll));
        assert!(a.watcher.scanning, "scan running");
        let _task = a.update(Message::Watch(WatchEvent::Poll));
        let _task = rescan(&mut a);
        assert!(!a.watcher.scanning, "scan done");
        let lines = a.log.len();
        let _task = rescan(&mut a);
        assert_eq!(a.log.len(), lines, "nothing changed, nothing logged");

        fs::write(d.path().join("u.csv"), "k\n1\n").unwrap();
        fs::write(d.path().join("t.csv"), "id,g,h\n1,2,3\n").unwrap();
        fs::remove_file(d.path().join("notes.md")).unwrap();
        let _task = rescan(&mut a);
        assert!(
            a.log.last().unwrap().text.starts_with("3 files changed"),
            "logged: {}",
            a.log.last().unwrap().text
        );
        let names: Vec<&str> = a.files.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["t.csv", "u.csv"], "search index follows the tree");

        // What the refresh tasks do, done here.
        let changed: HashSet<PathBuf> = [d.path().join("t.csv"), d.path().join("u.csv")].into();
        let engine = a.sql_engine_for_tests().unwrap();
        let old = a.sql.views.clone();
        let done = resync(&engine, &old, &a.data_files(), &changed);
        let _task = a.update(Message::Sql(SqlEvent::Resynced(done)));
        assert_eq!(views(&a), ["t", "u"], "new file registered");
        assert!(
            a.sql.tables.iter().any(|t| t == "u"),
            "completion knows the new view"
        );
        let _task = a.update(Message::Opened(table, load(&d.path().join("t.csv"))));
        match &a.tab(table).unwrap().content {
            TabContent::Table(t) => assert_eq!(t.dataset.columns().len(), 3, "reloaded"),
            other => panic!("expected a table, got {other:?}"),
        }

        fs::remove_file(d.path().join("u.csv")).unwrap();
        let _task = rescan(&mut a);
        let old = a.sql.views.clone();
        let done = resync(&engine, &old, &a.data_files(), &HashSet::new());
        let _task = a.update(Message::Sql(SqlEvent::Resynced(done)));
        assert_eq!(views(&a), ["t"], "removed file dropped");
        let _task = a.update(Message::Sql(SqlEvent::Resynced(Err("x".into()))));
        assert!(
            a.log.last().unwrap().text.contains("not refreshed"),
            "error logged"
        );
        let _task = a.update(Message::Watch(WatchEvent::Failed("gone".into())));
        assert!(
            a.log.last().unwrap().text.contains("gone"),
            "scan error logged"
        );

        // A scan of another folder (the project changed meanwhile) is dropped.
        let other = tempfile::tempdir().unwrap();
        let explorer = Explorer::scan(other.path());
        let stamps = explorer.stamps();
        let _task = a.update(Message::Watch(WatchEvent::Scanned(Box::new(Scan {
            explorer,
            stamps,
        }))));
        assert_eq!(a.files.len(), 1, "ignored");
    }

    #[test]
    fn nothing_to_watch_without_a_project() {
        let mut a = app(Args::default());
        assert!(!a.is_watching(), "no folder");
        let _task = a.update(Message::Watch(WatchEvent::Poll));
        assert!(!a.watcher.scanning, "no scan");
        let d = workspace();
        let mut shot = app(Args {
            workspace: Some(d.path().into()),
            screenshot: Some(d.path().join("s.png")),
            ..Args::default()
        });
        let _task = shot.update(Message::Watch(WatchEvent::Poll));
        assert!(!shot.watcher.scanning, "screenshots stay still");
    }
}
