// SPDX-License-Identifier: Apache-2.0
//! Python highlighting for file tabs: a small line lexer that carries
//! triple-quoted strings across lines. It colors what reading code needs
//! (keywords, strings, numbers, comments, and the names `def`, `class` and
//! decorators introduce); language intelligence comes with the agents.

use std::ops::Range;

use dataworks_ui::Syntax;
use iced::Color;
use iced::advanced::text::highlighter::Highlighter;

const KEYWORDS: [&str; 35] = [
    "and", "as", "assert", "async", "await", "break", "case", "class", "continue", "def", "del",
    "elif", "else", "except", "finally", "for", "from", "global", "if", "import", "in", "is",
    "lambda", "match", "nonlocal", "not", "or", "pass", "raise", "return", "try", "type", "while",
    "with", "yield",
];

const CONSTANTS: [&str; 3] = ["True", "False", "None"];

/// Where a line starts: in code, or inside a triple-quoted string opened by
/// this quote character.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum State {
    #[default]
    Code,
    Triple(char),
}

/// Colored spans of a line.
pub(crate) type Spans = Vec<(Range<usize>, Kind)>;

/// What a span of a line is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Keyword,
    Constant,
    String,
    Number,
    Comment,
    /// A name `def` or `class` introduces, or a decorator.
    Definition,
    Plain,
}

/// Splits `line` into colored spans, starting in `state`; returns the spans
/// and the state the next line starts in. Spaces and plain symbols are
/// left out.
pub(crate) fn scan(line: &str, state: State) -> (Spans, State) {
    let bytes = line.as_bytes();
    let mut spans = Vec::new();
    let mut i = 0;
    if let State::Triple(q) = state {
        match find_triple(line, 0, q) {
            Some(end) => {
                spans.push((0..end, Kind::String));
                i = end;
            }
            None => return (vec![(0..line.len(), Kind::String)], state),
        }
    }
    let mut after_def = false;
    while i < bytes.len() {
        let c = bytes[i];
        let start = i;
        if c == b'#' {
            spans.push((i..line.len(), Kind::Comment));
            break;
        }
        if let Some((open, quote)) = string_start(line, i) {
            let q = char::from(quote);
            if line[open..].starts_with(&format!("{q}{q}{q}")) {
                let Some(end) = find_triple(line, open + 3, q) else {
                    spans.push((start..line.len(), Kind::String));
                    return (spans, State::Triple(q));
                };
                spans.push((start..end, Kind::String));
                i = end;
                continue;
            }
            let end = find_quote(bytes, open + 1, quote);
            spans.push((start..end, Kind::String));
            i = end;
            continue;
        }
        if c.is_ascii_digit() || (c == b'.' && bytes.get(i + 1).is_some_and(u8::is_ascii_digit)) {
            i = number_end(bytes, i);
            spans.push((start..i, Kind::Number));
            continue;
        }
        if c == b'@' && bytes.get(i + 1).is_some_and(|b| is_name_start(*b)) {
            i += 1;
            while i < bytes.len() && (is_name(bytes[i]) || bytes[i] == b'.') {
                i += 1;
            }
            spans.push((start..i, Kind::Definition));
            continue;
        }
        if is_name_start(c) {
            while i < bytes.len() && is_name(bytes[i]) {
                i += 1;
            }
            let word = &line[start..i];
            let kind = if after_def {
                Kind::Definition
            } else if KEYWORDS.contains(&word) {
                Kind::Keyword
            } else if CONSTANTS.contains(&word) {
                Kind::Constant
            } else {
                Kind::Plain
            };
            after_def = matches!(word, "def" | "class");
            if kind != Kind::Plain {
                spans.push((start..i, kind));
            }
            continue;
        }
        if !c.is_ascii_whitespace() {
            after_def = false;
        }
        // Skip one character, whatever its width.
        i += line[i..].chars().next().map_or(1, char::len_utf8);
    }
    (spans, State::Code)
}

const fn is_name_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_' || b >= 0x80
}

const fn is_name(b: u8) -> bool {
    is_name_start(b) || b.is_ascii_digit()
}

/// The opening quote's index and byte when a string (with an optional
/// `r`, `b`, `f`, `u` prefix) starts at `i`.
fn string_start(line: &str, i: usize) -> Option<(usize, u8)> {
    let bytes = line.as_bytes();
    let prefix = bytes[i..]
        .iter()
        .take(2)
        .take_while(|b| matches!(b.to_ascii_lowercase(), b'r' | b'b' | b'f' | b'u'))
        .count();
    // A prefix only counts right before a quote, and not inside a name.
    if prefix > 0 && i > 0 && is_name(bytes[i - 1]) {
        return None;
    }
    (0..=prefix).find_map(|p| {
        let q = *bytes.get(i + p)?;
        matches!(q, b'\'' | b'"').then_some((i + p, q))
    })
}

/// The end of a one-line string whose body starts at `from`: after the
/// closing quote, or the end of the line.
fn find_quote(bytes: &[u8], from: usize, quote: u8) -> usize {
    let mut i = from;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b if b == quote => return i + 1,
            _ => i += 1,
        }
    }
    bytes.len()
}

/// The end of a triple-quoted string whose body starts at `from`, if it
/// closes on this line.
fn find_triple(line: &str, from: usize, quote: char) -> Option<usize> {
    let close = format!("{quote}{quote}{quote}");
    let bytes = line.as_bytes();
    let mut i = from;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i += 2;
        } else if line[i..].starts_with(&close) {
            return Some(i + 3);
        } else {
            i += 1;
        }
    }
    None
}

fn number_end(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() {
        let b = bytes[i];
        let exponent_sign = matches!(b, b'+' | b'-')
            && i > 0
            && matches!(bytes[i - 1], b'e' | b'E')
            && !bytes[..i].starts_with(b"0x");
        if b.is_ascii_alphanumeric() || b == b'_' || b == b'.' || exponent_sign {
            i += 1;
        } else {
            break;
        }
    }
    i
}

/// Highlights Python one line at a time.
#[derive(Debug)]
pub(crate) struct Python {
    syntax: Syntax,
    starts: Vec<State>,
    current: usize,
}

impl Python {
    const fn color(&self, kind: Kind) -> Color {
        let s = self.syntax;
        match kind {
            Kind::Keyword => s.keyword,
            Kind::Constant | Kind::Number => s.number,
            Kind::String => s.string,
            Kind::Comment => s.comment,
            Kind::Definition => s.table,
            Kind::Plain => s.plain,
        }
    }
}

impl Highlighter for Python {
    type Settings = Syntax;
    type Highlight = Color;
    type Iterator<'a> = std::vec::IntoIter<(Range<usize>, Color)>;

    fn new(settings: &Self::Settings) -> Self {
        Self {
            syntax: *settings,
            starts: vec![State::Code],
            current: 0,
        }
    }

    fn update(&mut self, new_settings: &Self::Settings) {
        self.syntax = *new_settings;
        self.change_line(0);
    }

    fn change_line(&mut self, line: usize) {
        self.starts.truncate(line + 1);
        self.current = line.min(self.starts.len() - 1);
    }

    fn highlight_line(&mut self, line: &str) -> Self::Iterator<'_> {
        let start = self.starts.get(self.current).copied().unwrap_or_default();
        let (spans, end) = scan(line, start);
        self.current += 1;
        self.starts.truncate(self.current);
        self.starts.push(end);
        spans
            .into_iter()
            .map(|(r, k)| (r, self.color(k)))
            .collect::<Vec<_>>()
            .into_iter()
    }

    fn current_line(&self) -> usize {
        self.current
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dataworks_ui::Tokens;

    fn kinds(line: &str) -> Vec<(&str, Kind)> {
        scan(line, State::Code)
            .0
            .into_iter()
            .map(|(r, k)| (&line[r], k))
            .collect()
    }

    #[test]
    fn colors_python() {
        assert_eq!(
            kinds("def fare_per_mile(trips, *, min_miles=0.5):  # ok"),
            [
                ("def", Kind::Keyword),
                ("fare_per_mile", Kind::Definition),
                ("0.5", Kind::Number),
                ("# ok", Kind::Comment),
            ],
            "def"
        );
        assert_eq!(
            kinds("@app.route('/x') class"),
            [
                ("@app.route", Kind::Definition),
                ("'/x'", Kind::String),
                ("class", Kind::Keyword),
            ],
            "decorator"
        );
        assert_eq!(
            kinds(r#"x = f"{a}" + rb'\'' + "open"#),
            [
                (r#"f"{a}""#, Kind::String),
                (r"rb'\''", Kind::String),
                ("\"open", Kind::String),
            ],
            "prefixes, escapes, unclosed"
        );
        assert_eq!(
            kinds("if x is None and 1e-3 > 0x1F: return True"),
            [
                ("if", Kind::Keyword),
                ("is", Kind::Keyword),
                ("None", Kind::Constant),
                ("and", Kind::Keyword),
                ("1e-3", Kind::Number),
                ("0x1F", Kind::Number),
                ("return", Kind::Keyword),
                ("True", Kind::Constant),
            ],
            "constants and numbers"
        );
        assert_eq!(kinds("bar = .5"), [(".5", Kind::Number)], "leading dot");
        assert_eq!(kinds("buffer = 1"), [("1", Kind::Number)], "not a prefix");
        assert_eq!(
            kinds("名前 = 'é'"),
            [("'é'", Kind::String)],
            "non-ASCII names"
        );
        assert_eq!(kinds("x = y - 1")[0], ("1", Kind::Number), "minus");
    }

    #[test]
    fn carries_docstrings_across_lines() {
        let (spans, state) = scan("    '''Summary", State::Code);
        assert_eq!(spans, [(4..14, Kind::String)], "opened");
        assert_eq!(state, State::Triple('\''), "inside");
        let (spans, state) = scan("still inside", state);
        assert_eq!(spans, [(0..12, Kind::String)], "whole line");
        let (spans, state) = scan(r"end \''' ''' + 1", state);
        assert_eq!(spans[0], (0..12, Kind::String), "escaped quotes skipped");
        assert_eq!(spans[1].1, Kind::Number, "code after");
        assert_eq!(state, State::Code, "closed");
        let (spans, state) = scan(r#"s = """one line""""#, State::Code);
        assert_eq!(spans, [(4..18, Kind::String)], "closed on its line");
        assert_eq!(state, State::Code, "and done");
    }

    #[test]
    fn highlights_line_by_line() {
        let syntax = Tokens::DARK.syntax();
        let mut h = Python::new(&syntax);
        let first: Vec<_> = h.highlight_line("import polars as pl").collect();
        assert_eq!(first[0], (0..6, syntax.keyword), "keyword");
        let _ = h.highlight_line("\"\"\"doc").count();
        let inside: Vec<_> = h.highlight_line("x = 1").collect();
        assert_eq!(inside, [(0..5, syntax.string)], "inside the docstring");
        assert_eq!(h.current_line(), 3, "three lines");
        h.change_line(1);
        assert_eq!(h.current_line(), 1, "restart at the edit");
        let _ = h.highlight_line("pass").count();
        let after: Vec<_> = h.highlight_line("x = 1").collect();
        assert_eq!(after, [(4..5, syntax.number)], "code again");
        h.change_line(9);
        assert_eq!(h.current_line(), 3, "clamped");
        let light = Tokens::LIGHT.syntax();
        h.update(&light);
        assert_eq!(h.current_line(), 0, "re-highlight");
        let spans: Vec<_> = h.highlight_line("def f(): '''x'''  # c").collect();
        assert_eq!(spans[1], (4..5, light.table), "definition");
        assert_eq!(spans[2], (9..16, light.string), "string");
        assert_eq!(spans[3], (18..21, light.comment), "comment");
    }
}
