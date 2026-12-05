// SPDX-License-Identifier: Apache-2.0
//! A small, forgiving SQL lexer.
//!
//! It never fails: unterminated strings and comments run to the end of the
//! input. The editor highlights one line at a time, so scanning can resume
//! from the [`State`] the previous line ended in.

use std::ops::Range;

pub mod format;
pub mod lint;

pub use format::format;
pub use lint::{Finding, lint};

/// What a token is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenKind {
    /// A reserved word such as `SELECT` (any case).
    Keyword,
    /// A bare name.
    Identifier,
    /// A `"double quoted"` name.
    QuotedIdentifier,
    /// A `'string'` or `$$dollar quoted$$` literal.
    String,
    /// A numeric literal.
    Number,
    /// A `-- line` or `/* block */` comment.
    Comment,
    /// `;`, which ends a statement.
    Semicolon,
    /// Any other symbol: operators, commas, parentheses.
    Symbol,
    /// Spaces, tabs and newlines.
    Whitespace,
}

/// A token's kind and its byte range in the scanned text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    /// What the token is.
    pub kind: TokenKind,
    /// Byte range in the scanned text.
    pub range: Range<usize>,
}

/// Where scanning stands at the end of a chunk of text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum State {
    /// Between tokens.
    #[default]
    Normal,
    /// Inside a `/* block comment */`.
    BlockComment,
    /// Inside a `'string'`.
    String,
    /// Inside a `"quoted identifier"`.
    QuotedIdentifier,
    /// Inside a `$$dollar quoted$$` string.
    DollarString,
}

/// Reserved words highlighted as keywords: upper case, sorted.
const KEYWORDS: [&str; 128] = [
    "ADD",
    "ALL",
    "ALTER",
    "AND",
    "ANTI",
    "ANY",
    "AS",
    "ASC",
    "ASOF",
    "ATTACH",
    "BEGIN",
    "BETWEEN",
    "BIGINT",
    "BOOLEAN",
    "BOTH",
    "BY",
    "CASE",
    "CAST",
    "CHECK",
    "COLUMN",
    "COMMIT",
    "CONSTRAINT",
    "COPY",
    "CREATE",
    "CROSS",
    "CUBE",
    "CURRENT",
    "DATE",
    "DEFAULT",
    "DELETE",
    "DESC",
    "DESCRIBE",
    "DETACH",
    "DISTINCT",
    "DOUBLE",
    "DROP",
    "ELSE",
    "END",
    "EXCEPT",
    "EXCLUDE",
    "EXISTS",
    "EXPLAIN",
    "FALSE",
    "FETCH",
    "FILTER",
    "FIRST",
    "FLOAT",
    "FOLLOWING",
    "FOR",
    "FOREIGN",
    "FROM",
    "FULL",
    "GROUP",
    "GROUPING",
    "HAVING",
    "IF",
    "ILIKE",
    "IN",
    "INNER",
    "INSERT",
    "INSTALL",
    "INTEGER",
    "INTERSECT",
    "INTERVAL",
    "INTO",
    "IS",
    "JOIN",
    "KEY",
    "LAST",
    "LATERAL",
    "LEFT",
    "LIKE",
    "LIMIT",
    "LOAD",
    "MACRO",
    "NATURAL",
    "NOT",
    "NULL",
    "NULLS",
    "OFFSET",
    "ON",
    "OR",
    "ORDER",
    "OUTER",
    "OVER",
    "PARTITION",
    "PIVOT",
    "POSITIONAL",
    "PRAGMA",
    "PRECEDING",
    "PRIMARY",
    "QUALIFY",
    "RANGE",
    "RECURSIVE",
    "REFERENCES",
    "REPLACE",
    "RETURNING",
    "RIGHT",
    "ROLLBACK",
    "ROLLUP",
    "ROW",
    "ROWS",
    "SAMPLE",
    "SCHEMA",
    "SELECT",
    "SEMI",
    "SEQUENCE",
    "SET",
    "SHOW",
    "SUMMARIZE",
    "TABLE",
    "TEMP",
    "TEMPORARY",
    "THEN",
    "TIMESTAMP",
    "TRUE",
    "UNBOUNDED",
    "UNION",
    "UNPIVOT",
    "UPDATE",
    "USING",
    "VALUES",
    "VARCHAR",
    "VIEW",
    "WHEN",
    "WHERE",
    "WINDOW",
    "WITH",
];

/// Whether `word` is a SQL keyword (case-insensitive).
#[must_use]
pub fn is_keyword(word: &str) -> bool {
    word.len() <= 12
        && KEYWORDS
            .binary_search(&word.to_ascii_uppercase().as_str())
            .is_ok()
}

/// Every keyword, upper case and sorted (for completion).
#[must_use]
pub const fn keywords() -> &'static [&'static str] {
    &KEYWORDS
}

/// Splits `text` into tokens covering every byte, starting in `state`.
/// Returns the tokens and the state at the end of `text`.
#[must_use]
pub fn scan(text: &str, state: State) -> (Vec<Token>, State) {
    let mut s = Scanner {
        text,
        bytes: text.as_bytes(),
        pos: 0,
        tokens: Vec::new(),
    };
    let mut state = state;
    // Finish a construct left open by the previous chunk.
    if state != State::Normal {
        state = s.resume(state);
    }
    while s.pos < s.bytes.len() && state == State::Normal {
        state = s.next_token();
    }
    (s.tokens, state)
}

/// Tokens of a complete text.
#[must_use]
pub fn tokenize(text: &str) -> Vec<Token> {
    scan(text, State::Normal).0
}

/// Byte ranges of the statements in `text`, split on `;` outside strings and
/// comments. Ranges are trimmed of surrounding whitespace; statements made
/// only of whitespace and comments are dropped.
#[must_use]
pub fn statements(text: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    let mut end = 0;
    for t in tokenize(text) {
        match t.kind {
            TokenKind::Semicolon => {
                if let Some(s) = start.take() {
                    out.push(s..end);
                }
            }
            TokenKind::Whitespace | TokenKind::Comment => {}
            _ => {
                start.get_or_insert(t.range.start);
                end = t.range.end;
            }
        }
    }
    if let Some(s) = start {
        out.push(s..end);
    }
    out
}

/// The statement the cursor at byte `offset` is in, DataGrip style: the
/// last one starting at or before it (so a cursor after `;` or on a blank
/// line runs the statement above), else the first.
#[must_use]
pub fn statement_at(text: &str, offset: usize) -> Option<Range<usize>> {
    let all = statements(text);
    all.iter()
        .rev()
        .find(|r| r.start <= offset)
        .or_else(|| all.first())
        .cloned()
}

/// The first keyword or identifier of `statement`, upper case, skipping
/// comments and parentheses.
#[must_use]
pub fn first_word(statement: &str) -> Option<String> {
    tokenize(statement)
        .into_iter()
        .find(|t| matches!(t.kind, TokenKind::Keyword | TokenKind::Identifier))
        .map(|t| statement[t.range].to_ascii_uppercase())
}

struct Scanner<'a> {
    text: &'a str,
    bytes: &'a [u8],
    pos: usize,
    tokens: Vec<Token>,
}

impl Scanner<'_> {
    fn push(&mut self, kind: TokenKind, start: usize) {
        if self.pos > start {
            self.tokens.push(Token {
                kind,
                range: start..self.pos,
            });
        }
    }

    fn peek(&self, offset: usize) -> Option<u8> {
        self.bytes.get(self.pos + offset).copied()
    }

    /// Continues a construct that started in an earlier chunk.
    fn resume(&mut self, state: State) -> State {
        let start = self.pos;
        let (kind, open) = match state {
            State::BlockComment => (TokenKind::Comment, self.block_comment()),
            State::String => (TokenKind::String, self.quoted(b'\'')),
            State::QuotedIdentifier => (TokenKind::QuotedIdentifier, self.quoted(b'"')),
            State::DollarString => (TokenKind::String, self.dollar()),
            State::Normal => return State::Normal,
        };
        self.push(kind, start);
        if open { state } else { State::Normal }
    }

    /// Scans one token from `pos`; returns the state afterwards.
    fn next_token(&mut self) -> State {
        let start = self.pos;
        let b = self.bytes[self.pos];
        let (kind, state) = match b {
            b' ' | b'\t' | b'\r' | b'\n' => {
                self.skip_while(|c| c.is_ascii_whitespace());
                (TokenKind::Whitespace, State::Normal)
            }
            b'-' if self.peek(1) == Some(b'-') => {
                self.skip_while(|c| c != b'\n');
                (TokenKind::Comment, State::Normal)
            }
            b'/' if self.peek(1) == Some(b'*') => {
                self.pos += 2;
                let open = self.block_comment();
                (TokenKind::Comment, open_state(open, State::BlockComment))
            }
            b'\'' => {
                self.pos += 1;
                let open = self.quoted(b'\'');
                (TokenKind::String, open_state(open, State::String))
            }
            b'"' => {
                self.pos += 1;
                let open = self.quoted(b'"');
                (
                    TokenKind::QuotedIdentifier,
                    open_state(open, State::QuotedIdentifier),
                )
            }
            b'$' if self.peek(1) == Some(b'$') => {
                self.pos += 2;
                let open = self.dollar();
                (TokenKind::String, open_state(open, State::DollarString))
            }
            b';' => {
                self.pos += 1;
                (TokenKind::Semicolon, State::Normal)
            }
            b'0'..=b'9' => {
                self.number();
                (TokenKind::Number, State::Normal)
            }
            b'.' if self.peek(1).is_some_and(|c| c.is_ascii_digit()) => {
                self.number();
                (TokenKind::Number, State::Normal)
            }
            c if is_word_start(c) => {
                self.skip_while(is_word_byte);
                let word = &self.text[start..self.pos];
                let kind = if is_keyword(word) {
                    TokenKind::Keyword
                } else {
                    TokenKind::Identifier
                };
                (kind, State::Normal)
            }
            _ => {
                // One symbol, which may be a multi-byte character.
                let width = self.text[start..].chars().next().map_or(1, char::len_utf8);
                self.pos += width;
                (TokenKind::Symbol, State::Normal)
            }
        };
        self.push(kind, start);
        state
    }

    fn skip_while(&mut self, keep: impl Fn(u8) -> bool) {
        while self.pos < self.bytes.len() && keep(self.bytes[self.pos]) {
            self.pos += 1;
        }
    }

    /// Consumes up to and including `*/`; returns whether it is still open.
    fn block_comment(&mut self) -> bool {
        while self.pos < self.bytes.len() {
            if self.bytes[self.pos] == b'*' && self.peek(1) == Some(b'/') {
                self.pos += 2;
                return false;
            }
            self.pos += 1;
        }
        true
    }

    /// Consumes up to and including the closing `quote` (doubled quotes are
    /// escapes); returns whether it is still open.
    fn quoted(&mut self, quote: u8) -> bool {
        while self.pos < self.bytes.len() {
            if self.bytes[self.pos] == quote {
                if self.peek(1) == Some(quote) {
                    self.pos += 2;
                    continue;
                }
                self.pos += 1;
                return false;
            }
            self.pos += 1;
        }
        true
    }

    /// Consumes up to and including `$$`; returns whether it is still open.
    fn dollar(&mut self) -> bool {
        while self.pos < self.bytes.len() {
            if self.bytes[self.pos] == b'$' && self.peek(1) == Some(b'$') {
                self.pos += 2;
                return false;
            }
            self.pos += 1;
        }
        true
    }

    /// Digits, one decimal point and an exponent.
    fn number(&mut self) {
        self.skip_while(|c| c.is_ascii_digit() || c == b'_');
        if self.peek(0) == Some(b'.') {
            self.pos += 1;
            self.skip_while(|c| c.is_ascii_digit() || c == b'_');
        }
        if matches!(self.peek(0), Some(b'e' | b'E')) {
            let sign = usize::from(matches!(self.peek(1), Some(b'+' | b'-')));
            if self.peek(1 + sign).is_some_and(|c| c.is_ascii_digit()) {
                self.pos += 1 + sign;
                self.skip_while(|c| c.is_ascii_digit());
            }
        }
    }
}

const fn open_state(open: bool, state: State) -> State {
    if open { state } else { State::Normal }
}

const fn is_word_start(c: u8) -> bool {
    c.is_ascii_alphabetic() || c == b'_' || c >= 0x80
}

const fn is_word_byte(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c >= 0x80
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn kinds(text: &str) -> Vec<(TokenKind, &str)> {
        tokenize(text)
            .into_iter()
            .filter(|t| t.kind != TokenKind::Whitespace)
            .map(|t| (t.kind, &text[t.range]))
            .collect()
    }

    #[test]
    fn keywords_are_sorted_and_upper_case() {
        assert!(KEYWORDS.windows(2).all(|w| w[0] < w[1]), "sorted, unique");
        assert!(
            KEYWORDS
                .iter()
                .all(|k| k.chars().all(|c| c.is_ascii_uppercase())),
            "upper case"
        );
        assert!(KEYWORDS.iter().all(|k| k.len() <= 12), "length bound holds");
        assert!(is_keyword("select") && is_keyword("Where"), "any case");
        assert!(
            !is_keyword("trips") && !is_keyword("averylongidentifier"),
            "names"
        );
        assert_eq!(keywords().len(), KEYWORDS.len(), "exposed");
    }

    #[test]
    fn tokenizes_a_query() {
        use TokenKind as K;
        assert_eq!(
            kinds("SELECT \"fare usd\", 1.5e3 FROM trips -- note\nWHERE x = 'it''s';"),
            [
                (K::Keyword, "SELECT"),
                (K::QuotedIdentifier, "\"fare usd\""),
                (K::Symbol, ","),
                (K::Number, "1.5e3"),
                (K::Keyword, "FROM"),
                (K::Identifier, "trips"),
                (K::Comment, "-- note"),
                (K::Keyword, "WHERE"),
                (K::Identifier, "x"),
                (K::Symbol, "="),
                (K::String, "'it''s'"),
                (K::Semicolon, ";"),
            ]
        );
        assert_eq!(
            kinds("/* a */ .5 $$x;y$$ 2e 3e-2 1_000 é"),
            [
                (K::Comment, "/* a */"),
                (K::Number, ".5"),
                (K::String, "$$x;y$$"),
                (K::Number, "2"),
                (K::Identifier, "e"),
                (K::Number, "3e-2"),
                (K::Number, "1_000"),
                (K::Identifier, "é"),
            ]
        );
        assert_eq!(
            kinds("a.b → c"),
            [
                (K::Identifier, "a"),
                (K::Symbol, "."),
                (K::Identifier, "b"),
                // Like DuckDB's scanner, any non-ASCII character can be part of a name.
                (K::Identifier, "→"),
                (K::Identifier, "c"),
            ]
        );
    }

    #[test]
    fn resumes_open_constructs_across_lines() {
        for (open, state, rest, kind) in [
            (
                "/* start",
                State::BlockComment,
                "end */ x",
                TokenKind::Comment,
            ),
            ("'start", State::String, "end' x", TokenKind::String),
            (
                "\"start",
                State::QuotedIdentifier,
                "end\" x",
                TokenKind::QuotedIdentifier,
            ),
            ("$$start", State::DollarString, "end$$ x", TokenKind::String),
        ] {
            let (tokens, after) = scan(open, State::Normal);
            assert_eq!(after, state, "{open} stays open");
            assert_eq!(tokens.len(), 1, "{open} is one token");
            let (tokens, after) = scan(rest, state);
            assert_eq!(after, State::Normal, "{rest} closes");
            assert_eq!(tokens[0].kind, kind, "{rest} continues the construct");
            assert_eq!(
                tokens.last().map(|t| t.kind),
                Some(TokenKind::Identifier),
                "then code"
            );
            let (_, still) = scan("no end", state);
            assert_eq!(still, state, "{state:?} survives a line without a close");
        }
        assert_eq!(scan("", State::String).1, State::String, "empty line");
        assert_eq!(scan("x", State::Normal).1, State::Normal, "normal");
    }

    #[test]
    fn finds_the_statement_at_the_cursor() {
        let text = "  SELECT 1;\n\nSELECT 2;\nSELECT 3";
        let at = |offset| statement_at(text, offset).map(|r| &text[r]);
        assert_eq!(at(0), Some("SELECT 1"), "before the first");
        assert_eq!(at(5), Some("SELECT 1"), "inside");
        assert_eq!(at(11), Some("SELECT 1"), "after its semicolon");
        assert_eq!(at(12), Some("SELECT 1"), "on the blank line below");
        assert_eq!(at(13), Some("SELECT 2"), "at the start of the next");
        assert_eq!(at(text.len()), Some("SELECT 3"), "at the end");
        assert_eq!(statement_at("-- none", 0), None, "no statements");
    }

    #[test]
    fn splits_statements() {
        let text = "SELECT 1; -- only a comment\n;\n  SELECT ';' AS s ;\nCREATE VIEW v AS SELECT 2";
        let parts: Vec<&str> = statements(text).into_iter().map(|r| &text[r]).collect();
        assert_eq!(
            parts,
            ["SELECT 1", "SELECT ';' AS s", "CREATE VIEW v AS SELECT 2"],
            "split on top-level semicolons"
        );
        assert!(
            statements("  -- nothing\n/* here */ ;").is_empty(),
            "comments only"
        );
        assert_eq!(
            first_word("/* c */ (SELECT 1)").as_deref(),
            Some("SELECT"),
            "first word"
        );
        assert_eq!(
            first_word("with x as (select 1) from x").as_deref(),
            Some("WITH"),
            "upper"
        );
        assert_eq!(first_word(" 42 ").as_deref(), None, "no words");
    }

    proptest! {
        #[test]
        fn tokens_cover_every_byte(text in "\\PC{0,80}", state in 0..5u8) {
            let state = [
                State::Normal,
                State::BlockComment,
                State::String,
                State::QuotedIdentifier,
                State::DollarString,
            ][usize::from(state)];
            let (tokens, _) = scan(&text, state);
            let mut at = 0;
            for t in &tokens {
                prop_assert_eq!(t.range.start, at, "contiguous");
                prop_assert!(t.range.end > t.range.start, "non-empty");
                prop_assert!(text.is_char_boundary(t.range.end), "char boundary");
                at = t.range.end;
            }
            prop_assert_eq!(at, text.len(), "covers the text");
            for r in statements(&text) {
                prop_assert!(r.start < r.end && r.end <= text.len(), "statement in bounds");
            }
        }
    }
}
