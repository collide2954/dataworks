// SPDX-License-Identifier: Apache-2.0
//! The editor: text in a rope, selections, undo, folds and syntax, changed
//! only through [`Action`]s so that every edit is undoable and keeps the
//! folds and the line states in step.

use std::borrow::Cow;
use std::ops::Range;

use ropey::Rope;

use crate::fold::Folds;
use crate::history::{Change, History, Run};
use crate::selection::{Selection, Selections};
use crate::syntax::{Language, Span, Syntax};
use crate::text::{self, Class};
use crate::view::View;

/// A way to move the caret.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Motion {
    /// One character (grapheme) left.
    Left,
    /// One character right.
    Right,
    /// To the start of the word before.
    WordLeft,
    /// To the end of the word after.
    WordRight,
    /// One row up.
    Up,
    /// One row down.
    Down,
    /// To the first non-blank character, or the line start from there.
    Home,
    /// To the line end.
    End,
    /// A page up.
    PageUp,
    /// A page down.
    PageDown,
    /// To the start of the text.
    DocumentStart,
    /// To the end of the text.
    DocumentEnd,
}

/// What a click selects.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Click {
    /// A caret.
    Caret,
    /// The word under the pointer (a double click).
    Word,
    /// The line under the pointer (a triple click).
    Line,
}

/// Something done to the editor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Moves every caret, extending the selections or not.
    Move(Motion, bool),
    /// A click at display `row` and display `column`. `extend` (Shift)
    /// extends the primary selection to it; `add` (Alt+Shift) adds a caret
    /// there, or removes the one already there.
    Click {
        /// Display row.
        row: usize,
        /// Display column.
        column: usize,
        /// What it selects.
        kind: Click,
        /// Extend the primary selection.
        extend: bool,
        /// Add a caret.
        add: bool,
    },
    /// Drags the primary selection's head to display `row` and `column`.
    Drag {
        /// Display row.
        row: usize,
        /// Display column.
        column: usize,
    },
    /// Selects everything.
    SelectAll,
    /// Types or pastes text at every selection.
    Insert(String),
    /// Pastes text: one line per selection when the line count matches.
    Paste(String),
    /// A new line, indented like the current one (more after a `:` in
    /// Python).
    Enter,
    /// Deletes the selection or the character before the caret (back to
    /// the previous tab stop in leading spaces).
    Backspace,
    /// Deletes the selection or the character after the caret.
    Delete,
    /// Deletes to the start of the word before.
    DeleteWordLeft,
    /// Deletes to the end of the word after.
    DeleteWordRight,
    /// Tab: indents selected lines, or inserts spaces to the next stop.
    Indent,
    /// Shift+Tab: unindents the lines of every selection.
    Unindent,
    /// Adds a caret on the row above the topmost one (or below the
    /// bottommost one).
    AddCaret {
        /// Below instead of above.
        below: bool,
    },
    /// Selects the word at the caret, then each next occurrence of the
    /// selection.
    SelectNextOccurrence,
    /// Removes the occurrence selected last.
    UnselectOccurrence,
    /// Selects every occurrence of the selection (or the word at the
    /// caret).
    SelectAllOccurrences,
    /// Escape: back to one caret, or no selection.
    Collapse,
    /// Scrolls by display rows.
    Scroll(isize),
    /// Scrolls horizontally by columns.
    ScrollColumns(isize),
    /// Folds or unfolds the region `line` heads.
    ToggleFold(usize),
    /// Folds the innermost region around the caret.
    Fold,
    /// Unfolds the region at the caret.
    Unfold,
    /// Folds every region.
    FoldAll,
    /// Unfolds everything.
    UnfoldAll,
    /// Undoes the last step.
    Undo,
    /// Redoes the step undone last.
    Redo,
    /// Comments or uncomments the lines of every selection.
    ToggleComment,
    /// Duplicates the line of each caret, or each selection.
    Duplicate,
    /// Deletes the lines of every selection.
    DeleteLines,
    /// Moves the lines of every selection one line up (or down).
    MoveLines {
        /// Down instead of up.
        down: bool,
    },
    /// Grows every selection to the next unit around it: word, string,
    /// brackets, line, block, everything.
    ExtendSelection,
    /// Takes back the last [`Action::ExtendSelection`].
    ShrinkSelection,
    /// Parses for another slice of time while [`Editor::is_parsing`]; the
    /// widget sends it each frame until the parse is done.
    Parse,
}

/// The code editor's state.
#[derive(Debug)]
pub struct Editor {
    pub(crate) rope: Rope,
    pub(crate) selections: Selections,
    history: History,
    pub(crate) folds: Folds,
    syntax: Option<Syntax>,
    language: Language,
    pub(crate) line_ending: &'static str,
    revision: u64,
    /// The selections before each Extend Selection, for Shrink Selection.
    pub(crate) grown: Vec<Selections>,
    /// The selections the last Extend Selection made.
    pub(crate) grown_to: Option<Selections>,
    /// The view's scroll position and size.
    pub view: View,
}

impl Clone for Editor {
    /// A copy of the editor; its line states are lexed again.
    fn clone(&self) -> Self {
        Self {
            rope: self.rope.clone(),
            selections: self.selections.clone(),
            history: self.history.clone(),
            folds: self.folds.clone(),
            syntax: Syntax::new(self.language, &self.rope),
            language: self.language,
            line_ending: self.line_ending,
            revision: self.revision,
            grown: self.grown.clone(),
            grown_to: self.grown_to.clone(),
            view: self.view.clone(),
        }
    }
}

impl Default for Editor {
    fn default() -> Self {
        Self::new("", Language::Plain)
    }
}

/// Maps positions in the text before a set of edits to the text after.
pub(crate) struct Mapper {
    /// The edits in the old text, sorted: (start, end, inserted chars), and
    /// the change in length the edits before each made.
    edits: Vec<(usize, usize, usize, isize)>,
}

impl Mapper {
    /// Where `pos` ends up. A position inside an edit moves to the start of
    /// its new text, or the end when `after`; so does one at an insert.
    pub(crate) fn map(&self, pos: usize, after: bool) -> usize {
        let i = self
            .edits
            .partition_point(|&(s, e, _, _)| e < pos || (e == pos && s < pos));
        let shift = |p: usize, delta: isize| p.saturating_add_signed(delta);
        match self.edits.get(i) {
            Some(&(s, _, inserted, delta)) if s <= pos => {
                shift(s, delta) + if after { inserted } else { 0 }
            }
            Some(&(_, _, _, delta)) => shift(pos, delta),
            None => self.edits.last().map_or(pos, |&(s, e, inserted, delta)| {
                shift(pos, delta + inserted.cast_signed() - (e - s).cast_signed())
            }),
        }
    }
}

impl Editor {
    /// An editor holding `text` in `language`, with the caret at the start.
    #[must_use]
    pub fn new(text: &str, language: Language) -> Self {
        let rope = Rope::from_str(text);
        let syntax = Syntax::new(language, &rope);
        Self {
            line_ending: text::detect_line_ending(text),
            rope,
            selections: Selections::default(),
            history: History::default(),
            folds: Folds::default(),
            syntax,
            language,
            revision: 0,
            grown: Vec::new(),
            grown_to: None,
            view: View::default(),
        }
    }

    /// The whole text.
    #[must_use]
    pub fn text(&self) -> String {
        self.rope.to_string()
    }

    /// The text's rope, for reading.
    #[must_use]
    pub const fn rope(&self) -> &Rope {
        &self.rope
    }

    /// The language.
    #[must_use]
    pub const fn language(&self) -> Language {
        self.language
    }

    /// The number of lines; text ending with a line break has an empty last
    /// line.
    #[must_use]
    pub fn line_count(&self) -> usize {
        self.rope.len_lines()
    }

    /// Line `line` without its break; empty past the end.
    #[must_use]
    pub fn line(&self, line: usize) -> Cow<'_, str> {
        self.rope
            .get_line(line)
            .map_or(Cow::Borrowed(""), |l| text::content(l).into())
    }

    /// Changes with every edit, undo and redo.
    #[must_use]
    pub const fn revision(&self) -> u64 {
        self.revision
    }

    /// The selections.
    #[must_use]
    pub const fn selections(&self) -> &Selections {
        &self.selections
    }

    /// The folds.
    #[must_use]
    pub const fn folds(&self) -> &Folds {
        &self.folds
    }

    /// The line and character column of character `pos`.
    #[must_use]
    pub fn line_column(&self, pos: usize) -> (usize, usize) {
        let pos = pos.min(self.rope.len_chars());
        let line = self.rope.char_to_line(pos);
        (line, pos - self.rope.line_to_char(line))
    }

    /// The character at `line` and `column`, clamped into the text.
    #[must_use]
    pub fn position(&self, line: usize, column: usize) -> usize {
        let line = line.min(self.rope.len_lines() - 1);
        self.rope.line_to_char(line) + column.min(text::line_len(&self.rope, line))
    }

    /// The selected text of every selection, joined by line breaks.
    #[must_use]
    pub fn selected_text(&self) -> String {
        let parts: Vec<String> = self
            .selections
            .all()
            .iter()
            .filter(|s| !s.is_empty())
            .map(|s| self.rope.slice(s.range()).to_string())
            .collect();
        parts.join(self.line_ending)
    }

    /// Whether the text differs from the last [`Self::mark_saved`].
    #[must_use]
    pub fn is_modified(&self) -> bool {
        self.history.is_modified()
    }

    /// Remembers the current text as saved; the next edit starts a new
    /// undo step.
    pub fn mark_saved(&mut self) {
        self.history.mark_saved();
    }

    /// The highlighted spans of `lines`, one list per line.
    #[must_use]
    pub fn highlight(&self, lines: Range<usize>) -> Vec<Vec<Span>> {
        match &self.syntax {
            Some(syntax) => syntax.highlight(&self.rope, lines),
            None => vec![Vec::new(); lines.len()],
        }
    }

    /// The byte offset of the primary caret.
    #[must_use]
    pub fn caret_byte(&self) -> usize {
        self.rope.char_to_byte(self.selections.primary().head)
    }

    /// Replaces every one of `ranges` with `text` as one undo step, the
    /// caret after the first.
    pub fn replace_all(&mut self, ranges: Vec<Range<usize>>, text: &str) -> bool {
        let first = ranges.iter().map(|r| r.end).min();
        let edits = ranges.into_iter().map(|r| (r, text.to_owned())).collect();
        self.transact(edits, None, |m, before| {
            first.map_or_else(
                || before.clone(),
                |end| Selections::single(Selection::caret(m.map(end, true))),
            )
        })
    }

    /// Replaces the text with `text`, the same text laid out again (only
    /// whitespace and letter case differ), as one undo step. Only the part
    /// that differs is replaced, and the caret stays among the same
    /// characters. Returns whether the text changed.
    pub fn reformat(&mut self, text: &str) -> bool {
        let old: Vec<char> = self.rope.chars().collect();
        let new: Vec<char> = text.chars().collect();
        let prefix = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
        let suffix = old[prefix..]
            .iter()
            .rev()
            .zip(new[prefix..].iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        if prefix == old.len() && old.len() == new.len() {
            return false;
        }
        // The caret's place: after how many characters that are not spaces.
        let head = self.selections.primary().head.min(old.len());
        let ink = old[..head].iter().filter(|c| !c.is_whitespace()).count();
        let mut seen = 0;
        let caret = new
            .iter()
            .position(|c| {
                let here = seen == ink;
                seen += usize::from(!c.is_whitespace());
                here
            })
            .unwrap_or(new.len());
        let inserted: String = new[prefix..new.len() - suffix].iter().collect();
        self.transact(
            vec![(prefix..old.len() - suffix, inserted)],
            None,
            |_, _| Selections::single(Selection::caret(caret)),
        )
    }

    /// Selects `range` alone, revealing it.
    pub fn select(&mut self, range: Range<usize>) {
        let len = self.rope.len_chars();
        self.set_selections(Selections::single(Selection::new(
            range.start.min(len),
            range.end.min(len),
        )));
        self.history.close();
    }

    /// Replaces `range` with `text` as one undo step, leaving the caret
    /// after it.
    pub fn replace(&mut self, range: Range<usize>, text: &str) {
        let len = self.rope.len_chars();
        let range = range.start.min(len)..range.end.min(len);
        let end = range.end;
        self.transact(vec![(range, text.to_owned())], None, |m, _| {
            Selections::single(Selection::caret(m.map(end, true)))
        });
    }

    /// Does `action`. Returns whether the text changed.
    pub fn apply(&mut self, action: Action) -> bool {
        let revision = self.revision;
        match action {
            Action::Move(motion, extend) => self.motion(motion, extend),
            Action::Click {
                row,
                column,
                kind,
                extend,
                add,
            } => self.click(row, column, kind, extend, add),
            Action::Drag { row, column } => self.drag(row, column),
            Action::SelectAll => {
                self.set_selections(Selections::single(Selection::new(0, self.rope.len_chars())));
            }
            Action::Insert(text) => self.insert(&text),
            Action::Paste(text) => self.paste(&text),
            Action::Enter => self.enter_placed(),
            Action::Backspace => self.backspace(),
            Action::Delete => self.delete(),
            Action::DeleteWordLeft => self.delete_to(Motion::WordLeft),
            Action::DeleteWordRight => self.delete_to(Motion::WordRight),
            Action::Indent => self.indent(),
            Action::Unindent => self.unindent(),
            Action::AddCaret { below } => self.add_caret(below),
            Action::SelectNextOccurrence => self.select_next_occurrence(),
            Action::UnselectOccurrence => {
                self.selections.remove_primary();
                self.view.reveal();
            }
            Action::SelectAllOccurrences => self.select_all_occurrences(),
            Action::Collapse => self.collapse(),
            Action::Scroll(rows) => self.view.scroll(rows, self.rows()),
            Action::ScrollColumns(columns) => self.view.scroll_columns(columns),
            Action::ToggleFold(line) => self.toggle_fold(line),
            Action::Fold => self.fold_at_caret(),
            Action::Unfold => self.unfold_at_caret(),
            Action::FoldAll => self.fold_all(),
            Action::UnfoldAll => self.folds.clear(),
            Action::Undo => self.step(false),
            Action::Redo => self.step(true),
            Action::ToggleComment => self.toggle_comment(),
            Action::Duplicate => self.duplicate(),
            Action::DeleteLines => self.delete_lines(),
            Action::MoveLines { down } => self.move_lines(down),
            Action::ExtendSelection => self.extend_selection(),
            Action::ShrinkSelection => self.shrink_selection(),
            Action::Parse => {}
        }
        if let Some(syntax) = &mut self.syntax {
            syntax.parse(&self.rope);
        }
        self.revision != revision
    }

    /// Whether the line states are behind the text: lines the pass has
    /// not reached are highlighted from their states before the edit.
    #[must_use]
    pub fn is_parsing(&self) -> bool {
        self.syntax.as_ref().is_some_and(Syntax::is_parsing)
    }

    /// The characters of the word at display `row` and `column`, if the
    /// point is on one: not past the end of its line, nor on spaces or
    /// punctuation.
    #[must_use]
    pub fn word_under(&self, row: usize, column: usize) -> Option<Range<usize>> {
        if row >= self.rows() {
            return None;
        }
        let line = self.folds.line_of(row);
        let slice = text::content(self.rope.line(line));
        if column >= text::display_width(slice) {
            return None;
        }
        // `column_at` rounds to the nearer edge; the point is on the
        // character that starts at or before it.
        let mut at = text::column_at(slice, column);
        if text::display_column(slice, at) > column {
            at -= 1;
        }
        let pos = self.rope.line_to_char(line) + at;
        (self.rope.get_char(pos).map(Class::of) == Some(Class::Word)).then(|| self.word_at(pos))
    }

    /// Whether display `row` and `column` fall inside a selection: where a
    /// right click keeps the selection rather than moving the caret.
    #[must_use]
    pub fn in_selection(&self, row: usize, column: usize) -> bool {
        if row >= self.rows() {
            return false;
        }
        let line = self.folds.line_of(row);
        let slice = text::content(self.rope.line(line));
        let pos = self.rope.line_to_char(line) + text::column_at(slice, column);
        self.selections.all().iter().any(|s| {
            let r = s.range();
            !r.is_empty() && r.start <= pos && pos <= r.end
        })
    }

    /// The number of display rows.
    #[must_use]
    pub fn rows(&self) -> usize {
        self.folds.rows(self.rope.len_lines())
    }

    /// Replaces the selections, unfolding what hides their carets, and asks
    /// the view to show the primary one.
    pub(crate) fn set_selections(&mut self, mut selections: Selections) {
        let len = self.rope.len_chars();
        if selections.all().iter().any(|s| s.anchor.max(s.head) > len) {
            selections.map(|s| Selection {
                anchor: s.anchor.min(len),
                head: s.head.min(len),
                goal: s.goal,
            });
        }
        for s in selections.all() {
            let line = self.rope.char_to_line(s.head);
            self.folds.reveal(line);
        }
        self.selections = selections;
        self.view.reveal();
    }

    /// Moves every selection with `f`, ending any run of typing.
    pub(crate) fn move_each(&mut self, f: impl FnMut(&Self, Selection) -> Selection) {
        let mut f = f;
        let moved: Vec<Selection> = self.selections.all().iter().map(|s| f(self, *s)).collect();
        let primary = self.selections.primary_index();
        self.set_selections(Selections::new(moved, primary));
        self.history.close();
    }

    /// Applies `edits` (in the current text; overlapping ones are dropped)
    /// as one undo step, then places the selections with `place`, given a
    /// mapper from old positions to new ones and the selections before.
    /// Returns whether anything changed.
    pub(crate) fn transact(
        &mut self,
        mut edits: Vec<(Range<usize>, String)>,
        run: Option<Run>,
        place: impl FnOnce(&Mapper, &Selections) -> Selections,
    ) -> bool {
        edits.sort_by_key(|(r, _)| (r.start, r.end));
        let mut kept: Vec<(Range<usize>, String)> = Vec::with_capacity(edits.len());
        for (range, text) in edits {
            let clear = kept.last().is_none_or(|(last, _)| {
                range.start >= last.end && !(range.start == last.start && last.is_empty())
            });
            if clear && !(range.is_empty() && text.is_empty()) {
                kept.push((range, text));
            }
        }
        if kept.is_empty() {
            return false;
        }
        let mut mapper = Mapper {
            edits: Vec::with_capacity(kept.len()),
        };
        let mut delta: isize = 0;
        for (range, text) in &kept {
            let inserted = text.chars().count();
            mapper.edits.push((range.start, range.end, inserted, delta));
            delta += inserted.cast_signed() - range.len().cast_signed();
        }
        let changes: Vec<Change> = kept
            .into_iter()
            .rev()
            .map(|(range, inserted)| Change {
                at: range.start,
                removed: self.rope.slice(range).to_string(),
                inserted,
            })
            .collect();
        for change in &changes {
            self.apply_change(change);
        }
        let before = self.selections.clone();
        let after = place(&mapper, &before);
        self.set_selections(after.clone());
        self.history.record(changes, before, after, run);
        true
    }

    /// Makes one change to the text, keeping the line states and the folds
    /// in step.
    fn apply_change(&mut self, change: &Change) {
        if let Some(syntax) = &mut self.syntax {
            syntax.edit(&self.rope, change);
        }
        let line = self.rope.char_to_line(change.at);
        self.folds.edit(
            line,
            change.removed.matches('\n').count(),
            change.inserted.matches('\n').count(),
        );
        let removed = change.removed.chars().count();
        self.rope.remove(change.at..change.at + removed);
        self.rope.insert(change.at, &change.inserted);
        self.revision += 1;
    }

    /// Ends any run of typing: the next edit is a new undo step.
    pub(crate) fn history_close(&mut self) {
        self.history.close();
    }

    fn step(&mut self, redo: bool) {
        let step = if redo {
            self.history.redo()
        } else {
            self.history.undo()
        };
        let Some(step) = step.cloned() else {
            return;
        };
        if redo {
            for change in &step.changes {
                self.apply_change(change);
            }
            self.set_selections(step.after);
        } else {
            for change in step.changes.iter().rev() {
                self.apply_change(&change.inverse());
            }
            self.set_selections(step.before);
        }
    }

    /// The default placement after an edit: each selection mapped, a caret
    /// after any text inserted at it, a selection still around what it
    /// covered.
    pub(crate) fn mapped(m: &Mapper, before: &Selections) -> Selections {
        let list = before
            .all()
            .iter()
            .map(|s| {
                if s.is_empty() {
                    Selection::caret(m.map(s.head, true))
                } else {
                    let start = m.map(s.range().start, false);
                    let end = m.map(s.range().end, true);
                    if s.head >= s.anchor {
                        Selection::new(start, end)
                    } else {
                        Selection::new(end, start)
                    }
                }
            })
            .collect();
        Selections::new(list, before.primary_index())
    }

    /// Replaces every selection with `text`, carets after it.
    fn insert(&mut self, text: &str) {
        let mut one = text.chars();
        if let (Some(c), None) = (one.next(), one.next())
            && self.type_char(c)
        {
            return;
        }
        let mut chars = text.chars();
        let run = match (chars.next(), chars.next()) {
            (Some(c), None) if Class::of(c) != Class::Space && Class::of(c) != Class::Break => {
                Some(Run::Word)
            }
            _ => None,
        };
        let edits = self
            .selections
            .all()
            .iter()
            .map(|s| (s.range(), text.to_owned()))
            .collect();
        self.transact(edits, run, Self::after_inserts);
    }

    /// Carets after the text each selection was replaced with.
    fn after_inserts(m: &Mapper, before: &Selections) -> Selections {
        let list = before
            .all()
            .iter()
            .map(|s| Selection::caret(m.map(s.range().end, true)))
            .collect();
        Selections::new(list, before.primary_index())
    }

    /// Pastes `text`: with as many lines as selections, one line each.
    fn paste(&mut self, text: &str) {
        let lines: Vec<&str> = text.lines().collect();
        if self.selections.len() > 1 && lines.len() == self.selections.len() {
            let edits = self
                .selections
                .all()
                .iter()
                .zip(lines)
                .map(|(s, line)| (s.range(), line.to_owned()))
                .collect();
            self.transact(edits, None, Self::after_inserts);
        } else {
            let edits = self
                .selections
                .all()
                .iter()
                .map(|s| (s.range(), text.to_owned()))
                .collect();
            self.transact(edits, None, Self::after_inserts);
        }
    }

    /// Deletes each selection, or for a caret the range `f` gives.
    fn delete_each(&mut self, run: Option<Run>, f: impl Fn(&Self, usize) -> Range<usize>) {
        let edits = self
            .selections
            .all()
            .iter()
            .map(|s| {
                let range = if s.is_empty() {
                    f(self, s.head)
                } else {
                    s.range()
                };
                (range, String::new())
            })
            .collect();
        if !self.transact(edits, run, Self::after_inserts) {
            // Nothing to delete: still drop any selection.
            self.move_each(|_, s| Selection::caret(s.head));
        }
    }

    fn backspace(&mut self) {
        self.delete_each(Some(Run::Delete), |e, pos| {
            if let Some(pair) = e.empty_pair(pos) {
                return pair;
            }
            let (line, column) = e.line_column(pos);
            let before: String = e.rope.line(line).chars().take(column).collect();
            if column > 0 && before.chars().all(|c| c == ' ') {
                let to = (column - 1) / text::TAB_WIDTH * text::TAB_WIDTH;
                return pos - (column - to)..pos;
            }
            e.motion_target(pos, Motion::Left)..pos
        });
    }

    fn delete(&mut self) {
        self.delete_each(Some(Run::Delete), |e, pos| {
            pos..e.motion_target(pos, Motion::Right)
        });
    }

    fn delete_to(&mut self, motion: Motion) {
        self.delete_each(None, |e, pos| {
            let to = e.motion_target(pos, motion);
            pos.min(to)..pos.max(to)
        });
    }

    fn collapse(&mut self) {
        if self.selections.len() > 1 {
            self.selections.collapse();
            self.view.reveal();
        } else {
            self.move_each(|_, s| Selection::caret(s.head));
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::Tag;

    #[test]
    fn knows_what_is_selected() {
        let mut e = Editor::new("hello world\nnext\n", Language::Plain);
        e.select(6..11);
        assert!(e.in_selection(0, 8), "inside");
        assert!(e.in_selection(0, 6), "at the start");
        assert!(!e.in_selection(0, 2), "before");
        assert!(!e.in_selection(1, 1), "another line");
        assert!(!e.in_selection(9, 0), "past the end");
        e.select(3..3);
        assert!(!e.in_selection(0, 3), "a caret selects nothing");
    }

    /// An editor holding `text` with selections marked in it: `|` a caret,
    /// `[` and `]` a selection's anchor and head (`]` before `[` selects
    /// backwards). The last marked selection is primary.
    pub(crate) fn editor(marked: &str, language: Language) -> Editor {
        let (text, selections) = parse(marked);
        let mut e = Editor::new(&text, language);
        e.selections = selections;
        e
    }

    fn parse(marked: &str) -> (String, Selections) {
        let mut text = String::new();
        let mut list = Vec::new();
        let mut open: Option<(usize, char)> = None;
        for c in marked.chars() {
            let at = text.chars().count();
            match (c, open) {
                ('|', _) => list.push(Selection::caret(at)),
                ('[' | ']', None) => open = Some((at, c)),
                ('[' | ']', Some((start, first))) => {
                    list.push(if first == '[' {
                        Selection::new(start, at)
                    } else {
                        Selection::new(at, start)
                    });
                    open = None;
                }
                _ => text.push(c),
            }
        }
        if list.is_empty() {
            list.push(Selection::caret(0));
        }
        let primary = list.len() - 1;
        (text, Selections::new(list, primary))
    }

    /// The text with its selections marked, as [`editor`] reads them.
    pub(crate) fn show(e: &Editor) -> String {
        let mut marks: Vec<(usize, char)> = Vec::new();
        for s in e.selections.all() {
            if s.is_empty() {
                marks.push((s.head, '|'));
            } else if s.head > s.anchor {
                marks.extend([(s.anchor, '['), (s.head, ']')]);
            } else {
                marks.extend([(s.head, ']'), (s.anchor, '[')]);
            }
        }
        marks.sort_by_key(|(at, _)| *at);
        let mut out = String::new();
        let mut marks = marks.into_iter().peekable();
        for (i, c) in e.text().chars().chain(std::iter::once('\0')).enumerate() {
            while let Some((_, m)) = marks.next_if(|(at, _)| *at == i) {
                out.push(m);
            }
            if c != '\0' {
                out.push(c);
            }
        }
        out
    }

    /// Applies `actions` to `marked` Python text and shows the result.
    pub(crate) fn after(marked: &str, actions: &[Action]) -> String {
        let mut e = editor(marked, Language::Python);
        for a in actions {
            e.apply(a.clone());
        }
        show(&e)
    }

    #[test]
    fn marks_round_trip() {
        for marked in ["a|b", "[ab]c|", "]ab[", "x"] {
            let e = editor(marked, Language::Plain);
            let expected = if marked == "x" { "|x" } else { marked };
            assert_eq!(show(&e), expected, "{marked}");
        }
    }

    #[test]
    fn reads_text() {
        let e = editor("ab\r\ncd|\n", Language::Plain);
        assert_eq!(e.line_count(), 3, "an empty last line");
        assert_eq!(e.line(0), "ab", "without the break");
        assert_eq!(e.line(9), "", "past the end");
        assert_eq!(e.line_column(6), (1, 2), "line and column");
        assert_eq!(e.position(1, 99), 6, "clamped to the line");
        assert_eq!(e.position(99, 0), 7, "clamped to the last line");
        assert_eq!(e.line_ending, "\r\n", "kept");
        assert_eq!(e.rope().len_chars(), 7, "rope");
        assert_eq!(e.language(), Language::Plain, "language");
        assert!(!e.is_modified(), "fresh");
        assert_eq!(Editor::default().text(), "", "empty");
    }

    #[test]
    fn types_at_every_caret() {
        assert_eq!(
            after("a|b\nc|d\n", &[Action::Insert("x".into())]),
            "ax|b\ncx|d\n",
            "at both"
        );
        assert_eq!(
            after("[ab]c", &[Action::Insert("é".into())]),
            "é|c",
            "replacing the selection"
        );
        assert_eq!(
            after("a|", &[Action::Insert(String::new())]),
            "a|",
            "nothing typed"
        );
    }

    #[test]
    fn pastes_a_line_per_caret() {
        assert_eq!(
            after("|\n|\n", &[Action::Paste("one\ntwo".into())]),
            "one|\ntwo|\n",
            "split"
        );
        assert_eq!(
            after("|\n|\n", &[Action::Paste("x".into())]),
            "x|\nx|\n",
            "the same at each"
        );
    }

    #[test]
    fn enters_with_indentation() {
        assert_eq!(
            after("def f():|", &[Action::Enter]),
            "def f():\n    |",
            "deeper after a colon"
        );
        assert_eq!(
            after("    x = 1|\n", &[Action::Enter]),
            "    x = 1\n    |\n",
            "the same indent"
        );
        assert_eq!(
            after("  |x", &[Action::Enter]),
            "  \n  |x",
            "only the indent before the caret"
        );
        let mut e = editor("a|\r\n", Language::Sql);
        e.apply(Action::Enter);
        assert_eq!(show(&e), "a\r\n|\r\n", "the file's line break");
        let mut e = editor("x:|", Language::Sql);
        e.apply(Action::Enter);
        assert_eq!(show(&e), "x:\n|", "only Python");
    }

    #[test]
    fn deletes() {
        assert_eq!(after("ab|c", &[Action::Backspace]), "a|c", "before");
        assert_eq!(after("ab|c", &[Action::Delete]), "ab|", "after");
        assert_eq!(
            after("a\r\n|b", &[Action::Backspace]),
            "a|b",
            "a whole CRLF"
        );
        assert_eq!(after("a|\r\nb", &[Action::Delete]), "a|b", "forward too");
        assert_eq!(after("|ab", &[Action::Backspace]), "|ab", "nothing before");
        assert_eq!(after("ab|", &[Action::Delete]), "ab|", "nothing after");
        assert_eq!(after("[ab]c", &[Action::Delete]), "|c", "the selection");
        assert_eq!(
            after("      |x", &[Action::Backspace]),
            "    |x",
            "to the tab stop"
        );
        assert_eq!(
            after("  x  |", &[Action::Backspace]),
            "  x |",
            "one space after code"
        );
        assert_eq!(
            after("e\u{301}|", &[Action::Backspace]),
            "|",
            "a whole grapheme"
        );
        assert_eq!(
            after("foo bar|", &[Action::DeleteWordLeft]),
            "foo |",
            "a word back"
        );
        assert_eq!(
            after("|foo bar", &[Action::DeleteWordRight]),
            "| bar",
            "a word on"
        );
        assert_eq!(after("a|b|c", &[Action::Backspace]), "|c", "at every caret");
    }

    #[test]
    fn undoes_in_steps() {
        let mut e = editor("|", Language::Python);
        for c in "ab cd".chars() {
            e.apply(Action::Insert(c.to_string()));
        }
        e.apply(Action::Move(Motion::Left, false));
        e.apply(Action::Insert("x".into()));
        assert_eq!(show(&e), "ab cx|d", "typed");
        assert!(e.is_modified(), "modified");
        let undo = |e: &mut Editor| e.apply(Action::Undo);
        assert!(undo(&mut e), "changed");
        assert_eq!(show(&e), "ab c|d", "the move broke the run");
        undo(&mut e);
        assert_eq!(show(&e), "ab |", "a word at a time");
        undo(&mut e);
        assert_eq!(show(&e), "ab|", "the space");
        undo(&mut e);
        assert_eq!(show(&e), "|", "back to the start");
        assert!(!undo(&mut e), "no further");
        assert!(!e.is_modified(), "as loaded");
        e.apply(Action::Redo);
        e.apply(Action::Redo);
        assert_eq!(show(&e), "ab |", "redone");
        e.mark_saved();
        e.apply(Action::Insert("z".into()));
        e.apply(Action::Insert("z".into()));
        undo(&mut e);
        assert_eq!(show(&e), "ab |", "the typing undone");
        assert!(!e.is_modified(), "back at the save");
        e.apply(Action::Backspace);
        e.apply(Action::Backspace);
        assert!(!e.apply(Action::Redo), "a new edit dropped the redo steps");
        undo(&mut e);
        assert_eq!(show(&e), "ab |", "a run of deletes is one step");
    }

    #[test]
    fn undoes_multi_cursor_edits() {
        let mut e = editor("|a\n|b\n|c", Language::Plain);
        let before = e.text();
        e.apply(Action::Insert("xy".into()));
        e.apply(Action::Paste("1\n2\n3".into()));
        assert_eq!(show(&e), "xy1|a\nxy2|b\nxy3|c", "edited");
        e.apply(Action::Undo);
        e.apply(Action::Undo);
        assert_eq!(e.text(), before, "undone");
        assert_eq!(show(&e), "|a\n|b\n|c", "carets restored");
        e.apply(Action::Redo);
        e.apply(Action::Redo);
        assert_eq!(show(&e), "xy1|a\nxy2|b\nxy3|c", "redone");
    }

    #[test]
    fn replaces_and_selects() {
        let mut e = editor("|hello world", Language::Plain);
        e.select(6..99);
        assert_eq!(show(&e), "hello [world]", "selected, clamped");
        assert_eq!(e.selected_text(), "world", "text");
        e.replace(0..5, "bye");
        assert_eq!(show(&e), "bye| world", "replaced");
        e.apply(Action::Undo);
        assert_eq!(e.text(), "hello world", "one step");
        e.apply(Action::SelectAll);
        assert_eq!(e.selected_text(), "hello world", "all");
        assert!(e.replace_all(vec![6..7, 0..1], "_"), "replaced");
        assert_eq!(show(&e), "_|ello _orld", "both, the caret after the first");
        assert!(!e.replace_all(Vec::new(), "x"), "nothing to replace");
        e.select(3..3);
        assert_eq!(e.caret_byte(), 3, "bytes");
        let copy = e.clone();
        assert_eq!(
            (copy.text(), copy.revision()),
            (e.text(), e.revision()),
            "cloned"
        );
        assert_eq!(copy.highlight(0..1), e.highlight(0..1), "with its syntax");
        let mut multi = editor("[a]b[c]", Language::Plain);
        multi.apply(Action::Collapse);
        assert_eq!(show(&multi), "ab[c]", "one left");
        multi.apply(Action::Collapse);
        assert_eq!(show(&multi), "abc|", "no selection");
        assert_eq!(
            editor("[a]b[c]", Language::Plain).selected_text(),
            "a\nc",
            "joined"
        );
    }

    #[test]
    fn maps_through_edits() {
        let m = Mapper {
            edits: vec![(2, 4, 1, 0), (6, 6, 3, -1)],
        };
        let mapped: Vec<usize> = (0..9).map(|p| m.map(p, false)).collect();
        assert_eq!(mapped, [0, 1, 2, 2, 3, 4, 5, 9, 10], "shifted");
        assert_eq!(m.map(3, true), 3, "inside, to the end of the new text");
        assert_eq!(m.map(6, true), 8, "after an insert");
        assert_eq!(m.map(2, true), 3, "at an edit's start");
    }

    #[test]
    fn parses_big_files_a_slice_at_a_time() {
        let line = "def f(x):\n    return [x, 'y', 2.5]  # long enough to fill a file\n";
        let text = line.repeat((1 << 20) / line.len());
        let mut e = Editor::new(&text, Language::Python);
        while e.is_parsing() {
            assert!(!e.apply(Action::Parse), "parsing changes no text");
        }
        assert_eq!(e.highlight(0..1)[0][0].tag, Tag::Keyword, "highlighted");
        assert!(
            !Editor::new("x", Language::Plain).is_parsing(),
            "plain text"
        );
    }

    #[test]
    fn finds_the_word_under_a_point() {
        let e = Editor::new("SELECT t.fare_usd\n\tFROM trips", Language::Plain);
        assert_eq!(e.word_under(0, 0), Some(0..6), "a keyword");
        assert_eq!(e.word_under(0, 6), None, "a space");
        assert_eq!(e.word_under(0, 8), None, "a dot");
        assert_eq!(e.word_under(0, 12), Some(9..17), "after the dot");
        assert_eq!(e.word_under(0, 17), None, "past the end");
        assert_eq!(e.word_under(1, 2), None, "inside a tab");
        assert_eq!(e.word_under(1, 4), Some(19..23), "after a tab");
        assert_eq!(e.word_under(2, 0), None, "no such row");
    }

    #[test]
    fn reformats_in_one_step() {
        let mut e = editor("select a,b|\nfrom t", Language::Sql);
        assert!(e.reformat("SELECT\n    a,\n    b\nFROM t"), "changed");
        assert_eq!(e.text(), "SELECT\n    a,\n    b\nFROM t", "reformatted");
        assert_eq!(e.selections().primary().head, 19, "still after b");
        assert!(!e.reformat("SELECT\n    a,\n    b\nFROM t"), "already");
        e.apply(Action::Undo);
        assert_eq!(e.text(), "select a,b\nfrom t", "one undo step");
        let mut e = editor("|x", Language::Plain);
        assert!(e.reformat("x "), "a space added");
        assert_eq!(e.selections().primary().head, 0, "the caret at the start");
        assert!(e.reformat(""), "emptied");
        assert_eq!(e.selections().primary().head, 0, "nothing left");
    }

    #[test]
    fn drops_overlapping_edits() {
        let mut e = editor("abcdef|", Language::Plain);
        let changed = e.transact(
            vec![
                (0..3, "x".into()),
                (2..4, "y".into()),
                (5..5, "z".into()),
                (5..5, "w".into()),
                (6..6, String::new()),
            ],
            None,
            Editor::mapped,
        );
        assert!(changed, "changed");
        assert_eq!(e.text(), "xdezf", "the first of overlapping edits");
        assert!(!e.transact(Vec::new(), None, Editor::mapped), "nothing");
    }
}
