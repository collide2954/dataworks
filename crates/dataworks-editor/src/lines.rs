// SPDX-License-Identifier: Apache-2.0
//! Line edits, JetBrains style: they work on every line a caret or
//! selection touches. Comment with Line Comment, Duplicate Line or
//! Selection, Move Line Up and Down, Indent and Unindent.

use std::ops::{Range, RangeInclusive};

use crate::editor::{Editor, Mapper, Motion};
use crate::selection::{Selection, Selections};
use crate::text;

impl Editor {
    /// The lines `s` covers; a selection ending at a line start leaves that
    /// line out.
    fn covered(&self, s: Selection) -> RangeInclusive<usize> {
        let (first, _) = self.line_column(s.range().start);
        let (last, column) = self.line_column(s.range().end);
        let last = if column == 0 && last > first {
            last - 1
        } else {
            last
        };
        first..=last
    }

    /// The covered lines of every selection, overlapping blocks merged.
    fn blocks(&self) -> Vec<RangeInclusive<usize>> {
        let mut blocks: Vec<RangeInclusive<usize>> = Vec::new();
        for s in self.selections.all() {
            let b = self.covered(*s);
            match blocks.last_mut() {
                Some(last) if *b.start() <= *last.end() + 1 => {
                    *last = *last.start()..=(*last.end()).max(*b.end());
                }
                _ => blocks.push(b),
            }
        }
        blocks
    }

    /// The characters of `line` without its break.
    fn line_range(&self, line: usize) -> Range<usize> {
        let start = self.rope.line_to_char(line);
        start..start + text::line_len(&self.rope, line)
    }

    pub(crate) fn toggle_comment(&mut self) {
        let Some(marker) = self.language().line_comment() else {
            return;
        };
        let mut edits = Vec::new();
        for block in self.blocks() {
            let code: Vec<usize> = block
                .clone()
                .filter(|&l| !text::is_blank(self.rope.line(l)))
                .collect();
            let commented = !code.is_empty()
                && code.iter().all(|&l| {
                    let line = self.line(l);
                    line.trim_start().starts_with(marker)
                });
            if commented {
                for &l in &code {
                    let line = self.line(l);
                    let indent = line.len() - line.trim_start().len();
                    let rest = &line[indent + marker.len()..];
                    let len = marker.chars().count() + usize::from(rest.starts_with(' '));
                    let at = self.rope.line_to_char(l) + line[..indent].chars().count();
                    edits.push((at..at + len, String::new()));
                }
            } else {
                let indent = code
                    .iter()
                    .map(|&l| text::indent_len(self.rope.line(l)))
                    .min()
                    .unwrap_or(0);
                let lines: Vec<usize> = if code.is_empty() {
                    block.collect()
                } else {
                    code
                };
                for l in lines {
                    let at = self.line_range(l).start + indent.min(text::line_len(&self.rope, l));
                    edits.push((at..at, format!("{marker} ")));
                }
            }
        }
        let carets = self.selections.all().iter().all(Selection::is_empty);
        self.transact(edits, None, Self::mapped);
        if carets {
            self.motion(Motion::Down, false);
        }
    }

    pub(crate) fn duplicate(&mut self) {
        let mut edits = Vec::new();
        let mut last_line = None;
        for s in self.selections.all() {
            if s.is_empty() {
                let (line, _) = self.line_column(s.head);
                if last_line != Some(line) {
                    let range = self.line_range(line);
                    let copy = format!("{}{}", self.line_ending, self.rope.slice(range.clone()));
                    edits.push((range.end..range.end, copy));
                    last_line = Some(line);
                }
            } else {
                let r = s.range();
                edits.push((r.end..r.end, self.rope.slice(r).to_string()));
            }
        }
        let ending = self.line_ending.chars().count();
        let lines: Vec<Range<usize>> = self
            .selections
            .all()
            .iter()
            .map(|s| self.line_range(self.line_column(s.head).0))
            .collect();
        self.transact(edits, None, |m: &Mapper, before: &Selections| {
            let list = before
                .all()
                .iter()
                .zip(lines)
                .map(|(s, line)| {
                    if s.is_empty() {
                        Selection::caret(m.map(line.end, false) + ending + s.head - line.start)
                    } else {
                        let start = m.map(s.range().end, false);
                        let end = start + s.range().len();
                        if s.head >= s.anchor {
                            Selection::new(start, end)
                        } else {
                            Selection::new(end, start)
                        }
                    }
                })
                .collect();
            Selections::new(list, before.primary_index())
        });
    }

    /// Swaps the lines of every selection with the line above (or below),
    /// the selections moving with them.
    pub(crate) fn move_lines(&mut self, down: bool) {
        let blocks = self.blocks();
        let lines = self.rope.len_lines();
        let at_edge = blocks.iter().any(|b| {
            if down {
                *b.end() + 1 >= lines
            } else {
                *b.start() == 0
            }
        });
        if at_edge {
            return;
        }
        let mut edits = Vec::new();
        // The characters moving with each block, through the start of the
        // line after it, and how far they move.
        let mut spans: Vec<(RangeInclusive<usize>, isize)> = Vec::new();
        for b in &blocks {
            let block = self.rope.line_to_char(*b.start())..self.line_range(*b.end()).end;
            let span = block.start..=self.rope.line_to_char(*b.end() + 1);
            let text = |r: Range<usize>| self.rope.slice(r).to_string();
            if down {
                let other = self.line_range(b.end() + 1);
                let moved = format!(
                    "{}{}{}",
                    text(other.clone()),
                    text(block.end..other.start),
                    text(block.clone())
                );
                edits.push((block.start..other.end, moved));
                spans.push((span, (other.end - block.end).cast_signed()));
            } else {
                let other = self.line_range(b.start() - 1);
                let moved = format!(
                    "{}{}{}",
                    text(block.clone()),
                    text(other.end..block.start),
                    text(other.clone())
                );
                edits.push((other.start..block.end, moved));
                spans.push((span, -(block.start - other.start).cast_signed()));
            }
        }
        let shift = move |p: usize| {
            spans
                .iter()
                .find(|(span, _)| span.contains(&p))
                .map_or(p, |(_, d)| p.saturating_add_signed(*d))
        };
        self.transact(edits, None, |_, before| {
            let mut all = before.clone();
            all.map(|s| Selection {
                anchor: shift(s.anchor),
                head: shift(s.head),
                goal: s.goal,
            });
            all
        });
    }

    /// Deletes the covered lines with their breaks (the break before, for
    /// the last line), carets to the start of the line that follows.
    pub(crate) fn delete_lines(&mut self) {
        let lines = self.rope.len_lines();
        let edits = self
            .blocks()
            .into_iter()
            .map(|b| {
                let end = self.rope.line_to_char((*b.end() + 1).min(lines));
                let start = if *b.end() + 1 >= lines && *b.start() > 0 {
                    self.line_range(b.start() - 1).end
                } else {
                    self.rope.line_to_char(*b.start())
                };
                (start..end, String::new())
            })
            .collect();
        self.transact(edits, None, |m, before| {
            let mut all = before.clone();
            all.map(|s| Selection::caret(m.map(s.head, false)));
            all
        });
    }

    pub(crate) fn indent(&mut self) {
        let mut edits = Vec::new();
        let mut indented = None;
        for s in self.selections.all() {
            if s.is_empty() {
                let (line, column) = self.line_column(s.head);
                let x = text::display_column(self.rope.line(line), column);
                let spaces = text::TAB_WIDTH - x % text::TAB_WIDTH;
                edits.push((s.head..s.head, " ".repeat(spaces)));
            } else {
                for line in self.covered(*s) {
                    if indented.is_some_and(|l| l >= line) || text::line_len(&self.rope, line) == 0
                    {
                        continue;
                    }
                    let at = self.rope.line_to_char(line);
                    edits.push((at..at, " ".repeat(text::TAB_WIDTH)));
                    indented = Some(line);
                }
            }
        }
        self.transact(edits, None, Self::mapped);
    }

    pub(crate) fn unindent(&mut self) {
        let mut edits = Vec::new();
        for block in self.blocks() {
            for line in block {
                let l = self.rope.line(line);
                let remove = if l.get_char(0) == Some('\t') {
                    1
                } else {
                    l.chars()
                        .take(text::TAB_WIDTH)
                        .take_while(|c| *c == ' ')
                        .count()
                };
                let at = self.rope.line_to_char(line);
                edits.push((at..at + remove, String::new()));
            }
        }
        self.transact(edits, None, Self::mapped);
    }
}

#[cfg(test)]
mod tests {
    use crate::editor::Action;
    use crate::editor::tests::{after, editor, show};
    use crate::syntax::Language;

    #[test]
    fn comments_lines() {
        let c = |marked| after(marked, &[Action::ToggleComment]);
        assert_eq!(c("  a|\n  b\n"), "  # a\n  b|\n", "a caret moves down");
        assert_eq!(c("  # a|\nb"), "  a\nb|", "uncommented");
        assert_eq!(c("#a|\nb"), "a\nb|", "without a space");
        assert_eq!(
            c("[  a\n\n    b\n]c"),
            "[  # a\n\n  #   b\n]c",
            "the common indent, blanks skipped"
        );
        assert_eq!(c("[  # a\n\n  #   b\n]c"), "[  a\n\n    b\n]c", "and back");
        assert_eq!(c("[\n]"), "[# \n]", "only blank lines");
        assert_eq!(c("a|\nb|\n"), "# a\n# b|\n|", "every caret's line");
        let mut sql = editor("|select 1", Language::Sql);
        sql.apply(Action::ToggleComment);
        assert_eq!(show(&sql), "-- select 1|", "SQL");
        let mut plain = editor("|x", Language::Plain);
        assert!(
            !plain.apply(Action::ToggleComment),
            "no comments in plain text"
        );
    }

    #[test]
    fn duplicates() {
        let d = |marked| after(marked, &[Action::Duplicate]);
        assert_eq!(d("a|b\nc"), "ab\na|b\nc", "the line, the caret on the copy");
        assert_eq!(d("ab\nc|"), "ab\nc\nc|", "the last line");
        assert_eq!(
            d("x[ab]y"),
            "xab[ab]y",
            "the selection, then selects the copy"
        );
        assert_eq!(d("x]ab[y"), "xab]ab[y", "backwards");
        assert_eq!(d("|a|b\nc|"), "ab\n|a|b\nc\nc|", "each line once");
    }

    #[test]
    fn moves_lines() {
        let up = |marked| after(marked, &[Action::MoveLines { down: false }]);
        let down = |marked| after(marked, &[Action::MoveLines { down: true }]);
        assert_eq!(up("a\nb|c\nd"), "b|c\na\nd", "up");
        assert_eq!(down("a\nb|c\nd"), "a\nd\nb|c", "down, to the last line");
        assert_eq!(up("a|\nb"), "a|\nb", "not past the top");
        assert_eq!(down("a\nb|"), "a\nb|", "not past the bottom");
        assert_eq!(down("[a\nb\n]c\n"), "c\n[a\nb\n]", "a selected block");
        assert_eq!(up("a\r\nb|\r\n"), "b|\r\na\r\n", "CRLF");
        assert_eq!(up("x\n|a\ny\n|b"), "|a\nx\n|b\ny", "every block");
        assert_eq!(
            down("[a\n]b"),
            "b\n[a]",
            "onto the last line, kept inside the text"
        );
    }

    #[test]
    fn deletes_lines() {
        let d = |marked| after(marked, &[Action::DeleteLines]);
        assert_eq!(d("a\nb|c\nd"), "a\n|d", "the line");
        assert_eq!(d("a\nb|"), "a|", "the last line, with the break before");
        assert_eq!(d("[a\nb]\nc"), "|c", "every selected line");
        assert_eq!(d("a|"), "|", "the only line");
        assert_eq!(d("|a\n|b\nc"), "|c", "every caret's");
    }

    #[test]
    fn indents() {
        let tab = |marked| after(marked, &[Action::Indent]);
        let untab = |marked| after(marked, &[Action::Unindent]);
        assert_eq!(tab("ab|"), "ab  |", "to the next stop");
        assert_eq!(
            tab("[a\n\nb]"),
            "[    a\n\n    b]",
            "selected lines, blanks skipped"
        );
        assert_eq!(tab("[a]\n[b]"), "[    a]\n[    b]", "each line once");
        assert_eq!(untab("      a|"), "  a|", "a stop");
        assert_eq!(
            untab("\t\ta|\n  b|"),
            "\ta|\nb|",
            "a tab, or the spaces there are"
        );
        assert_eq!(untab("a|"), "a|", "nothing to take");
    }
}
