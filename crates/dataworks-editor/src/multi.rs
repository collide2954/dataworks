// SPDX-License-Identifier: Apache-2.0
//! Multiple carets (JetBrains: Add Selection for Next Occurrence, Alt+J;
//! Unselect Occurrence, Alt+Shift+J; Select All Occurrences,
//! Ctrl+Alt+Shift+J; Clone Caret Above and Below), and the fold commands.

use crate::editor::Editor;
use crate::fold::region_at;
use crate::selection::{Selection, Selections};
use crate::text;

impl Editor {
    pub(crate) fn add_caret(&mut self, below: bool) {
        let all = self.selections.all();
        let from = if below { all[all.len() - 1] } else { all[0] };
        let (line, column) = self.line_column(from.head);
        let goal = from
            .goal
            .unwrap_or_else(|| text::display_column(self.rope.line(line), column));
        let row = self.folds.row_of(line);
        let target = if below {
            (row + 1 < self.rows()).then_some(row + 1)
        } else {
            row.checked_sub(1)
        };
        let Some(target) = target else {
            return;
        };
        let line = self.folds.line_of(target);
        let head = self.rope.line_to_char(line) + text::column_at(self.rope.line(line), goal);
        let mut next = self.selections.clone();
        next.push(Selection {
            goal: Some(goal),
            ..Selection::caret(head)
        });
        self.set_selections(next);
    }

    /// The primary selection's text, after selecting the word at the caret
    /// if nothing is selected. `None` when there is no word there.
    fn needle(&mut self) -> Option<String> {
        let primary = self.selections.primary();
        if primary.is_empty() {
            let word = self.word_at(primary.head);
            let is_word = self
                .rope
                .get_char(word.start)
                .is_some_and(|c| text::Class::of(c) == text::Class::Word);
            if !is_word {
                return None;
            }
            let mut all = self.selections.clone();
            all.map(|s| {
                if s == primary {
                    Selection::new(word.start, word.end)
                } else {
                    s
                }
            });
            self.set_selections(all);
            return None;
        }
        Some(self.rope.slice(primary.range()).to_string())
    }

    /// Where `needle` occurs in the text, in characters.
    fn occurrences(&self, needle: &str) -> Vec<usize> {
        let haystack = self.rope.to_string();
        haystack
            .match_indices(needle)
            .map(|(byte, _)| self.rope.byte_to_char(byte))
            .collect()
    }

    pub(crate) fn select_next_occurrence(&mut self) {
        let Some(needle) = self.needle() else {
            return;
        };
        let len = needle.chars().count();
        let from = self.selections.primary().range().end;
        let taken = |at: usize| {
            self.selections
                .all()
                .iter()
                .any(|s| s.range() == (at..at + len))
        };
        let found = self.occurrences(&needle);
        let next = found
            .iter()
            .filter(|&&at| at >= from)
            .chain(found.iter().filter(|&&at| at < from))
            .find(|&&at| !taken(at))
            .copied();
        if let Some(at) = next {
            let mut all = self.selections.clone();
            all.push(Selection::new(at, at + len));
            self.set_selections(all);
        }
    }

    pub(crate) fn select_all_occurrences(&mut self) {
        let needle = match self.needle() {
            Some(needle) => needle,
            None if !self.selections.primary().is_empty() => self
                .rope
                .slice(self.selections.primary().range())
                .to_string(),
            None => return,
        };
        let len = needle.chars().count();
        let primary = self.selections.primary().range().start;
        let found = self.occurrences(&needle);
        let index = found.iter().position(|&at| at == primary).unwrap_or(0);
        let list = found
            .into_iter()
            .map(|at| Selection::new(at, at + len))
            .collect();
        self.set_selections(Selections::new(list, index));
    }

    pub(crate) fn toggle_fold(&mut self, line: usize) {
        if self.folds.unfold(line) {
            return;
        }
        if let Some(last) = region_at(&self.rope, line) {
            self.fold(line, last);
        }
    }

    /// Folds `header..=last`, moving carets out of the hidden lines to the
    /// header's end.
    fn fold(&mut self, header: usize, last: usize) {
        self.folds.fold(header, last);
        let end = self.position(header, usize::MAX);
        let mut all = self.selections.clone();
        let folds = &self.folds;
        let rope = &self.rope;
        all.map(|s| {
            if folds.is_hidden(rope.char_to_line(s.head)) {
                Selection::caret(end)
            } else {
                s
            }
        });
        self.set_selections(all);
    }

    /// The innermost foldable region holding `line`, unfolded.
    fn region_around(&self, line: usize) -> Option<(usize, usize)> {
        (0..=line).rev().find_map(|h| {
            if self.folds.is_folded(h) {
                return None;
            }
            region_at(&self.rope, h)
                .filter(|&last| last >= line)
                .map(|last| (h, last))
        })
    }

    pub(crate) fn fold_at_caret(&mut self) {
        let (line, _) = self.line_column(self.selections.primary().head);
        if let Some((header, last)) = self.region_around(line) {
            self.fold(header, last);
        }
    }

    pub(crate) fn unfold_at_caret(&mut self) {
        let (line, _) = self.line_column(self.selections.primary().head);
        self.folds.unfold(line);
    }

    pub(crate) fn fold_all(&mut self) {
        let lines = self.rope.len_lines();
        let mut regions = Vec::new();
        for line in 0..lines {
            if let Some(last) = region_at(&self.rope, line) {
                regions.push((line, last));
            }
        }
        for (header, last) in regions {
            self.fold(header, last);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::editor::tests::{after, editor, show};
    use crate::editor::{Action, Motion};
    use crate::syntax::Language;

    #[test]
    fn clones_carets() {
        let above = || Action::AddCaret { below: false };
        let below = || Action::AddCaret { below: true };
        assert_eq!(after("abc\nx\nab|c", &[above()]), "abc\nx|\nab|c", "above");
        assert_eq!(
            after("abc\nx\nab|c", &[above(), above()]),
            "ab|c\nx|\nab|c",
            "the goal kept"
        );
        assert_eq!(after("a|b\nc", &[below()]), "a|b\nc|", "below");
        assert_eq!(after("a|b", &[above()]), "a|b", "nothing above");
        assert_eq!(after("a|b", &[below()]), "a|b", "nothing below");
    }

    #[test]
    fn selects_occurrences() {
        let next = || Action::SelectNextOccurrence;
        assert_eq!(
            after("name| x name name", &[next()]),
            "[name] x name name",
            "the word first"
        );
        assert_eq!(
            after("name| x name name", &[next(), next()]),
            "[name] x [name] name",
            "then the next"
        );
        assert_eq!(
            after("foo x [foo] foo", &[next(), next()]),
            "[foo] x [foo] [foo]",
            "wrapping around"
        );
        assert_eq!(
            after("[foo] foo", &[next(), next(), next()]),
            "[foo] [foo]",
            "no more"
        );
        assert_eq!(after("a |. b", &[next()]), "a |. b", "no word");
        assert_eq!(
            after("[foo] foo", &[next(), Action::UnselectOccurrence]),
            "[foo] foo",
            "unselected"
        );
        let all = || Action::SelectAllOccurrences;
        assert_eq!(after("é b é|", &[all()]), "[é] b [é]", "every one");
        assert_eq!(after("a [x] x", &[all()]), "a [x] [x]", "of the selection");
        assert_eq!(after("a |. b", &[all()]), "a |. b", "no word");
        let mut e = editor("x x x|", Language::Plain);
        e.apply(all());
        assert_eq!(
            e.selections().primary_index(),
            2,
            "the caret's stays primary"
        );
        e.apply(Action::Insert("y".into()));
        assert_eq!(show(&e), "y| y| y|", "typed at each");
    }

    #[test]
    fn folds() {
        let text = "def f():\n    if x:\n        a\n    b|\nc\n";
        let mut e = editor(text, Language::Python);
        e.apply(Action::Fold);
        assert_eq!(e.folds().regions(), [(0, 3)], "the region around the caret");
        assert_eq!(
            show(&e),
            "def f():|\n    if x:\n        a\n    b\nc\n",
            "the caret out of it"
        );
        e.apply(Action::Unfold);
        assert!(e.folds().regions().is_empty(), "unfolded");
        e.apply(Action::FoldAll);
        assert_eq!(e.folds().regions(), [(0, 3), (1, 2)], "every region");
        assert_eq!(e.rows(), 3, "two rows and the last line");
        e.apply(Action::UnfoldAll);
        assert_eq!(e.rows(), 6, "all back");
        e.apply(Action::ToggleFold(1));
        assert_eq!(e.folds().regions(), [(1, 2)], "toggled");
        e.apply(Action::Move(Motion::DocumentStart, false));
        e.apply(Action::Move(Motion::Down, false));
        e.apply(Action::Move(Motion::Down, false));
        assert_eq!(
            e.line_column(e.selections().primary().head).0,
            3,
            "past the fold"
        );
        e.apply(Action::Fold);
        assert_eq!(
            e.folds().regions(),
            [(0, 3), (1, 2)],
            "the outer one, the inner one folded"
        );
        e.apply(Action::ToggleFold(0));
        e.apply(Action::ToggleFold(1));
        e.apply(Action::ToggleFold(4));
        assert!(
            e.folds().regions().is_empty(),
            "nothing to fold at the last line"
        );
        e.select(20..20);
        e.apply(Action::ToggleFold(1));
        e.select(28..28);
        assert!(
            e.folds().regions().is_empty(),
            "selecting inside reveals it"
        );
    }
}
