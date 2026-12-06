// SPDX-License-Identifier: Apache-2.0
//! Find in Files (Ctrl+Shift+F): plain-text search through the project's
//! text files.
//!
//! The files are read once when the popup opens (open documents with their
//! unsaved edits); each keystroke then searches the text in memory, which
//! takes a few milliseconds for a typical project.

use std::fs::File;
use std::io::Read as _;
use std::ops::Range;
use std::path::{Path, PathBuf};

/// Files larger than this are not searched: they are data, not code.
pub(crate) const MAX_FILE: u64 = 2 * 1024 * 1024;
/// The most matches shown; the count says when there are more.
pub(crate) const MAX_MATCHES: usize = 500;

/// A file's text to search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Source {
    pub path: PathBuf,
    /// Its path in the project, for display.
    pub relative: String,
    pub text: String,
}

/// A line with matches on it, listed once however many it has, as in
/// JetBrains IDEs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Match {
    /// Which source it is in.
    pub source: usize,
    /// Its line, 0-based.
    pub line: usize,
    /// The bytes of each match on the line, in order; never empty.
    pub marks: Vec<Range<usize>>,
    /// The whole line, without its line break.
    pub text: String,
}

/// What a search found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Found {
    /// The lines that matched.
    pub matches: Vec<Match>,
    /// How many matches there are on them.
    pub count: usize,
    /// How many files matched.
    pub files: usize,
    /// Whether matches were left out after [`MAX_MATCHES`].
    pub more: bool,
}

/// Whether a file with this name is searched: tables are left to the grid
/// and Search Everywhere.
pub(crate) fn searchable(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    !matches!(
        ext.as_str(),
        "csv"
            | "tsv"
            | "parquet"
            | "arrow"
            | "feather"
            | "ipc"
            | "duckdb"
            | "sqlite"
            | "db"
            | "xlsx"
            | "png"
            | "jpg"
            | "jpeg"
            | "gif"
            | "ico"
            | "icns"
            | "pdf"
            | "zip"
            | "gz"
    )
}

/// Reads `path` if it is small text: not too large, no NUL bytes, UTF-8.
pub(crate) fn read_text(path: &Path) -> Option<String> {
    let file = File::open(path).ok()?;
    if file.metadata().ok()?.len() > MAX_FILE {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(MAX_FILE).read_to_end(&mut bytes).ok()?;
    if bytes.iter().take(8000).any(|b| *b == 0) {
        return None;
    }
    String::from_utf8(bytes).ok()
}

/// The sources for `files` (path and display path), taking the text of
/// `open` documents in place of what is on disk.
pub(crate) fn sources(files: &[(PathBuf, String)], open: &[(PathBuf, String)]) -> Vec<Source> {
    files
        .iter()
        .filter(|(path, _)| searchable(path))
        .filter_map(|(path, relative)| {
            let text = open
                .iter()
                .find(|(p, _)| p == path)
                .map(|(_, t)| t.clone())
                .or_else(|| read_text(path))?;
            Some(Source {
                path: path.clone(),
                relative: relative.clone(),
                text,
            })
        })
        .collect()
}

/// The matches of `query` in `sources`, in file then line order. Case is
/// ignored for ASCII letters unless `match_case`.
pub(crate) fn find(sources: &[Source], query: &str, match_case: bool) -> Found {
    let mut found = Found::default();
    if query.is_empty() {
        return found;
    }
    let needle = if match_case {
        query.to_owned()
    } else {
        query.to_ascii_lowercase()
    };
    for (s, source) in sources.iter().enumerate() {
        let mut in_file = false;
        for (n, line) in source.text.lines().enumerate() {
            // Lowering ASCII keeps byte positions where they are.
            let hay = if match_case {
                std::borrow::Cow::Borrowed(line)
            } else {
                std::borrow::Cow::Owned(line.to_ascii_lowercase())
            };
            let mut marks = Vec::new();
            for (start, _) in hay.match_indices(needle.as_str()) {
                if found.count == MAX_MATCHES {
                    found.more = true;
                    break;
                }
                found.count += 1;
                marks.push(start..start + needle.len());
            }
            if !marks.is_empty() {
                in_file = true;
                found.matches.push(Match {
                    source: s,
                    line: n,
                    marks,
                    text: line.to_owned(),
                });
            }
            if found.more {
                found.files += 1;
                return found;
            }
        }
        found.files += usize::from(in_file);
    }
    found
}

#[cfg(test)]
#[allow(
    clippy::single_range_in_vec_init,
    reason = "a list of marks that holds one"
)]
mod tests {
    use super::*;

    fn source(name: &str, text: &str) -> Source {
        Source {
            path: PathBuf::from(name),
            relative: name.to_owned(),
            text: text.to_owned(),
        }
    }

    #[test]
    fn finds_every_match_in_order() {
        let sources = [
            source("a.py", "fare = 1\nprint(fare, FARE)\n"),
            source("b.sql", "SELECT fare_usd FROM trips;\n"),
            source("c.md", "nothing here\n"),
        ];
        let f = find(&sources, "fare", false);
        assert_eq!(f.files, 2);
        assert_eq!(f.count, 4);
        let at: Vec<_> = f
            .matches
            .iter()
            .map(|m| (m.source, m.line, m.marks.clone()))
            .collect();
        assert_eq!(
            at,
            vec![
                (0, 0, vec![0..4]),
                (0, 1, vec![6..10, 12..16]),
                (1, 0, vec![7..11])
            ],
            "one row a line, each match marked"
        );
        assert_eq!(f.matches[1].text, "print(fare, FARE)");
        let exact = find(&sources, "FARE", true);
        assert_eq!(exact.count, 1, "match case");
        assert!(find(&sources, "", false).matches.is_empty(), "empty query");
        let unicode = [source("u.md", "Größe größe ÖL\n")];
        let m = &find(&unicode, "größe", false).matches[0].marks;
        assert_eq!(m.len(), 2);
        assert_eq!(&unicode[0].text[m[1].clone()], "größe", "bytes line up");
        assert!(
            find(&unicode, "öl", false).matches.is_empty(),
            "ASCII case only"
        );
    }

    #[test]
    fn stops_at_the_limit() {
        let many = "x\n".repeat(MAX_MATCHES + 10);
        let f = find(&[source("x.txt", &many)], "x", false);
        assert_eq!(f.count, MAX_MATCHES);
        assert_eq!(f.matches.len(), MAX_MATCHES);
        assert!(f.more);
        assert_eq!(f.files, 1);
        let wide = "x".repeat(MAX_MATCHES + 1);
        let f = find(&[source("w.txt", &wide)], "x", false);
        assert_eq!((f.count, f.matches.len()), (MAX_MATCHES, 1), "cut mid-line");
    }

    #[test]
    fn reads_small_text_files_preferring_open_documents() {
        let d = tempfile::tempdir().unwrap();
        let code = d.path().join("a.py");
        let data = d.path().join("t.csv");
        let binary = d.path().join("blob.bin");
        std::fs::write(&code, "on disk\n").unwrap();
        std::fs::write(&data, "a,b\n").unwrap();
        std::fs::write(&binary, b"ab\0cd").unwrap();
        let files: Vec<_> = [&code, &data, &binary]
            .iter()
            .map(|p| {
                (
                    (*p).clone(),
                    p.file_name().unwrap().to_string_lossy().into_owned(),
                )
            })
            .collect();
        let got = sources(&files, &[]);
        assert_eq!(got.len(), 1, "tables and binaries are skipped");
        assert_eq!(got[0].text, "on disk\n");
        let got = sources(&files, &[(code, "edited\n".to_owned())]);
        assert_eq!(got[0].text, "edited\n", "unsaved edits win");
        assert!(read_text(&d.path().join("missing")).is_none());
    }
}
