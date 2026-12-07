// SPDX-License-Identifier: Apache-2.0
//! The current cell of a grid, as in JetBrains IDEs' data editor: a click
//! puts it on a cell, the arrow keys move it, Home and End go to the ends
//! of the row (with Ctrl, of the table), Ctrl+C copies its value and
//! Escape lets it go. The Column Inspector follows its column.

use iced::Task;

use super::{App, Message, TabId};
use crate::keymap::{Chord, KeyCode};

impl App {
    /// Puts grid `id`'s current cell on `(row, col)`.
    pub(super) fn select_cell(&mut self, id: TabId, row: u64, col: usize) -> Task<Message> {
        let Some(t) = self.table_mut(id) else {
            return Task::none();
        };
        let same_column = t.selected == Some(col);
        t.cell = Some((row, col));
        if same_column {
            self.focus = Some(id);
            Task::none()
        } else {
            self.select_column(id, col)
        }
    }

    /// The grid the keyboard moves in: the one last clicked, while it is
    /// on screen and has a current cell.
    fn keyed_grid(&self) -> Option<TabId> {
        let id = self.focus?;
        let shown = self.active == Some(id) || self.active_result == Some(id);
        (shown && self.table(id)?.cell.is_some()).then_some(id)
    }

    /// The current cell's keys; `None` leaves the key to the keymap.
    pub(super) fn grid_key(&mut self, chord: Chord) -> Option<Task<Message>> {
        let id = self.keyed_grid()?;
        let t = self.table(id)?;
        let (row, col) = t.cell?;
        let last_row = t.dataset.row_count().saturating_sub(1);
        // Left and right go through the columns shown, in their order.
        let first_col = t.order.first().copied().unwrap_or(0);
        let last_col = t.order.last().copied().unwrap_or(0);
        let primary = if self.platform().default_button_last() {
            chord.logo && !chord.ctrl
        } else {
            chord.ctrl && !chord.logo
        };
        if chord.alt || chord.shift || (chord.ctrl || chord.logo) && !primary {
            return None;
        }
        let to = match chord.key {
            KeyCode::Char('c') if primary => {
                let value = t.page.row(row)?.get(col)?.as_deref().unwrap_or("");
                return Some(iced::clipboard::write(value.to_owned()));
            }
            KeyCode::Escape if !primary => {
                if let Some(t) = self.table_mut(id) {
                    t.cell = None;
                }
                return Some(Task::none());
            }
            KeyCode::Home if primary => (0, col),
            KeyCode::End if primary => (last_row, col),
            _ if primary => return None,
            KeyCode::Up => (row.saturating_sub(1), col),
            KeyCode::Down => (row.saturating_add(1).min(last_row), col),
            KeyCode::Left => (row, t.column_beside(col, -1)),
            KeyCode::Right => (row, t.column_beside(col, 1)),
            KeyCode::Home => (row, first_col),
            KeyCode::End => (row, last_col),
            _ => return None,
        };
        let task = self.select_cell(id, to.0, to.1);
        if let Some(t) = self.table_mut(id) {
            t.reveal = true;
        }
        Some(task)
    }
}

#[cfg(test)]
mod tests {
    use iced::keyboard::Modifiers;
    use iced::keyboard::key::Named;

    use super::*;
    use crate::app::filter::tests::ready;
    use crate::app::tests::{named, press};

    fn key(a: &mut App, n: Named) {
        let _task = a.update(named(n));
    }

    #[test]
    fn arrows_move_the_current_cell_and_its_column_follows() {
        let (_d, mut a, id) = ready();
        assert!(
            a.grid_key(Chord::new(KeyCode::Down)).is_none(),
            "no cell yet"
        );
        let _task = a.update(Message::SelectCell(id, 0, 0));
        assert_eq!(a.table(id).unwrap().cell, Some((0, 0)));
        key(&mut a, Named::ArrowDown);
        key(&mut a, Named::ArrowRight);
        let t = a.table(id).unwrap();
        assert_eq!(t.cell, Some((1, 1)));
        assert_eq!(t.selected, Some(1), "the inspector follows");
        assert!(t.reveal, "scrolled into view");
        // Stops at the edges.
        key(&mut a, Named::ArrowUp);
        key(&mut a, Named::ArrowUp);
        key(&mut a, Named::End);
        let t = a.table(id).unwrap();
        let last = t.dataset.columns().len() - 1;
        assert_eq!(t.cell, Some((0, last)));
        // Ctrl+End, ⌘End on macOS: the last row.
        let primary = if a.platform().default_button_last() {
            Modifiers::LOGO
        } else {
            Modifiers::CTRL
        };
        let _task = a.update(press(
            iced::keyboard::Key::Named(Named::End),
            iced::keyboard::key::Physical::Unidentified(
                iced::keyboard::key::NativeCode::Unidentified,
            ),
            primary,
        ));
        let rows = a.table(id).unwrap().dataset.row_count();
        assert_eq!(a.table(id).unwrap().cell, Some((rows - 1, last)));
        key(&mut a, Named::Home);
        assert_eq!(a.table(id).unwrap().cell, Some((rows - 1, 0)));
        key(&mut a, Named::Escape);
        assert_eq!(a.table(id).unwrap().cell, None, "Escape lets go");
    }

    #[test]
    fn a_scroll_ends_the_reveal() {
        let (_d, mut a, id) = ready();
        let _task = a.update(Message::SelectCell(id, 0, 0));
        key(&mut a, Named::ArrowDown);
        let view = a.table(id).unwrap().view;
        let _task = a.update(Message::Scrolled(id, view));
        assert!(!a.table(id).unwrap().reveal);
    }
}
