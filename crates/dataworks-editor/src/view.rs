// SPDX-License-Identifier: Apache-2.0
//! The part of the text on screen: the first display row and column, and
//! how many fit. The view sets its size as it lays out and the editor
//! scrolls to the primary caret after it moves. Cells let the view do both
//! while only borrowing the editor.

use std::cell::Cell;

use crate::editor::Editor;
use crate::text;

/// Rows kept between the caret and the top or bottom edge when scrolling to
/// it.
const MARGIN_ROWS: usize = 2;

/// Columns kept between the caret and the right edge.
const MARGIN_COLUMNS: usize = 4;

/// The scroll position and size of the view.
#[derive(Debug, Clone, Default)]
pub struct View {
    top: Cell<usize>,
    left: Cell<usize>,
    rows: Cell<usize>,
    columns: Cell<usize>,
    reveal: Cell<bool>,
}

impl View {
    /// The first display row shown.
    #[must_use]
    pub fn top(&self) -> usize {
        self.top.get()
    }

    /// The first display column shown.
    #[must_use]
    pub fn left(&self) -> usize {
        self.left.get()
    }

    /// The rows that fit.
    #[must_use]
    pub fn rows(&self) -> usize {
        self.rows.get()
    }

    /// The columns that fit.
    #[must_use]
    pub fn columns(&self) -> usize {
        self.columns.get()
    }

    /// Sets how many rows and columns fit.
    pub fn resize(&self, rows: usize, columns: usize) {
        self.rows.set(rows);
        self.columns.set(columns);
    }

    /// Asks to scroll to the primary caret at the next layout.
    pub fn reveal(&self) {
        self.reveal.set(true);
    }

    /// The furthest the view scrolls down in `total` rows: until the last
    /// row is halfway up.
    fn max_top(&self, total: usize) -> usize {
        total
            .saturating_sub(self.rows.get() / 2)
            .min(total.saturating_sub(1))
    }

    /// Scrolls to display row `top`, within the `total` rows.
    pub fn scroll_to(&self, top: usize, total: usize) {
        self.top.set(top.min(self.max_top(total)));
    }

    /// Scrolls by `delta` rows within the `total` rows.
    pub fn scroll(&self, delta: isize, total: usize) {
        self.scroll_to(self.top.get().saturating_add_signed(delta), total);
    }

    /// Scrolls by `delta` columns.
    pub fn scroll_columns(&self, delta: isize) {
        self.left.set(self.left.get().saturating_add_signed(delta));
    }
}

impl Editor {
    /// Scrolls the view to the primary caret if a move asked to, now that
    /// the view knows its size. The view calls this as it lays out.
    pub fn follow(&self) {
        let view = &self.view;
        if !view.reveal.take() {
            return;
        }
        let total = self.rows();
        view.scroll_to(view.top(), total);
        let head = self.selections.primary().head;
        let (line, column) = self.line_column(head);
        let row = self.folds.row_of(line);
        let rows = view.rows().max(1);
        let margin = MARGIN_ROWS.min(rows.saturating_sub(1) / 2);
        if row < view.top() + margin {
            view.top.set(row.saturating_sub(margin));
        } else if row + margin >= view.top() + rows {
            view.scroll_to(row + margin + 1 - rows, total);
        }
        let x = text::display_column(self.rope.line(line), column);
        let columns = view.columns().max(1);
        let margin = MARGIN_COLUMNS.min(columns / 2);
        if x < view.left() + margin.min(view.left()) {
            view.left.set(x.saturating_sub(margin));
        } else if x + margin >= view.left() + columns {
            view.left.set(x + margin + 1 - columns);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::editor::tests::editor;
    use crate::editor::{Action, Motion};
    use crate::syntax::Language;

    #[test]
    fn scrolls_within_the_text() {
        let e = editor(&"x\n".repeat(99), Language::Plain);
        let view = &e.view;
        view.resize(10, 20);
        assert_eq!((view.rows(), view.columns()), (10, 20), "sized");
        view.scroll(5, e.rows());
        assert_eq!(view.top(), 5, "down");
        view.scroll(-9, e.rows());
        assert_eq!(view.top(), 0, "not above the start");
        view.scroll(500, e.rows());
        assert_eq!(view.top(), 95, "until the last line is halfway up");
        view.scroll_columns(3);
        view.scroll_columns(-5);
        assert_eq!(view.left(), 0, "not left of the start");
        let short = editor("x", Language::Plain);
        short.view.resize(10, 20);
        short.view.scroll(5, short.rows());
        assert_eq!(short.view.top(), 0, "nowhere to go");
    }

    #[test]
    fn follows_the_caret() {
        let line = "y".repeat(50);
        let mut e = editor(&format!("{line}\n").repeat(99), Language::Plain);
        e.view.resize(10, 20);
        e.follow();
        assert_eq!(e.view.top(), 0, "nothing asked");
        e.apply(Action::Move(Motion::DocumentEnd, false));
        e.follow();
        assert_eq!(e.view.top(), 92, "the end, with a margin below");
        e.apply(Action::Move(Motion::DocumentStart, false));
        e.apply(Action::Move(Motion::Down, false));
        e.apply(Action::Move(Motion::Down, false));
        e.apply(Action::Move(Motion::Down, false));
        e.follow();
        assert_eq!(e.view.top(), 1, "up, with a margin above");
        e.apply(Action::Move(Motion::End, false));
        e.follow();
        assert_eq!(e.view.left(), 35, "right, with a margin");
        e.apply(Action::Move(Motion::Home, false));
        e.follow();
        assert_eq!(e.view.left(), 0, "back");
        e.apply(Action::Scroll(3));
        assert_eq!(e.view.top(), 4, "scrolled");
        e.apply(Action::ScrollColumns(2));
        assert_eq!(e.view.left(), 2, "sideways");
    }
}
