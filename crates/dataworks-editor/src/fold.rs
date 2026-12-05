// SPDX-License-Identifier: Apache-2.0
//! Code folding. A fold hides the lines after its header up to its last
//! line; the view shows display rows, which skip hidden lines. Foldable
//! regions come from indentation: a line followed by more deeply indented
//! lines folds them.

use ropey::Rope;

use crate::text::{indent_len, is_blank};

/// Lines looked past a header for its body; a region further away is not
/// offered.
const LOOKAHEAD: usize = 64;

/// The folded regions of a document.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Folds {
    /// Folded regions as (header, last line), sorted, possibly nested.
    regions: Vec<(usize, usize)>,
    /// The hidden lines: merged (first, last) intervals, sorted, with the
    /// hidden lines before each.
    hidden: Vec<(usize, usize, usize)>,
}

impl Folds {
    /// The folded regions: (header line, last line).
    #[must_use]
    pub fn regions(&self) -> &[(usize, usize)] {
        &self.regions
    }

    /// Whether `line` heads a folded region.
    #[must_use]
    pub fn is_folded(&self, line: usize) -> bool {
        self.regions.iter().any(|(h, _)| *h == line)
    }

    /// Folds lines `header + 1..=last` under `header`.
    pub fn fold(&mut self, header: usize, last: usize) {
        if last > header && !self.is_folded(header) {
            let at = self.regions.partition_point(|r| *r < (header, last));
            self.regions.insert(at, (header, last));
            self.rebuild();
        }
    }

    /// Unfolds the region `header` heads. Returns whether there was one.
    pub fn unfold(&mut self, header: usize) -> bool {
        let before = self.regions.len();
        self.regions.retain(|(h, _)| *h != header);
        self.rebuild();
        self.regions.len() != before
    }

    /// Unfolds everything.
    pub fn clear(&mut self) {
        self.regions.clear();
        self.hidden.clear();
    }

    /// Unfolds every region hiding `line`. Returns whether any did.
    pub fn reveal(&mut self, line: usize) -> bool {
        let before = self.regions.len();
        self.regions.retain(|(h, l)| !(*h < line && line <= *l));
        self.rebuild();
        self.regions.len() != before
    }

    fn rebuild(&mut self) {
        self.hidden.clear();
        let mut before = 0;
        let mut current: Option<(usize, usize)> = None;
        for &(h, l) in &self.regions {
            match current {
                Some((_, last)) if h < last => {
                    current = current.map(|(f, last)| (f, last.max(l)));
                }
                _ => {
                    if let Some((f, last)) = current {
                        self.hidden.push((f, last, before));
                        before += last - f + 1;
                    }
                    current = Some((h + 1, l));
                }
            }
        }
        if let Some((f, last)) = current {
            self.hidden.push((f, last, before));
        }
    }

    /// Whether `line` is hidden.
    #[must_use]
    pub fn is_hidden(&self, line: usize) -> bool {
        self.interval_at(line).is_some()
    }

    fn interval_at(&self, line: usize) -> Option<(usize, usize, usize)> {
        let i = self.hidden.partition_point(|(f, _, _)| *f <= line);
        let interval = *self.hidden.get(i.checked_sub(1)?)?;
        (line <= interval.1).then_some(interval)
    }

    /// The display row of `line`; a hidden line shows on its header's row.
    #[must_use]
    pub fn row_of(&self, line: usize) -> usize {
        if let Some((first, _, before)) = self.interval_at(line) {
            return first - 1 - before;
        }
        let i = self.hidden.partition_point(|(f, _, _)| *f <= line);
        match i.checked_sub(1).map(|i| self.hidden[i]) {
            Some((f, l, before)) => line - before - (l - f + 1),
            None => line,
        }
    }

    /// The line on display row `row`.
    #[must_use]
    pub fn line_of(&self, row: usize) -> usize {
        let i = self
            .hidden
            .partition_point(|(f, _, before)| f - before <= row);
        match i.checked_sub(1).map(|i| self.hidden[i]) {
            Some((f, l, before)) => row + before + (l - f + 1),
            None => row,
        }
    }

    /// The display rows of a document with `lines` lines.
    #[must_use]
    pub fn rows(&self, lines: usize) -> usize {
        self.hidden
            .last()
            .map_or(lines, |(f, l, before)| lines - before - (l - f + 1))
    }

    /// The next visible line after `line`, if any before `lines`.
    #[must_use]
    pub fn next_visible(&self, line: usize, lines: usize) -> Option<usize> {
        let next = self.line_of(self.row_of(line) + 1);
        (next < lines).then_some(next)
    }

    /// The visible line before `line`, if any.
    #[must_use]
    pub fn previous_visible(&self, line: usize) -> Option<usize> {
        let row = self.row_of(line).checked_sub(1)?;
        Some(self.line_of(row))
    }

    /// Updates the regions for an edit at line `line` that took out
    /// `removed` line breaks and put in `inserted`: regions after it move,
    /// and regions it touches unfold.
    pub fn edit(&mut self, line: usize, removed: usize, inserted: usize) {
        if self.regions.is_empty() {
            return;
        }
        let end = line + removed;
        let same_line = removed == 0 && inserted == 0;
        self.regions.retain(|&(h, l)| {
            let touches = end >= h && line <= l;
            !touches || (same_line && line == h)
        });
        for (h, l) in &mut self.regions {
            if *h > line {
                *h = *h + inserted - removed;
                *l = *l + inserted - removed;
            }
        }
        self.rebuild();
    }
}

/// Whether `line` heads a foldable region, without finding its end: the
/// view asks this for every line on screen.
#[must_use]
pub fn foldable(rope: &Rope, line: usize) -> bool {
    let lines = rope.len_lines();
    let Some(header) = rope.get_line(line) else {
        return false;
    };
    if is_blank(header) {
        return false;
    }
    (line + 1..lines.min(line + 1 + LOOKAHEAD))
        .find(|&i| !is_blank(rope.line(i)))
        .is_some_and(|next| indent_len(rope.line(next)) > indent_len(header))
}

/// The foldable region `line` heads in `rope`: its last line, when the
/// lines after it are more deeply indented.
#[must_use]
pub fn region_at(rope: &Rope, line: usize) -> Option<usize> {
    let lines = rope.len_lines();
    let header = rope.get_line(line)?;
    if is_blank(header) {
        return None;
    }
    let indent = indent_len(header);
    let next = (line + 1..lines.min(line + 1 + LOOKAHEAD)).find(|&i| !is_blank(rope.line(i)))?;
    if indent_len(rope.line(next)) <= indent {
        return None;
    }
    let mut last = next;
    for i in next + 1..lines {
        let l = rope.line(i);
        if is_blank(l) {
            continue;
        }
        if indent_len(l) <= indent {
            break;
        }
        last = i;
    }
    Some(last)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_rows_and_lines() {
        let mut f = Folds::default();
        assert_eq!((f.row_of(5), f.line_of(5), f.rows(10)), (5, 5, 10), "none");
        f.fold(2, 4);
        f.fold(7, 8);
        // Lines: 0 1 2 [3 4] 5 6 7 [8] 9
        let rows: Vec<usize> = (0..10).map(|l| f.row_of(l)).collect();
        assert_eq!(rows, [0, 1, 2, 2, 2, 3, 4, 5, 5, 6], "rows");
        let lines: Vec<usize> = (0..7).map(|r| f.line_of(r)).collect();
        assert_eq!(lines, [0, 1, 2, 5, 6, 7, 9], "lines");
        assert_eq!(f.rows(10), 7, "rows in all");
        assert!(
            f.is_hidden(3) && !f.is_hidden(2) && !f.is_hidden(5),
            "hidden"
        );
        assert!(f.is_folded(2) && !f.is_folded(3), "headers");
        assert_eq!(f.next_visible(2, 10), Some(5), "past the fold");
        assert_eq!(f.next_visible(9, 10), None, "the last line");
        assert_eq!(f.previous_visible(5), Some(2), "back to the header");
        assert_eq!(f.previous_visible(0), None, "the first line");
    }

    #[test]
    fn nests_and_unfolds() {
        let mut f = Folds::default();
        f.fold(3, 4);
        f.fold(1, 6);
        f.fold(1, 6);
        f.fold(5, 5);
        assert_eq!(f.regions(), [(1, 6), (3, 4)], "nested, once, never empty");
        assert_eq!((f.rows(8), f.line_of(2)), (3, 7), "the outer one hides all");
        assert!(f.unfold(1), "unfolded");
        assert!(!f.unfold(1), "already");
        assert_eq!(f.line_of(4), 5, "the inner one still hides");
        f.fold(1, 6);
        assert!(f.reveal(4), "revealed");
        assert!(f.regions().is_empty(), "both unfolded");
        assert!(!f.reveal(4), "nothing hid it");
        f.fold(0, 1);
        f.clear();
        assert_eq!(f.rows(3), 3, "cleared");
    }

    #[test]
    fn follows_edits() {
        let mut f = Folds::default();
        f.edit(0, 0, 1);
        f.fold(2, 4);
        f.fold(7, 8);
        f.edit(0, 0, 2);
        assert_eq!(f.regions(), [(4, 6), (9, 10)], "moved down");
        f.edit(4, 0, 0);
        assert_eq!(
            f.regions(),
            [(4, 6), (9, 10)],
            "typing on a header keeps it"
        );
        f.edit(5, 0, 0);
        assert_eq!(f.regions(), [(9, 10)], "an edit inside unfolds");
        f.edit(1, 1, 0);
        assert_eq!(f.regions(), [(8, 9)], "moved up");
        f.edit(8, 0, 1);
        assert!(f.regions().is_empty(), "a new line on the header unfolds");
    }

    #[test]
    fn finds_regions_by_indentation() {
        let rope = Rope::from_str("def f():\n    a\n\n    b\nx\nif y:\n\n  z\n  w\n  \n");
        assert_eq!(region_at(&rope, 0), Some(3), "to the last indented line");
        assert_eq!(region_at(&rope, 1), None, "nothing deeper");
        assert_eq!(region_at(&rope, 2), None, "blank");
        assert_eq!(
            region_at(&rope, 5),
            Some(8),
            "past a blank line, to the end"
        );
        assert_eq!(region_at(&rope, 99), None, "past the end");
        let heads: Vec<bool> = (0..12).map(|l| foldable(&rope, l)).collect();
        let regions: Vec<bool> = (0..12).map(|l| region_at(&rope, l).is_some()).collect();
        assert_eq!(heads, regions, "foldable where there is a region");
        let far = format!("a\n{}  b\n", "\n".repeat(LOOKAHEAD + 1));
        assert_eq!(region_at(&Rope::from_str(&far), 0), None, "too far");
    }
}
