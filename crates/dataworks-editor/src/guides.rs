// SPDX-License-Identifier: Apache-2.0
//! Indent guides: the thin vertical lines in a line's indentation, one per
//! level, and the block the caret is in, whose guide is drawn brighter.
//!
//! A blank line takes the smaller indent of the nearest lines with text
//! above and below it, so guides run unbroken through blank lines inside a
//! block and stop at blank lines after it.

use std::ops::Range;

use ropey::Rope;

use crate::text::{TAB_WIDTH, display_column, indent_len, is_blank};

/// How far to look for a line with text from a blank line.
const NEAR: usize = 200;
/// How far to look for the ends of the caret's block.
const BLOCK: usize = 5000;

/// The guides of some lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Guides {
    /// How many guides each line asked for has, at display columns
    /// `0, TAB_WIDTH, 2 * TAB_WIDTH, ...`.
    pub levels: Vec<usize>,
    /// The caret's block: the display column of its guide, and its lines.
    pub active: Option<(usize, Range<usize>)>,
}

/// The indent of `line` in display columns, or `None` when it is blank.
fn written(rope: &Rope, line: usize) -> Option<usize> {
    let slice = rope.line(line);
    (!is_blank(slice)).then(|| display_column(slice, indent_len(slice)))
}

/// The indent `line` is drawn with, blank lines taking their neighbors'.
fn indent(rope: &Rope, line: usize) -> usize {
    if let Some(w) = written(rope, line) {
        return w;
    }
    let above = (line.saturating_sub(NEAR)..line)
        .rev()
        .find_map(|l| written(rope, l));
    let below = (line + 1..(line + NEAR).min(rope.len_lines())).find_map(|l| written(rope, l));
    above.unwrap_or(0).min(below.unwrap_or(0))
}

/// The guides of `lines`, with the block of `caret_line` picked out.
#[must_use]
pub fn guides(rope: &Rope, lines: &[usize], caret_line: usize) -> Guides {
    let levels = lines
        .iter()
        .map(|&l| indent(rope, l).div_ceil(TAB_WIDTH))
        .collect();
    Guides {
        levels,
        active: block(rope, caret_line),
    }
}

/// The innermost block holding `line`: the guide column under its indent
/// and the lines indented past that column around it.
fn block(rope: &Rope, line: usize) -> Option<(usize, Range<usize>)> {
    let line = line.min(rope.len_lines().saturating_sub(1));
    let w = indent(rope, line);
    if w == 0 {
        return None;
    }
    let column = (w - 1) / TAB_WIDTH * TAB_WIDTH;
    let inside = |l: usize| written(rope, l).is_none_or(|w| w > column);
    let mut start = line;
    while start > 0 && line - start < BLOCK && inside(start - 1) {
        start -= 1;
    }
    let mut end = line + 1;
    while end < rope.len_lines() && end - line < BLOCK && inside(end) {
        end += 1;
    }
    // The guide ends at the block's last line with text.
    while end > line + 1 && written(rope, end - 1).is_none() {
        end -= 1;
    }
    Some((column, start..end))
}

#[cfg(test)]
mod tests {
    use super::*;

    const CODE: &str = "def f():\n    x = 1\n\n    if x:\n        y\n\nz\n";

    #[test]
    fn counts_levels_through_blank_lines() {
        let rope = Rope::from_str(CODE);
        let all: Vec<usize> = (0..rope.len_lines()).collect();
        let g = guides(&rope, &all, 0);
        assert_eq!(
            g.levels,
            [0, 1, 1, 1, 2, 0, 0, 0],
            "a blank line inside a block keeps its guide, one after it does not"
        );
        assert_eq!(g.active, None, "the caret at the top level");
    }

    #[test]
    fn picks_out_the_caret_block() {
        let rope = Rope::from_str(CODE);
        let active = |line| guides(&rope, &[], line).active;
        assert_eq!(active(1), Some((0, 1..5)), "the body of f");
        assert_eq!(active(2), Some((0, 1..5)), "a blank line inside it");
        assert_eq!(active(4), Some((4, 4..5)), "the body of the if");
        assert_eq!(active(5), None, "a blank line after the block");
        assert_eq!(active(99), None, "past the end");
    }

    #[test]
    fn measures_tabs_in_display_columns() {
        let rope = Rope::from_str("a\n\tb\n\t\tc\n");
        let g = guides(&rope, &[1, 2], 2);
        assert_eq!(g.levels, [1, 2]);
        assert_eq!(g.active, Some((TAB_WIDTH, 2..3)));
    }
}
