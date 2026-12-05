// SPDX-License-Identifier: Apache-2.0
//! A small, forgiving Python lexer.
//!
//! It never fails: an unterminated triple-quoted string runs to the end of
//! the input, and a one-line string ends with its line. The editor
//! highlights one line at a time, so scanning can resume from the
//! [`State`] the previous line ended in.

use std::ops::Range;

/// What a token is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenKind {
    /// A reserved word such as `def` or `None`.
    Keyword,
    /// A name.
    Identifier,
    /// Part of a string literal, quotes and prefix included.
    String,
    /// An escape inside a string, such as `\n`.
    Escape,
    /// A `{` or `}` around a replacement field in an f-string.
    Interpolation,
    /// The code inside a replacement field of an f-string.
    Embedded,
    /// A numeric literal.
    Number,
    /// A `# comment`.
    Comment,
    /// `+`, `==`, `->` and the like.
    Operator,
    /// Brackets, commas, colons, dots and `\` line joins.
    Punctuation,
    /// `@name` (dotted names included) at the start of a line.
    Decorator,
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
    /// `'''` or `"""`.
    pub triple: bool,
    /// An `r` prefix: backslashes are not escapes.
    pub raw: bool,
    /// An `f` prefix: `{}` hold code.
    pub format: bool,
}

/// Where scanning stands at the end of a chunk of text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum State {
    /// Between tokens.
    #[default]
    Normal,
    /// Inside a string: a triple-quoted one, or a one-line string whose
    /// line ended in a `\`.
    String(Quote),
}

/// Reserved words, sorted.
const KEYWORDS: [&str; 35] = [
    "False", "None", "True", "and", "as", "assert", "async", "await", "break", "class", "continue",
    "def", "del", "elif", "else", "except", "finally", "for", "from", "global", "if", "import",
    "in", "is", "lambda", "nonlocal", "not", "or", "pass", "raise", "return", "try", "while",
    "with", "yield",
];

/// Operators, longest first so the scanner takes the longest match.
const OPERATORS: [&str; 39] = [
    "**=", "//=", ">>=", "<<=", "->", ":=", "**", "//", "<<", ">>", "<=", ">=", "==", "!=", "+=",
    "-=", "*=", "/=", "%=", "&=", "|=", "^=", "@=", "+", "-", "*", "/", "%", "@", "&", "|", "^",
    "~", "<", ">", "=", "!", "?", "$",
];

/// Whether `word` is a Python keyword.
#[must_use]
pub fn is_keyword(word: &str) -> bool {
    KEYWORDS.binary_search(&word).is_ok()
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

    /// Whether only whitespace came before `pos` on its line.
    fn at_line_start(&self) -> bool {
        self.bytes[..self.pos]
            .iter()
            .rev()
            .take_while(|&&b| b != b'\n')
            .all(|b| *b == b' ' || *b == b'\t')
    }

    /// Scans one token from `pos`; returns the state afterwards.
    fn next_token(&mut self) -> State {
        let start = self.pos;
        let b = self.bytes[self.pos];
        let kind = match b {
            b' ' | b'\t' | b'\r' | b'\n' | b'\x0c' => {
                self.skip_while(|c| matches!(c, b' ' | b'\t' | b'\r' | b'\n' | b'\x0c'));
                TokenKind::Whitespace
            }
            b'#' => {
                self.skip_while(|c| c != b'\n');
                TokenKind::Comment
            }
            b'\'' | b'"' => return self.string(start, start),
            b'0'..=b'9' => {
                self.number();
                TokenKind::Number
            }
            b'.' if self.peek(1).is_some_and(|c| c.is_ascii_digit()) => {
                self.number();
                TokenKind::Number
            }
            b'@' if self.at_line_start() && self.peek(1).is_some_and(is_word_start) => {
                self.pos += 1;
                self.skip_while(|c| is_word_byte(c) || c == b'.');
                TokenKind::Decorator
            }
            c if is_word_start(c) => {
                self.skip_while(is_word_byte);
                let word = &self.text[start..self.pos];
                if matches!(self.peek(0), Some(b'\'' | b'"')) && is_string_prefix(word) {
                    return self.string(start, self.pos);
                }
                if is_keyword(word) {
                    TokenKind::Keyword
                } else {
                    TokenKind::Identifier
                }
            }
            b'(' | b')' | b'[' | b']' | b'{' | b'}' | b',' | b':' | b';' | b'.' | b'\\' => {
                // `:=` is an operator and `...` one piece of punctuation.
                if b == b':' && self.peek(1) == Some(b'=') {
                    self.pos += 2;
                    TokenKind::Operator
                } else {
                    let dots =
                        b == b'.' && self.peek(1) == Some(b'.') && self.peek(2) == Some(b'.');
                    self.pos += if dots { 3 } else { 1 };
                    TokenKind::Punctuation
                }
            }
            _ => {
                let rest = &self.text[start..];
                if let Some(op) = OPERATORS.iter().find(|op| rest.starts_with(**op)) {
                    self.pos += op.len();
                    TokenKind::Operator
                } else {
                    self.pos += rest.chars().next().map_or(1, char::len_utf8);
                    TokenKind::Punctuation
                }
            }
        };
        self.push(kind, start);
        State::Normal
    }

    /// Scans a string whose prefix starts at `start` and whose quotes
    /// start at `quote_at`.
    fn string(&mut self, start: usize, quote_at: usize) -> State {
        let prefix = self.text[start..quote_at].to_ascii_lowercase();
        let mark = self.bytes[quote_at];
        let triple = self.bytes.get(quote_at + 1) == Some(&mark)
            && self.bytes.get(quote_at + 2) == Some(&mark);
        self.pos = quote_at + if triple { 3 } else { 1 };
        let q = Quote {
            mark,
            triple,
            raw: prefix.contains('r'),
            format: prefix.contains('f') || prefix.contains('t'),
        };
        self.string_body(q, start)
    }

    /// Scans the inside of a string from `pos` (the string's text so far
    /// starts at `start`); returns the state after it.
    fn string_body(&mut self, q: Quote, start: usize) -> State {
        let mut piece = start;
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            if b == q.mark && (!q.triple || (self.peek(1) == Some(b) && self.peek(2) == Some(b))) {
                self.pos += if q.triple { 3 } else { 1 };
                self.push(TokenKind::String, piece);
                return State::Normal;
            }
            match b {
                b'\n' if !q.triple => {
                    // A one-line string ends with its line, closed or not.
                    self.push(TokenKind::String, piece);
                    return State::Normal;
                }
                b'\\' if q.raw => {
                    // A backslash still keeps the next quote in a raw string.
                    self.pos = (self.pos + 2).min(self.bytes.len());
                    if self.pos == self.bytes.len() && !q.triple {
                        self.push(TokenKind::String, piece);
                        return State::String(q);
                    }
                }
                b'\\' => {
                    self.push(TokenKind::String, piece);
                    let at = self.pos;
                    self.escape();
                    self.push(TokenKind::Escape, at);
                    piece = self.pos;
                    if self.pos == self.bytes.len() && !q.triple && self.bytes[at + 1..].is_empty()
                    {
                        // A `\` ending the line continues the string.
                        return State::String(q);
                    }
                }
                b'{' | b'}' if q.format && self.peek(1) == Some(b) => self.pos += 2,
                b'{' if q.format => {
                    self.push(TokenKind::String, piece);
                    self.field(q);
                    piece = self.pos;
                }
                _ => self.pos += 1,
            }
        }
        self.push(TokenKind::String, piece);
        if q.triple {
            State::String(q)
        } else {
            State::Normal
        }
    }

    /// An escape from its `\`: a character, octal or hex digits, or a
    /// `\N{name}`.
    fn escape(&mut self) {
        self.pos += 1;
        let Some(c) = self.peek(0) else {
            return;
        };
        self.pos += match c {
            b'x' => 1 + self.digits(1, 2, |d| d.is_ascii_hexdigit()),
            b'u' => 1 + self.digits(1, 4, |d| d.is_ascii_hexdigit()),
            b'U' => 1 + self.digits(1, 8, |d| d.is_ascii_hexdigit()),
            b'0'..=b'7' => self.digits(0, 3, |d| (b'0'..=b'7').contains(&d)),
            b'N' if self.peek(1) == Some(b'{') => self.bytes[self.pos..]
                .iter()
                .position(|&d| d == b'}')
                .map_or(self.bytes.len() - self.pos, |i| i + 1),
            _ => self.text[self.pos..]
                .chars()
                .next()
                .map_or(1, char::len_utf8),
        };
    }

    /// How many of the `max` bytes from `pos + skip` are digits.
    fn digits(&self, skip: usize, max: usize, digit: impl Fn(u8) -> bool) -> usize {
        (0..max)
            .take_while(|i| self.peek(skip + i).is_some_and(&digit))
            .count()
    }

    /// A replacement field of an f-string, from its `{` to its `}` (or the
    /// string's end).
    fn field(&mut self, q: Quote) {
        let open = self.pos;
        self.pos += 1;
        self.push(TokenKind::Interpolation, open);
        let code = self.pos;
        let mut depth = 0_usize;
        while let Some(b) = self.peek(0) {
            match b {
                b'{' | b'[' | b'(' => depth += 1,
                b']' | b')' => depth = depth.saturating_sub(1),
                b'}' if depth == 0 => break,
                b'}' => depth -= 1,
                b'\n' if !q.triple => break,
                _ if b == q.mark => break,
                _ => {}
            }
            self.pos += 1;
        }
        self.push(TokenKind::Embedded, code);
        if self.peek(0) == Some(b'}') {
            let close = self.pos;
            self.pos += 1;
            self.push(TokenKind::Interpolation, close);
        }
    }

    fn skip_while(&mut self, keep: impl Fn(u8) -> bool) {
        while self.pos < self.bytes.len() && keep(self.bytes[self.pos]) {
            self.pos += 1;
        }
    }

    /// Decimal, hex, octal or binary digits, a fraction, an exponent and
    /// an imaginary `j`.
    fn number(&mut self) {
        if self.peek(0) == Some(b'0')
            && matches!(self.peek(1), Some(b'x' | b'X' | b'o' | b'O' | b'b' | b'B'))
        {
            self.pos += 2;
            self.skip_while(|c| c.is_ascii_hexdigit() || c == b'_');
            return;
        }
        self.skip_while(|c| c.is_ascii_digit() || c == b'_');
        if self.peek(0) == Some(b'.') {
            self.pos += 1;
            self.skip_while(|c| c.is_ascii_digit() || c == b'_');
        }
        if matches!(self.peek(0), Some(b'e' | b'E')) {
            let sign = usize::from(matches!(self.peek(1), Some(b'+' | b'-')));
            if self.peek(1 + sign).is_some_and(|c| c.is_ascii_digit()) {
                self.pos += 1 + sign;
                self.skip_while(|c| c.is_ascii_digit() || c == b'_');
            }
        }
        if matches!(self.peek(0), Some(b'j' | b'J')) {
            self.pos += 1;
        }
    }
}

/// Whether `word` is a string prefix such as `r`, `b`, `f` or `rb`.
fn is_string_prefix(word: &str) -> bool {
    word.len() <= 2
        && word
            .bytes()
            .all(|c| matches!(c.to_ascii_lowercase(), b'r' | b'b' | b'u' | b'f' | b't'))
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
    fn keywords_are_sorted() {
        assert!(KEYWORDS.windows(2).all(|w| w[0] < w[1]), "sorted, unique");
        assert!(is_keyword("def") && is_keyword("None"), "keywords");
        assert!(!is_keyword("print") && !is_keyword("none"), "case matters");
        for (i, op) in OPERATORS.iter().enumerate() {
            assert!(
                OPERATORS[..i].iter().all(|o| !op.starts_with(o)),
                "{op} comes before its prefixes"
            );
        }
    }

    #[test]
    fn tokenizes_code() {
        use TokenKind as K;
        assert_eq!(
            kinds("def f(x: int = 0x1F) -> None:  # done\n    return x ** 2.5e-3j"),
            [
                (K::Keyword, "def"),
                (K::Identifier, "f"),
                (K::Punctuation, "("),
                (K::Identifier, "x"),
                (K::Punctuation, ":"),
                (K::Identifier, "int"),
                (K::Operator, "="),
                (K::Number, "0x1F"),
                (K::Punctuation, ")"),
                (K::Operator, "->"),
                (K::Keyword, "None"),
                (K::Punctuation, ":"),
                (K::Comment, "# done"),
                (K::Keyword, "return"),
                (K::Identifier, "x"),
                (K::Operator, "**"),
                (K::Number, "2.5e-3j"),
            ]
        );
        assert_eq!(
            kinds("@app.route\nx[...] := .5 ; a@b é→"),
            [
                (K::Decorator, "@app.route"),
                (K::Identifier, "x"),
                (K::Punctuation, "["),
                (K::Punctuation, "..."),
                (K::Punctuation, "]"),
                (K::Operator, ":="),
                (K::Number, ".5"),
                (K::Punctuation, ";"),
                (K::Identifier, "a"),
                (K::Operator, "@"),
                (K::Identifier, "b"),
                (K::Identifier, "é→"),
            ]
        );
        assert_eq!(kinds("`"), [(K::Punctuation, "`")], "anything else");
    }

    #[test]
    fn tokenizes_strings() {
        use TokenKind as K;
        assert_eq!(
            kinds(r#"'a\n' "it's" r'\d\'' b"\x41\101\N{DASH}\u00e9é" rb'x'"#),
            [
                (K::String, "'a"),
                (K::Escape, "\\n"),
                (K::String, "'"),
                (K::String, "\"it's\""),
                (K::String, r"r'\d\''"),
                (K::String, "b\""),
                (K::Escape, "\\x41"),
                (K::Escape, "\\101"),
                (K::Escape, "\\N{DASH}"),
                (K::Escape, "\\u00e9"),
                (K::String, "é\""),
                (K::String, "rb'x'"),
            ]
        );
        assert_eq!(
            kinds("f'{x:>{w}} {{y}}' F\"{a['k']}\""),
            [
                (K::String, "f'"),
                (K::Interpolation, "{"),
                (K::Embedded, "x:>{w}"),
                (K::Interpolation, "}"),
                (K::String, " {{y}}'"),
                (K::String, "F\""),
                (K::Interpolation, "{"),
                (K::Embedded, "a['k']"),
                (K::Interpolation, "}"),
                (K::String, "\""),
            ]
        );
        assert_eq!(
            kinds("'open\nx"),
            [(K::String, "'open"), (K::Identifier, "x")],
            "a one-line string ends with its line"
        );
        assert_eq!(
            kinds("f'{x"),
            [
                (K::String, "f'"),
                (K::Interpolation, "{"),
                (K::Embedded, "x")
            ]
        );
        assert_eq!(
            kinds("'\\"),
            [(K::String, "'"), (K::Escape, "\\")],
            "a lone backslash"
        );
    }

    #[test]
    fn resumes_strings_across_lines() {
        let q = |mark, triple, raw| Quote {
            mark,
            triple,
            raw,
            format: false,
        };
        for (open, state, rest) in [
            (
                "x = '''start",
                State::String(q(b'\'', true, false)),
                "end''' + y",
            ),
            (
                "\"\"\"doc",
                State::String(q(b'"', true, false)),
                "more\"\"\" + y",
            ),
            ("'one \\", State::String(q(b'\'', false, false)), "two' + y"),
            ("r'one \\", State::String(q(b'\'', false, true)), "two' + y"),
        ] {
            let (_, after) = scan(open, State::Normal);
            assert_eq!(after, state, "{open} stays open");
            let (tokens, after) = scan(rest, state);
            assert_eq!(after, State::Normal, "{rest} closes");
            assert_eq!(tokens[0].kind, TokenKind::String, "{rest} continues");
            assert_eq!(
                tokens.last().map(|t| t.kind),
                Some(TokenKind::Identifier),
                "then code"
            );
        }
        let triple = State::String(q(b'"', true, false));
        assert_eq!(scan("no end", triple).1, triple, "a line without a close");
        assert_eq!(scan("", triple).1, triple, "an empty line");
        assert_eq!(
            scan("'unclosed", State::Normal).1,
            State::Normal,
            "one line"
        );
    }

    proptest! {
        #[test]
        fn tokens_cover_every_byte(text in "\\PC{0,80}", state in 0..4u8) {
            let state = match state {
                0 => State::Normal,
                n => State::String(Quote {
                    mark: if n == 1 { b'\'' } else { b'"' },
                    triple: n != 3,
                    raw: n == 2,
                    format: n == 3,
                }),
            };
            let (tokens, _) = scan(&text, state);
            let mut at = 0;
            for t in &tokens {
                prop_assert_eq!(t.range.start, at, "contiguous");
                prop_assert!(t.range.end > t.range.start, "non-empty");
                prop_assert!(text.is_char_boundary(t.range.end), "char boundary");
                at = t.range.end;
            }
            prop_assert_eq!(at, text.len(), "covers the text");
        }
    }
}
