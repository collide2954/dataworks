// SPDX-License-Identifier: Apache-2.0
//! Selections: one or more ranges, each with a fixed anchor and a moving
//! head (the caret). They are kept sorted and never overlap: ranges that
//! come to overlap merge.

use std::ops::Range;

/// One selection: the text between `anchor` and `head`, in characters. A
/// caret is a selection whose anchor is its head.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Selection {
    /// The end that stays put when the selection is extended.
    pub anchor: usize,
    /// The end with the caret.
    pub head: usize,
    /// The display column vertical motions aim for, kept across short
    /// lines.
    pub goal: Option<usize>,
}

impl Selection {
    /// A caret at `at`.
    #[must_use]
    pub const fn caret(at: usize) -> Self {
        Self {
            anchor: at,
            head: at,
            goal: None,
        }
    }

    /// The selection from `anchor` to `head`.
    #[must_use]
    pub const fn new(anchor: usize, head: usize) -> Self {
        Self {
            anchor,
            head,
            goal: None,
        }
    }

    /// The selected range, start first.
    #[must_use]
    pub fn range(&self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }

    /// Whether nothing is selected.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.anchor == self.head
    }

    /// This selection with its head moved to `head`, extending it or not.
    #[must_use]
    pub const fn to(self, head: usize, extend: bool) -> Self {
        Self {
            anchor: if extend { self.anchor } else { head },
            head,
            goal: None,
        }
    }
}

/// All selections, sorted by position, with one primary: the one the view
/// follows and single-cursor commands use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selections {
    list: Vec<Selection>,
    primary: usize,
}

impl Default for Selections {
    fn default() -> Self {
        Self::single(Selection::caret(0))
    }
}

impl Selections {
    /// Just `selection`.
    #[must_use]
    pub fn single(selection: Selection) -> Self {
        Self {
            list: vec![selection],
            primary: 0,
        }
    }

    /// `list` sorted and merged, with the one at `primary` primary.
    ///
    /// # Panics
    ///
    /// If `list` is empty.
    #[must_use]
    pub fn new(list: Vec<Selection>, primary: usize) -> Self {
        assert!(!list.is_empty(), "at least one selection");
        let primary = primary.min(list.len() - 1);
        let mut s = Self { list, primary };
        s.normalize();
        s
    }

    /// The selections, sorted.
    #[must_use]
    pub fn all(&self) -> &[Selection] {
        &self.list
    }

    /// The primary selection.
    #[must_use]
    pub fn primary(&self) -> Selection {
        self.list[self.primary]
    }

    /// The index of the primary selection in [`Self::all`].
    #[must_use]
    pub const fn primary_index(&self) -> usize {
        self.primary
    }

    /// How many there are.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.list.len()
    }

    /// Never true: there is always at least one.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// Adds `selection` and makes it primary.
    pub fn push(&mut self, selection: Selection) {
        self.list.push(selection);
        self.primary = self.list.len() - 1;
        self.normalize();
    }

    /// Removes the primary selection unless it is the only one; the one
    /// before it becomes primary.
    pub fn remove_primary(&mut self) {
        if self.list.len() > 1 {
            self.list.remove(self.primary);
            self.primary = self.primary.saturating_sub(1);
        }
    }

    /// Just the primary selection.
    pub fn collapse(&mut self) {
        let keep = self.primary();
        *self = Self::single(keep);
    }

    /// Changes every selection with `f`, then merges.
    pub fn map(&mut self, mut f: impl FnMut(Selection) -> Selection) {
        for s in &mut self.list {
            *s = f(*s);
        }
        self.normalize();
    }

    /// Sorts and merges overlapping selections (and carets at one place),
    /// keeping track of the primary one.
    fn normalize(&mut self) {
        let primary = self.list[self.primary];
        let mut order: Vec<(Selection, bool)> = self
            .list
            .iter()
            .enumerate()
            .map(|(i, s)| (*s, i == self.primary))
            .collect();
        order.sort_by_key(|(s, _)| (s.range().start, s.range().end));
        let mut merged: Vec<(Selection, bool)> = Vec::with_capacity(order.len());
        for (s, is_primary) in order {
            match merged.last_mut() {
                Some((last, last_primary)) if overlaps(last, &s) => {
                    let start = last.range().start;
                    let end = last.range().end.max(s.range().end);
                    // Keep the direction of the selection the caret was in.
                    let forward = if is_primary {
                        s.head >= s.anchor
                    } else {
                        last.head >= last.anchor
                    };
                    *last = if forward {
                        Selection::new(start, end)
                    } else {
                        Selection::new(end, start)
                    };
                    *last_primary |= is_primary;
                }
                _ => merged.push((s, is_primary)),
            }
        }
        self.primary = merged.iter().position(|(_, p)| *p).unwrap_or(0);
        self.list = merged.into_iter().map(|(s, _)| s).collect();
        if self.list[self.primary].range() == primary.range() {
            self.list[self.primary].goal = primary.goal;
        }
    }
}

/// Whether `b`, which starts at or after `a`, overlaps it: shares text, or
/// both are carets at one place, or a caret sits inside a selection.
fn overlaps(a: &Selection, b: &Selection) -> bool {
    let (a, b) = (a.range(), b.range());
    b.start < a.end || b.start == a.start || (b.start == a.end && b.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selections_have_ranges() {
        let s = Selection::new(5, 2);
        assert_eq!(s.range(), 2..5, "start first");
        assert!(!s.is_empty(), "selected");
        assert!(Selection::caret(3).is_empty(), "a caret");
        assert_eq!(s.to(7, true), Selection::new(5, 7), "extended");
        assert_eq!(s.to(7, false), Selection::caret(7), "moved");
    }

    #[test]
    fn merges_overlaps() {
        let s = Selections::new(
            vec![
                Selection::caret(9),
                Selection::new(1, 4),
                Selection::new(6, 3),
                Selection::caret(9),
                Selection::caret(12),
            ],
            2,
        );
        assert_eq!(
            s.all(),
            [
                Selection::new(6, 1),
                Selection::caret(9),
                Selection::caret(12)
            ],
            "sorted, merged, the primary's direction kept"
        );
        assert_eq!(s.primary(), Selection::new(6, 1), "primary followed");
        assert_eq!(s.len(), 3, "count");
        assert!(!s.is_empty(), "never empty");
        let touching = Selections::new(vec![Selection::new(0, 2), Selection::new(2, 4)], 0);
        assert_eq!(touching.len(), 2, "touching selections stay apart");
        let caret_at_end = Selections::new(vec![Selection::new(0, 2), Selection::caret(2)], 1);
        assert_eq!(
            caret_at_end.all(),
            [Selection::new(0, 2)],
            "a caret at the end joins"
        );
    }

    #[test]
    fn adds_removes_and_collapses() {
        let mut s = Selections::default();
        assert_eq!(s.primary(), Selection::caret(0), "starts at the start");
        s.push(Selection::caret(5));
        s.push(Selection::caret(3));
        assert_eq!(s.primary(), Selection::caret(3), "the newest is primary");
        assert_eq!(s.primary_index(), 1, "sorted in the middle");
        s.remove_primary();
        assert_eq!(s.primary(), Selection::caret(0), "the one before");
        s.map(|sel| Selection::caret(sel.head + 1));
        assert_eq!(
            s.all(),
            [Selection::caret(1), Selection::caret(6)],
            "mapped"
        );
        s.collapse();
        assert_eq!(s.all(), [Selection::caret(1)], "one left");
        s.remove_primary();
        assert_eq!(s.len(), 1, "the last one stays");
    }

    #[test]
    fn keeps_the_goal_column() {
        let mut s = Selections::default();
        s.map(|sel| Selection {
            goal: Some(7),
            ..sel
        });
        assert_eq!(s.primary().goal, Some(7), "kept");
    }

    #[test]
    #[should_panic(expected = "at least one selection")]
    fn needs_a_selection() {
        let _never = Selections::new(Vec::new(), 0);
    }
}
