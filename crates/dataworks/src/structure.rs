// SPDX-License-Identifier: Apache-2.0
//! File Structure (Ctrl+F12): the outline of a document. That is classes,
//! functions, methods, top-level names and cells in Python; statements,
//! tables, views and CTEs in SQL; headings in Markdown.
//!
//! The outline is read with the same lexers that color the code, so a
//! `def` inside a docstring or a `CREATE` inside a string is not taken for
//! one.

use dataworks_editor::cell_title;
use dataworks_lang::python::{self, TokenKind as Py};
use dataworks_lang::sql::{self, TokenKind as Sql};

/// What an outline entry is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SymbolKind {
    Class,
    Function,
    Method,
    /// A name assigned at the top of a module.
    Variable,
    /// A `# %%` cell.
    Cell,
    /// A SQL statement with no name of its own, such as a `SELECT`.
    Statement,
    Table,
    View,
    /// A `WITH` query's named part.
    Cte,
    Heading,
}

/// One entry of the outline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Symbol {
    pub name: String,
    /// Shown faintly after the name: a function's parameters, what a
    /// statement reads from.
    pub detail: String,
    pub kind: SymbolKind,
    /// The line it is on, 0-based.
    pub line: usize,
    /// The column of its name, 0-based, in characters.
    pub column: usize,
    /// How deeply it is nested: methods in classes, CTEs in statements.
    pub depth: usize,
}

/// The outline of `text`, a file with extension `extension`.
pub(crate) fn outline(extension: &str, text: &str) -> Vec<Symbol> {
    match extension.to_ascii_lowercase().as_str() {
        "py" | "pyi" | "pyw" => python_outline(text),
        "sql" => sql_outline(text),
        "md" | "markdown" => markdown_outline(text),
        _ => Vec::new(),
    }
}

/// Where on its line byte `byte` is, in characters.
fn column_of(line: &str, byte: usize) -> usize {
    line.get(..byte).map_or(0, |s| s.chars().count())
}

/// The longest a parameter list is shown before it is cut.
const MAX_DETAIL: usize = 48;

fn shorten(s: &str) -> String {
    if s.chars().count() <= MAX_DETAIL {
        return s.to_owned();
    }
    let mut out: String = s.chars().take(MAX_DETAIL - 1).collect();
    out.push('…');
    out
}

fn python_outline(text: &str) -> Vec<Symbol> {
    let mut out = Vec::new();
    // Open classes and functions: their indent and whether a class.
    let mut open: Vec<(usize, bool)> = Vec::new();
    let mut state = python::State::Normal;
    for (n, line) in text.split_inclusive('\n').enumerate() {
        let starts_in_string = state != python::State::Normal;
        let (tokens, end) = python::scan(line, state);
        state = end;
        if starts_in_string {
            continue;
        }
        if let Some(title) = cell_title(line) {
            let name = if title.is_empty() { "Cell" } else { title };
            out.push(Symbol {
                name: name.to_owned(),
                detail: String::new(),
                kind: SymbolKind::Cell,
                line: n,
                column: 0,
                depth: 0,
            });
            continue;
        }
        let words: Vec<_> = tokens
            .iter()
            .filter(|t| !matches!(t.kind, Py::Whitespace | Py::Comment))
            .collect();
        let Some(first) = words.first() else {
            continue;
        };
        let indent = first.range.start;
        let text_of = |i: usize| words.get(i).map(|t| &line[t.range.clone()]);
        let at = usize::from(text_of(0) == Some("async"));
        let keyword = text_of(at);
        if let (Some(kw @ ("def" | "class")), Some(name)) = (keyword, words.get(at + 1))
            && name.kind == Py::Identifier
        {
            while open.last().is_some_and(|(i, _)| *i >= indent) {
                open.pop();
            }
            let class = kw == "class";
            let kind = match (class, open.last()) {
                (true, _) => SymbolKind::Class,
                (false, Some((_, true))) => SymbolKind::Method,
                (false, _) => SymbolKind::Function,
            };
            out.push(Symbol {
                name: line[name.range.clone()].to_owned(),
                detail: signature(line, name.range.end, class),
                kind,
                line: n,
                column: column_of(line, name.range.start),
                depth: open.len(),
            });
            open.push((indent, class));
        } else if indent == 0 && first.kind == Py::Identifier && text_of(1) == Some("=") {
            open.clear();
            out.push(Symbol {
                name: line[first.range.clone()].to_owned(),
                detail: String::new(),
                kind: SymbolKind::Variable,
                line: n,
                column: 0,
                depth: 0,
            });
        } else if indent == 0 {
            open.clear();
        }
    }
    out
}

/// The parameters after a function's name ending at byte `from` of `line`,
/// or a class's bases: from `(` to its `)`, cut if long or if they go on
/// past the line.
fn signature(line: &str, from: usize, class: bool) -> String {
    let rest = line[from..].trim_start();
    if !rest.starts_with('(') {
        return String::new();
    }
    let mut depth = 0;
    for (i, ch) in rest.char_indices() {
        match ch {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => {
                depth -= 1;
                if depth == 0 {
                    let params = &rest[..=i];
                    return if class && params == "()" {
                        String::new()
                    } else {
                        shorten(params)
                    };
                }
            }
            _ => {}
        }
    }
    shorten(&format!("{}…)", rest.trim_end().trim_end_matches(',')))
}

fn sql_outline(text: &str) -> Vec<Symbol> {
    let line_of = |byte: usize| text[..byte].matches('\n').count();
    let column = |byte: usize| {
        let start = text[..byte].rfind('\n').map_or(0, |i| i + 1);
        text[start..byte].chars().count()
    };
    let mut out = Vec::new();
    for range in sql::statements(text) {
        let base = range.start;
        let words: Vec<_> = sql::tokenize(&text[range])
            .into_iter()
            .filter(|t| !matches!(t.kind, Sql::Whitespace | Sql::Comment))
            .map(|t| (t.kind, t.range.start + base..t.range.end + base))
            .collect();
        let word = |i: usize| words.get(i).map_or("", |(_, r)| &text[r.clone()]);
        let upper = |i: usize| word(i).to_ascii_uppercase();
        let Some((_, first)) = words.first() else {
            continue;
        };
        let mut ctes = Vec::new();
        let mut i = 0;
        if upper(0) == "WITH" {
            i = 1;
            if upper(1) == "RECURSIVE" {
                i = 2;
            }
            // name AS ( … ), name AS ( … ) …
            while i + 2 < words.len() && upper(i + 1) == "AS" && word(i + 2) == "(" {
                ctes.push(words[i].1.start);
                let mut depth = 0;
                let mut j = i + 2;
                while j < words.len() {
                    match word(j) {
                        "(" => depth += 1,
                        ")" => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                    j += 1;
                }
                i = j + 1;
                if word(i) == "," {
                    i += 1;
                } else {
                    break;
                }
            }
        }
        let (name, detail, kind) = describe(&words, i, text);
        out.push(Symbol {
            name,
            detail,
            kind,
            line: line_of(first.start),
            column: column(first.start),
            depth: 0,
        });
        for at in ctes {
            let end = text[at..]
                .find(|c: char| !(c.is_alphanumeric() || c == '_' || c == '"'))
                .map_or(text.len(), |e| at + e);
            out.push(Symbol {
                name: text[at..end].trim_matches('"').to_owned(),
                detail: String::new(),
                kind: SymbolKind::Cte,
                line: line_of(at),
                column: column(at),
                depth: 1,
            });
        }
    }
    out
}

/// A statement's name, detail and kind, from its words from `i` on (after
/// any `WITH` part).
fn describe(
    words: &[(Sql, std::ops::Range<usize>)],
    i: usize,
    text: &str,
) -> (String, String, SymbolKind) {
    let word = |k: usize| words.get(k).map_or("", |(_, r)| &text[r.clone()]);
    let upper = |k: usize| word(k).to_ascii_uppercase();
    // The first name after the keyword `after`, from word `from` on.
    let after = |keyword: &str, from: usize| {
        (from..words.len())
            .find(|&k| upper(k) == keyword)
            .map(|k| word(k + 1).trim_matches('"').to_owned())
            .filter(|s| !s.is_empty() && s != "(")
    };
    let keyword = upper(i);
    if keyword == "CREATE" {
        let mut k = i + 1;
        while matches!(
            upper(k).as_str(),
            "OR" | "REPLACE" | "TEMP" | "TEMPORARY" | "UNIQUE"
        ) {
            k += 1;
        }
        let what = upper(k);
        k += 1;
        if upper(k) == "IF" {
            k += 3;
        }
        let name = word(k).trim_matches('"').to_owned();
        let kind = match what.as_str() {
            "VIEW" => SymbolKind::View,
            "TABLE" => SymbolKind::Table,
            _ => SymbolKind::Statement,
        };
        let detail = after("FROM", k).map_or_else(String::new, |t| format!("from {t}"));
        return (name, detail, kind);
    }
    let detail = match keyword.as_str() {
        "SELECT" => after("FROM", i).map(|t| format!("from {t}")),
        "INSERT" => after("INTO", i).map(|t| format!("into {t}")),
        "DELETE" => after("FROM", i).map(|t| format!("from {t}")),
        "UPDATE" | "COPY" | "ATTACH" | "DROP" | "ALTER" => {
            let mut k = i + 1;
            while matches!(
                upper(k).as_str(),
                "TABLE" | "VIEW" | "IF" | "EXISTS" | "DATABASE"
            ) {
                k += 1;
            }
            Some(word(k).trim_matches('"').to_owned()).filter(|s| !s.is_empty())
        }
        _ => None,
    };
    (keyword, detail.unwrap_or_default(), SymbolKind::Statement)
}

fn markdown_outline(text: &str) -> Vec<Symbol> {
    let mut fenced = false;
    let mut out = Vec::new();
    for (n, line) in text.lines().enumerate() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
            continue;
        }
        let level = line.chars().take_while(|c| *c == '#').count();
        if fenced || level == 0 || level > 6 || !line[level..].starts_with(' ') {
            continue;
        }
        out.push(Symbol {
            name: line[level..].trim().to_owned(),
            detail: String::new(),
            kind: SymbolKind::Heading,
            line: n,
            column: level + 1,
            depth: level - 1,
        });
    }
    out
}

/// The entry `line` (0-based) is in: the last one starting on or before
/// it.
pub(crate) fn enclosing(symbols: &[Symbol], line: usize) -> Option<usize> {
    symbols.iter().rposition(|s| s.line <= line)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(symbols: &[Symbol]) -> Vec<(String, SymbolKind, usize)> {
        symbols
            .iter()
            .map(|s| (s.name.clone(), s.kind, s.depth))
            .collect()
    }

    #[test]
    fn outlines_python() {
        let src = "\
\"\"\"Fares.

def not_a_function(): inside the docstring
\"\"\"
import polars as pl

TRIPS = \"data/trips.parquet\"
MIN_KM = 0.8  # comment


@cache
def trips() -> pl.LazyFrame:
    return pl.scan_parquet(TRIPS)


class Fares(Base):
    def __init__(self, path: str, *, limit: int = 10):
        self.path = path

    async def load(self):
        def inner(x):
            return x
        return inner


# %% Plot
x = 1
";
        let symbols = outline("py", src);
        assert_eq!(
            names(&symbols),
            vec![
                ("TRIPS".to_owned(), SymbolKind::Variable, 0),
                ("MIN_KM".to_owned(), SymbolKind::Variable, 0),
                ("trips".to_owned(), SymbolKind::Function, 0),
                ("Fares".to_owned(), SymbolKind::Class, 0),
                ("__init__".to_owned(), SymbolKind::Method, 1),
                ("load".to_owned(), SymbolKind::Method, 1),
                ("inner".to_owned(), SymbolKind::Function, 2),
                ("Plot".to_owned(), SymbolKind::Cell, 0),
                ("x".to_owned(), SymbolKind::Variable, 0),
            ]
        );
        let init = &symbols[4];
        assert_eq!(init.detail, "(self, path: str, *, limit: int = 10)");
        assert_eq!((init.line, init.column), (16, 8));
        assert_eq!(symbols[3].detail, "(Base)", "bases");
        assert_eq!(symbols[2].detail, "()");
        assert_eq!(enclosing(&symbols, 18), Some(4), "inside __init__");
        assert_eq!(enclosing(&symbols, 0), None, "above everything");
    }

    #[test]
    fn long_and_wrapped_signatures_are_cut() {
        let s = outline("py", "def f(a,\n      b):\n    pass\n");
        assert_eq!(s[0].detail, "(a…)");
        let long = format!("def g({}):\n", "argument, ".repeat(10));
        let s = outline("py", &long);
        assert!(s[0].detail.ends_with('…') && s[0].detail.chars().count() == MAX_DETAIL);
    }

    #[test]
    fn outlines_sql() {
        let src = "\
-- Boroughs
CREATE OR REPLACE VIEW busy AS
SELECT * FROM trips WHERE fare > 10;

WITH zoned AS (
    SELECT * FROM trips JOIN zones USING (zone_id)
), totals AS (SELECT borough, count(*) AS n FROM zoned GROUP BY 1)
SELECT * FROM totals;

CREATE TABLE IF NOT EXISTS \"clean\" AS SELECT 1;
INSERT INTO clean SELECT 2;
SELECT ';CREATE TABLE fake' AS s;
";
        let symbols = outline("sql", src);
        assert_eq!(
            names(&symbols),
            vec![
                ("busy".to_owned(), SymbolKind::View, 0),
                ("SELECT".to_owned(), SymbolKind::Statement, 0),
                ("zoned".to_owned(), SymbolKind::Cte, 1),
                ("totals".to_owned(), SymbolKind::Cte, 1),
                ("clean".to_owned(), SymbolKind::Table, 0),
                ("INSERT".to_owned(), SymbolKind::Statement, 0),
                ("SELECT".to_owned(), SymbolKind::Statement, 0),
            ]
        );
        assert_eq!(symbols[0].detail, "from trips");
        assert_eq!(symbols[0].line, 1);
        assert_eq!(symbols[1].detail, "from totals");
        assert_eq!(symbols[1].line, 4, "WITH starts the statement");
        assert_eq!((symbols[3].line, symbols[3].column), (6, 3));
        assert_eq!(symbols[5].detail, "into clean");
    }

    #[test]
    fn outlines_markdown_and_nothing_else() {
        let src = "# Taxi\n\nText\n\n## Data\n```\n# not a heading\n```\n### Notes\n#nospace\n";
        assert_eq!(
            names(&outline("md", src)),
            vec![
                ("Taxi".to_owned(), SymbolKind::Heading, 0),
                ("Data".to_owned(), SymbolKind::Heading, 1),
                ("Notes".to_owned(), SymbolKind::Heading, 2),
            ]
        );
        assert_eq!(outline("csv", "a,b\n"), Vec::new());
    }
}
