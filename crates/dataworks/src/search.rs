// SPDX-License-Identifier: Apache-2.0
//! Search Everywhere: fuzzy matching over files, dataset columns and actions.

use std::path::PathBuf;

use dataworks_data::ColumnKind;

use crate::keymap::Command;

/// Which result kinds the popup shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Scope {
    #[default]
    All,
    Files,
    Columns,
    Actions,
}

impl Scope {
    /// Tab order in the popup.
    pub(crate) const ALL: [Self; 4] = [Self::All, Self::Files, Self::Columns, Self::Actions];

    /// Tab label.
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Files => "Files",
            Self::Columns => "Columns",
            Self::Actions => "Actions",
        }
    }

    /// The next tab (Tab key), wrapping around.
    pub(crate) const fn next(self) -> Self {
        match self {
            Self::All => Self::Files,
            Self::Files => Self::Columns,
            Self::Columns => Self::Actions,
            Self::Actions => Self::All,
        }
    }
}

/// A searchable dataset column.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct IndexedColumn {
    pub path: PathBuf,
    pub file: String,
    pub index: usize,
    pub name: String,
    pub kind: ColumnKind,
    pub dtype: String,
}

/// A searchable file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct IndexedFile {
    pub path: PathBuf,
    pub name: String,
    /// Path relative to the workspace, for display.
    pub relative: String,
}

/// What activating a result does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Target {
    File(PathBuf),
    Column { path: PathBuf, index: usize },
    Action(Command),
}

/// One search result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Hit {
    pub target: Target,
    pub title: String,
    /// Shown faintly right after the title, e.g. a column's type.
    pub note: String,
    /// Shown at the right end of the row, e.g. where it is.
    pub detail: String,
    pub section: Scope,
    pub kind: Option<ColumnKind>,
}

/// Results per section in the "All" tab.
pub(crate) const PER_SECTION: usize = 5;
/// Results in a single-kind tab.
pub(crate) const MAX_RESULTS: usize = 40;

/// Scores `candidate` against `query`: `None` if the query's characters do not
/// all appear in order. Higher is better: consecutive matches, matches at word
/// starts and an exact prefix score highest; long candidates score lower.
pub(crate) fn score(query: &str, candidate: &str) -> Option<u32> {
    let q: Vec<char> = query.chars().flat_map(char::to_lowercase).collect();
    if q.is_empty() {
        return Some(0);
    }
    let c: Vec<char> = candidate.chars().collect();
    let (total, _) = best_match(&q, &c)?;
    let prefix = candidate.to_lowercase().starts_with(&query.to_lowercase());
    let bonus = if prefix { 20 } else { 0 };
    let length_penalty = u32::try_from(c.len().min(60)).unwrap_or(60) / 4;
    Some((total + bonus + 100).saturating_sub(length_penalty))
}

/// Greedy matching misses camel humps ("tp" in "tripParquet"), so also try
/// a pass that jumps ahead to word starts, and keep the better result.
fn best_match(q: &[char], c: &[char]) -> Option<(u32, Vec<usize>)> {
    let plain = match_score(q, c, false);
    let humps = match_score(q, c, true);
    match (plain, humps) {
        (Some(a), Some(b)) => Some(if b.0 > a.0 { b } else { a }),
        (a, b) => a.or(b),
    }
}

/// Which characters of `candidate` (by index) `query` matched, as
/// [`score`] counts them, for marking in a result.
pub(crate) fn matched(query: &str, candidate: &str) -> Vec<usize> {
    let q: Vec<char> = query.trim().chars().flat_map(char::to_lowercase).collect();
    let c: Vec<char> = candidate.chars().collect();
    if q.is_empty() {
        return Vec::new();
    }
    // Where the query appears whole, mark that run, at a word start if it
    // can: "tip" in "tips.py" is its first three letters.
    let whole = |i: &usize| (0..q.len()).all(|k| c.get(i + k).is_some_and(|&ch| matches(ch, q[k])));
    let mut runs = (0..c.len()).filter(whole);
    let first = runs.clone().next();
    if let Some(start) = runs.find(|&i| is_word_start(&c, i)).or(first) {
        return (start..start + q.len()).collect();
    }
    // Otherwise the matching in fewest pieces reads best: "tip" in
    // "trips.parquet" is t and ip, not t, i and the p of "parquet".
    let runs = |at: &[usize]| 1 + at.windows(2).filter(|w| w[1] != w[0] + 1).count();
    [match_score(&q, &c, false), match_score(&q, &c, true)]
        .into_iter()
        .flatten()
        .min_by(|a, b| runs(&a.1).cmp(&runs(&b.1)).then(b.0.cmp(&a.0)))
        .map_or_else(Vec::new, |(_, at)| at)
}

fn is_word_start(c: &[char], i: usize) -> bool {
    i == 0 || !c[i - 1].is_alphanumeric() || (c[i].is_uppercase() && c[i - 1].is_lowercase())
}

fn matches(ch: char, want: char) -> bool {
    ch.to_lowercase().eq(std::iter::once(want))
}

/// Scores one left-to-right matching of `q` in `c`, with the indices it
/// matched; `None` if it fails.
fn match_score(q: &[char], c: &[char], prefer_word_starts: bool) -> Option<(u32, Vec<usize>)> {
    let mut total: u32 = 0;
    let mut at = Vec::with_capacity(q.len());
    let mut prev: Option<usize> = None;
    let mut from = 0;
    for want in q {
        let plain = (from..c.len()).find(|&i| matches(c[i], *want))?;
        let i = if prefer_word_starts && !is_word_start(c, plain) {
            (plain..c.len())
                .find(|&i| matches(c[i], *want) && is_word_start(c, i))
                .unwrap_or(plain)
        } else {
            plain
        };
        total += 1;
        if is_word_start(c, i) {
            total += 8;
        }
        if prev.is_some_and(|p| p + 1 == i) {
            total += 5;
        }
        prev = Some(i);
        at.push(i);
        from = i + 1;
    }
    Some((total, at))
}

/// Ranks `items` by `score(query, key(item))`, best first, keeping input order
/// among ties, and truncates to `limit`.
fn rank<T>(
    query: &str,
    items: impl Iterator<Item = T>,
    key: impl Fn(&T) -> &str,
    limit: usize,
) -> Vec<T> {
    let mut scored: Vec<(u32, usize, T)> = items
        .enumerate()
        .filter_map(|(i, item)| score(query, key(&item)).map(|s| (s, i, item)))
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    scored
        .into_iter()
        .take(limit)
        .map(|(_, _, item)| item)
        .collect()
}

/// Everything Search Everywhere can find.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Corpus<'a> {
    pub files: &'a [IndexedFile],
    pub columns: &'a [IndexedColumn],
    pub actions: &'a [Command],
}

/// Results for `query` in `scope`, grouped by section in the "All" tab.
pub(crate) fn search(query: &str, scope: Scope, corpus: Corpus<'_>) -> Vec<Hit> {
    let query = query.trim();
    let limit = if scope == Scope::All {
        PER_SECTION
    } else {
        MAX_RESULTS
    };
    let mut hits = Vec::new();
    if matches!(scope, Scope::All | Scope::Files) {
        hits.extend(
            rank(query, corpus.files.iter(), |f| f.name.as_str(), limit)
                .into_iter()
                .map(|f| Hit {
                    target: Target::File(f.path.clone()),
                    title: f.name.clone(),
                    note: String::new(),
                    detail: f.relative.clone(),
                    section: Scope::Files,
                    kind: None,
                }),
        );
    }
    if matches!(scope, Scope::All | Scope::Columns) {
        hits.extend(
            rank(query, corpus.columns.iter(), |c| c.name.as_str(), limit)
                .into_iter()
                .map(|c| Hit {
                    target: Target::Column {
                        path: c.path.clone(),
                        index: c.index,
                    },
                    title: c.name.clone(),
                    note: c.dtype.clone(),
                    detail: c.file.clone(),
                    section: Scope::Columns,
                    kind: Some(c.kind),
                }),
        );
    }
    if matches!(scope, Scope::All | Scope::Actions) {
        hits.extend(
            rank(query, corpus.actions.iter(), |a| a.label(), limit)
                .into_iter()
                .map(|a| Hit {
                    target: Target::Action(*a),
                    title: a.label().to_owned(),
                    note: String::new(),
                    detail: String::new(),
                    section: Scope::Actions,
                    kind: None,
                }),
        );
    }
    hits
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::Tool;

    #[test]
    fn marks_the_letters_it_matched() {
        assert_eq!(matched("zone", "zones.csv"), [0, 1, 2, 3]);
        assert_eq!(matched("tp", "tripParquet"), [0, 4], "camel humps");
        assert_eq!(matched("tip", "tips.py"), [0, 1, 2], "whole, not humps");
        assert_eq!(matched("usd", "fare_usd"), [5, 6, 7]);
        assert_eq!(matched("tip", "trips.parquet"), [0, 2, 3], "fewest pieces");
        assert_eq!(matched("Id", "trip_id_id"), [5, 6], "case aside");
        assert_eq!(matched("fu", "fare_usd"), [0, 5], "word starts");
        assert_eq!(matched(" ", "fare"), Vec::<usize>::new());
        assert_eq!(matched("xyz", "fare"), Vec::<usize>::new());
    }

    #[test]
    fn scoring_prefers_tight_matches() {
        assert_eq!(score("", "anything"), Some(0), "empty query matches all");
        assert_eq!(score("xyz", "fare_usd"), None, "no match");
        assert_eq!(score("df", "fd"), None, "order matters");
        let prefix = score("fare", "fare_usd").unwrap();
        let inner = score("fare", "base_fare").unwrap();
        assert!(prefix > inner, "prefix beats inner: {prefix} vs {inner}");
        let words = score("pa", "pickup_at").unwrap();
        let scattered = score("pa", "upgrade").unwrap();
        assert!(words > scattered, "word starts: {words} vs {scattered}");
        let camel = score("tp", "tripParquet").unwrap();
        let flat = score("tp", "tripparquet").unwrap();
        assert!(camel > flat, "camel humps count as word starts");
        assert!(score("TRIP", "trips.parquet").is_some(), "case-insensitive");
        let short = score("a", "a").unwrap();
        let long = score("a", &format!("a{}", "x".repeat(80))).unwrap();
        assert!(short > long, "shorter candidates win");
    }

    fn corpus() -> (Vec<IndexedFile>, Vec<IndexedColumn>, Vec<Command>) {
        let file = |name: &str| IndexedFile {
            path: PathBuf::from(name),
            name: name.to_owned(),
            relative: format!("data/{name}"),
        };
        let column = |name: &str, index| IndexedColumn {
            path: PathBuf::from("trips.parquet"),
            file: "trips.parquet".to_owned(),
            index,
            name: name.to_owned(),
            kind: ColumnKind::Float,
            dtype: "f64".to_owned(),
        };
        (
            vec![file("trips.parquet"), file("zones.csv"), file("fares.py")],
            vec![
                column("fare_usd", 0),
                column("tip_usd", 1),
                column("distance_km", 2),
            ],
            vec![Command::FindAction, Command::Tool(Tool::Terminal)],
        )
    }

    #[test]
    fn searches_every_scope() {
        let (files, columns, actions) = corpus();
        let c = Corpus {
            files: &files,
            columns: &columns,
            actions: &actions,
        };
        let all = search("fa", Scope::All, c);
        let sections: Vec<Scope> = all.iter().map(|h| h.section).collect();
        assert_eq!(
            sections,
            [Scope::Files, Scope::Columns, Scope::Actions],
            "grouped by section: {all:?}"
        );
        assert_eq!(
            all[0].target,
            Target::File(PathBuf::from("fares.py")),
            "file target"
        );
        assert_eq!(all[0].detail, "data/fares.py", "relative path detail");
        assert_eq!(
            all[1].target,
            Target::Column {
                path: PathBuf::from("trips.parquet"),
                index: 0
            },
            "column target"
        );
        assert_eq!(all[1].kind, Some(ColumnKind::Float), "column kind");
        assert_eq!(all[1].note, "f64", "column type");
        assert_eq!(all[1].detail, "trips.parquet", "column file");
        assert_eq!(all[2].target, Target::Action(Command::FindAction), "action");

        let only = search("usd", Scope::Columns, c);
        assert_eq!(only.len(), 2, "columns only");
        assert!(
            only.iter().all(|h| h.section == Scope::Columns),
            "scope respected"
        );
        assert_eq!(
            search("", Scope::Files, c).len(),
            3,
            "empty query lists all"
        );
        assert_eq!(
            search("  term ", Scope::Actions, c)[0].title,
            "Terminal Tool Window",
            "query trimmed"
        );
    }

    #[test]
    fn limits_and_ties() {
        let files: Vec<IndexedFile> = (0..100)
            .map(|i| IndexedFile {
                path: PathBuf::from(format!("f{i:03}.csv")),
                name: format!("f{i:03}.csv"),
                relative: String::new(),
            })
            .collect();
        let c = Corpus {
            files: &files,
            columns: &[],
            actions: &[],
        };
        assert_eq!(search("f", Scope::All, c).len(), PER_SECTION, "section cap");
        let hits = search("f", Scope::Files, c);
        assert_eq!(hits.len(), MAX_RESULTS, "tab cap");
        assert_eq!(hits[0].title, "f000.csv", "ties keep input order");
        assert_eq!(hits[1].title, "f001.csv", "ties keep input order");
    }

    #[test]
    fn scopes_cycle() {
        let mut s = Scope::default();
        let mut seen = Vec::new();
        for _ in 0..4 {
            seen.push(s.label());
            s = s.next();
        }
        assert_eq!(s, Scope::All, "wraps");
        assert_eq!(seen, ["All", "Files", "Columns", "Actions"], "order");
        assert_eq!(Scope::ALL.len(), 4, "tabs");
    }
}
