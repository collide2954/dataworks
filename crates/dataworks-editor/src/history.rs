// SPDX-License-Identifier: Apache-2.0
//! Undo and Redo. Each user action is one transaction: the text changes
//! it made and the selections before and after. A run of typed word
//! characters, or of deletes, joins one transaction until anything else
//! happens, the caret moves or the document is saved.

use crate::selection::Selections;

/// One replacement: `removed` taken out at character `at`, `inserted`
/// put in. Changes in a list apply one after another, each to the text
/// the one before left.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Change {
    /// Where, in characters.
    pub(crate) at: usize,
    /// The text taken out.
    pub(crate) removed: String,
    /// The text put in.
    pub(crate) inserted: String,
}

impl Change {
    /// The change that undoes this one.
    #[must_use]
    pub(crate) fn inverse(&self) -> Self {
        Self {
            at: self.at,
            removed: self.inserted.clone(),
            inserted: self.removed.clone(),
        }
    }

    fn bytes(&self) -> usize {
        self.removed.len() + self.inserted.len()
    }
}

/// Edits that group into one undo step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Run {
    /// Typing word characters.
    Word,
    /// Backspace or Delete.
    Delete,
}

/// One undo step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Transaction {
    /// Identifies the text this step leaves, for saved-state tracking.
    pub id: u64,
    pub changes: Vec<Change>,
    pub before: Selections,
    pub after: Selections,
}

impl Transaction {
    fn bytes(&self) -> usize {
        self.changes.iter().map(Change::bytes).sum()
    }
}

/// Steps kept; the oldest go first.
const LIMIT: usize = 1000;

/// Changed text kept across the steps, in bytes: big edits keep fewer.
const BYTE_LIMIT: usize = 64 << 20;

/// The undo and redo stacks.
#[derive(Debug, Clone, Default)]
pub(crate) struct History {
    undo: Vec<Transaction>,
    redo: Vec<Transaction>,
    /// The run the last step belongs to, which the next edit of the same
    /// kind joins.
    run: Option<Run>,
    next_id: u64,
    /// The text id at the last save.
    saved: u64,
}

impl History {
    /// Records an action's changes, joining the last step when both are
    /// part of one run.
    pub(crate) fn record(
        &mut self,
        changes: Vec<Change>,
        before: Selections,
        after: Selections,
        run: Option<Run>,
    ) {
        if changes.is_empty() {
            return;
        }
        self.redo.clear();
        match self.undo.last_mut() {
            Some(last) if run.is_some() && run == self.run => {
                last.changes.extend(changes);
                last.after = after;
            }
            _ => {
                self.next_id += 1;
                self.undo.push(Transaction {
                    id: self.next_id,
                    changes,
                    before,
                    after,
                });
                trim(&mut self.undo, LIMIT, BYTE_LIMIT);
            }
        }
        self.run = run;
    }

    /// Ends the current run: the next edit starts a new step.
    pub(crate) fn close(&mut self) {
        self.run = None;
    }

    /// The step to undo, moved to the redo stack.
    pub(crate) fn undo(&mut self) -> Option<&Transaction> {
        self.run = None;
        let step = self.undo.pop()?;
        self.redo.push(step);
        self.redo.last()
    }

    /// The step to redo, moved back to the undo stack.
    pub(crate) fn redo(&mut self) -> Option<&Transaction> {
        self.run = None;
        let step = self.redo.pop()?;
        self.undo.push(step);
        self.undo.last()
    }

    /// Identifies the current text among the steps.
    fn current(&self) -> u64 {
        self.undo.last().map_or(0, |t| t.id)
    }

    /// Remembers the current text as saved.
    pub(crate) fn mark_saved(&mut self) {
        self.saved = self.current();
        self.close();
    }

    /// Whether the text differs from the last save, as far as the steps
    /// tell.
    pub(crate) fn is_modified(&self) -> bool {
        self.current() != self.saved
    }

    #[cfg(test)]
    pub(crate) fn steps(&self) -> (usize, usize) {
        (self.undo.len(), self.redo.len())
    }
}

/// Drops the oldest steps until at most `steps` remain holding at most
/// `bytes`, always keeping the newest.
fn trim(undo: &mut Vec<Transaction>, steps: usize, bytes: usize) {
    let mut held: usize = undo.iter().map(Transaction::bytes).sum();
    let mut drop = 0;
    while undo.len() - drop > steps.max(1) || (held > bytes && undo.len() - drop > 1) {
        held -= undo[drop].bytes();
        drop += 1;
    }
    undo.drain(..drop);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::selection::Selection;

    fn change(at: usize, removed: &str, inserted: &str) -> Change {
        Change {
            at,
            removed: removed.into(),
            inserted: inserted.into(),
        }
    }

    #[test]
    fn inverts_changes() {
        assert_eq!(
            change(2, "abc", "xy").inverse(),
            change(2, "xy", "abc"),
            "inverse"
        );
    }

    #[test]
    fn joins_runs() {
        let mut h = History::default();
        let s = Selections::default;
        assert!(!h.is_modified(), "fresh");
        h.record(vec![], s(), s(), None);
        assert_eq!(h.steps(), (0, 0), "nothing changed");
        h.record(vec![change(0, "", "a")], s(), s(), Some(Run::Word));
        h.record(vec![change(1, "", "b")], s(), s(), Some(Run::Word));
        assert_eq!(h.steps(), (1, 0), "one run");
        h.record(vec![change(1, "b", "")], s(), s(), Some(Run::Delete));
        assert_eq!(h.steps(), (2, 0), "a delete starts another");
        h.close();
        h.record(vec![change(0, "a", "")], s(), s(), Some(Run::Delete));
        assert_eq!(h.steps(), (3, 0), "closed");
        h.record(vec![change(0, "", "x")], s(), s(), None);
        h.record(vec![change(0, "", "y")], s(), s(), None);
        assert_eq!(h.steps(), (5, 0), "other edits are steps of their own");
        assert!(h.is_modified(), "modified");
        h.mark_saved();
        assert!(!h.is_modified(), "saved");
        let undone = h.undo().unwrap().changes.clone();
        assert_eq!(undone, [change(0, "", "y")], "the last step");
        assert!(h.is_modified(), "undone past the save");
        assert!(h.redo().is_some(), "redone");
        assert!(!h.is_modified(), "back at the save");
        assert!(h.redo().is_none(), "nothing more to redo");
        while h.undo().is_some() {}
        assert_eq!(h.steps(), (0, 5), "all undone");
        h.record(vec![change(0, "", "z")], s(), s(), None);
        assert_eq!(h.steps(), (1, 0), "a new edit drops the redo steps");
    }

    #[test]
    fn keeps_a_bounded_history() {
        let mut h = History::default();
        for i in 0..LIMIT + 10 {
            let s = Selections::single(Selection::caret(i));
            h.record(vec![change(i, "", "x")], s.clone(), s, None);
        }
        assert_eq!(h.steps().0, LIMIT, "oldest dropped");

        let step = |text: &str| Transaction {
            id: 0,
            changes: vec![change(0, "", text)],
            before: Selections::default(),
            after: Selections::default(),
        };
        let mut undo = vec![step("aaaa"), step("bb"), step("cc"), step("dddddd")];
        trim(&mut undo, 10, 9);
        assert_eq!(undo, [step("cc"), step("dddddd")], "bytes bound it");
        trim(&mut undo, 10, 1);
        assert_eq!(undo, [step("dddddd")], "the newest always stays");
        trim(&mut undo, 0, 100);
        assert_eq!(undo.len(), 1, "even with no steps allowed");
    }
}
