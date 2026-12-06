// SPDX-License-Identifier: Apache-2.0
//! Formats SQL the way people lay it out by hand: each clause on its own
//! line, a select list of several columns one per line, conditions joined
//! by `AND` or `OR` one per line, and subqueries and CTE bodies indented
//! inside their parentheses.
//!
//! ```sql
//! WITH recent AS (
//!     SELECT *
//!     FROM trips
//!     WHERE pickup_at > DATE '2024-01-01'
//! )
//! SELECT
//!     borough,
//!     round(avg(fare_usd), 2) AS avg_fare
//! FROM recent
//! WHERE payment = 'card'
//!     AND passengers > 1
//! GROUP BY borough
//! ORDER BY avg_fare DESC;
//! ```
//!
//! Keywords become upper case; names, strings and comments are kept as
//! written. The formatter only moves whitespace and changes the case of
//! keywords, so the query means the same, and formatting twice gives the
//! same text as formatting once.

use super::{TokenKind, tokenize};

/// Operators written as more than one symbol character.
const OPERATORS: [&str; 22] = [
    "!=", "!~~", "&&", "**", "->", "->>", "//", "::", ":=", "<<", "<=", "<>", "<@", "==", "=>",
    ">=", ">>", "@>", "^@", "||", "~~", "!~",
];

/// Keywords that read as a function when a `(` follows right after them,
/// such as `left(name, 3)` or `CAST(x AS INTEGER)`.
const CALLABLE: [&str; 14] = [
    "CAST", "DATE", "DOUBLE", "EXISTS", "FILTER", "FIRST", "FLOAT", "GROUPING", "IF", "LAST",
    "LEFT", "REPLACE", "RIGHT", "ROW",
];

/// Words that come before `JOIN`: `LEFT OUTER JOIN`, `ASOF JOIN`.
const JOIN_KINDS: [&str; 10] = [
    "ANTI",
    "ASOF",
    "CROSS",
    "FULL",
    "INNER",
    "LEFT",
    "NATURAL",
    "OUTER",
    "POSITIONAL",
    "RIGHT",
];

/// Spaces per level of indentation.
const INDENT: usize = 4;

/// One significant token: whitespace dropped, adjacent operator
/// characters joined.
#[derive(Debug, Clone)]
struct Tok<'a> {
    kind: TokenKind,
    text: &'a str,
    /// Where it starts in the source.
    start: usize,
    /// The keyword in upper case, or empty.
    upper: String,
    /// Whether a line break came before it in the source.
    newline_before: bool,
    /// Whether whitespace came before it in the source.
    space_before: bool,
}

impl Tok<'_> {
    fn is(&self, text: &str) -> bool {
        self.kind == TokenKind::Symbol && self.text == text
    }

    fn keyword(&self, word: &str) -> bool {
        self.kind == TokenKind::Keyword && self.upper == word
    }
}

/// The significant tokens of `text`.
fn significant(text: &str) -> Vec<Tok<'_>> {
    let mut out: Vec<Tok<'_>> = Vec::new();
    let mut newline = false;
    let mut space = false;
    let mut glued = false;
    for t in tokenize(text) {
        let s = &text[t.range.clone()];
        if t.kind == TokenKind::Whitespace {
            newline |= s.contains('\n');
            space = true;
            glued = false;
            continue;
        }
        if t.kind == TokenKind::Symbol
            && glued
            && let Some(last) = out.last_mut()
            && last.kind == TokenKind::Symbol
        {
            let joined = &text[last.start..t.range.end];
            if OPERATORS.contains(&joined) {
                last.text = joined;
                continue;
            }
        }
        out.push(Tok {
            kind: t.kind,
            text: s,
            start: t.range.start,
            upper: if t.kind == TokenKind::Keyword {
                s.to_ascii_uppercase()
            } else {
                String::new()
            },
            newline_before: newline,
            space_before: space,
        });
        newline = false;
        space = false;
        glued = true;
    }
    out
}

/// The clause a level of the query is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Clause {
    /// Before the first clause, or one without special layout.
    Other,
    /// `SELECT`: a list of several items goes one per line.
    Select,
    /// `WHERE`, `HAVING`, `QUALIFY`: `AND` and `OR` start lines.
    Condition,
    /// `WITH`: each CTE starts a line.
    With,
}

/// A query level: the whole statement, or the inside of parentheses.
#[derive(Debug, Clone)]
struct Level {
    /// Whether clauses start lines here: the statement, a subquery or a
    /// CTE body, not a function's arguments.
    block: bool,
    /// The indent of clauses at this level.
    base: usize,
    /// The indent of the line the `(` was on.
    opened_at: usize,
    clause: Clause,
    /// Whether the select list goes one item per line.
    list: bool,
    /// Whether a `BETWEEN` waits for its `AND`.
    between: bool,
}

impl Level {
    const fn new(block: bool, base: usize, opened_at: usize) -> Self {
        Self {
            block,
            base,
            opened_at,
            clause: Clause::Other,
            list: false,
            between: false,
        }
    }
}

/// The text being written.
struct Writer {
    out: String,
    /// The indent of the current line.
    indent: usize,
    /// Whether nothing is on the current line yet.
    fresh: bool,
}

impl Writer {
    /// Starts a new line at `indent` (or moves an empty one there).
    fn line(&mut self, indent: usize) {
        if !self.fresh {
            let kept = self.out.trim_end_matches(' ').len();
            self.out.truncate(kept);
            self.out.push('\n');
        }
        self.indent = indent;
        self.fresh = true;
    }

    /// Writes `text`, after a space if `space` and the line is not empty.
    fn put(&mut self, text: &str, space: bool) {
        if self.fresh {
            self.out.extend(std::iter::repeat_n(' ', self.indent));
            self.fresh = false;
        } else if space {
            self.out.push(' ');
        }
        self.out.push_str(text);
    }
}

/// `text` formatted. Statements are separated by a blank line.
#[must_use]
pub fn format(text: &str) -> String {
    let toks = significant(text);
    let mut f = Formatter {
        toks: &toks,
        w: Writer {
            out: String::with_capacity(text.len() + text.len() / 4),
            indent: 0,
            fresh: true,
        },
        levels: vec![Level::new(true, 0, 0)],
        unary: false,
        list_pending: false,
    };
    for i in 0..toks.len() {
        f.token(i);
    }
    let mut out = f.w.out;
    let kept = out.trim_end().len();
    out.truncate(kept);
    if !out.is_empty() && text.ends_with('\n') {
        out.push('\n');
    }
    out
}

struct Formatter<'a, 't> {
    toks: &'a [Tok<'t>],
    w: Writer,
    levels: Vec<Level>,
    /// Whether the last token written was a sign (`-1`), not an operator.
    unary: bool,
    /// Whether the select list's first item still has to start its line.
    list_pending: bool,
}

impl Formatter<'_, '_> {
    fn level(&mut self) -> &mut Level {
        let last = self.levels.len() - 1;
        &mut self.levels[last]
    }

    /// The token before `i`, comments skipped.
    fn prev(&self, i: usize) -> Option<&Tok<'_>> {
        self.toks[..i]
            .iter()
            .rev()
            .find(|t| t.kind != TokenKind::Comment)
    }

    fn next(&self, i: usize) -> Option<&Tok<'_>> {
        self.toks.get(i + 1)
    }

    /// Whether token `i` is a keyword used as a function: `left(`.
    fn is_call(&self, i: usize) -> bool {
        let t = &self.toks[i];
        t.kind == TokenKind::Keyword
            && CALLABLE.contains(&t.upper.as_str())
            && self.next(i).is_some_and(|n| n.is("(") && !n.space_before)
    }

    fn token(&mut self, i: usize) {
        let t = self.toks[i].clone();
        if self.list_pending && !t.keyword("DISTINCT") && !t.keyword("ALL") {
            self.list_pending = false;
            let base = self.level().base;
            self.w.line(base + INDENT);
        }
        match t.kind {
            TokenKind::Comment => self.comment(&t),
            TokenKind::Semicolon => {
                self.w.put(";", false);
                self.levels.truncate(1);
                self.levels[0] = Level::new(true, 0, 0);
                if i + 1 < self.toks.len() {
                    self.w.line(0);
                    self.w.out.push('\n');
                }
            }
            TokenKind::Symbol => self.symbol(i, &t),
            TokenKind::Keyword if !self.is_call(i) => self.keyword(i, &t),
            _ => {
                let space = self.space_before(i);
                self.w.put(t.text, space);
            }
        }
        self.unary = matches!(t.text, "-" | "+") && t.kind == TokenKind::Symbol && self.sign(i);
    }

    /// Whether the `-` or `+` at `i` is a sign rather than an operator.
    fn sign(&self, i: usize) -> bool {
        match self.prev(i) {
            None => true,
            Some(p) => match p.kind {
                TokenKind::Symbol => !p.is(")") && !p.is("]"),
                TokenKind::Keyword => !matches!(p.upper.as_str(), "NULL" | "TRUE" | "FALSE"),
                _ => false,
            },
        }
    }

    /// Whether a space goes before token `i` on a line with text: where
    /// layout wants one, or where without one the two would read as other
    /// tokens (`0` `.` as `0.`, `-` `-` as a comment).
    fn space_before(&self, i: usize) -> bool {
        self.wants_space(i)
            || self
                .prev(i)
                .is_some_and(|p| !touches(p.text, self.toks[i].text))
    }

    /// Whether layout wants a space before token `i`.
    fn wants_space(&self, i: usize) -> bool {
        let t = &self.toks[i];
        let Some(p) = self.prev(i) else {
            return false;
        };
        if p.kind == TokenKind::Symbol && t.kind == TokenKind::Symbol {
            // Kept apart, or they would read as other operators: `:` then
            // `::` written together reads as `::` then `:`.
            let joined = format!("{}{}", p.text, t.text);
            if merged_symbols(&joined) != [p.text, t.text] {
                return true;
            }
        }
        if self.unary {
            return false;
        }
        if t.kind == TokenKind::Symbol && matches!(t.text, "," | ")" | "." | "::" | "]" | "}") {
            return false;
        }
        if p.kind == TokenKind::Symbol && matches!(p.text, "(" | "." | "::" | "[" | "{") {
            return false;
        }
        let name = matches!(p.kind, TokenKind::Identifier | TokenKind::QuotedIdentifier);
        if t.is("[") {
            return !(name || p.is(")") || p.is("]"));
        }
        if t.is("(") {
            // `* RENAME (...)`, `* REPLACE (...)`: not calls.
            let star_modifier = self.prev(i - 1).is_some_and(|pp| pp.is("*"));
            return (!name || star_modifier) && !self.is_call(i - 1);
        }
        true
    }

    fn comment(&mut self, t: &Tok<'_>) {
        if t.newline_before && !self.w.fresh {
            let indent = self.w.indent;
            self.w.line(indent);
        }
        self.w.put(t.text, true);
        if t.text.starts_with("--") {
            let indent = self.w.indent;
            self.w.line(indent);
        }
    }

    fn symbol(&mut self, i: usize, t: &Tok<'_>) {
        match t.text {
            "(" => {
                let block = self
                    .next(i)
                    .is_some_and(|n| n.keyword("SELECT") || n.keyword("WITH"));
                let space = self.space_before(i);
                self.w.put("(", space);
                let opened_at = self.w.indent;
                let base = if block {
                    opened_at + INDENT
                } else {
                    self.level().base
                };
                self.levels.push(Level::new(block, base, opened_at));
                if block {
                    self.w.line(base);
                }
            }
            "[" | "{" => {
                let space = self.space_before(i);
                self.w.put(t.text, space);
                let base = self.level().base;
                let opened_at = self.w.indent;
                self.levels.push(Level::new(false, base, opened_at));
            }
            ")" | "]" | "}" => {
                if self.levels.len() > 1
                    && let Some(level) = self.levels.pop()
                    && level.block
                {
                    self.w.line(level.opened_at);
                }
                self.w.put(t.text, false);
            }
            "," => {
                self.w.put(",", false);
                let level = self.level().clone();
                match level.clause {
                    Clause::Select if level.list && level.block => {
                        self.w.line(level.base + INDENT);
                    }
                    Clause::With if level.block => self.w.line(level.base),
                    _ => {}
                }
            }
            _ => {
                let space = self.space_before(i);
                self.w.put(t.text, space);
            }
        }
    }

    fn keyword(&mut self, i: usize, t: &Tok<'_>) {
        let level = self.level().clone();
        if level.block
            && let Some(clause) = self.clause_at(i)
        {
            if !self.w.fresh {
                self.w.line(level.base);
            }
            self.w.put(&t.upper, false);
            let list = clause == Clause::Select && self.select_items(i) > 1;
            let lv = self.level();
            lv.clause = clause;
            lv.list = list;
            lv.between = false;
            self.list_pending = list;
            return;
        }
        if level.block && level.clause == Clause::Condition {
            match t.upper.as_str() {
                "BETWEEN" => self.level().between = true,
                "AND" if level.between => self.level().between = false,
                "AND" | "OR" => self.w.line(level.base + INDENT),
                _ => {}
            }
        }
        let space = self.space_before(i);
        self.w.put(&t.upper, space);
    }

    /// The clause keyword `i` starts, if it starts one.
    fn clause_at(&self, i: usize) -> Option<Clause> {
        let t = &self.toks[i];
        let prev = self.prev(i).map_or("", |p| p.upper.as_str());
        let next = self.next(i).map_or("", |n| n.upper.as_str());
        let after_join_kind = JOIN_KINDS.contains(&prev);
        let clause = match t.upper.as_str() {
            "SELECT" => Clause::Select,
            "WHERE" | "HAVING" | "QUALIFY" => Clause::Condition,
            "WITH"
                if self
                    .prev(i)
                    .is_none_or(|p| p.is("(") || p.kind == TokenKind::Semicolon) =>
            {
                Clause::With
            }
            "FROM" if !matches!(prev, "DISTINCT" | "DELETE") => Clause::Other,
            "GROUP" | "ORDER" if next == "BY" => Clause::Other,
            "LIMIT" | "OFFSET" | "WINDOW" | "RETURNING" | "VALUES" | "SET" | "UNION"
            | "INTERSECT" => Clause::Other,
            "EXCEPT" if !self.prev(i).is_some_and(|p| p.is("*")) => Clause::Other,
            "JOIN" if !after_join_kind => Clause::Other,
            word if JOIN_KINDS.contains(&word)
                && !after_join_kind
                && (next == "JOIN" || JOIN_KINDS.contains(&next))
                && !self.is_call(i) =>
            {
                Clause::Other
            }
            _ => return None,
        };
        Some(clause)
    }

    /// How many items the select list after `SELECT` at `i` has.
    fn select_items(&self, i: usize) -> usize {
        let mut depth = 0usize;
        let mut items = 1;
        for (k, t) in self.toks.iter().enumerate().skip(i + 1) {
            match t.kind {
                TokenKind::Semicolon => break,
                TokenKind::Symbol if t.text == "(" => depth += 1,
                TokenKind::Symbol if t.text == ")" => {
                    if depth == 0 {
                        break;
                    }
                    depth -= 1;
                }
                TokenKind::Symbol if t.text == "," && depth == 0 => items += 1,
                TokenKind::Keyword if depth == 0 && self.clause_at(k).is_some() => break,
                _ => {}
            }
        }
        items
    }
}

/// Symbol characters written together, merged into operators the way
/// [`significant`] merges them: each character joins the one before when
/// the two make an operator.
fn merged_symbols(symbols: &str) -> Vec<&str> {
    let mut out: Vec<&str> = Vec::new();
    let mut start = 0;
    for (i, c) in symbols.char_indices() {
        let end = i + c.len_utf8();
        if let Some(last) = out.last_mut()
            && OPERATORS.contains(&&symbols[start..end])
        {
            *last = &symbols[start..end];
            continue;
        }
        out.push(&symbols[i..end]);
        start = i;
    }
    out
}

/// Whether `a` and `b` written with nothing between still read as the
/// same tokens.
fn touches(a: &str, b: &str) -> bool {
    let joined = format!("{a}{b}");
    let apart = tokenize(a).len() + tokenize(b).len();
    let together = tokenize(&joined);
    together.len() == apart && together.iter().any(|t| t.range.end == a.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[track_caller]
    fn formats(input: &str, expected: &str) {
        let out = format(input);
        assert_eq!(out, expected, "\n{out}");
        assert_eq!(format(&out), out, "formatting again changes nothing");
    }

    #[test]
    fn lays_out_clauses_and_lists() {
        formats(
            "select borough, round(avg(fare_usd),2) as avg_fare, count(*) from trips \
             where payment='card' and passengers>=2 group by borough order by 2 desc limit 5",
            "SELECT\n    borough,\n    round(avg(fare_usd), 2) AS avg_fare,\n    count(*)\n\
             FROM trips\nWHERE payment = 'card'\n    AND passengers >= 2\n\
             GROUP BY borough\nORDER BY 2 DESC\nLIMIT 5",
        );
        formats("SELECT * FROM t", "SELECT *\nFROM t");
        formats(
            "select distinct a, b from t",
            "SELECT DISTINCT\n    a,\n    b\nFROM t",
        );
    }

    #[test]
    fn indents_subqueries_and_ctes() {
        formats(
            "with a as (select * from t where x between 1 and 2 and y), b as (select 1) \
             select * from a join b on a.id = b.id left outer join (select id from c) d using (id)",
            "WITH a AS (\n    SELECT *\n    FROM t\n    WHERE x BETWEEN 1 AND 2\n        AND y\n),\n\
             b AS (\n    SELECT 1\n)\nSELECT *\nFROM a\nJOIN b ON a.id = b.id\n\
             LEFT OUTER JOIN (\n    SELECT id\n    FROM c\n) d USING (id)",
        );
        formats(
            "select a from t where a in (select a from u) or not exists (select 1)",
            "SELECT a\nFROM t\nWHERE a IN (\n    SELECT a\n    FROM u\n)\n    OR NOT EXISTS (\n        SELECT 1\n    )",
        );
    }

    #[test]
    fn spaces_operators_and_calls() {
        formats(
            "SELECT x::int, -1, a - -b, t.*, arr[1], [1, 2], left(s,3), CAST(x AS DATE), \
             a||b, a<>b, a != b, j->>'k' FROM t",
            "SELECT\n    x::int,\n    -1,\n    a - -b,\n    t.*,\n    arr[1],\n    [1, 2],\n    \
             left(s, 3),\n    CAST(x AS DATE),\n    a || b,\n    a <> b,\n    a != b,\n    j ->> 'k'\nFROM t",
        );
        formats(
            "SELECT sum(x) OVER (PARTITION BY g ORDER BY d) FROM t",
            "SELECT sum(x) OVER (PARTITION BY g ORDER BY d)\nFROM t",
        );
        formats(
            "SELECT * EXCLUDE (a) FROM t UNION ALL SELECT * FROM u EXCEPT SELECT 1",
            "SELECT * EXCLUDE (a)\nFROM t\nUNION ALL\nSELECT *\nFROM u\nEXCEPT\nSELECT 1",
        );
    }

    #[test]
    fn keeps_comments_and_statements() {
        formats(
            "-- top\nselect 1; select 2 -- two\n; /* block */ select 3\n",
            "-- top\nSELECT 1;\n\nSELECT 2 -- two\n;\n\n/* block */\nSELECT 3\n",
        );
        formats(
            "WITH\n-- Rename a\nrenamed AS (\n    SELECT * RENAME (\"a\" AS \"b\") FROM t\n)\nSELECT * FROM renamed",
            "WITH\n-- Rename a\nrenamed AS (\n    SELECT * RENAME (\"a\" AS \"b\")\n    FROM t\n)\nSELECT *\nFROM renamed",
        );
        formats("", "");
        formats("SELECT 'unclosed", "SELECT 'unclosed");
    }

    proptest! {
        #[test]
        fn only_moves_whitespace(text in "[a-z0-9 ,()\\[\\]{}'*=<>!:;.\\-\n/|]{0,80}") {
            let out = format(&text);
            prop_assert_eq!(&format(&out), &out, "idempotent");
            let squash = |s: &str| -> String {
                s.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_ascii_lowercase()
            };
            prop_assert_eq!(squash(&out), squash(&text), "same characters");
        }
    }
}
