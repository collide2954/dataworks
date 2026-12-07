// SPDX-License-Identifier: Apache-2.0
//! Pure geometry for the virtualized grid: scrolling, visibility and hit
//! testing. Kept free of rendering so it is exhaustively unit-tested.
//!
//! Vertical positions are `f64`: at 26 px per row, an `f32` loses whole-pixel
//! precision beyond ~650k rows, and DataWorks targets 10M+ row tables.

use std::ops::Range;

use dataworks_data::{Column, Page};

use crate::fonts::MONO_ADVANCE;

/// Fixed metrics of the grid.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Metrics {
    /// Height of one body row.
    pub row_height: f64,
    /// Height of the two-line column header.
    pub header_height: f32,
    /// Font size of cell text.
    pub cell_text: f32,
    /// Horizontal padding inside cells.
    pub cell_padding: f32,
    /// Thickness of scrollbar thumbs.
    pub scrollbar: f32,
}

impl Default for Metrics {
    fn default() -> Self {
        Self {
            row_height: 26.0,
            header_height: 46.0,
            cell_text: crate::fonts::BODY,
            cell_padding: 10.0,
            scrollbar: 10.0,
        }
    }
}

/// Scroll position of the grid body, in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct View {
    /// Vertical scroll offset.
    pub y: f64,
    /// Horizontal scroll offset.
    pub x: f32,
}

/// What lies under a point in the grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hit {
    /// The top-left corner cell.
    Corner,
    /// A column header.
    Header(usize),
    /// A row number in the gutter.
    Gutter(u64),
    /// A body cell `(row, column)`.
    Cell(u64, usize),
    /// The vertical scrollbar track.
    VerticalScrollbar,
    /// Empty space.
    Nothing,
}

/// Grid geometry for one frame: metrics, column widths and table size.
///
/// Columns are counted as shown, left to right. The first `frozen` of them
/// stay put beside the row numbers while the rest scroll sideways.
#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    /// Fixed metrics.
    pub metrics: Metrics,
    /// Width of each column shown, left to right.
    pub widths: Vec<f32>,
    /// How many of the first columns are frozen.
    pub frozen: usize,
    /// Number of rows in the table.
    pub rows: u64,
    /// Viewport width.
    pub width: f32,
    /// Viewport height.
    pub height: f32,
}

impl Layout {
    /// Width of the row-number gutter, sized to the largest row number.
    #[must_use]
    pub fn gutter_width(&self) -> f32 {
        let digits = self.rows.max(1).ilog10() + 1;
        #[allow(clippy::cast_precision_loss, reason = "at most 20 digits")]
        let digits = digits.max(3) as f32;
        digits * self.metrics.cell_text * MONO_ADVANCE + 2.0 * self.metrics.cell_padding
    }

    /// Width of the frozen columns.
    #[must_use]
    pub fn frozen_width(&self) -> f32 {
        self.widths.iter().take(self.frozen).sum()
    }

    /// The viewport x where the scrolling columns start: after the row
    /// numbers and the frozen columns.
    #[must_use]
    pub fn scroll_left(&self) -> f32 {
        self.gutter_width() + self.frozen_width()
    }

    /// Total width of the columns that scroll.
    #[must_use]
    pub fn content_width(&self) -> f32 {
        self.widths.iter().skip(self.frozen).sum()
    }

    /// Total height of all rows.
    #[must_use]
    #[allow(clippy::cast_precision_loss, reason = "f64 is exact up to 2^53 rows")]
    pub fn content_height(&self) -> f64 {
        self.rows as f64 * self.metrics.row_height
    }

    /// Height available to body rows.
    #[must_use]
    pub fn body_height(&self) -> f64 {
        f64::from((self.height - self.metrics.header_height).max(0.0))
    }

    /// Width the scrolling columns show in.
    #[must_use]
    pub fn body_width(&self) -> f32 {
        (self.width - self.scroll_left()).max(0.0)
    }

    /// Clamps a view so the content never scrolls past its edges.
    #[must_use]
    pub fn clamp(&self, view: View) -> View {
        let max_y = (self.content_height() - self.body_height()).max(0.0);
        let max_x = (self.content_width() - self.body_width()).max(0.0);
        View {
            y: view.y.clamp(0.0, max_y),
            x: view.x.clamp(0.0, max_x),
        }
    }

    /// The view nearest `view` that shows all of cell `(row, column)`.
    #[must_use]
    #[allow(
        clippy::cast_precision_loss,
        reason = "row offsets stay far inside f64's exact range"
    )]
    pub fn reveal(&self, row: u64, column: usize, view: View) -> View {
        let rh = self.metrics.row_height;
        let top = row as f64 * rh;
        let y = if top < view.y {
            top
        } else {
            view.y.max(top + rh - self.body_height())
        };
        let left: f32 = self
            .widths
            .get(self.frozen..column)
            .map_or(0.0, |w| w.iter().sum());
        let width = self.widths.get(column).copied().unwrap_or(0.0);
        let x = if column < self.frozen {
            // Frozen columns always show.
            view.x
        } else if left < view.x {
            left
        } else {
            view.x.max((left + width - self.body_width()).min(left))
        };
        self.clamp(View { y, x })
    }

    /// Rows intersecting the viewport.
    #[must_use]
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "values are clamped non-negative and bounded by the row count"
    )]
    pub fn visible_rows(&self, view: View) -> Range<u64> {
        let rh = self.metrics.row_height;
        let first = (view.y / rh).floor().max(0.0) as u64;
        let last = ((view.y + self.body_height()) / rh).ceil().max(0.0) as u64;
        first.min(self.rows)..last.min(self.rows)
    }

    /// Scrolling columns intersecting the viewport, with the x position
    /// (relative to [`Self::scroll_left`]) where the first one starts.
    #[must_use]
    pub fn visible_columns(&self, view: View) -> (Range<usize>, f32) {
        let mut x = -view.x;
        let mut first = None;
        let mut end = self.widths.len();
        let mut start_x = 0.0;
        for (i, w) in self.widths.iter().enumerate().skip(self.frozen) {
            if first.is_none() && x + w > 0.0 {
                first = Some(i);
                start_x = x;
            }
            if x >= self.body_width() {
                end = i;
                break;
            }
            x += w;
        }
        let first = first.unwrap_or(self.widths.len());
        (first..end.max(first), start_x)
    }

    /// The y coordinate (viewport space) of the top of `row`.
    #[must_use]
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        reason = "the result is within the viewport, far inside f32 range"
    )]
    pub fn row_y(&self, row: u64, view: View) -> f32 {
        (row as f64 * self.metrics.row_height - view.y) as f32 + self.metrics.header_height
    }

    /// Vertical scrollbar thumb as `(y, height)` in viewport space, if the
    /// content overflows.
    #[must_use]
    #[allow(clippy::cast_possible_truncation, reason = "within viewport bounds")]
    pub fn vertical_thumb(&self, view: View) -> Option<(f32, f32)> {
        let content = self.content_height();
        let visible = self.body_height();
        if content <= visible || visible <= 0.0 {
            return None;
        }
        let track = visible;
        let h = (track * visible / content).max(24.0).min(track);
        let max_scroll = content - visible;
        let y = (view.y / max_scroll) * (track - h);
        Some((self.metrics.header_height + y as f32, h as f32))
    }

    /// The view that puts the scrollbar thumb's top at viewport `y`.
    #[must_use]
    pub fn view_for_thumb(&self, y: f32, view: View) -> View {
        let Some((_, h)) = self.vertical_thumb(view) else {
            return view;
        };
        let track = self.body_height() - f64::from(h);
        let t = (f64::from(y - self.metrics.header_height) / track).clamp(0.0, 1.0);
        let max_scroll = self.content_height() - self.body_height();
        self.clamp(View {
            y: t * max_scroll,
            x: view.x,
        })
    }

    /// The x coordinate (viewport space) where `column` starts, if it
    /// exists.
    #[must_use]
    pub fn column_x(&self, column: usize, view: View) -> Option<f32> {
        let before: f32 = self.widths.get(..column)?.iter().sum();
        Some(if column < self.frozen {
            self.gutter_width() + before
        } else {
            self.gutter_width() + before - view.x
        })
    }

    /// The x coordinate (viewport space) where `column` ends, if it exists.
    #[must_use]
    pub fn column_end(&self, column: usize, view: View) -> Option<f32> {
        Some(self.column_x(column, view)? + self.widths.get(column)?)
    }

    /// The column at viewport x `px`, if any.
    #[must_use]
    pub fn column_at(&self, px: f32, view: View) -> Option<usize> {
        let mut x = self.gutter_width();
        if px < x {
            return None;
        }
        for (i, w) in self.widths.iter().enumerate() {
            if i == self.frozen {
                // The scrolling columns start under the frozen ones.
                x -= view.x;
            }
            x += w;
            if px < x && (i < self.frozen || px >= self.scroll_left()) {
                return Some(i);
            }
        }
        None
    }

    /// Where a column dropped at viewport x `px` goes: the index of the
    /// column it lands before, or the column count to land last.
    #[must_use]
    pub fn drop_slot(&self, px: f32, view: View) -> usize {
        match self.column_at(px, view) {
            Some(i) => {
                let left = self.column_x(i, view).unwrap_or(px);
                let w = self.widths.get(i).copied().unwrap_or(0.0);
                if px < left + w / 2.0 { i } else { i + 1 }
            }
            None if px < self.gutter_width() => 0,
            None => self.widths.len(),
        }
    }

    /// What lies at viewport point `(px, py)`.
    #[must_use]
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "offsets are checked non-negative before casting"
    )]
    pub fn hit(&self, px: f32, py: f32, view: View) -> Hit {
        if px < 0.0 || py < 0.0 || px >= self.width || py >= self.height {
            return Hit::Nothing;
        }
        if px >= self.width - self.metrics.scrollbar
            && py >= self.metrics.header_height
            && self.vertical_thumb(view).is_some()
        {
            return Hit::VerticalScrollbar;
        }
        let gutter = self.gutter_width();
        let column = || self.column_at(px, view);
        if py < self.metrics.header_height {
            return if px < gutter {
                Hit::Corner
            } else {
                column().map_or(Hit::Nothing, Hit::Header)
            };
        }
        let body_y = view.y + f64::from(py - self.metrics.header_height);
        let row = (body_y / self.metrics.row_height) as u64;
        if row >= self.rows {
            return Hit::Nothing;
        }
        if px < gutter {
            return Hit::Gutter(row);
        }
        column().map_or(Hit::Nothing, |c| Hit::Cell(row, c))
    }
}

/// Picks a width for every column from its header and a sample page.
#[must_use]
#[allow(clippy::cast_precision_loss, reason = "character counts are small")]
pub fn auto_widths(columns: &[Column], sample: &Page, metrics: Metrics) -> Vec<f32> {
    let char_w = metrics.cell_text * MONO_ADVANCE;
    columns
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let header = c.name.chars().count().max(c.dtype.chars().count()) as f32 * 7.4 + 38.0;
            let cells = sample
                .rows
                .iter()
                .filter_map(|r| r.get(i)?.as_deref())
                .map(|s| s.chars().count())
                .max()
                .unwrap_or(4) as f32
                * char_w;
            (header.max(cells) + 2.0 * metrics.cell_padding).clamp(84.0, 320.0)
        })
        .collect()
}

/// Truncates `s` to at most `max_chars` characters, ending with `…` if cut.
#[must_use]
pub fn ellipsize(s: &str, max_chars: usize) -> std::borrow::Cow<'_, str> {
    if s.chars().count() <= max_chars {
        return s.into();
    }
    if max_chars == 0 {
        return "".into();
    }
    let mut out: String = s.chars().take(max_chars - 1).collect();
    out.push('…');
    out.into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use dataworks_data::ColumnKind;

    #[test]
    fn reveal_scrolls_just_enough() {
        let l = layout(1_000);
        let rh = l.metrics.row_height;
        let here = View {
            y: 10.0 * rh,
            x: 0.0,
        };
        assert_eq!(l.reveal(12, 0, here), here, "already shown");
        assert_eq!(l.reveal(3, 0, here).y, 3.0 * rh, "above: to the top");
        let below = l.reveal(40, 0, here);
        assert!(
            (below.y + l.body_height() - 41.0 * rh).abs() < 1e-6,
            "below: to the bottom"
        );
        // The third column ends at 450 px, past the body's right edge.
        let right = l.reveal(12, 2, here);
        assert!(
            (right.x - (450.0 - l.body_width())).abs() < 1e-3,
            "{right:?}"
        );
        assert_eq!(l.reveal(12, 0, right).x, 0.0, "back to the left");
    }

    fn layout(rows: u64) -> Layout {
        Layout {
            metrics: Metrics::default(),
            widths: vec![100.0, 150.0, 200.0, 120.0],
            frozen: 0,
            rows,
            width: 400.0,
            height: 46.0 + 260.0,
        }
    }

    #[test]
    fn sizes() {
        let l = layout(1_000);
        assert!(
            (l.content_width() - 570.0).abs() < f32::EPSILON,
            "sum of widths"
        );
        assert!(
            (l.content_height() - 26_000.0).abs() < f64::EPSILON,
            "rows x height"
        );
        assert!(
            (l.body_height() - 260.0).abs() < f64::EPSILON,
            "minus header"
        );
        assert!(l.gutter_width() > 40.0, "gutter fits 4 digits");
        assert!(
            layout(10_000_000).gutter_width() > l.gutter_width(),
            "gutter grows"
        );
        let tiny = Layout {
            height: 10.0,
            ..layout(1)
        };
        assert!(tiny.body_height().abs() < f64::EPSILON, "never negative");
    }

    #[test]
    fn clamping() {
        let l = layout(1_000);
        let v = l.clamp(View { y: -5.0, x: -1.0 });
        assert_eq!(v, View::default(), "clamped to origin");
        let v = l.clamp(View { y: 1e12, x: 1e6 });
        assert!((v.y - (26_000.0 - 260.0)).abs() < 1e-9, "clamped to bottom");
        assert!(
            (v.x - (570.0 - l.body_width())).abs() < 1e-3,
            "clamped to right"
        );
        let small = layout(2);
        assert!(
            small.clamp(View { y: 50.0, x: 0.0 }).y.abs() < f64::EPSILON,
            "no scroll when it fits"
        );
    }

    #[test]
    fn visible_ranges() {
        let l = layout(1_000);
        assert_eq!(l.visible_rows(View::default()), 0..10, "first screen");
        assert_eq!(
            l.visible_rows(View { y: 13.0, x: 0.0 }),
            0..11,
            "partial rows count"
        );
        assert_eq!(
            l.visible_rows(View { y: 1e9, x: 0.0 }),
            1_000..1_000,
            "past end is empty"
        );
        let (cols, x0) = l.visible_columns(View::default());
        assert_eq!(cols, 0..3, "columns up to the body width");
        assert!(x0.abs() < f32::EPSILON, "starts at body edge");
        let (cols, x0) = l.visible_columns(View { y: 0.0, x: 120.0 });
        assert_eq!(cols.start, 1, "first column scrolled out");
        assert!(
            (x0 + 20.0).abs() < f32::EPSILON,
            "second column partially visible"
        );
        let empty = Layout {
            widths: vec![],
            ..layout(1)
        };
        assert_eq!(empty.visible_columns(View::default()).0, 0..0, "no columns");
    }

    #[test]
    fn far_rows_keep_pixel_precision() {
        let l = layout(50_000_000);
        let view = View {
            y: 49_999_990.0 * 26.0,
            x: 0.0,
        };
        let r = l.visible_rows(view);
        assert_eq!(r.start, 49_999_990, "exact first row at 50M rows");
        assert!((l.row_y(r.start, view) - 46.0).abs() < 1e-3, "pixel exact");
    }

    #[test]
    fn scrollbar_geometry() {
        let l = layout(1_000);
        let (y0, h) = l.vertical_thumb(View::default()).unwrap();
        assert!(
            (y0 - 46.0).abs() < f32::EPSILON && h >= 24.0,
            "thumb at top"
        );
        let bottom = l.clamp(View {
            y: f64::MAX,
            x: 0.0,
        });
        let (y1, _) = l.vertical_thumb(bottom).unwrap();
        assert!((y1 + h - 306.0).abs() < 1e-3, "thumb reaches bottom");
        assert!(
            layout(3).vertical_thumb(View::default()).is_none(),
            "no thumb when it fits"
        );
        let v = l.view_for_thumb(y1, View::default());
        assert!(
            (v.y - bottom.y).abs() < 1.0,
            "dragging thumb to bottom scrolls to end"
        );
        let v = l.view_for_thumb(0.0, bottom);
        assert!(v.y.abs() < f64::EPSILON, "drag above track scrolls to top");
        let small = layout(3);
        assert_eq!(
            small.view_for_thumb(100.0, View::default()),
            View::default(),
            "no-op"
        );
    }

    #[test]
    fn hit_testing() {
        let l = layout(1_000);
        let g = l.gutter_width();
        let v = View::default();
        assert_eq!(l.hit(1.0, 1.0, v), Hit::Corner, "corner");
        assert_eq!(l.hit(g + 5.0, 10.0, v), Hit::Header(0), "first header");
        assert_eq!(l.hit(g + 105.0, 10.0, v), Hit::Header(1), "second header");
        let first = l.widths[0];
        assert_eq!(l.column_end(0, v), Some(g + first), "first column end");
        assert_eq!(
            l.column_end(0, View { y: 0.0, x: 4.0 }),
            Some(g + first - 4.0),
            "scrolled column end"
        );
        assert_eq!(l.column_end(99, v), None, "no such column");
        assert_eq!(l.hit(5.0, 46.0 + 27.0, v), Hit::Gutter(1), "gutter row 1");
        assert_eq!(l.hit(g + 5.0, 46.0 + 1.0, v), Hit::Cell(0, 0), "cell");
        let scrolled = View {
            y: 26.0 * 10.0,
            x: 100.0,
        };
        assert_eq!(
            l.hit(g + 5.0, 46.0 + 1.0, scrolled),
            Hit::Cell(10, 1),
            "scrolled cell"
        );
        assert_eq!(l.hit(399.0, 100.0, v), Hit::VerticalScrollbar, "scrollbar");
        assert_eq!(l.hit(-1.0, 5.0, v), Hit::Nothing, "outside");
        assert_eq!(l.hit(5.0, 500.0, v), Hit::Nothing, "below");
        let short = layout(2);
        assert_eq!(
            short.hit(g + 5.0, 46.0 + 100.0, v),
            Hit::Nothing,
            "past last row"
        );
        let narrow = Layout {
            widths: vec![10.0],
            ..layout(2)
        };
        assert_eq!(
            narrow.hit(g + 50.0, 10.0, v),
            Hit::Nothing,
            "past last header"
        );
        assert_eq!(
            narrow.hit(g + 50.0, 50.0, v),
            Hit::Nothing,
            "past last column"
        );
    }

    #[test]
    fn frozen_columns_stay_while_the_rest_scroll() {
        let l = Layout {
            frozen: 1,
            ..layout(1_000)
        };
        let g = l.gutter_width();
        assert!(
            (l.scroll_left() - (g + 100.0)).abs() < 1e-3,
            "after the first"
        );
        assert!((l.content_width() - 470.0).abs() < 1e-3, "the rest scroll");
        let v = View { y: 0.0, x: 120.0 };
        assert_eq!(l.column_x(0, v), Some(g), "frozen: not scrolled");
        assert_eq!(l.column_x(1, v), Some(g + 100.0 - 120.0), "scrolled");
        assert_eq!(l.column_x(9, v), None, "no such column");
        // The second column is scrolled under the first: the first is hit.
        assert_eq!(l.column_at(g + 50.0, v), Some(0), "frozen on top");
        assert_eq!(l.column_at(g + 110.0, v), Some(1), "its visible end");
        assert_eq!(l.column_at(g + 140.0, v), Some(2), "the next");
        assert_eq!(l.column_at(1.0, v), None, "the row numbers");
        assert_eq!(l.hit(g + 50.0, 60.0, v), Hit::Cell(0, 0), "a frozen cell");
        let (cols, x0) = l.visible_columns(v);
        assert_eq!(cols.start, 1, "only scrolling columns");
        assert!((x0 + 120.0).abs() < 1e-3, "from the scroll edge: {x0}");
        assert_eq!(l.reveal(0, 0, v).x, v.x, "a frozen column shows already");
        assert_eq!(l.reveal(0, 1, v).x, 0.0, "the first scrolling column");
        let all = Layout {
            frozen: 4,
            ..layout(1)
        };
        assert_eq!(all.visible_columns(View::default()).0, 4..4, "none scroll");
        assert!(all.content_width().abs() < 1e-3, "nothing to scroll");
    }

    #[test]
    fn drops_land_before_the_nearer_edge() {
        let l = layout(10);
        let g = l.gutter_width();
        let v = View::default();
        assert_eq!(l.drop_slot(g + 10.0, v), 0, "left half of the first");
        assert_eq!(l.drop_slot(g + 90.0, v), 1, "its right half");
        assert_eq!(l.drop_slot(g + 260.0, v), 2, "left half of the third");
        assert_eq!(l.drop_slot(5.0, v), 0, "over the row numbers: first");
        let narrow = Layout {
            widths: vec![50.0],
            ..layout(10)
        };
        assert_eq!(narrow.drop_slot(g + 300.0, v), 1, "past the end: last");
    }

    #[test]
    fn widths_and_ellipsis() {
        let cols = vec![
            Column {
                name: "id".into(),
                kind: ColumnKind::Integer,
                dtype: "i64".into(),
            },
            Column {
                name: "description".into(),
                kind: ColumnKind::Text,
                dtype: "str".into(),
            },
        ];
        let page = Page {
            offset: 0,
            rows: vec![
                vec![Some("1".into()), Some("x".repeat(500).into())],
                vec![None, None],
            ],
        };
        let w = auto_widths(&cols, &page, Metrics::default());
        assert!((w[0] - 84.0).abs() < f32::EPSILON, "minimum width");
        assert!((w[1] - 320.0).abs() < f32::EPSILON, "maximum width");
        assert_eq!(ellipsize("hello", 10), "hello", "fits");
        assert_eq!(ellipsize("hello", 3), "he…", "cut");
        assert_eq!(ellipsize("hello", 0), "", "nothing fits");
    }
}
