// SPDX-License-Identifier: Apache-2.0
//! Which columns a grid shows and in what order: hiding a column and
//! showing them all again, dragging a header to another place, and
//! freezing the first columns so they stay beside the row numbers while
//! the rest scroll. Columns keep their index in the table everywhere else
//! (selection, sorting, the current cell); only the grid's order changes.

use iced::Task;

use super::{App, Message, TabId, Table};

/// A change to the columns a grid shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ColumnsEvent {
    /// Hides a column; the last one shown stays.
    Hide(usize),
    /// Shows every column again, the hidden ones where they were.
    ShowAll,
    /// Freezes the columns shown up to and including this one.
    Freeze(usize),
    /// Lets every column scroll again.
    Unfreeze,
    /// Moves a column to before the column shown at this place (or last,
    /// at their count), as a header dropped there.
    Move(usize, usize),
}

/// Where column `column` shows in `table`, if it does.
pub(crate) fn place(table: &Table, column: usize) -> Option<usize> {
    table.order.iter().position(|&c| c == column)
}

/// How many columns `table` hides.
pub(crate) fn hidden(table: &Table) -> usize {
    table
        .dataset
        .columns()
        .len()
        .saturating_sub(table.order.len())
}

impl Table {
    /// Shows every column, in the table's order, none frozen.
    pub(crate) fn reset_columns(&mut self) {
        self.order = (0..self.dataset.columns().len()).collect();
        self.frozen = 0;
    }

    /// Keeps the columns shown, their order and the frozen ones when the
    /// table's steps change its columns: `old` names the columns before,
    /// and `rename` gives each one's name now (`None`: gone). Columns new
    /// to the table show at the end.
    pub(crate) fn carry_columns(
        &mut self,
        old: &[String],
        rename: impl Fn(&str) -> Option<String>,
    ) {
        let shown_all = self.frozen == 0 && self.order.iter().copied().eq(0..old.len());
        if shown_all {
            self.reset_columns();
            return;
        }
        let columns = self.dataset.columns();
        let now = |i: usize| {
            let name = rename(old.get(i)?)?;
            columns.iter().position(|c| c.name == name)
        };
        let known: Vec<usize> = (0..old.len()).filter_map(now).collect();
        let mut order: Vec<usize> = self.order.iter().filter_map(|&i| now(i)).collect();
        let frozen = self.order[..self.frozen]
            .iter()
            .filter_map(|&i| now(i))
            .count();
        order.extend((0..columns.len()).filter(|i| !known.contains(i)));
        if order.is_empty() {
            self.reset_columns();
        } else {
            self.order = order;
            self.frozen = frozen;
        }
    }

    /// Applies `event` to the columns shown.
    fn change_columns(&mut self, event: ColumnsEvent) {
        match event {
            ColumnsEvent::Hide(column) => self.hide(column),
            ColumnsEvent::ShowAll => {
                let count = self.dataset.columns().len();
                for column in 0..count {
                    if !self.order.contains(&column) {
                        // Before the first column shown that comes after it.
                        let at = self
                            .order
                            .iter()
                            .position(|&c| c > column)
                            .unwrap_or(self.order.len());
                        if at < self.frozen {
                            self.frozen += 1;
                        }
                        self.order.insert(at, column);
                    }
                }
            }
            ColumnsEvent::Freeze(column) => {
                if let Some(at) = place(self, column) {
                    self.frozen = at + 1;
                }
            }
            ColumnsEvent::Unfreeze => self.frozen = 0,
            ColumnsEvent::Move(column, to) => self.move_column(column, to),
        }
    }

    fn hide(&mut self, column: usize) {
        let Some(at) = place(self, column) else {
            return;
        };
        if self.order.len() <= 1 {
            return;
        }
        self.order.remove(at);
        if at < self.frozen {
            self.frozen -= 1;
        }
        // The current cell goes to the column that took the place.
        if let Some((row, c)) = self.cell
            && c == column
        {
            let next = self.order[at.min(self.order.len() - 1)];
            self.cell = Some((row, next));
        }
    }

    /// Moves `column` to before place `to`. A column dropped among the
    /// frozen ones is frozen; one dropped among the rest scrolls; one
    /// dropped on the edge stays on its side.
    fn move_column(&mut self, column: usize, to: usize) {
        let Some(from) = place(self, column) else {
            return;
        };
        let was_frozen = from < self.frozen;
        self.order.remove(from);
        let at = if to > from { to - 1 } else { to }.min(self.order.len());
        let frozen = self.frozen - usize::from(was_frozen);
        self.order.insert(at, column);
        self.frozen = frozen + usize::from(at < frozen || at == frozen && was_frozen);
    }

    /// Hides the columns named in `hide` and freezes up to the one named
    /// `freeze`, as the command line asks.
    pub(crate) fn apply_named(&mut self, hide: &[String], freeze: Option<&str>) {
        let index = |name: &str| self.dataset.columns().iter().position(|c| c.name == name);
        let hide: Vec<usize> = hide.iter().filter_map(|n| index(n)).collect();
        let freeze = freeze.and_then(index);
        for column in hide {
            self.hide(column);
        }
        if let Some(column) = freeze {
            self.change_columns(ColumnsEvent::Freeze(column));
        }
    }

    /// The column shown `step` places from `column` (negative: to the
    /// left), stopping at the ends.
    pub(crate) fn column_beside(&self, column: usize, step: isize) -> usize {
        let at = place(self, column).unwrap_or(0);
        let to = at.saturating_add_signed(step).min(self.order.len() - 1);
        self.order.get(to).copied().unwrap_or(column)
    }
}

impl App {
    pub(super) fn columns_event(&mut self, id: TabId, event: ColumnsEvent) -> Task<Message> {
        if let Some(t) = self.table_mut(id) {
            t.change_columns(event);
            t.reveal = t.cell.is_some();
        }
        Task::none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::{app, open_now};
    use crate::args::Args;

    /// A table of four columns, `a` to `d`.
    fn ready() -> (tempfile::TempDir, App, TabId) {
        let d = tempfile::tempdir().unwrap();
        let csv = d.path().join("w.csv");
        std::fs::write(&csv, "a,b,c,d\n1,2,3,4\n5,6,7,8\n").unwrap();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        let id = open_now(&mut a, csv);
        (d, a, id)
    }

    fn table(a: &App, id: TabId) -> &Table {
        a.table(id).unwrap()
    }

    fn send(a: &mut App, id: TabId, e: ColumnsEvent) {
        let _task = a.update(Message::Columns(id, e));
    }

    #[test]
    fn hides_and_shows_columns_where_they_were() {
        let (_d, mut a, id) = ready();
        let n = table(&a, id).dataset.columns().len();
        assert_eq!(n, 4, "a to d");
        assert_eq!(table(&a, id).order, (0..n).collect::<Vec<_>>(), "all shown");
        let _task = a.update(Message::SelectCell(id, 0, 1));
        send(&mut a, id, ColumnsEvent::Hide(1));
        let t = table(&a, id);
        assert!(!t.order.contains(&1), "hidden");
        assert_eq!(hidden(t), 1);
        assert_eq!(t.cell, Some((0, 2)), "the cell moves to the next column");
        send(&mut a, id, ColumnsEvent::Hide(99));
        assert_eq!(hidden(table(&a, id)), 1, "no such column");
        send(&mut a, id, ColumnsEvent::ShowAll);
        assert_eq!(
            table(&a, id).order,
            (0..n).collect::<Vec<_>>(),
            "back in place"
        );
        for c in 0..n {
            send(&mut a, id, ColumnsEvent::Hide(c));
        }
        assert_eq!(table(&a, id).order, [n - 1], "the last one stays");
        send(&mut a, id, ColumnsEvent::ShowAll);
        let _task = a.update(Message::SelectCell(id, 0, n - 1));
        send(&mut a, id, ColumnsEvent::Hide(n - 1));
        assert_eq!(
            table(&a, id).cell,
            Some((0, n - 2)),
            "the last: to the one before"
        );
    }

    #[test]
    fn freezes_up_to_a_column_and_keeps_frozen_ones_frozen() {
        let (_d, mut a, id) = ready();
        send(&mut a, id, ColumnsEvent::Freeze(1));
        assert_eq!(table(&a, id).frozen, 2, "the first two");
        send(&mut a, id, ColumnsEvent::Freeze(99));
        assert_eq!(table(&a, id).frozen, 2, "no such column");
        send(&mut a, id, ColumnsEvent::Hide(0));
        assert_eq!(table(&a, id).frozen, 1, "a frozen column hidden");
        send(&mut a, id, ColumnsEvent::ShowAll);
        let t = table(&a, id);
        assert_eq!((t.order[0], t.frozen), (0, 2), "shown again, frozen again");
        send(&mut a, id, ColumnsEvent::Unfreeze);
        assert_eq!(table(&a, id).frozen, 0);
    }

    #[test]
    fn moves_columns_dropped_on_headers() {
        let (_d, mut a, id) = ready();
        let n = table(&a, id).dataset.columns().len();
        send(&mut a, id, ColumnsEvent::Move(0, 2));
        assert_eq!(table(&a, id).order[..3], [1, 0, 2], "before the third");
        send(&mut a, id, ColumnsEvent::Move(2, 0));
        assert_eq!(table(&a, id).order[..3], [2, 1, 0], "to the front");
        send(&mut a, id, ColumnsEvent::Move(2, n));
        assert_eq!(table(&a, id).order.last(), Some(&2), "last");
        send(&mut a, id, ColumnsEvent::Move(99, 0));
        assert_eq!(table(&a, id).order.len(), n, "no such column");

        // Frozen: [1 | 0 ...]; dropping into or out of the frozen ones.
        let t = a.table_mut(id).unwrap();
        t.reset_columns();
        t.frozen = 1;
        send(&mut a, id, ColumnsEvent::Move(2, 0));
        let t = table(&a, id);
        assert_eq!(
            (t.order[..3].to_vec(), t.frozen),
            (vec![2, 0, 1], 2),
            "frozen in"
        );
        send(&mut a, id, ColumnsEvent::Move(2, 3));
        let t = table(&a, id);
        assert_eq!((t.order[..3].to_vec(), t.frozen), (vec![0, 1, 2], 1), "out");
        send(&mut a, id, ColumnsEvent::Move(0, 1));
        let t = table(&a, id);
        assert_eq!((t.order[0], t.frozen), (0, 1), "on the edge: stays frozen");
        send(&mut a, id, ColumnsEvent::Move(1, 1));
        let t = table(&a, id);
        assert_eq!((t.order[1], t.frozen), (1, 1), "on the edge: still scrolls");
    }

    #[test]
    fn the_command_line_lays_out_the_first_table() {
        let d = tempfile::tempdir().unwrap();
        let csv = d.path().join("w.csv");
        std::fs::write(&csv, "a,b,c,d\n1,2,3,4\n").unwrap();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            hide: vec!["b".into()],
            freeze: Some("c".into()),
            ..Args::default()
        });
        let id = open_now(&mut a, csv);
        let t = table(&a, id);
        assert_eq!((t.order.clone(), t.frozen), (vec![0, 2, 3], 2), "a, c | d");
        assert!(a.pending_columns.is_none(), "applied once");
    }

    #[test]
    fn steps_that_change_columns_keep_the_layout_by_name() {
        let (d, mut a, id) = ready();
        send(&mut a, id, ColumnsEvent::Hide(0));
        send(&mut a, id, ColumnsEvent::Move(3, 0));
        send(&mut a, id, ColumnsEvent::Freeze(3));
        // Shown: d | b, c. Then b is renamed to x, c removed and e added.
        let t = a.table_mut(id).unwrap();
        let old: Vec<String> = ["a", "b", "c", "d"].map(str::to_owned).into();
        let csv = d.path().join("after.csv");
        std::fs::write(&csv, "a,x,d,e\n1,2,4,5\n").unwrap();
        t.dataset = std::sync::Arc::new(dataworks_data::Dataset::open(&csv).unwrap());
        t.carry_columns(&old, |n| match n {
            "b" => Some("x".to_owned()),
            "c" => None,
            n => Some(n.to_owned()),
        });
        assert_eq!((t.order.clone(), t.frozen), (vec![2, 1, 3], 1), "d | x, e");
        t.reset_columns();
        t.carry_columns(&old, |n| Some(n.to_owned()));
        assert_eq!(
            (t.order.clone(), t.frozen),
            (vec![0, 1, 2, 3], 0),
            "all, as is"
        );
    }

    #[test]
    fn arrow_keys_step_over_hidden_columns() {
        use crate::keymap::{Chord, KeyCode};
        let (_d, mut a, id) = ready();
        send(&mut a, id, ColumnsEvent::Hide(1));
        send(&mut a, id, ColumnsEvent::Move(3, 0));
        // Shown: d, a, c.
        let _task = a.update(Message::SelectCell(id, 0, 3));
        let mut at = Vec::new();
        for key in [
            KeyCode::Right,
            KeyCode::Right,
            KeyCode::Right,
            KeyCode::Left,
        ] {
            let _task = a.grid_key(Chord::new(key));
            at.push(table(&a, id).cell.unwrap().1);
        }
        assert_eq!(at, [0, 2, 2, 0], "d to a to c, and back");
        let _task = a.grid_key(Chord::new(KeyCode::Home));
        assert_eq!(table(&a, id).cell, Some((0, 3)), "Home: the first shown");
        let _task = a.grid_key(Chord::new(KeyCode::End));
        assert_eq!(table(&a, id).cell, Some((0, 2)), "End: the last shown");
    }

    #[test]
    fn applies_names_from_the_command_line_and_steps_through_shown_columns() {
        let (_d, mut a, id) = ready();
        let names: Vec<String> = table(&a, id)
            .dataset
            .columns()
            .iter()
            .map(|c| c.name.clone())
            .collect();
        let t = a.table_mut(id).unwrap();
        t.apply_named(&[names[1].clone(), "nope".into()], Some(&names[2]));
        assert!(!t.order.contains(&1), "hidden by name");
        assert_eq!(t.frozen, 2, "frozen up to the third: now second");
        assert_eq!(t.column_beside(0, 1), 2, "steps over the hidden one");
        assert_eq!(t.column_beside(2, -1), 0, "back");
        assert_eq!(t.column_beside(0, -5), 0, "stops at the start");
        let last = *t.order.last().unwrap();
        assert_eq!(t.column_beside(0, 99), last, "stops at the end");
    }
}
