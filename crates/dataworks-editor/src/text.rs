// SPDX-License-Identifier: Apache-2.0
//! Text helpers over a rope: line lengths without their break, display
//! columns (tabs to the next stop, wide characters as two), grapheme
//! boundaries and word classes.

use ropey::Rope;
pub use ropey::RopeSlice;
use unicode_segmentation::GraphemeCursor;
use unicode_width::UnicodeWidthChar;

/// Columns between tab stops.
pub const TAB_WIDTH: usize = 4;

/// Characters looked at on each side when finding a grapheme boundary;
/// clusters longer than this split, which only pathological text has.
const GRAPHEME_WINDOW: usize = 32;

/// The number of characters on line `line`, without its line break.
#[must_use]
pub fn line_len(rope: &Rope, line: usize) -> usize {
    content(rope.line(line)).len_chars()
}

/// `line` without its line break (`\n` or `\r\n`).
#[must_use]
pub fn content(line: RopeSlice<'_>) -> RopeSlice<'_> {
    let mut end = line.len_chars();
    if end > 0 && line.char(end - 1) == '\n' {
        end -= 1;
        if end > 0 && line.char(end - 1) == '\r' {
            end -= 1;
        }
    }
    line.slice(..end)
}

/// The columns `c` takes when it starts at column `at`.
#[must_use]
pub fn char_width(c: char, at: usize) -> usize {
    if c == '\t' {
        TAB_WIDTH - at % TAB_WIDTH
    } else {
        c.width().unwrap_or(1)
    }
}

/// The display column of character `column` of `line`.
#[must_use]
pub fn display_column(line: RopeSlice<'_>, column: usize) -> usize {
    line.chars()
        .take(column)
        .fold(0, |at, c| at + char_width(c, at))
}

/// The character of `line` (without its break) at or before display column
/// `goal`; a character the goal falls inside counts if the goal is past its
/// middle.
#[must_use]
pub fn column_at(line: RopeSlice<'_>, goal: usize) -> usize {
    let mut at = 0;
    for (i, c) in content(line).chars().enumerate() {
        let w = char_width(c, at);
        if goal < at + w.div_ceil(2) {
            return i;
        }
        at += w;
    }
    content(line).len_chars()
}

/// The display width of `line` without its break.
#[must_use]
pub fn display_width(line: RopeSlice<'_>) -> usize {
    let content = content(line);
    display_column(content, content.len_chars())
}

/// The leading spaces and tabs of `line`, in characters.
#[must_use]
pub fn indent_len(line: RopeSlice<'_>) -> usize {
    line.chars().take_while(|c| *c == ' ' || *c == '\t').count()
}

/// Whether `line` holds nothing but whitespace.
#[must_use]
pub fn is_blank(line: RopeSlice<'_>) -> bool {
    line.chars().all(char::is_whitespace)
}

/// The window of `line` around `column` and where it starts.
fn window(line: RopeSlice<'_>, column: usize) -> (String, usize) {
    let start = column.saturating_sub(GRAPHEME_WINDOW);
    let end = (column + GRAPHEME_WINDOW).min(line.len_chars());
    (line.slice(start..end).to_string(), start)
}

/// The grapheme boundary after character `column` of `line` (without its
/// break), or `None` at its end.
#[must_use]
pub fn next_grapheme(line: RopeSlice<'_>, column: usize) -> Option<usize> {
    if column >= line.len_chars() {
        return None;
    }
    let (text, start) = window(line, column);
    let byte = char_to_byte(&text, column - start);
    let mut cursor = GraphemeCursor::new(byte, text.len(), true);
    let next = cursor
        .next_boundary(&text, 0)
        .ok()
        .flatten()
        .unwrap_or(text.len());
    Some(start + text[..next].chars().count())
}

/// The grapheme boundary before character `column` of `line`, or `None` at
/// its start.
#[must_use]
pub fn previous_grapheme(line: RopeSlice<'_>, column: usize) -> Option<usize> {
    if column == 0 {
        return None;
    }
    let (text, start) = window(line, column);
    let byte = char_to_byte(&text, column - start);
    let mut cursor = GraphemeCursor::new(byte, text.len(), true);
    let previous = cursor.prev_boundary(&text, 0).ok().flatten().unwrap_or(0);
    Some(start + text[..previous].chars().count())
}

fn char_to_byte(text: &str, chars: usize) -> usize {
    text.char_indices()
        .nth(chars)
        .map_or(text.len(), |(i, _)| i)
}

/// What a character is, for word motions and double-click selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    /// Letters, digits and underscores.
    Word,
    /// Spaces and tabs.
    Space,
    /// Line breaks.
    Break,
    /// Everything else.
    Punctuation,
}

impl Class {
    /// The class of `c`.
    #[must_use]
    pub fn of(c: char) -> Self {
        if c == '\n' || c == '\r' {
            Self::Break
        } else if c.is_whitespace() {
            Self::Space
        } else if c.is_alphanumeric() || c == '_' {
            Self::Word
        } else {
            Self::Punctuation
        }
    }
}

/// The line break `text` uses: `\r\n` when its first line ends with one.
#[must_use]
pub fn detect_line_ending(text: &str) -> &'static str {
    match text.find('\n') {
        Some(i) if i > 0 && text.as_bytes()[i - 1] == b'\r' => "\r\n",
        _ => "\n",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_without_breaks() {
        let rope = Rope::from_str("ab\r\ncd\n\nlast");
        let lens: Vec<usize> = (0..rope.len_lines()).map(|i| line_len(&rope, i)).collect();
        assert_eq!(lens, [2, 2, 0, 4], "breaks left out");
        assert_eq!(content(rope.line(0)).to_string(), "ab", "CRLF");
        assert_eq!(line_len(&Rope::from_str("\r"), 0), 1, "a lone CR stays");
    }

    #[test]
    fn display_columns() {
        let rope = Rope::from_str("a\tb界c\n");
        let line = rope.line(0);
        let cols: Vec<usize> = (0..=5).map(|i| display_column(line, i)).collect();
        assert_eq!(cols, [0, 1, 4, 5, 7, 8], "tab to the stop, wide as two");
        assert_eq!(display_width(line), 8, "width");
        assert_eq!(column_at(line, 0), 0, "start");
        assert_eq!(column_at(line, 2), 1, "inside the tab, before its middle");
        assert_eq!(column_at(line, 3), 2, "past the tab's middle");
        assert_eq!(column_at(line, 5), 3, "the left half of a wide character");
        assert_eq!(column_at(line, 6), 4, "its right half");
        assert_eq!(column_at(line, 99), 5, "past the end");
        assert_eq!(char_width('\u{301}', 0), 0, "combining marks take none");
    }

    #[test]
    fn graphemes() {
        let rope = Rope::from_str("e\u{301}x👍🏽\n");
        let line = content(rope.line(0));
        assert_eq!(next_grapheme(line, 0), Some(2), "with its accent");
        assert_eq!(next_grapheme(line, 2), Some(3), "plain");
        assert_eq!(next_grapheme(line, 3), Some(5), "emoji and skin tone");
        assert_eq!(next_grapheme(line, 5), None, "end");
        assert_eq!(previous_grapheme(line, 5), Some(3), "back over the emoji");
        assert_eq!(previous_grapheme(line, 2), Some(0), "back over the accent");
        assert_eq!(previous_grapheme(line, 0), None, "start");
        let long = Rope::from_str(&"x".repeat(100));
        assert_eq!(next_grapheme(long.line(0), 60), Some(61), "far along");
        assert_eq!(previous_grapheme(long.line(0), 60), Some(59), "back");
    }

    #[test]
    fn classes_indents_and_endings() {
        let classes: Vec<Class> = "a_1 \t\n\r.".chars().map(Class::of).collect();
        assert_eq!(
            classes,
            [
                Class::Word,
                Class::Word,
                Class::Word,
                Class::Space,
                Class::Space,
                Class::Break,
                Class::Break,
                Class::Punctuation
            ],
            "classes"
        );
        let rope = Rope::from_str(" \t x\n  \n");
        assert_eq!(indent_len(rope.line(0)), 3, "spaces and tabs");
        assert!(!is_blank(rope.line(0)), "code");
        assert!(is_blank(rope.line(1)), "blank");
        assert_eq!(detect_line_ending("a\r\nb\n"), "\r\n", "windows");
        assert_eq!(
            detect_line_ending("a\nb\r\n"),
            "\n",
            "the first line decides"
        );
        assert_eq!(detect_line_ending("\nb"), "\n", "empty first line");
        assert_eq!(detect_line_ending("none"), "\n", "no breaks");
    }
}
