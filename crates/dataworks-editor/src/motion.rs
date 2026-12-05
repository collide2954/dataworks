// SPDX-License-Identifier: Apache-2.0
//! Caret motions, clicks and drags.

use crate::editor::{Click, Editor, Motion};
use crate::selection::{Selection, Selections};
use crate::text::{self, Class};

impl Editor {
    /// Moves every caret by `motion`, extending the selections or not. An
    /// unextended Left or Right on a selection goes to its edge.
    pub(crate) fn motion(&mut self, motion: Motion, extend: bool) {
        self.move_each(|e, s| {
            if !extend && !s.is_empty() {
                match motion {
                    Motion::Left => return Selection::caret(s.range().start),
                    Motion::Right => return Selection::caret(s.range().end),
                    _ => {}
                }
            }
            match motion {
                Motion::Up | Motion::Down | Motion::PageUp | Motion::PageDown => {
                    e.vertical(s, motion, extend)
                }
                _ => s.to(e.motion_target(s.head, motion), extend),
            }
        });
    }

    /// Where `motion` takes a caret at `pos`, for motions within the text
    /// flow (not vertical ones, which move to the line start or end).
    pub(crate) fn motion_target(&self, pos: usize, motion: Motion) -> usize {
        let (line, column) = self.line_column(pos);
        let content = text::content(self.rope.line(line));
        match motion {
            Motion::Left => text::previous_grapheme(content, column).map_or_else(
                || {
                    self.folds
                        .previous_visible(line)
                        .map_or(pos, |l| self.position(l, usize::MAX))
                },
                |c| pos - column + c,
            ),
            Motion::Right => text::next_grapheme(content, column).map_or_else(
                || {
                    self.folds
                        .next_visible(line, self.rope.len_lines())
                        .map_or(pos, |l| self.rope.line_to_char(l))
                },
                |c| pos - column + c,
            ),
            Motion::WordLeft => self.word_left(pos),
            Motion::WordRight => self.word_right(pos),
            Motion::Home | Motion::Up | Motion::PageUp => {
                let indent = text::indent_len(content);
                let to = if column == indent || motion != Motion::Home {
                    0
                } else {
                    indent
                };
                pos - column + to
            }
            Motion::End | Motion::Down | Motion::PageDown => pos - column + content.len_chars(),
            Motion::DocumentStart => 0,
            Motion::DocumentEnd => self.rope.len_chars(),
        }
    }

    /// A vertical move of `s` by a row or a page, aiming for its goal
    /// column; past the first or last row it goes to the line's start or
    /// end.
    fn vertical(&self, s: Selection, motion: Motion, extend: bool) -> Selection {
        let (line, column) = self.line_column(s.head);
        let goal = s
            .goal
            .unwrap_or_else(|| text::display_column(self.rope.line(line), column));
        let row = self.folds.row_of(line);
        let step = match motion {
            Motion::PageUp | Motion::PageDown => self.view.rows().max(2) - 1,
            _ => 1,
        };
        let up = matches!(motion, Motion::Up | Motion::PageUp);
        let last = self.rows() - 1;
        let target = if up {
            row.checked_sub(step).or_else(|| (row > 0).then_some(0))
        } else {
            (row + step <= last)
                .then_some(row + step)
                .or_else(|| (row < last).then_some(last))
        };
        let Some(target) = target else {
            return Selection {
                goal: Some(goal),
                ..s.to(self.motion_target(s.head, motion), extend)
            };
        };
        let line = self.folds.line_of(target);
        let column = text::column_at(self.rope.line(line), goal);
        Selection {
            goal: Some(goal),
            ..s.to(self.rope.line_to_char(line) + column, extend)
        }
    }

    fn word_left(&self, pos: usize) -> usize {
        let mut chars = self.rope.chars_at(pos);
        let mut at = pos;
        while chars.prev().is_some_and(|c| Class::of(c) == Class::Space) {
            at -= 1;
        }
        let Some(class) = self.rope.get_char(at.wrapping_sub(1)).map(Class::of) else {
            return at;
        };
        if class == Class::Break {
            if at != pos {
                return at;
            }
            let (line, _) = self.line_column(pos);
            return self.motion_target(self.rope.line_to_char(line), Motion::Left);
        }
        let mut chars = self.rope.chars_at(at);
        while chars.prev().is_some_and(|c| Class::of(c) == class) {
            at -= 1;
        }
        at
    }

    fn word_right(&self, pos: usize) -> usize {
        let mut chars = self.rope.chars_at(pos);
        let mut at = pos;
        let mut next = chars.next();
        while next.is_some_and(|c| Class::of(c) == Class::Space) {
            at += 1;
            next = chars.next();
        }
        let Some(class) = next.map(Class::of) else {
            return at;
        };
        if class == Class::Break {
            return if at == pos {
                self.motion_target(pos, Motion::Right)
            } else {
                at
            };
        }
        while next.is_some_and(|c| Class::of(c) == class) {
            at += 1;
            next = chars.next();
        }
        at
    }

    /// The word (or run of punctuation or spaces) around `pos`.
    pub(crate) fn word_at(&self, pos: usize) -> std::ops::Range<usize> {
        let class_at = |p: usize| self.rope.get_char(p).map(Class::of);
        let class = match (class_at(pos), pos.checked_sub(1).and_then(class_at)) {
            (Some(Class::Word), _) | (_, None) => class_at(pos),
            (_, Some(Class::Word)) => Some(Class::Word),
            (here, before) => here.filter(|c| *c != Class::Break).or(before),
        };
        let Some(class) = class.filter(|c| *c != Class::Break) else {
            return pos..pos;
        };
        let mut start = pos;
        while start > 0 && class_at(start - 1) == Some(class) {
            start -= 1;
        }
        let mut end = pos;
        while class_at(end) == Some(class) {
            end += 1;
        }
        start..end
    }

    /// The character at display `row` and `column`.
    fn at_row(&self, row: usize, column: usize) -> usize {
        let line = self.folds.line_of(row.min(self.rows() - 1));
        self.rope.line_to_char(line) + text::column_at(self.rope.line(line), column)
    }

    pub(crate) fn click(
        &mut self,
        row: usize,
        column: usize,
        kind: Click,
        extend: bool,
        add: bool,
    ) {
        let pos = self.at_row(row, column);
        let range = match kind {
            Click::Caret => pos..pos,
            Click::Word => self.word_at(pos),
            Click::Line => {
                let line = self.rope.char_to_line(pos);
                let end = self
                    .rope
                    .line_to_char((line + 1).min(self.rope.len_lines()));
                self.rope.line_to_char(line)..end
            }
        };
        let selection = Selection::new(range.start, range.end);
        let next = if add {
            let mut all = self.selections.clone();
            let existing = all.all().iter().position(|s| s.is_empty() && s.head == pos);
            match existing {
                Some(i) if all.len() > 1 => {
                    let rest: Vec<Selection> = all
                        .all()
                        .iter()
                        .copied()
                        .enumerate()
                        .filter(|(j, _)| *j != i)
                        .map(|(_, s)| s)
                        .collect();
                    Selections::new(rest, usize::MAX)
                }
                _ => {
                    all.push(selection);
                    all
                }
            }
        } else if extend {
            let primary = self.selections.primary();
            Selections::single(primary.to(range.end.max(pos), true))
        } else {
            Selections::single(selection)
        };
        self.set_selections(next);
        self.history_close();
    }

    pub(crate) fn drag(&mut self, row: usize, column: usize) {
        let pos = self.at_row(row, column);
        let mut all = self.selections.clone();
        let primary = all.primary();
        all.map(|s| if s == primary { s.to(pos, true) } else { s });
        self.set_selections(all);
        self.history_close();
    }
}

#[cfg(test)]
mod tests {
    use crate::editor::tests::{after, editor, show};
    use crate::editor::{Action, Click, Motion};
    use crate::syntax::Language;

    fn moved(marked: &str, motion: Motion, extend: bool) -> String {
        after(marked, &[Action::Move(motion, extend)])
    }

    #[test]
    fn moves_by_characters() {
        assert_eq!(moved("a|b", Motion::Left, false), "|ab", "left");
        assert_eq!(moved("a|b", Motion::Right, false), "ab|", "right");
        assert_eq!(moved("|ab", Motion::Left, false), "|ab", "the start");
        assert_eq!(moved("ab|", Motion::Right, false), "ab|", "the end");
        assert_eq!(
            moved("a\r\n|b", Motion::Left, false),
            "a|\r\nb",
            "over CRLF"
        );
        assert_eq!(
            moved("a|\r\nb", Motion::Right, false),
            "a\r\n|b",
            "over CRLF forward"
        );
        assert_eq!(moved("x👍🏽|", Motion::Left, false), "x|👍🏽", "graphemes");
        assert_eq!(
            moved("[ab]c", Motion::Left, false),
            "|abc",
            "to the selection's start"
        );
        assert_eq!(moved("]ab[c", Motion::Right, false), "ab|c", "to its end");
        assert_eq!(moved("a|bc", Motion::Right, true), "a[b]c", "extended");
        assert_eq!(
            moved("a[b]c", Motion::Left, true),
            "a|bc",
            "shrunk to nothing"
        );
    }

    #[test]
    fn moves_by_words() {
        let words = |marked: &str, motion| moved(marked, motion, false);
        assert_eq!(
            words("|foo.bar  baz", Motion::WordRight),
            "foo|.bar  baz",
            "a word"
        );
        assert_eq!(
            words("foo|.bar  baz", Motion::WordRight),
            "foo.|bar  baz",
            "punctuation"
        );
        assert_eq!(
            words("foo.bar|  baz", Motion::WordRight),
            "foo.bar  baz|",
            "past spaces"
        );
        assert_eq!(
            words("a  |\nb", Motion::WordRight),
            "a  \n|b",
            "over the break"
        );
        assert_eq!(
            words("a|  \nb", Motion::WordRight),
            "a  |\nb",
            "to the line end"
        );
        assert_eq!(words("ab  |", Motion::WordRight), "ab  |", "the end");
        assert_eq!(
            words("foo.bar  baz|", Motion::WordLeft),
            "foo.bar  |baz",
            "back a word"
        );
        assert_eq!(
            words("foo.bar  |baz", Motion::WordLeft),
            "foo.|bar  baz",
            "past spaces"
        );
        assert_eq!(
            words("a\n   |b", Motion::WordLeft),
            "a\n|   b",
            "to the line start"
        );
        assert_eq!(words("a\n|b", Motion::WordLeft), "a|\nb", "over the break");
        assert_eq!(words("  |a", Motion::WordLeft), "|  a", "the start");
    }

    #[test]
    fn moves_along_lines() {
        assert_eq!(moved("  ab|", Motion::Home, false), "  |ab", "to the code");
        assert_eq!(
            moved("  |ab", Motion::Home, false),
            "|  ab",
            "then the line start"
        );
        assert_eq!(moved("|  ab", Motion::Home, false), "  |ab", "and back");
        assert_eq!(
            moved("|ab\r\n", Motion::End, false),
            "ab|\r\n",
            "to the end"
        );
        assert_eq!(
            moved("a\nb|", Motion::DocumentStart, false),
            "|a\nb",
            "start"
        );
        assert_eq!(
            moved("|a\nb", Motion::DocumentEnd, true),
            "[a\nb]",
            "end, extended"
        );
    }

    #[test]
    fn moves_up_and_down() {
        assert_eq!(
            moved("abc|\nx\nabcd", Motion::Down, false),
            "abc\nx|\nabcd",
            "clamped"
        );
        assert_eq!(
            after(
                "abc|\nx\nabcd",
                &[
                    Action::Move(Motion::Down, false),
                    Action::Move(Motion::Down, false)
                ]
            ),
            "abc\nx\nabc|d",
            "the goal column kept"
        );
        assert_eq!(
            moved("a\tb\nxxxx|xx", Motion::Up, false),
            "a\t|b\nxxxxxx",
            "display columns"
        );
        assert_eq!(
            moved("ab|c", Motion::Up, false),
            "|abc",
            "up from the first line"
        );
        assert_eq!(
            moved("a|bc", Motion::Down, false),
            "abc|",
            "down from the last"
        );
        assert_eq!(moved("a|\nb", Motion::Down, true), "a[\nb]", "extended");
        let text = "x\n".repeat(30);
        let mut e = editor(&format!("|{text}"), Language::Plain);
        e.view.resize(10, 80);
        e.apply(Action::Move(Motion::PageDown, false));
        assert_eq!(
            e.line_column(e.selections().primary().head),
            (9, 0),
            "a page less a row"
        );
        e.apply(Action::Move(Motion::PageDown, false));
        e.apply(Action::Move(Motion::PageDown, false));
        e.apply(Action::Move(Motion::PageDown, false));
        assert_eq!(
            e.line_column(e.selections().primary().head),
            (30, 0),
            "to the last row"
        );
        e.apply(Action::Move(Motion::PageUp, false));
        assert_eq!(
            e.line_column(e.selections().primary().head),
            (21, 0),
            "back up"
        );
    }

    #[test]
    fn moves_over_folds() {
        let mut e = editor("if x:\n    a\n    b\n|c\n", Language::Python);
        e.apply(Action::ToggleFold(0));
        e.apply(Action::Move(Motion::Up, false));
        assert_eq!(
            e.line_column(e.selections().primary().head),
            (0, 0),
            "up past the fold"
        );
        e.apply(Action::Move(Motion::End, false));
        e.apply(Action::Move(Motion::Right, false));
        assert_eq!(
            e.line_column(e.selections().primary().head),
            (3, 0),
            "right past it"
        );
        e.apply(Action::Move(Motion::Left, false));
        assert_eq!(
            e.line_column(e.selections().primary().head),
            (0, 5),
            "and back"
        );
        assert!(e.folds().is_folded(0), "still folded");
    }

    #[test]
    fn clicks_and_drags() {
        let click = |kind, extend, add| Action::Click {
            row: 1,
            column: 5,
            kind,
            extend,
            add,
        };
        let text = "one\nfoo bar.baz\n";
        assert_eq!(
            after(&format!("|{text}"), &[click(Click::Caret, false, false)]),
            "one\nfoo b|ar.baz\n",
            "caret"
        );
        assert_eq!(
            after(&format!("|{text}"), &[click(Click::Word, false, false)]),
            "one\nfoo [bar].baz\n",
            "word"
        );
        assert_eq!(
            after(&format!("|{text}"), &[click(Click::Line, false, false)]),
            "one\n[foo bar.baz\n]",
            "line"
        );
        assert_eq!(
            after(
                &format!("o|ne\n{}", &text[4..]),
                &[click(Click::Caret, true, false)]
            ),
            "o[ne\nfoo b]ar.baz\n",
            "extended"
        );
        let added = after(&format!("|{text}"), &[click(Click::Caret, false, true)]);
        assert_eq!(added, "|one\nfoo b|ar.baz\n", "added");
        assert_eq!(
            after(&added, &[click(Click::Caret, false, true)]),
            "|one\nfoo bar.baz\n",
            "removed again"
        );
        assert_eq!(
            after(
                &format!("|{text}"),
                &[
                    click(Click::Caret, false, false),
                    Action::Drag { row: 0, column: 1 }
                ]
            ),
            "o]ne\nfoo b[ar.baz\n",
            "dragged"
        );
        let mut e = editor(text, Language::Plain);
        e.apply(Action::Click {
            row: 9,
            column: 0,
            kind: Click::Caret,
            extend: false,
            add: false,
        });
        assert_eq!(show(&e), "one\nfoo bar.baz\n|", "below the text");
    }

    #[test]
    fn finds_words() {
        let e = editor("foo  bar.\n", Language::Plain);
        assert_eq!(e.word_at(1), 0..3, "inside");
        assert_eq!(e.word_at(3), 0..3, "just after");
        assert_eq!(e.word_at(4), 3..5, "spaces");
        assert_eq!(e.word_at(8), 5..8, "the word before punctuation");
        assert_eq!(e.word_at(9), 8..9, "punctuation");
        assert_eq!(e.word_at(10), 10..10, "an empty line");
    }
}
