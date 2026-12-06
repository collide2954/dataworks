// SPDX-License-Identifier: Apache-2.0
//! The workspace file tree.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use dataworks_data::Format;

/// Upper bound on scanned entries, so huge folders never stall startup.
const MAX_ENTRIES: usize = 5_000;
/// Maximum folder depth scanned.
const MAX_DEPTH: usize = 6;

/// One file or folder in the tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Node {
    pub path: PathBuf,
    pub name: String,
    pub depth: usize,
    pub is_dir: bool,
    pub format: Option<Format>,
}

/// What tells one version of a file from the next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Stamp {
    len: u64,
    modified: Option<SystemTime>,
}

impl Stamp {
    /// The stamp of the file at `path` now.
    pub(crate) fn of(path: &Path) -> Self {
        let meta = std::fs::metadata(path).ok();
        Self {
            len: meta.as_ref().map_or(0, std::fs::Metadata::len),
            modified: meta.and_then(|m| m.modified().ok()),
        }
    }
}

/// A [`Stamp`] per file.
pub(crate) type Stamps = HashMap<PathBuf, Stamp>;

/// Files added or modified between `old` and `new`, and files removed.
pub(crate) fn changes(old: &Stamps, new: &Stamps) -> (HashSet<PathBuf>, Vec<PathBuf>) {
    let changed = new
        .iter()
        .filter(|(p, s)| old.get(*p) != Some(s))
        .map(|(p, _)| p.clone())
        .collect();
    let mut removed: Vec<PathBuf> = old
        .keys()
        .filter(|p| !new.contains_key(*p))
        .cloned()
        .collect();
    removed.sort();
    (changed, removed)
}

/// A scanned workspace folder.
#[derive(Debug, Clone, Default)]
pub(crate) struct Explorer {
    pub root: Option<PathBuf>,
    /// Where the root is, as the root row shows it: `~/code/project`.
    pub location: String,
    /// The root folder's name.
    title: String,
    nodes: Vec<Node>,
    expanded: HashSet<PathBuf>,
}

impl Explorer {
    /// Scans `root`, expanding the top-level folders.
    pub(crate) fn scan(root: &Path) -> Self {
        let mut nodes = Vec::new();
        walk(root, 0, &mut nodes);
        // The root row starts open, as do the top-level folders.
        let expanded = nodes
            .iter()
            .filter(|n| n.is_dir && n.depth == 0)
            .map(|n| n.path.clone())
            .chain([root.to_path_buf()])
            .collect();
        Self {
            root: Some(root.to_path_buf()),
            // Absolute, so `-w .` reads as the folder's real place.
            location: crate::view::welcome::tilde(
                &std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf()),
            ),
            title: root
                .file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
            nodes,
            expanded,
        }
    }

    /// Takes the tree of a later scan of the same folder, keeping which
    /// folders are expanded; new top-level folders start expanded. Returns
    /// whether the tree changed.
    pub(crate) fn refresh(&mut self, scanned: Self) -> bool {
        if scanned.nodes == self.nodes {
            return false;
        }
        let known: HashSet<&Path> = self.nodes.iter().map(|n| n.path.as_path()).collect();
        let added: Vec<PathBuf> = scanned
            .nodes
            .iter()
            .filter(|n| n.is_dir && n.depth == 0 && !known.contains(n.path.as_path()))
            .map(|n| n.path.clone())
            .collect();
        self.expanded.extend(added);
        self.nodes = scanned.nodes;
        true
    }

    /// Size and modification time of every scanned file, to tell which
    /// changed between scans.
    pub(crate) fn stamps(&self) -> Stamps {
        self.files()
            .map(|n| (n.path.clone(), Stamp::of(&n.path)))
            .collect()
    }

    /// Display name of the workspace.
    pub(crate) fn name(&self) -> String {
        if self.root.is_none() || self.title.is_empty() {
            return "No folder".to_owned();
        }
        self.title.clone()
    }

    /// The root folder's name, as its row shows it.
    pub(crate) fn root_name(&self) -> &str {
        &self.title
    }

    /// Expands or collapses a folder.
    pub(crate) fn toggle(&mut self, dir: &Path) {
        if !self.expanded.remove(dir) {
            self.expanded.insert(dir.to_path_buf());
        }
    }

    /// Closes every folder but the root.
    pub(crate) fn collapse_all(&mut self) {
        let root = self.root.clone();
        self.expanded.retain(|p| Some(p) == root.as_ref());
    }

    /// Whether `dir` is expanded.
    pub(crate) fn is_expanded(&self, dir: &Path) -> bool {
        self.expanded.contains(dir)
    }

    /// Every scanned file (not folders), in tree order.
    pub(crate) fn files(&self) -> impl Iterator<Item = &Node> {
        self.nodes.iter().filter(|n| !n.is_dir)
    }

    /// `path` relative to the workspace root, with `/` separators.
    pub(crate) fn relative(&self, path: &Path) -> String {
        let rel = self
            .root
            .as_deref()
            .and_then(|r| path.strip_prefix(r).ok())
            .unwrap_or(path);
        rel.components()
            .map(|c| c.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/")
    }

    /// Nodes to display: children of collapsed folders are hidden. A
    /// non-empty `filter` instead shows every file whose name matches.
    pub(crate) fn visible(&self, filter: &str) -> Vec<&Node> {
        let filter = filter.trim().to_lowercase();
        if !filter.is_empty() {
            return self
                .nodes
                .iter()
                .filter(|n| !n.is_dir && n.name.to_lowercase().contains(&filter))
                .collect();
        }
        let mut out = Vec::new();
        let mut hidden_below: Option<usize> = None;
        for n in &self.nodes {
            if hidden_below.is_some_and(|d| n.depth > d) {
                continue;
            }
            hidden_below = (n.is_dir && !self.is_expanded(&n.path)).then_some(n.depth);
            out.push(n);
        }
        out
    }
}

fn walk(dir: &Path, depth: usize, out: &mut Vec<Node>) {
    if depth > MAX_DEPTH || out.len() >= MAX_ENTRIES {
        return;
    }
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = read
        .flatten()
        .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
        .map(|e| (e.path(), e.file_type().is_ok_and(|t| t.is_dir())))
        .filter(|(p, is_dir)| !is_dir || !is_ignored_dir(p))
        .collect();
    entries.sort_by(|(a, ad), (b, bd)| bd.cmp(ad).then_with(|| a.file_name().cmp(&b.file_name())));
    for (path, is_dir) in entries {
        if out.len() >= MAX_ENTRIES {
            return;
        }
        let name = path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let format = if is_dir {
            None
        } else {
            Format::from_path(&path)
        };
        out.push(Node {
            path: path.clone(),
            name,
            depth,
            is_dir,
            format,
        });
        if is_dir {
            walk(&path, depth + 1, out);
        }
    }
}

fn is_ignored_dir(p: &Path) -> bool {
    matches!(
        p.file_name().and_then(|n| n.to_str()),
        Some("target" | "node_modules" | "__pycache__" | ".pixi")
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn fixture() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        fs::create_dir_all(d.path().join("data/raw")).unwrap();
        fs::create_dir_all(d.path().join("target")).unwrap();
        fs::write(d.path().join("data/a.csv"), "x\n1\n").unwrap();
        fs::write(d.path().join("data/raw/b.parquet"), "").unwrap();
        fs::write(d.path().join("readme.md"), "").unwrap();
        fs::write(d.path().join(".hidden"), "").unwrap();
        fs::write(d.path().join("pixi.toml"), "").unwrap();
        d
    }

    #[test]
    fn scans_sorted_and_filtered() {
        let d = fixture();
        let e = Explorer::scan(d.path());
        assert_eq!(
            e.name(),
            d.path().file_name().unwrap().to_string_lossy(),
            "name"
        );
        let names: Vec<_> = e.visible("").iter().map(|n| n.name.as_str()).collect();
        assert_eq!(
            names,
            ["data", "raw", "a.csv", "pixi.toml", "readme.md"],
            "dirs first, hidden skipped"
        );
        let csv = e
            .visible("")
            .into_iter()
            .find(|n| n.name == "a.csv")
            .unwrap();
        assert_eq!(csv.format, Some(Format::Csv), "format detected");
        assert_eq!(csv.depth, 1, "depth");
        assert_eq!(e.files().count(), 4, "files only");
        assert_eq!(e.relative(&csv.path), "data/a.csv", "relative path");
        assert_eq!(
            Explorer::default().relative(Path::new("x/y")),
            "x/y",
            "no root: unchanged"
        );
    }

    #[test]
    fn expand_collapse_and_search() {
        let d = fixture();
        let mut e = Explorer::scan(d.path());
        let raw = d.path().join("data/raw");
        assert!(e.is_expanded(d.path()), "the root row starts open");
        assert!(!e.is_expanded(&raw), "nested folders start collapsed");
        e.toggle(&raw);
        assert!(
            e.visible("").iter().any(|n| n.name == "b.parquet"),
            "expanded shows children"
        );
        e.toggle(&d.path().join("data"));
        assert_eq!(e.visible("").len(), 3, "collapsed parent hides subtree");
        let hits: Vec<_> = e.visible("PARQ").iter().map(|n| n.name.clone()).collect();
        assert_eq!(
            hits,
            ["b.parquet"],
            "search ignores collapse state and case"
        );
    }

    #[test]
    fn refreshes_and_tells_changes() {
        let d = fixture();
        let mut e = Explorer::scan(d.path());
        let before = e.stamps();
        assert_eq!(before.len(), 4, "a stamp per file");
        e.toggle(&d.path().join("data"));
        assert!(!e.refresh(Explorer::scan(d.path())), "nothing changed");

        fs::create_dir(d.path().join("models")).unwrap();
        fs::write(d.path().join("models/m.csv"), "y\n2\n").unwrap();
        fs::write(d.path().join("data/a.csv"), "x\n1\n2\n").unwrap();
        fs::remove_file(d.path().join("readme.md")).unwrap();
        assert!(e.refresh(Explorer::scan(d.path())), "tree changed");
        assert!(!e.is_expanded(&d.path().join("data")), "collapsed kept");
        assert!(e.is_expanded(&d.path().join("models")), "new folder open");
        let (changed, removed) = changes(&before, &e.stamps());
        let mut changed: Vec<_> = changed.into_iter().collect();
        changed.sort();
        assert_eq!(
            changed,
            [d.path().join("data/a.csv"), d.path().join("models/m.csv")],
            "modified and added"
        );
        assert_eq!(removed, [d.path().join("readme.md")], "removed");
    }

    #[test]
    fn empty_and_missing_roots() {
        let e = Explorer::default();
        assert_eq!(e.name(), "No folder", "placeholder name");
        assert!(e.visible("").is_empty(), "no nodes");
        let missing = Explorer::scan(Path::new("/definitely/not/here"));
        assert!(missing.visible("").is_empty(), "unreadable root is empty");
    }
}
