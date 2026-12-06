// SPDX-License-Identifier: Apache-2.0
//! A small, forgiving R lexer.
//!
//! It never fails: an unterminated string runs to the end of the input. R
//! strings may span lines, so scanning resumes from the [`State`] the
//! previous line ended in.

use std::ops::Range;

/// What a token is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenKind {
    /// A reserved word such as `function` or `TRUE`.
    Keyword,
    /// A name.
    Identifier,
    /// A name in backticks, such as `` `trip distance` ``.
    QuotedIdentifier,
    /// Part of a string literal, quotes included.
    String,
    /// An escape inside a string, such as `\n`.
    Escape,
    /// A numeric literal: `1`, `1.5e3`, `0xFF`, `10L`, `2i`.
    Number,
    /// A `# comment`.
    Comment,
    /// `<-`, `|>`, `%in%` and the like.
    Operator,
    /// Brackets, commas and semicolons.
    Punctuation,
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

/// A string literal's quoting, which decides how it ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Quote {
    /// `'` or `"`.
    pub mark: u8,
    /// For a raw string such as `r"-(...)-"`, its closing bracket and the
    /// number of dashes; backslashes are not escapes in it.
    pub raw: Option<(u8, u8)>,
}

/// Where scanning stands at the end of a chunk of text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum State {
    /// Between tokens.
    #[default]
    Normal,
    /// Inside a string.
    String(Quote),
}

/// Reserved words, sorted.
const KEYWORDS: [&str; 20] = [
    "FALSE",
    "Inf",
    "NA",
    "NA_character_",
    "NA_complex_",
    "NA_integer_",
    "NA_real_",
    "NULL",
    "NaN",
    "TRUE",
    "break",
    "else",
    "for",
    "function",
    "if",
    "in",
    "next",
    "repeat",
    "return",
    "while",
];

/// Operators, longest first so the scanner takes the longest match.
/// `%...%` operators are scanned apart.
const OPERATORS: [&str; 30] = [
    ":::", "<<-", "->>", "<-", "->", "|>", "::", ":=", "<=", ">=", "==", "!=", "&&", "||", "**",
    "+", "-", "*", "/", "^", "<", ">", "!", "&", "|", "~", "?", ":", "=", "$",
];

/// Whether `word` is an R reserved word.
#[must_use]
pub fn is_keyword(word: &str) -> bool {
    KEYWORDS.binary_search(&word).is_ok()
}

/// Whether `word` is one of R's constants: `TRUE`, `NA`, `NULL` and the
/// like.
#[must_use]
pub fn is_constant(word: &str) -> bool {
    is_keyword(word) && word.starts_with(|c: char| c.is_ascii_uppercase())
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
    if let State::String(q) = state {
        state = s.string_body(q, s.pos);
    }
    while s.pos < s.bytes.len() {
        state = s.next_token();
    }
    (s.tokens, state)
}

/// Tokens of a complete text.
#[must_use]
pub fn tokenize(text: &str) -> Vec<Token> {
    scan(text, State::Normal).0
}

struct Scanner<'a> {
    text: &'a str,
    bytes: &'a [u8],
    pos: usize,
    tokens: Vec<Token>,
}

const fn is_name_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'.' || b >= 0x80
}

const fn is_name_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'.' || b == b'_' || b >= 0x80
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

    fn next_token(&mut self) -> State {
        let start = self.pos;
        let b = self.bytes[self.pos];
        match b {
            b' ' | b'\t' | b'\r' | b'\n' | 0x0c => {
                while self
                    .peek(0)
                    .is_some_and(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n' | 0x0c))
                {
                    self.pos += 1;
                }
                self.push(TokenKind::Whitespace, start);
            }
            b'#' => {
                while self.peek(0).is_some_and(|b| b != b'\n') {
                    self.pos += 1;
                }
                self.push(TokenKind::Comment, start);
            }
            b'"' | b'\'' => {
                self.pos += 1;
                return self.string_body(Quote { mark: b, raw: None }, start);
            }
            b'r' | b'R' if matches!(self.peek(1), Some(b'"' | b'\'')) => {
                if let Some(q) = self.raw_opening() {
                    return self.string_body(q, start);
                }
                self.name(start);
            }
            b'`' => {
                self.enclosed(b'`');
                self.push(TokenKind::QuotedIdentifier, start);
            }
            b'0'..=b'9' => self.number(start),
            b'.' if self.peek(1).is_some_and(|b| b.is_ascii_digit()) => self.number(start),
            b'%' => {
                self.enclosed(b'%');
                self.push(TokenKind::Operator, start);
            }
            b'(' | b')' | b'[' | b']' | b'{' | b'}' | b',' | b';' => {
                self.pos += 1;
                self.push(TokenKind::Punctuation, start);
            }
            // `\(x)` is short for `function(x)`.
            b'\\' if self.peek(1) == Some(b'(') => {
                self.pos += 1;
                self.push(TokenKind::Keyword, start);
            }
            _ if is_name_start(b) || b == b'_' => self.name(start),
            _ => {
                let rest = &self.text[self.pos..];
                let len = OPERATORS
                    .iter()
                    .find(|op| rest.starts_with(*op))
                    .map_or_else(
                        || rest.chars().next().map_or(1, char::len_utf8),
                        |op| op.len(),
                    );
                self.pos += len;
                let kind = if OPERATORS
                    .iter()
                    .any(|op| op.len() == len && rest.starts_with(op))
                {
                    TokenKind::Operator
                } else {
                    TokenKind::Punctuation
                };
                self.push(kind, start);
            }
        }
        State::Normal
    }

    /// Skips a `` `name` `` or `%op%` closed by `mark` on its line.
    fn enclosed(&mut self, mark: u8) {
        self.pos += 1;
        while self.peek(0).is_some_and(|b| b != mark && b != b'\n') {
            self.pos += if self.peek(0) == Some(b'\\') { 2 } else { 1 };
        }
        if self.peek(0) == Some(mark) {
            self.pos += 1;
        }
        self.pos = self.pos.min(self.bytes.len());
        while !self.text.is_char_boundary(self.pos) {
            self.pos += 1;
        }
    }

    fn name(&mut self, start: usize) {
        while self.peek(0).is_some_and(is_name_byte) {
            self.pos += 1;
        }
        // Stop on a character boundary, should a multi-byte name end the
        // text oddly.
        while !self.text.is_char_boundary(self.pos) {
            self.pos += 1;
        }
        let kind = if is_keyword(&self.text[start..self.pos]) {
            TokenKind::Keyword
        } else {
            TokenKind::Identifier
        };
        self.push(kind, start);
    }

    fn number(&mut self, start: usize) {
        if self.peek(0) == Some(b'0') && matches!(self.peek(1), Some(b'x' | b'X')) {
            self.pos += 2;
            while self.peek(0).is_some_and(|b| b.is_ascii_hexdigit()) {
                self.pos += 1;
            }
        } else {
            while self
                .peek(0)
                .is_some_and(|b| b.is_ascii_digit() || b == b'.')
            {
                self.pos += 1;
            }
            if matches!(self.peek(0), Some(b'e' | b'E'))
                && (self.peek(1).is_some_and(|b| b.is_ascii_digit())
                    || (matches!(self.peek(1), Some(b'+' | b'-'))
                        && self.peek(2).is_some_and(|b| b.is_ascii_digit())))
            {
                self.pos += 2;
                while self.peek(0).is_some_and(|b| b.is_ascii_digit()) {
                    self.pos += 1;
                }
            }
        }
        if matches!(self.peek(0), Some(b'L' | b'i')) {
            self.pos += 1;
        }
        self.push(TokenKind::Number, start);
    }

    /// At `r"`, the opening of a raw string such as `r"-(`, consumed; `None`
    /// (nothing consumed) when what follows is not one.
    fn raw_opening(&mut self) -> Option<Quote> {
        let mark = self.peek(1)?;
        let mut at = 2;
        while self.peek(at) == Some(b'-') {
            at += 1;
        }
        let close = match self.peek(at)? {
            b'(' => b')',
            b'[' => b']',
            b'{' => b'}',
            _ => return None,
        };
        let dashes = u8::try_from(at - 2).ok()?;
        self.pos += at + 1;
        Some(Quote {
            mark,
            raw: Some((close, dashes)),
        })
    }

    /// Scans a string's text from `self.pos` to its closing quote or the end
    /// of the text; the string token starts at `start`.
    fn string_body(&mut self, q: Quote, start: usize) -> State {
        let mut part = start;
        while let Some(b) = self.peek(0) {
            if let Some((close, dashes)) = q.raw {
                let dashes = usize::from(dashes);
                let ends = b == close
                    && (1..=dashes).all(|k| self.peek(k) == Some(b'-'))
                    && self.peek(dashes + 1) == Some(q.mark);
                if ends {
                    self.pos += dashes + 2;
                    self.push(TokenKind::String, part);
                    return State::Normal;
                }
                self.pos += 1;
                continue;
            }
            if b == q.mark {
                self.pos += 1;
                self.push(TokenKind::String, part);
                return State::Normal;
            }
            if b == b'\\' {
                self.push(TokenKind::String, part);
                let at = self.pos;
                self.pos += 1;
                match self.peek(0) {
                    Some(b'x') => self.hex(1, 2),
                    Some(b'u' | b'U') if self.peek(1) == Some(b'{') => {
                        self.pos += 2;
                        while self.peek(0).is_some_and(|b| b != b'}' && b != q.mark) {
                            self.pos += 1;
                        }
                        if self.peek(0) == Some(b'}') {
                            self.pos += 1;
                        }
                    }
                    Some(b'u') => self.hex(1, 4),
                    Some(b'U') => self.hex(1, 8),
                    Some(b'0'..=b'7') => {
                        let mut n = 0;
                        while n < 3 && self.peek(0).is_some_and(|b| (b'0'..=b'7').contains(&b)) {
                            self.pos += 1;
                            n += 1;
                        }
                    }
                    Some(c) => self.pos += char_len(c),
                    None => {}
                }
                self.push(TokenKind::Escape, at);
                part = self.pos;
                continue;
            }
            self.pos += 1;
        }
        // Stop on a character boundary.
        while !self.text.is_char_boundary(self.pos) {
            self.pos += 1;
        }
        self.push(TokenKind::String, part);
        State::String(q)
    }

    /// Skips a letter and up to `max` hex digits after it.
    fn hex(&mut self, letter: usize, max: usize) {
        self.pos += letter;
        let mut n = 0;
        while n < max && self.peek(0).is_some_and(|b| b.is_ascii_hexdigit()) {
            self.pos += 1;
            n += 1;
        }
    }
}

/// The length of the UTF-8 character starting with byte `b`.
const fn char_len(b: u8) -> usize {
    match b {
        0xf0.. => 4,
        0xe0.. => 3,
        0xc0.. => 2,
        _ => 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(text: &str) -> Vec<(TokenKind, &str)> {
        tokenize(text)
            .into_iter()
            .filter(|t| t.kind != TokenKind::Whitespace)
            .map(|t| (t.kind, &text[t.range]))
            .collect()
    }

    #[test]
    fn keywords_are_sorted() {
        assert!(KEYWORDS.is_sorted(), "binary search needs order");
    }

    #[test]
    fn scans_an_assignment_and_a_pipe() {
        use TokenKind as K;
        assert_eq!(
            kinds("fares <- trips |> subset(fare > 2.5e1, select = -id) # keep"),
            [
                (K::Identifier, "fares"),
                (K::Operator, "<-"),
                (K::Identifier, "trips"),
                (K::Operator, "|>"),
                (K::Identifier, "subset"),
                (K::Punctuation, "("),
                (K::Identifier, "fare"),
                (K::Operator, ">"),
                (K::Number, "2.5e1"),
                (K::Punctuation, ","),
                (K::Identifier, "select"),
                (K::Operator, "="),
                (K::Operator, "-"),
                (K::Identifier, "id"),
                (K::Punctuation, ")"),
                (K::Comment, "# keep"),
            ]
        );
    }

    #[test]
    fn scans_names_numbers_and_operators() {
        use TokenKind as K;
        assert_eq!(
            kinds("is.na(.x_1) && x %in% 0xFF:10L || `a b`$c ::: d <<- 1i"),
            [
                (K::Identifier, "is.na"),
                (K::Punctuation, "("),
                (K::Identifier, ".x_1"),
                (K::Punctuation, ")"),
                (K::Operator, "&&"),
                (K::Identifier, "x"),
                (K::Operator, "%in%"),
                (K::Number, "0xFF"),
                (K::Operator, ":"),
                (K::Number, "10L"),
                (K::Operator, "||"),
                (K::QuotedIdentifier, "`a b`"),
                (K::Operator, "$"),
                (K::Identifier, "c"),
                (K::Operator, ":::"),
                (K::Identifier, "d"),
                (K::Operator, "<<-"),
                (K::Number, "1i"),
            ]
        );
        assert_eq!(kinds(".5"), [(K::Number, ".5")], "a leading dot");
        assert_eq!(kinds("1e-3"), [(K::Number, "1e-3")], "a signed exponent");
        assert_eq!(kinds("TRUE"), [(K::Keyword, "TRUE")], "constants are words");
        assert_eq!(
            kinds(r"\(x) x"),
            [
                (K::Keyword, "\\"),
                (K::Punctuation, "("),
                (K::Identifier, "x"),
                (K::Punctuation, ")"),
                (K::Identifier, "x"),
            ],
            "a lambda"
        );
        assert_eq!(kinds("@"), [(K::Punctuation, "@")], "slots");
        assert_eq!(kinds("é"), [(K::Identifier, "é")], "non-ASCII names");
    }

    #[test]
    fn scans_strings_and_escapes() {
        use TokenKind as K;
        assert_eq!(
            kinds(r#""a\n\x41\u00e9\u{1F600}\101" 'b'"#),
            [
                (K::String, "\"a"),
                (K::Escape, "\\n"),
                (K::Escape, "\\x41"),
                (K::Escape, "\\u00e9"),
                (K::Escape, "\\u{1F600}"),
                (K::Escape, "\\101"),
                (K::String, "\""),
                (K::String, "'b'"),
            ]
        );
        assert_eq!(
            kinds(r#"r"(C:\path)" R"-[a]"]-""#),
            [(K::String, r#"r"(C:\path)""#), (K::String, r#"R"-[a]"]-""#)],
            "raw strings"
        );
        assert_eq!(
            kinds(r#"r"x""#),
            [(K::Identifier, "r"), (K::String, "\"x\"")],
            "not a raw string without a bracket"
        );
    }

    #[test]
    fn strings_span_lines() {
        let (tokens, state) = scan("x <- \"one", State::Normal);
        assert_eq!(
            state,
            State::String(Quote {
                mark: b'"',
                raw: None
            }),
            "open at the end of the line"
        );
        assert_eq!(tokens.last().unwrap().kind, TokenKind::String, "string");
        let (tokens, state) = scan("two\" + 1", state);
        assert_eq!(state, State::Normal, "closed");
        assert_eq!(tokens[0].kind, TokenKind::String, "continues");
        assert_eq!(tokens[0].range, 0..4, "up to its quote");
        let (_, state) = scan(r#"r"-("#, State::Normal);
        let (tokens, state) = scan(r#")")-" + 1"#, state);
        assert_eq!(state, State::Normal, "a raw string ends at its own close");
        assert_eq!(tokens[0].range, 0..5, "past the inner quote");
    }

    #[test]
    fn never_fails_on_odd_input() {
        for text in [
            "`open", "%open", "\"\\", "0x", "1e", "r\"", "\\", "'é", "r\"--(",
        ] {
            let tokens = tokenize(text);
            let covered: usize = tokens.iter().map(|t| t.range.len()).sum();
            assert_eq!(covered, text.len(), "{text:?} is covered");
        }
    }
}
