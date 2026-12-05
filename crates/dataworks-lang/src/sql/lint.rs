// SPDX-License-Identifier: Apache-2.0
//! Finds SQL that runs but likely does not do what it says:
//!
//! * `x = NULL` (and `<>`, `!=`), which is never true.
//! * `NOT IN (SELECT ...)`, which returns no rows when the subquery
//!   returns a `NULL`.
//! * A `JOIN` with no `ON` or `USING`, which pairs every row with every
//!   row.
//! * `SELECT *` over a join with `ON`, which keeps both copies of the
//!   joined columns.
//! * A CTE that nothing reads.

use std::ops::Range;

use super::{TokenKind, tokenize};

/// Something worth a second look.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    /// Bytes of the text it is about.
    pub range: Range<usize>,
    /// What is wrong and what to write instead, in a sentence or two.
    pub message: String,
}

/// A significant token: no whitespace or comments.
#[derive(Debug, Clone)]
struct Tok<'a> {
    kind: TokenKind,
    text: &'a str,
    upper: String,
    range: Range<usize>,
}

impl Tok<'_> {
    fn is(&self, text: &str) -> bool {
        self.kind == TokenKind::Symbol && self.text == text
    }

    fn keyword(&self, word: &str) -> bool {
        self.kind == TokenKind::Keyword && self.upper == word
    }

    /// The name this token spells, if it is one, folded for comparison.
    fn name(&self) -> Option<String> {
        match self.kind {
            TokenKind::Identifier => Some(self.text.to_lowercase()),
            TokenKind::QuotedIdentifier => Some(
                self.text
                    .trim_matches('"')
                    .replace("\"\"", "\"")
                    .to_lowercase(),
            ),
            _ => None,
        }
    }
}

/// The significant tokens of `text`, with `!=` and `<>` joined.
fn significant(text: &str) -> Vec<Tok<'_>> {
    let mut out: Vec<Tok<'_>> = Vec::new();
    for t in tokenize(text) {
        if matches!(t.kind, TokenKind::Whitespace | TokenKind::Comment) {
            continue;
        }
        if let Some(last) = out.last_mut()
            && last.kind == TokenKind::Symbol
            && t.kind == TokenKind::Symbol
            && last.range.end == t.range.start
            && matches!(&text[last.range.start..t.range.end], "!=" | "<>")
        {
            last.range.end = t.range.end;
            last.text = &text[last.range.clone()];
            continue;
        }
        let s = &text[t.range.clone()];
        out.push(Tok {
            kind: t.kind,
            text: s,
            upper: if t.kind == TokenKind::Keyword {
                s.to_ascii_uppercase()
            } else {
                String::new()
            },
            range: t.range,
        });
    }
    out
}

/// Everything worth a second look in `text`, in order.
#[must_use]
pub fn lint(text: &str) -> Vec<Finding> {
    let toks = significant(text);
    let mut out = Vec::new();
    null_comparisons(&toks, &mut out);
    not_in_subqueries(&toks, &mut out);
    joins(&toks, &mut out);
    unused_ctes(&toks, &mut out);
    out.sort_by_key(|f| (f.range.start, f.range.end));
    out
}

fn finding(range: Range<usize>, message: &str) -> Finding {
    Finding {
        range,
        message: message.to_owned(),
    }
}

/// `x = NULL`, `x <> NULL`, `x != NULL`, outside `SET` (where `=` assigns).
fn null_comparisons(toks: &[Tok<'_>], out: &mut Vec<Finding>) {
    let mut assigning = false;
    for (i, t) in toks.iter().enumerate() {
        match t.upper.as_str() {
            "SET" => assigning = true,
            "WHERE" | "SELECT" | "FROM" | "RETURNING" | "HAVING" | "ON" => assigning = false,
            _ => {}
        }
        if t.kind == TokenKind::Semicolon {
            assigning = false;
        }
        let Some(next) = toks.get(i + 1) else {
            continue;
        };
        if !next.keyword("NULL") {
            continue;
        }
        let range = t.range.start..next.range.end;
        if t.is("=") && !assigning {
            out.push(finding(
                range,
                "Comparing with NULL is never true; write IS NULL",
            ));
        } else if t.is("<>") || t.is("!=") {
            out.push(finding(
                range,
                "Comparing with NULL is never true; write IS NOT NULL",
            ));
        }
    }
}

/// `NOT IN (SELECT ...)`.
fn not_in_subqueries(toks: &[Tok<'_>], out: &mut Vec<Finding>) {
    for w in toks.windows(4) {
        if w[0].keyword("NOT") && w[1].keyword("IN") && w[2].is("(") && w[3].keyword("SELECT") {
            out.push(finding(
                w[0].range.start..w[1].range.end,
                "NOT IN finds no rows if the subquery returns a NULL; NOT EXISTS does not",
            ));
        }
    }
}

/// Whether the keyword at `i` ends the part of a query a join is in.
fn ends_join(t: &Tok<'_>) -> bool {
    t.kind == TokenKind::Semicolon
        || matches!(
            t.upper.as_str(),
            "JOIN"
                | "WHERE"
                | "GROUP"
                | "HAVING"
                | "QUALIFY"
                | "WINDOW"
                | "ORDER"
                | "LIMIT"
                | "OFFSET"
                | "UNION"
                | "INTERSECT"
                | "EXCEPT"
                | "LEFT"
                | "RIGHT"
                | "FULL"
                | "INNER"
                | "CROSS"
                | "NATURAL"
                | "POSITIONAL"
                | "ASOF"
                | "SEMI"
                | "ANTI"
        )
}

/// Joins with no condition, and `SELECT *` over joins with `ON`.
fn joins(toks: &[Tok<'_>], out: &mut Vec<Finding>) {
    // The `SELECT *` of each open level, and whether it is flagged.
    let mut stars: Vec<Option<(Range<usize>, bool)>> = vec![None];
    for (i, t) in toks.iter().enumerate() {
        if t.is("(") {
            stars.push(None);
        } else if t.is(")") && stars.len() > 1 {
            stars.pop();
        } else if t.kind == TokenKind::Semicolon {
            stars = vec![None];
        } else if t.keyword("SELECT") {
            let star = toks.get(i + 1).filter(|n| n.is("*"));
            if let Some(last) = stars.last_mut() {
                *last = star.map(|s| (t.range.start..s.range.end, false));
            }
        } else if t.keyword("JOIN") {
            let kind = i.checked_sub(1).map_or("", |p| toks[p].upper.as_str());
            let unconditional = matches!(kind, "CROSS" | "NATURAL" | "POSITIONAL")
                || toks.get(i + 1).is_some_and(|n| n.keyword("LATERAL"));
            match condition(toks, i) {
                None if !unconditional => out.push(finding(
                    t.range.clone(),
                    "A join without ON or USING pairs every row with every row",
                )),
                Some(true) => {
                    if let Some(Some((range, flagged))) = stars.last_mut()
                        && !*flagged
                    {
                        *flagged = true;
                        out.push(finding(
                            range.clone(),
                            "SELECT * over a join with ON returns the joined columns twice",
                        ));
                    }
                }
                _ => {}
            }
        }
    }
}

/// The condition of the join at `i`: `Some(true)` for `ON`, `Some(false)`
/// for `USING`, `None` for none.
fn condition(toks: &[Tok<'_>], i: usize) -> Option<bool> {
    let mut depth = 0usize;
    for t in &toks[i + 1..] {
        if t.is("(") {
            depth += 1;
        } else if t.is(")") {
            if depth == 0 {
                return None;
            }
            depth -= 1;
        } else if depth == 0 {
            if t.keyword("ON") {
                return Some(true);
            }
            if t.keyword("USING") {
                return Some(false);
            }
            if ends_join(t) {
                return None;
            }
        }
    }
    None
}

/// CTEs that nothing after them reads.
fn unused_ctes(toks: &[Tok<'_>], out: &mut Vec<Finding>) {
    for (i, t) in toks.iter().enumerate() {
        if !t.keyword("WITH") {
            continue;
        }
        let at_start = i == 0 || toks[i - 1].is("(") || toks[i - 1].kind == TokenKind::Semicolon;
        if !at_start {
            continue;
        }
        let ctes = definitions(toks, i + 1);
        let end = statement_end(toks, i);
        for (name_at, name) in &ctes {
            let used = toks[i + 1..end]
                .iter()
                .enumerate()
                .any(|(k, r)| i + 1 + k != *name_at && r.name().as_ref() == Some(name));
            if !used {
                let at = &toks[*name_at];
                out.push(finding(
                    at.range.clone(),
                    &format!("Nothing reads the CTE {}", at.text),
                ));
            }
        }
    }
}

/// The CTEs defined from token `i` on (after `WITH`): where each name is
/// and the name, folded.
fn definitions(toks: &[Tok<'_>], mut i: usize) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    if toks.get(i).is_some_and(|t| t.keyword("RECURSIVE")) {
        i += 1;
    }
    loop {
        let Some(name) = toks.get(i).and_then(Tok::name) else {
            return out;
        };
        let name_at = i;
        i += 1;
        // Column names: `t(a, b) AS (...)`.
        if toks.get(i).is_some_and(|t| t.is("(")) {
            i = matching(toks, i) + 1;
        }
        if !toks.get(i).is_some_and(|t| t.keyword("AS")) {
            return out;
        }
        // `AS NOT MATERIALIZED (` and the like.
        while toks.get(i).is_some_and(|t| !t.is("(")) {
            i += 1;
        }
        if i >= toks.len() {
            return out;
        }
        out.push((name_at, name));
        i = matching(toks, i) + 1;
        if !toks.get(i).is_some_and(|t| t.is(",")) {
            return out;
        }
        i += 1;
    }
}

/// The index of the `)` matching the `(` at `open`, or the last token.
fn matching(toks: &[Tok<'_>], open: usize) -> usize {
    let mut depth = 0usize;
    for (k, t) in toks.iter().enumerate().skip(open) {
        if t.is("(") {
            depth += 1;
        } else if t.is(")") {
            depth -= 1;
            if depth == 0 {
                return k;
            }
        }
    }
    toks.len().saturating_sub(1)
}

/// The index just past the statement token `i` is in.
fn statement_end(toks: &[Tok<'_>], i: usize) -> usize {
    toks[i..]
        .iter()
        .position(|t| t.kind == TokenKind::Semicolon)
        .map_or(toks.len(), |p| i + p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        #[test]
        fn never_panics(words in proptest::collection::vec(
            "(WITH|SELECT|FROM|JOIN|ON|USING|NOT|IN|AS|NULL|SET|LEFT|CROSS|[a-c]|\\(|\\)|,|=|<>|;|\\*)",
            0..24,
        )) {
            let text = words.join(" ");
            for f in lint(&text) {
                prop_assert!(f.range.end <= text.len() && !f.message.is_empty());
            }
        }
    }

    /// The text each finding is about, and the start of its message.
    fn found(text: &str) -> Vec<(&str, String)> {
        lint(text)
            .into_iter()
            .map(|f| {
                let head: String = f
                    .message
                    .split_whitespace()
                    .take(3)
                    .collect::<Vec<_>>()
                    .join(" ");
                (&text[f.range], head)
            })
            .collect()
    }

    #[test]
    fn finds_null_comparisons() {
        assert_eq!(
            found("SELECT * FROM t WHERE a = NULL OR b <> null OR c != NULL"),
            [
                ("= NULL", "Comparing with NULL".to_owned()),
                ("<> null", "Comparing with NULL".to_owned()),
                ("!= NULL", "Comparing with NULL".to_owned()),
            ]
        );
        assert!(
            lint("UPDATE t SET a = NULL WHERE b IS NULL").is_empty(),
            "assignment"
        );
        assert_eq!(
            found("UPDATE t SET a = 1 WHERE b = NULL").len(),
            1,
            "after SET"
        );
        assert_eq!(
            lint("SELECT 1 WHERE a = NULL")[0].message,
            "Comparing with NULL is never true; write IS NULL"
        );
    }

    #[test]
    fn finds_not_in_subqueries() {
        assert_eq!(
            found("SELECT * FROM t WHERE id NOT IN (SELECT id FROM u)"),
            [("NOT IN", "NOT IN finds".to_owned())]
        );
        assert!(lint("SELECT 1 WHERE a NOT IN (1, 2)").is_empty(), "a list");
    }

    #[test]
    fn finds_joins_without_conditions() {
        assert_eq!(
            found("SELECT a.x FROM a JOIN b WHERE a.id = b.id"),
            [("JOIN", "A join without".to_owned())]
        );
        assert_eq!(
            found("SELECT a.x FROM a LEFT JOIN b JOIN c ON true"),
            [("JOIN", "A join without".to_owned())],
            "the first of two"
        );
        for fine in [
            "SELECT a.x FROM a CROSS JOIN b",
            "SELECT a.x FROM a NATURAL JOIN b",
            "SELECT a.x FROM a POSITIONAL JOIN b",
            "SELECT a.x FROM a JOIN LATERAL (SELECT 1) c",
            "SELECT a.x FROM a JOIN b USING (id)",
            "SELECT a.x FROM a JOIN (SELECT b.k FROM b) d ON d.k = a.k",
        ] {
            assert!(lint(fine).is_empty(), "{fine}: {:?}", lint(fine));
        }
        assert!(
            !lint("SELECT x FROM (SELECT * FROM a JOIN b) t").is_empty(),
            "ends at the subquery's )"
        );
    }

    #[test]
    fn finds_select_star_over_joins() {
        assert_eq!(
            found("SELECT * FROM a JOIN b ON a.id = b.id JOIN c ON c.id = a.id"),
            [("SELECT *", "SELECT * over".to_owned())],
            "once"
        );
        assert!(
            lint("SELECT * FROM a JOIN b USING (id)").is_empty(),
            "USING merges the column"
        );
        assert!(
            lint("SELECT a.* FROM a JOIN b ON a.id = b.id").is_empty(),
            "one side"
        );
        assert!(
            lint("SELECT * FROM a; SELECT x FROM a JOIN b ON true").is_empty(),
            "another statement"
        );
    }

    #[test]
    fn finds_unused_ctes() {
        assert_eq!(
            found(
                "WITH RECURSIVE a AS (SELECT 1), \"B\"(x) AS NOT MATERIALIZED (SELECT * FROM a) \
                 SELECT 2; SELECT * FROM b"
            ),
            [("\"B\"", "Nothing reads the".to_owned())]
        );
        assert!(
            lint("WITH a AS (SELECT 1), b AS (SELECT * FROM A) SELECT * FROM b").is_empty(),
            "names fold case"
        );
        assert!(
            lint("SELECT * FROM (WITH a AS (SELECT 1) SELECT * FROM a)").is_empty(),
            "in a subquery"
        );
        for broken in [
            "WITH",
            "WITH a",
            "WITH a AS",
            "WITH a (x",
            "WITH a AS (SELECT 1",
        ] {
            assert!(lint(broken).len() <= 1, "{broken}: no panic");
        }
        assert_eq!(
            lint("WITH a AS (SELECT 1) SELECT 2")[0].message,
            "Nothing reads the CTE a"
        );
    }
}
