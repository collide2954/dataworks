// SPDX-License-Identifier: Apache-2.0
//! Syntax highlighting with the line lexers of `dataworks-lang`.
//!
//! A lexer reads one line and hands the next line a small state (an open
//! string or comment), so the editor keeps the state each line starts in
//! and lexes only the lines on screen. An edit invalidates the states from
//! its line on; the pass that brings them up to date stops as soon as a
//! line past the edit starts in the state it started in before, so typing
//! in a big file redoes a line or two, not the rest of the file.
//!
//! Opening a big file, or an edit that opens a string, can still change
//! every later line: the pass then runs in slices of time, and lines it
//! has not reached keep the states they had before the edit.

use std::ops::Range;
use std::time::{Duration, Instant};

pub use dataworks_lang::{Language, Tag};
use dataworks_lang::{LineState, highlight_line};
use ropey::Rope;

use crate::history::Change;
use crate::text::content;

/// A highlighted piece of one line: characters `range` of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    /// Characters of the line.
    pub range: Range<usize>,
    /// What it is.
    pub tag: Tag,
}

/// Text above this size is not highlighted.
pub const MAX_BYTES: usize = 8 << 20;

/// Text up to this size is brought up to date at once, which takes well
/// under a frame.
const SMALL_BYTES: usize = 256 << 10;

/// The time a slice of the state pass may take.
pub(crate) const PARSE_SLICE: Duration = Duration::from_millis(6);

/// How many lines the pass lexes between looks at the clock.
const CLOCK_EVERY: usize = 64;

/// The state each line of a document starts in.
#[derive(Debug)]
pub(crate) struct Syntax {
    language: Language,
    /// The state each line starts in, for the first lines of the text.
    /// The first `valid` are up to date; the rest are from before the
    /// latest edits.
    states: Vec<LineState>,
    valid: usize,
    /// The first line whose state the pass may trust to be unchanged: the
    /// lines before it follow edited text.
    edited_to: usize,
    /// Whether edits arrived since the pass last finished.
    stale: bool,
}

impl Syntax {
    /// The states of `rope` in `language` (all of them, or when it is
    /// big, a first slice), unless the language is plain.
    pub(crate) fn new(language: Language, rope: &Rope) -> Option<Self> {
        if language == Language::Plain {
            return None;
        }
        let mut syntax = Self {
            language,
            states: vec![LineState::Start],
            valid: 1,
            edited_to: 0,
            stale: true,
        };
        syntax.parse(rope);
        Some(syntax)
    }

    /// Tells the states about `change`, made to `rope` (as it was before).
    pub(crate) fn edit(&mut self, rope: &Rope, change: &Change) {
        self.stale = true;
        let line = rope.char_to_line(change.at);
        let removed = change.removed.matches('\n').count();
        let inserted = change.inserted.matches('\n').count();
        // The lines the change replaced get new, unknown states.
        let from = (line + 1).min(self.states.len());
        let to = (line + 1 + removed).min(self.states.len());
        self.states
            .splice(from..to, std::iter::repeat_n(LineState::Start, inserted));
        self.states.truncate(rope.len_lines() - removed + inserted);
        self.valid = self.valid.min(line + 1);
        if self.edited_to > line {
            self.edited_to = (self.edited_to + inserted).saturating_sub(removed);
        }
        self.edited_to = self.edited_to.max(line + 1 + inserted);
    }

    /// Brings the states of `rope` up to date: all of them when it is
    /// small, else for a slice of time. Returns whether they are.
    pub(crate) fn parse(&mut self, rope: &Rope) -> bool {
        let budget = (rope.len_bytes() > SMALL_BYTES).then_some(PARSE_SLICE);
        self.parse_for(rope, budget)
    }

    /// Brings the states of `rope` up to date, for at most `budget` if
    /// given. Returns whether they are.
    pub(crate) fn parse_for(&mut self, rope: &Rope, budget: Option<Duration>) -> bool {
        if !self.stale {
            return true;
        }
        if rope.len_bytes() > MAX_BYTES {
            self.states.truncate(1);
            self.valid = 1;
            self.edited_to = 0;
            self.stale = false;
            return true;
        }
        let deadline = budget.map(|b| Instant::now() + b);
        let lines = rope.len_lines();
        self.states.truncate(lines);
        let mut text = String::new();
        let mut lexed = 0;
        while self.valid < lines {
            let line = self.valid - 1;
            let (_, next) = self.lex(rope, line, self.states[line], &mut text);
            let at = self.valid;
            if at < self.states.len() {
                if at >= self.edited_to && self.states[at] == next {
                    // From here on the text and its states are as before.
                    self.valid = self.states.len();
                    continue;
                }
                self.states[at] = next;
            } else {
                self.states.push(next);
            }
            self.valid += 1;
            lexed += 1;
            if lexed % CLOCK_EVERY == 0 && deadline.is_some_and(|d| Instant::now() >= d) {
                return false;
            }
        }
        self.edited_to = 0;
        self.stale = false;
        true
    }

    /// Whether the states are behind the text.
    pub(crate) const fn is_parsing(&self) -> bool {
        self.stale
    }

    /// The highlighted spans of lines `lines` of `rope`, one list per line,
    /// each sorted and not overlapping.
    pub(crate) fn highlight(&self, rope: &Rope, lines: Range<usize>) -> Vec<Vec<Span>> {
        let lines = lines.start.min(rope.len_lines())..lines.end.min(rope.len_lines());
        if rope.len_bytes() > MAX_BYTES {
            return vec![Vec::new(); lines.len()];
        }
        // Past the states known, a line starts as a fresh one would.
        let mut state = self
            .states
            .get(lines.start)
            .copied()
            .unwrap_or(LineState::Start);
        let mut text = String::new();
        lines
            .map(|line| {
                let (spans, next) = self.lex(rope, line, state, &mut text);
                state = next;
                in_chars(&text, spans)
            })
            .collect()
    }

    /// Lexes line `line` of `rope`, starting in `state`, into `text`.
    fn lex(
        &self,
        rope: &Rope,
        line: usize,
        state: LineState,
        text: &mut String,
    ) -> (Vec<dataworks_lang::Span>, LineState) {
        text.clear();
        text.extend(content(rope.line(line)).chunks());
        highlight_line(self.language, text, state)
    }
}

/// `spans`, sorted byte ranges of `line`, as character ranges.
fn in_chars(line: &str, spans: Vec<dataworks_lang::Span>) -> Vec<Span> {
    let mut chars = 0;
    let mut byte = 0;
    let mut to_chars = |at: usize| {
        chars += line[byte..at].chars().count();
        byte = at;
        chars
    };
    spans
        .into_iter()
        .map(|s| {
            let start = to_chars(s.range.start);
            let end = to_chars(s.range.end);
            Span {
                range: start..end,
                tag: s.tag,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tags(spans: &[Span], line: &str) -> Vec<(String, Tag)> {
        spans
            .iter()
            .map(|s| {
                let text: String = line
                    .chars()
                    .skip(s.range.start)
                    .take(s.range.len())
                    .collect();
                (text, s.tag)
            })
            .collect()
    }

    /// Applies `change` to `rope`, telling `syntax` first.
    fn apply(syntax: &mut Syntax, rope: &mut Rope, change: &Change) {
        syntax.edit(rope, change);
        rope.remove(change.at..change.at + change.removed.chars().count());
        rope.insert(change.at, &change.inserted);
    }

    fn insert(at: usize, text: &str) -> Change {
        Change {
            at,
            removed: String::new(),
            inserted: text.into(),
        }
    }

    #[test]
    fn knows_languages() {
        assert_eq!(Language::from_extension("PY"), Language::Python, "case");
        assert_eq!(Language::Python.line_comment(), Some("#"), "python");
        assert!(
            Syntax::new(Language::Plain, &Rope::new()).is_none(),
            "nothing to lex"
        );
    }

    #[test]
    fn highlights_python_in_characters() {
        let src = "def f(x):\n    return len(x) + 1  # done\ns = \"é\\n\"\n";
        let rope = Rope::from_str(src);
        let syntax = Syntax::new(Language::Python, &rope).unwrap();
        let lines: Vec<&str> = src.lines().collect();
        let all = syntax.highlight(&rope, 0..3);
        assert_eq!(
            tags(&all[0], lines[0]),
            [
                ("def".into(), Tag::Keyword),
                ("f".into(), Tag::Function),
                ("x".into(), Tag::Parameter),
            ],
            "a definition"
        );
        assert_eq!(
            tags(&all[1], lines[1]),
            [
                ("return".into(), Tag::Keyword),
                ("len".into(), Tag::Builtin),
                ("+".into(), Tag::Operator),
                ("1".into(), Tag::Number),
                ("# done".into(), Tag::Comment)
            ],
            "a line"
        );
        assert_eq!(
            tags(&all[2], lines[2]),
            [
                ("=".into(), Tag::Operator),
                ("\"é".into(), Tag::String),
                ("\\n".into(), Tag::Escape),
                ("\"".into(), Tag::String)
            ],
            "columns count characters, not bytes"
        );
        assert_eq!(
            syntax.highlight(&rope, 2..9).len(),
            2,
            "clipped to the text"
        );
    }

    #[test]
    fn carries_strings_across_lines() {
        let src = "x = '''a\nb'''\ny = 1\n";
        let mut rope = Rope::from_str(src);
        let mut syntax = Syntax::new(Language::Python, &rope).unwrap();
        let second = syntax.highlight(&rope, 1..2);
        assert_eq!(
            tags(&second[0], "b'''"),
            [("b'''".into(), Tag::String)],
            "inside the string from the line before"
        );
        // Closing the string early turns the next lines back into code.
        apply(&mut syntax, &mut rope, &insert(8, "'''"));
        assert!(syntax.is_parsing(), "behind the edit");
        assert!(syntax.parse(&rope), "caught up");
        let fresh = Syntax::new(Language::Python, &rope).unwrap();
        assert_eq!(
            syntax.highlight(&rope, 0..4),
            fresh.highlight(&rope, 0..4),
            "the same as lexing from scratch"
        );
        assert_eq!(syntax.states, fresh.states, "states");
    }

    #[test]
    fn edits_keep_the_states_in_step() {
        fn caught_up(syntax: &mut Syntax, rope: &Rope, what: &str) {
            assert!(syntax.parse(rope), "{what}: caught up");
            let fresh = Syntax::new(Language::Sql, rope).unwrap();
            assert_eq!(syntax.states, fresh.states, "{what}");
        }
        let mut rope = Rope::from_str("SELECT 1; /* a\nb */ SELECT 'x\ny';\nSELECT 2;\n");
        let mut syntax = Syntax::new(Language::Sql, &rope).unwrap();
        // Two edits before the pass catches up.
        apply(&mut syntax, &mut rope, &insert(0, "-- top\n"));
        let comment = Change {
            at: 7,
            removed: "SELECT 1; /* a\nb */".into(),
            inserted: "SELECT".into(),
        };
        apply(&mut syntax, &mut rope, &comment);
        caught_up(&mut syntax, &rope, "a comment removed");
        let end = rope.len_chars();
        apply(&mut syntax, &mut rope, &insert(end, "/*"));
        caught_up(&mut syntax, &rope, "a comment opened at the end");
        apply(&mut syntax, &mut rope, &insert(7, "/*\n"));
        caught_up(&mut syntax, &rope, "a comment over every line");
        let close = Change {
            at: 7,
            removed: "/*\n".into(),
            inserted: String::new(),
        };
        apply(&mut syntax, &mut rope, &close);
        caught_up(&mut syntax, &rope, "and gone again");
        assert!(!syntax.is_parsing(), "done");
    }

    #[test]
    fn leaves_huge_text_plain() {
        let rope = Rope::from_str(&"x = 1\n".repeat(MAX_BYTES / 6 + 1));
        let syntax = Syntax::new(Language::Python, &rope).unwrap();
        assert_eq!(syntax.states.len(), 1, "not lexed");
        assert!(
            syntax.highlight(&rope, 0..3).iter().all(Vec::is_empty),
            "plain"
        );
        assert!(format!("{syntax:?}").contains("stale"), "debug");
    }

    #[test]
    fn lexes_big_text_in_slices() {
        let line = "def f(x):\n    return [x, 'y', 2.5]  # a comment to make the line long\n";
        let mut rope = Rope::from_str(&line.repeat(SMALL_BYTES / line.len() * 4));
        let mut syntax = Syntax::new(Language::Python, &rope).unwrap();
        while !syntax.parse(&rope) {}
        // Opening a string at the top changes every line after it.
        apply(&mut syntax, &mut rope, &insert(0, "'''\n"));
        assert!(!syntax.parse_for(&rope, Some(Duration::ZERO)), "halted");
        assert!(syntax.is_parsing(), "under way");
        assert_eq!(
            syntax.highlight(&rope, 1001..1002)[0][0].tag,
            Tag::Keyword,
            "lines not reached keep their old states"
        );
        while !syntax.parse(&rope) {}
        assert_eq!(
            syntax.highlight(&rope, 1001..1002)[0][0].tag,
            Tag::String,
            "inside the string once the pass gets there"
        );
        // Grown past the limit while behind: plain.
        apply(&mut syntax, &mut rope, &insert(0, "x"));
        let huge = Rope::from_str(&"x\n".repeat(MAX_BYTES / 2 + 1));
        assert!(syntax.parse_for(&huge, None), "given up");
        assert_eq!(syntax.states.len(), 1, "plain");
    }
}
