// SPDX-License-Identifier: Apache-2.0
//! Highlighting: one line's tokens tagged for their colors, using what the
//! tokens around them say (a name after `def` is a function, a name before
//! `(` is called, a name after `FROM` is a table).

use std::ops::Range;

use crate::{python, r, sql};

/// The languages DataWorks highlights.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Language {
    /// No highlighting.
    #[default]
    Plain,
    /// Python.
    Python,
    /// SQL.
    Sql,
    /// R.
    R,
}

impl Language {
    /// The language of a file with extension `ext`.
    #[must_use]
    pub fn from_extension(ext: &str) -> Self {
        match ext.to_ascii_lowercase().as_str() {
            "py" | "pyi" | "pyw" => Self::Python,
            "sql" => Self::Sql,
            "r" => Self::R,
            _ => Self::Plain,
        }
    }

    /// The marker that starts a line comment.
    #[must_use]
    pub const fn line_comment(self) -> Option<&'static str> {
        match self {
            Self::Python | Self::R => Some("#"),
            Self::Sql => Some("--"),
            Self::Plain => None,
        }
    }
}

/// What a piece of code is, for its color.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tag {
    /// `def`, `SELECT`.
    Keyword,
    /// `+`, `=`.
    Operator,
    /// String literals.
    String,
    /// Escapes inside strings.
    Escape,
    /// Numbers.
    Number,
    /// `True`, `None`, `NULL`, `ALL_CAPS` names.
    Constant,
    /// Comments.
    Comment,
    /// Function names, called or defined.
    Function,
    /// Built-in functions such as `print` and `len`.
    Builtin,
    /// Types, classes and tables.
    Type,
    /// Attributes.
    Property,
    /// Parameters.
    Parameter,
    /// Brackets, commas and the like.
    Punctuation,
}

/// A tagged piece of a line: bytes `range` of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    /// Bytes of the line.
    pub range: Range<usize>,
    /// What it is.
    pub tag: Tag,
}

/// Where highlighting stands between two lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LineState {
    /// Nothing open (and the state of plain text).
    #[default]
    Start,
    /// Inside a Python string.
    Python(python::State),
    /// Inside a SQL string, quoted name or comment.
    Sql(sql::State),
    /// Inside an R string.
    R(r::State),
}

/// The tagged spans of `line` in `language`, sorted and not overlapping,
/// and the state the next line starts in. `line` may end in a line break.
#[must_use]
pub fn highlight_line(language: Language, line: &str, state: LineState) -> (Vec<Span>, LineState) {
    match language {
        Language::Plain => (Vec::new(), LineState::Start),
        Language::Python => {
            let state = match state {
                LineState::Python(s) => s,
                LineState::Start | LineState::Sql(_) | LineState::R(_) => python::State::Normal,
            };
            let (spans, end) = python_line(line, state);
            (
                spans,
                normal_or(end == python::State::Normal, LineState::Python(end)),
            )
        }
        Language::Sql => {
            let state = match state {
                LineState::Sql(s) => s,
                LineState::Start | LineState::Python(_) | LineState::R(_) => sql::State::Normal,
            };
            let (spans, end) = sql_line(line, state);
            (
                spans,
                normal_or(end == sql::State::Normal, LineState::Sql(end)),
            )
        }
        Language::R => {
            let state = match state {
                LineState::R(s) => s,
                LineState::Start | LineState::Python(_) | LineState::Sql(_) => r::State::Normal,
            };
            let (spans, end) = r_line(line, state);
            (spans, normal_or(end == r::State::Normal, LineState::R(end)))
        }
    }
}

const fn normal_or(normal: bool, open: LineState) -> LineState {
    if normal { LineState::Start } else { open }
}

/// Python's built-in functions and types, sorted.
const BUILTINS: [&str; 71] = [
    "__import__",
    "abs",
    "aiter",
    "all",
    "anext",
    "any",
    "ascii",
    "bin",
    "bool",
    "breakpoint",
    "bytearray",
    "bytes",
    "callable",
    "chr",
    "classmethod",
    "compile",
    "complex",
    "delattr",
    "dict",
    "dir",
    "divmod",
    "enumerate",
    "eval",
    "exec",
    "filter",
    "float",
    "format",
    "frozenset",
    "getattr",
    "globals",
    "hasattr",
    "hash",
    "help",
    "hex",
    "id",
    "input",
    "int",
    "isinstance",
    "issubclass",
    "iter",
    "len",
    "list",
    "locals",
    "map",
    "max",
    "memoryview",
    "min",
    "next",
    "object",
    "oct",
    "open",
    "ord",
    "pow",
    "print",
    "property",
    "range",
    "repr",
    "reversed",
    "round",
    "set",
    "setattr",
    "slice",
    "sorted",
    "staticmethod",
    "str",
    "sum",
    "super",
    "tuple",
    "type",
    "vars",
    "zip",
];

fn is_builtin(word: &str) -> bool {
    BUILTINS.binary_search(&word).is_ok()
}

/// Whether `word` is in `ALL_CAPS` (with at least two letters).
fn is_constant_name(word: &str) -> bool {
    word.bytes().filter(u8::is_ascii_uppercase).count() >= 2
        && word
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
}

/// What is around a Python name, for [`python_identifier`].
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent facts about one name"
)]
struct Around {
    after_def: bool,
    after_class: bool,
    after_dot: bool,
    before_call: bool,
    in_params: bool,
    soft_keyword: bool,
}

/// The tag for a Python name, from what is around it.
fn python_identifier(word: &str, at: Around) -> Option<Tag> {
    if at.after_def {
        Some(Tag::Function)
    } else if at.after_class {
        Some(Tag::Type)
    } else if at.in_params {
        Some(Tag::Parameter)
    } else if at.soft_keyword {
        Some(Tag::Keyword)
    } else if is_constant_name(word) {
        Some(Tag::Constant)
    } else if word.starts_with(|c: char| c.is_ascii_uppercase()) {
        Some(Tag::Type)
    } else if at.before_call {
        Some(if !at.after_dot && is_builtin(word) {
            Tag::Builtin
        } else {
            Tag::Function
        })
    } else if at.after_dot {
        Some(Tag::Property)
    } else if is_builtin(word) {
        Some(Tag::Builtin)
    } else {
        None
    }
}

/// Follows bracket `word` through the parameter list of a `def`: `params`
/// is the bracket depth inside it, once it opens after the name.
fn track_params(word: &str, params: &mut Option<usize>, after_def_name: &mut bool) {
    match (word, *params) {
        ("(", None) if *after_def_name => *params = Some(1),
        ("(" | "[" | "{", Some(d)) => *params = Some(d + 1),
        (")" | "]" | "}", Some(1)) => {
            *params = None;
            *after_def_name = false;
        }
        (")" | "]" | "}", Some(d)) => *params = Some(d - 1),
        _ => {}
    }
}

/// Tags for one line of Python.
fn python_line(line: &str, state: python::State) -> (Vec<Span>, python::State) {
    use python::TokenKind as K;
    let (tokens, end) = python::scan(line, state);
    let text = |i: usize| &line[tokens[i].range.clone()];
    // The tokens that matter for context: not spaces or comments.
    let code: Vec<usize> = (0..tokens.len())
        .filter(|&i| !matches!(tokens[i].kind, K::Whitespace | K::Comment))
        .collect();
    let is = |i: Option<usize>, kind: K, s: &str| {
        i.is_some_and(|i| tokens[i].kind == kind && text(i) == s)
    };
    let ends_in_colon = is(code.last().copied(), K::Punctuation, ":");
    let mut out = Vec::new();
    // Bracket depth inside a `def`'s parameter list, once it opens.
    let mut params: Option<usize> = None;
    let mut after_def_name = false;
    for (n, &i) in code.iter().enumerate() {
        let prev = n.checked_sub(1).map(|k| code[k]);
        let next = code.get(n + 1).copied();
        let word = text(i);
        let tag = match tokens[i].kind {
            K::Keyword if matches!(word, "True" | "False" | "None") => Some(Tag::Constant),
            K::Keyword | K::Interpolation => Some(Tag::Keyword),
            K::Identifier => {
                let in_params = params == Some(1)
                    && (is(prev, K::Punctuation, "(")
                        || is(prev, K::Punctuation, ",")
                        || is(prev, K::Operator, "*")
                        || is(prev, K::Operator, "**"));
                if is(prev, K::Keyword, "def") {
                    after_def_name = true;
                }
                let soft_keyword = n == 0
                    && matches!(word, "match" | "case")
                    && ends_in_colon
                    && code.len() > 2
                    && !is(next, K::Operator, "=")
                    && !is(next, K::Punctuation, ".");
                python_identifier(
                    word,
                    Around {
                        after_def: is(prev, K::Keyword, "def"),
                        after_class: is(prev, K::Keyword, "class"),
                        after_dot: is(prev, K::Punctuation, "."),
                        before_call: is(next, K::Punctuation, "("),
                        in_params,
                        soft_keyword,
                    },
                )
            }
            K::String => Some(Tag::String),
            K::Escape => Some(Tag::Escape),
            K::Number => Some(Tag::Number),
            K::Operator => Some(Tag::Operator),
            K::Decorator => Some(Tag::Function),
            K::Embedded | K::Punctuation | K::Comment | K::Whitespace => None,
        };
        if tokens[i].kind == K::Punctuation {
            track_params(word, &mut params, &mut after_def_name);
        }
        if let Some(tag) = tag {
            out.push(Span {
                range: tokens[i].range.clone(),
                tag,
            });
        }
    }
    add_comments(
        &mut out,
        tokens
            .iter()
            .filter(|t| t.kind == K::Comment)
            .map(|t| t.range.clone()),
    );
    (out, end)
}

/// SQL keywords that name types.
const SQL_TYPES: [&str; 9] = [
    "BIGINT",
    "BOOLEAN",
    "DATE",
    "DOUBLE",
    "FLOAT",
    "INTEGER",
    "INTERVAL",
    "TIMESTAMP",
    "VARCHAR",
];

/// Keywords after which a name is a table.
const SQL_TABLE_BEFORE: [&str; 6] = ["FROM", "INTO", "JOIN", "TABLE", "UPDATE", "VIEW"];

/// Tags for one line of SQL.
fn sql_line(line: &str, state: sql::State) -> (Vec<Span>, sql::State) {
    use sql::TokenKind as K;
    let (tokens, end) = sql::scan(line, state);
    let text = |i: usize| &line[tokens[i].range.clone()];
    let code: Vec<usize> = (0..tokens.len())
        .filter(|&i| !matches!(tokens[i].kind, K::Whitespace | K::Comment))
        .collect();
    let mut out = Vec::new();
    for (n, &i) in code.iter().enumerate() {
        let prev = n.checked_sub(1).map(|k| code[k]);
        let next = code.get(n + 1).copied();
        let word = text(i);
        let upper = || word.to_ascii_uppercase();
        let tag = match tokens[i].kind {
            K::Keyword if matches!(upper().as_str(), "TRUE" | "FALSE" | "NULL") => {
                Some(Tag::Constant)
            }
            K::Keyword if SQL_TYPES.contains(&upper().as_str()) => Some(Tag::Type),
            K::Keyword => Some(Tag::Keyword),
            K::Identifier if next.is_some_and(|j| text(j) == "(") => Some(Tag::Function),
            K::Identifier
                if prev.is_some_and(|j| {
                    tokens[j].kind == K::Keyword
                        && SQL_TABLE_BEFORE.contains(&text(j).to_ascii_uppercase().as_str())
                }) =>
            {
                Some(Tag::Type)
            }
            K::String => Some(Tag::String),
            K::Number => Some(Tag::Number),
            K::Semicolon => Some(Tag::Punctuation),
            K::Symbol if matches!(word, "(" | ")" | "," | ".") => Some(Tag::Punctuation),
            K::Symbol => Some(Tag::Operator),
            K::Identifier | K::QuotedIdentifier | K::Comment | K::Whitespace => None,
        };
        if let Some(tag) = tag {
            out.push(Span {
                range: tokens[i].range.clone(),
                tag,
            });
        }
    }
    add_comments(
        &mut out,
        tokens
            .iter()
            .filter(|t| t.kind == K::Comment)
            .map(|t| t.range.clone()),
    );
    (out, end)
}

/// R functions common enough to color as built in, sorted.
const R_BUILTINS: [&str; 64] = [
    "Filter",
    "Map",
    "Reduce",
    "Sys.Date",
    "Sys.time",
    "abs",
    "apply",
    "as.character",
    "as.factor",
    "as.integer",
    "as.numeric",
    "c",
    "cat",
    "cbind",
    "data.frame",
    "do.call",
    "exp",
    "factor",
    "format",
    "get",
    "head",
    "identical",
    "ifelse",
    "invisible",
    "is.na",
    "is.null",
    "lapply",
    "length",
    "levels",
    "library",
    "list",
    "log",
    "mapply",
    "matrix",
    "max",
    "mean",
    "median",
    "message",
    "min",
    "names",
    "nchar",
    "ncol",
    "nrow",
    "order",
    "paste",
    "paste0",
    "print",
    "range",
    "rbind",
    "rep",
    "require",
    "rev",
    "round",
    "sapply",
    "seq",
    "seq_along",
    "seq_len",
    "sort",
    "sprintf",
    "sqrt",
    "stop",
    "sum",
    "tail",
    "unique",
];

/// The tag for an R name, from the tokens before and after it; `in_params`
/// when it is directly inside a `function`'s parameter list.
fn r_identifier(
    word: &str,
    prev: Option<(r::TokenKind, &str)>,
    next: Option<(r::TokenKind, &str)>,
    after_next: Option<(r::TokenKind, &str)>,
    in_params: bool,
) -> Option<Tag> {
    use r::TokenKind as K;
    let separated = matches!(prev, Some((K::Punctuation, "(" | ",")));
    let named = matches!(next, Some((K::Operator, "=")));
    let defines = matches!(next, Some((K::Operator, "<-" | "=")))
        && matches!(after_next, Some((K::Keyword, "function" | "\\")));
    if separated && (in_params || named) {
        Some(Tag::Parameter)
    } else if matches!(next, Some((K::Operator, "::" | ":::"))) {
        Some(Tag::Type)
    } else if defines || matches!(next, Some((K::Punctuation, "("))) {
        let qualified = matches!(prev, Some((K::Operator, "::" | ":::")));
        Some(
            if !defines && !qualified && R_BUILTINS.binary_search(&word).is_ok() {
                Tag::Builtin
            } else {
                Tag::Function
            },
        )
    } else if matches!(prev, Some((K::Operator, "$") | (K::Punctuation, "@"))) {
        Some(Tag::Property)
    } else {
        None
    }
}

/// Tags for one line of R.
fn r_line(line: &str, state: r::State) -> (Vec<Span>, r::State) {
    use r::TokenKind as K;
    let (tokens, end) = r::scan(line, state);
    let text = |i: usize| &line[tokens[i].range.clone()];
    let code: Vec<usize> = (0..tokens.len())
        .filter(|&i| !matches!(tokens[i].kind, K::Whitespace | K::Comment))
        .collect();
    let mut out = Vec::new();
    // Bracket depth inside a `function`'s parameter list, once it opens.
    let mut params: Option<usize> = None;
    let mut after_function = false;
    for (n, &i) in code.iter().enumerate() {
        let prev = n.checked_sub(1).map(|k| code[k]);
        let next = code.get(n + 1).copied();
        let after_next = code.get(n + 2).copied();
        let word = text(i);
        let tag = match tokens[i].kind {
            K::Keyword if r::is_constant(word) => Some(Tag::Constant),
            K::Keyword => {
                after_function = word == "function" || word == "\\";
                Some(Tag::Keyword)
            }
            K::Identifier => {
                let at = |j: Option<usize>| j.map(|j| (tokens[j].kind, text(j)));
                r_identifier(word, at(prev), at(next), at(after_next), params == Some(1))
            }
            K::String => Some(Tag::String),
            K::Escape => Some(Tag::Escape),
            K::Number => Some(Tag::Number),
            K::Operator => Some(Tag::Operator),
            K::QuotedIdentifier | K::Punctuation | K::Comment | K::Whitespace => None,
        };
        if tokens[i].kind == K::Punctuation {
            match (word, params) {
                ("(", None) if after_function => params = Some(1),
                ("(" | "[" | "{", Some(d)) => params = Some(d + 1),
                (")" | "]" | "}", Some(1)) => {
                    params = None;
                    after_function = false;
                }
                (")" | "]" | "}", Some(d)) => params = Some(d - 1),
                _ => {}
            }
        }
        if let Some(tag) = tag {
            out.push(Span {
                range: tokens[i].range.clone(),
                tag,
            });
        }
    }
    add_comments(
        &mut out,
        tokens
            .iter()
            .filter(|t| t.kind == K::Comment)
            .map(|t| t.range.clone()),
    );
    (out, end)
}

/// Adds comment spans to `out`, keeping it sorted. A comment's line break
/// is not part of it.
fn add_comments(out: &mut Vec<Span>, comments: impl Iterator<Item = Range<usize>>) {
    let before = out.len();
    out.extend(comments.map(|range| Span {
        range,
        tag: Tag::Comment,
    }));
    if out.len() > before {
        out.sort_by_key(|s| s.range.start);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tags(language: Language, line: &str) -> Vec<(&str, Tag)> {
        highlight_line(language, line, LineState::Start)
            .0
            .into_iter()
            .map(|s| (&line[s.range], s.tag))
            .collect()
    }

    #[test]
    fn knows_languages() {
        assert_eq!(Language::from_extension("PY"), Language::Python, "case");
        assert_eq!(Language::from_extension("sql"), Language::Sql, "sql");
        assert_eq!(Language::from_extension("csv"), Language::Plain, "other");
        assert_eq!(Language::Sql.line_comment(), Some("--"), "sql");
        assert_eq!(Language::Python.line_comment(), Some("#"), "python");
        assert_eq!(Language::Plain.line_comment(), None, "plain");
        assert_eq!(
            highlight_line(Language::Plain, "def x", LineState::Start),
            (Vec::new(), LineState::Start),
            "plain text"
        );
        assert!(BUILTINS.windows(2).all(|w| w[0] < w[1]), "sorted");
        assert!(R_BUILTINS.windows(2).all(|w| w[0] < w[1]), "sorted");
        assert_eq!(Language::from_extension("R"), Language::R, "R");
        assert_eq!(Language::R.line_comment(), Some("#"), "R");
    }

    #[test]
    fn highlights_r() {
        use Tag as T;
        assert_eq!(
            tags(Language::R, "by_zone <- function(df, n = 10L) {"),
            [
                ("by_zone", T::Function),
                ("<-", T::Operator),
                ("function", T::Keyword),
                ("df", T::Parameter),
                ("n", T::Parameter),
                ("=", T::Operator),
                ("10L", T::Number),
            ]
        );
        assert_eq!(
            tags(
                Language::R,
                "x <- dplyr::filter(trips, fare > 2) |> head(n = 5) # top"
            ),
            [
                ("<-", T::Operator),
                ("dplyr", T::Type),
                ("::", T::Operator),
                ("filter", T::Function),
                (">", T::Operator),
                ("2", T::Number),
                ("|>", T::Operator),
                ("head", T::Builtin),
                ("n", T::Parameter),
                ("=", T::Operator),
                ("5", T::Number),
                ("# top", T::Comment),
            ]
        );
        assert_eq!(
            tags(Language::R, "if (is.na(d$fare)) NULL else \"a\\n\""),
            [
                ("if", T::Keyword),
                ("is.na", T::Builtin),
                ("$", T::Operator),
                ("fare", T::Property),
                ("NULL", T::Constant),
                ("else", T::Keyword),
                ("\"a", T::String),
                ("\\n", T::Escape),
                ("\"", T::String),
            ]
        );
        assert_eq!(
            tags(Language::R, "sq <- \\(v) v^2"),
            [
                ("sq", T::Function),
                ("<-", T::Operator),
                ("\\", T::Keyword),
                ("v", T::Parameter),
                ("^", T::Operator),
                ("2", T::Number),
            ],
            "a lambda"
        );
    }

    #[test]
    fn highlights_python() {
        use Tag as T;
        assert_eq!(
            tags(Language::Python, "def f(x, *rest, y: int = MAX) -> None:"),
            [
                ("def", T::Keyword),
                ("f", T::Function),
                ("x", T::Parameter),
                ("*", T::Operator),
                ("rest", T::Parameter),
                ("y", T::Parameter),
                ("int", T::Builtin),
                ("=", T::Operator),
                ("MAX", T::Constant),
                ("->", T::Operator),
                ("None", T::Constant),
            ]
        );
        assert_eq!(
            tags(
                Language::Python,
                "    return len(x) + df.groupby(k).size  # done"
            ),
            [
                ("return", T::Keyword),
                ("len", T::Builtin),
                ("+", T::Operator),
                ("groupby", T::Function),
                ("size", T::Property),
                ("# done", T::Comment),
            ]
        );
        assert_eq!(
            tags(
                Language::Python,
                "class Trip(Base): x = f\"{a}\\n\" if True else 1"
            ),
            [
                ("class", T::Keyword),
                ("Trip", T::Type),
                ("Base", T::Type),
                ("=", T::Operator),
                ("f\"", T::String),
                ("{", T::Keyword),
                ("}", T::Keyword),
                ("\\n", T::Escape),
                ("\"", T::String),
                ("if", T::Keyword),
                ("True", T::Constant),
                ("else", T::Keyword),
                ("1", T::Number),
            ]
        );
    }

    #[test]
    fn highlights_python_by_context() {
        use Tag as T;
        assert_eq!(
            tags(Language::Python, "@dataclass"),
            [("@dataclass", T::Function)],
            "decorators"
        );
        assert_eq!(
            tags(Language::Python, "match point:"),
            [("match", T::Keyword)],
            "a soft keyword"
        );
        assert_eq!(
            tags(Language::Python, "match = 1"),
            [("=", T::Operator), ("1", T::Number)]
        );
        assert_eq!(
            tags(Language::Python, "def g(a=[1, (2)], b=3): pass"),
            [
                ("def", T::Keyword),
                ("g", T::Function),
                ("a", T::Parameter),
                ("=", T::Operator),
                ("1", T::Number),
                ("2", T::Number),
                ("b", T::Parameter),
                ("=", T::Operator),
                ("3", T::Number),
                ("pass", T::Keyword),
            ],
            "nested brackets in defaults"
        );
    }

    #[test]
    fn highlights_sql() {
        use Tag as T;
        assert_eq!(
            tags(
                Language::Sql,
                "SELECT count(*), 'a' FROM trips t JOIN db.zones -- all"
            ),
            [
                ("SELECT", T::Keyword),
                ("count", T::Function),
                ("(", T::Punctuation),
                ("*", T::Operator),
                (")", T::Punctuation),
                (",", T::Punctuation),
                ("'a'", T::String),
                ("FROM", T::Keyword),
                ("trips", T::Type),
                ("JOIN", T::Keyword),
                ("db", T::Type),
                (".", T::Punctuation),
                ("-- all", T::Comment),
            ]
        );
        assert_eq!(
            tags(
                Language::Sql,
                "WHERE x IS NOT NULL AND d > DATE '2024-01-01';"
            ),
            [
                ("WHERE", T::Keyword),
                ("IS", T::Keyword),
                ("NOT", T::Keyword),
                ("NULL", T::Constant),
                ("AND", T::Keyword),
                (">", T::Operator),
                ("DATE", T::Type),
                ("'2024-01-01'", T::String),
                (";", T::Punctuation),
            ]
        );
    }

    #[test]
    fn carries_state_between_lines() {
        let (spans, state) = highlight_line(Language::Python, "x = '''doc\n", LineState::Start);
        assert!(matches!(state, LineState::Python(_)), "open: {state:?}");
        assert_eq!(spans.last().map(|s| s.tag), Some(Tag::String), "string");
        let (spans, state) = highlight_line(Language::Python, "more''' + 1", state);
        assert_eq!(state, LineState::Start, "closed");
        assert_eq!(
            spans[0],
            Span {
                range: 0..7,
                tag: Tag::String
            },
            "continues"
        );

        let (_, state) = highlight_line(Language::Sql, "/* a", LineState::Start);
        assert!(matches!(state, LineState::Sql(_)), "open comment");
        let (spans, state) = highlight_line(Language::Sql, "b */ SELECT", state);
        assert_eq!(
            (spans[0].tag, state),
            (Tag::Comment, LineState::Start),
            "closed"
        );
        // A state from another language is ignored.
        let (_, s) = highlight_line(Language::Sql, "x", LineState::Python(python::State::Normal));
        assert_eq!(s, LineState::Start, "fresh");
        let (_, s) = highlight_line(Language::Python, "x", LineState::Sql(sql::State::String));
        assert_eq!(s, LineState::Start, "fresh");

        let (_, state) = highlight_line(Language::R, "x <- 'a", LineState::Start);
        assert!(matches!(state, LineState::R(_)), "open R string");
        let (spans, state) = highlight_line(Language::R, "b' + 1", state);
        assert_eq!(
            (spans[0].tag, state),
            (Tag::String, LineState::Start),
            "closed"
        );
        let (_, s) = highlight_line(Language::R, "x", LineState::Sql(sql::State::String));
        assert_eq!(s, LineState::Start, "fresh");
        let (_, s) = highlight_line(Language::Sql, "x", LineState::R(r::State::Normal));
        assert_eq!(s, LineState::Start, "fresh");
    }
}
