// SPDX-License-Identifier: Apache-2.0
//! A GPU-drawn, virtualized data grid.
//!
//! Only the rows and columns intersecting the viewport are drawn, so frame
//! cost is independent of table size. Rows that are not loaded yet render as
//! placeholder bars while the application fetches them.

mod layout;

pub use layout::{Hit, Layout, Metrics, View, auto_widths, ellipsize};

use dataworks_data::{Column, Page};
use iced::advanced::text::Alignment as TextAlign;
use iced::alignment::Vertical;
use iced::mouse::{self, Cursor, ScrollDelta};
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, Path, Text};
use iced::{Color, Element, Length, Point, Rectangle, Renderer, Size, Theme, window};

use crate::fonts;
use crate::icon::Icon;
use crate::theme::{Tokens, with_alpha};

/// Lines scrolled per wheel notch.
const LINES_PER_NOTCH: f64 = 3.0;

/// Width of the sort button at the right end of each column header.
const SORT_ZONE: f32 = 24.0;

/// Room the column name leaves for the sort button.
const SORT_ROOM: f32 = SORT_ZONE - 8.0;

/// The direction a column is sorted in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortOrder {
    /// Smallest first.
    Ascending,
    /// Largest first.
    Descending,
}

/// What the pointer rests on, for a hover card.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Hover {
    /// A column header.
    Header(usize),
    /// A body cell `(row, column)` whose value does not fit its column.
    Cell(u64, usize),
}

/// Makes a message from what the pointer rests on.
type OnHover<'a, Message> = Box<dyn Fn(Option<Hover>) -> Message + 'a>;

/// Makes a message from a clicked cell's row and column.
type OnCell<'a, Message> = Box<dyn Fn(u64, usize) -> Message + 'a>;

/// Makes a message from a dragged column and where it was dropped.
type OnMove<'a, Message> = Box<dyn Fn(usize, usize) -> Message + 'a>;

/// How far a header is dragged before it moves rather than clicks.
const DRAG_START: f32 = 4.0;

/// Everything the grid needs to draw one frame.
///
/// Columns are named by their index in `columns` everywhere: in messages,
/// selection, sorting and the current cell. [`Self::order`] says which show
/// and in what order.
pub struct DataGrid<'a, Message> {
    columns: &'a [Column],
    page: &'a Page,
    layout_widths: &'a [f32],
    /// The columns shown, left to right; all, in order, when `None`.
    order: Option<&'a [usize]>,
    /// How many of the first columns shown are frozen.
    frozen: usize,
    on_move: Option<OnMove<'a, Message>>,
    rows: u64,
    view: View,
    selected: Option<usize>,
    /// The current cell `(row, column)`.
    cell: Option<(u64, usize)>,
    /// Whether to scroll the current cell into view.
    reveal: bool,
    tokens: Tokens,
    metrics: Metrics,
    /// Rounded bottom corners `(radius, outside color)`, matching an island.
    corners: Option<(f32, Color)>,
    on_scroll: Option<Box<dyn Fn(View) -> Message + 'a>>,
    on_wheel: Option<Box<dyn Fn(View) -> Message + 'a>>,
    /// Where an in-flight smooth scroll is heading; wheel notches add to it.
    scroll_target: Option<f64>,
    on_select: Option<Box<dyn Fn(usize) -> Message + 'a>>,
    on_cell: Option<OnCell<'a, Message>>,
    sort: Option<(usize, SortOrder)>,
    on_sort: Option<Box<dyn Fn(usize) -> Message + 'a>>,
    on_hover: Option<OnHover<'a, Message>>,
    on_context: Option<Box<dyn Fn(Hit) -> Message + 'a>>,
}

impl<'a, Message: 'a> DataGrid<'a, Message> {
    /// Creates a grid over `columns`, with `rows` total rows of which `page`
    /// is loaded.
    #[must_use]
    pub fn new(
        columns: &'a [Column],
        widths: &'a [f32],
        rows: u64,
        page: &'a Page,
        tokens: Tokens,
    ) -> Self {
        Self {
            columns,
            page,
            layout_widths: widths,
            order: None,
            frozen: 0,
            on_move: None,
            rows,
            view: View::default(),
            selected: None,
            cell: None,
            reveal: false,
            tokens,
            metrics: Metrics::default(),
            corners: None,
            on_scroll: None,
            on_wheel: None,
            scroll_target: None,
            on_select: None,
            on_cell: None,
            sort: None,
            on_sort: None,
            on_hover: None,
            on_context: None,
        }
    }

    /// Shows only the columns in `order`, left to right.
    #[must_use]
    pub const fn order(mut self, order: &'a [usize]) -> Self {
        self.order = Some(order);
        self
    }

    /// Freezes the first `count` columns shown: they stay beside the row
    /// numbers while the rest scroll sideways.
    #[must_use]
    pub const fn frozen(mut self, count: usize) -> Self {
        self.frozen = count;
        self
    }

    /// Message produced when the user drags a column header to another
    /// place: the column, and the place among the columns shown it lands
    /// before (their count to land last).
    #[must_use]
    pub fn on_move(mut self, f: impl Fn(usize, usize) -> Message + 'a) -> Self {
        self.on_move = Some(Box::new(f));
        self
    }

    /// The columns shown, left to right.
    fn shown(&self) -> Vec<usize> {
        self.order.map_or_else(
            || (0..self.columns.len()).collect(),
            |o| {
                o.iter()
                    .copied()
                    .filter(|&c| c < self.columns.len())
                    .collect()
            },
        )
    }

    /// Where column `column` shows, if it does.
    fn place(&self, column: usize) -> Option<usize> {
        match self.order {
            Some(o) => o.iter().position(|&c| c == column),
            None => (column < self.columns.len()).then_some(column),
        }
    }

    /// What lies at viewport point `p`, columns named by index.
    fn hit(&self, layout: &Layout, p: Point) -> Hit {
        let column = |d: usize| self.shown().get(d).copied();
        match layout.hit(p.x, p.y, self.view) {
            Hit::Header(d) => column(d).map_or(Hit::Nothing, Hit::Header),
            Hit::Cell(r, d) => column(d).map_or(Hit::Nothing, |c| Hit::Cell(r, c)),
            other => other,
        }
    }

    /// Sets the scroll position.
    #[must_use]
    pub const fn view(mut self, view: View) -> Self {
        self.view = view;
        self
    }

    /// Highlights a column.
    #[must_use]
    pub const fn selected(mut self, column: Option<usize>) -> Self {
        self.selected = column;
        self
    }

    /// Marks the current cell `(row, column)`, as the keyboard moves it.
    #[must_use]
    pub const fn cell(mut self, cell: Option<(u64, usize)>) -> Self {
        self.cell = cell;
        self
    }

    /// Scrolls the current cell into view at the next frame, through
    /// [`Self::on_scroll`], which then hears of the view even when it does
    /// not change.
    #[must_use]
    pub const fn reveal(mut self, reveal: bool) -> Self {
        self.reveal = reveal;
        self
    }

    /// Message produced when the user clicks a body cell. Without it, a
    /// click on a cell selects its column through [`Self::on_select`].
    #[must_use]
    pub fn on_cell(mut self, f: impl Fn(u64, usize) -> Message + 'a) -> Self {
        self.on_cell = Some(Box::new(f));
        self
    }

    /// Rounds the bottom corners with `radius`, painting `outside` beyond them,
    /// so the grid sits flush inside a rounded island.
    #[must_use]
    pub const fn rounded_bottom(mut self, radius: f32, outside: Color) -> Self {
        self.corners = Some((radius, outside));
        self
    }

    /// Message produced when the user scrolls; receives the clamped view.
    #[must_use]
    pub fn on_scroll(mut self, f: impl Fn(View) -> Message + 'a) -> Self {
        self.on_scroll = Some(Box::new(f));
        self
    }

    /// Message produced by mouse-wheel notches (not touchpad pixels or the
    /// scrollbar), for callers that animate them smoothly. Receives the
    /// clamped destination. Without it, notches go to [`Self::on_scroll`].
    #[must_use]
    pub fn on_wheel(mut self, f: impl Fn(View) -> Message + 'a) -> Self {
        self.on_wheel = Some(Box::new(f));
        self
    }

    /// The vertical destination of an in-flight smooth scroll, so quick
    /// successive notches accumulate instead of restarting from the
    /// on-screen position.
    #[must_use]
    pub const fn scroll_target(mut self, y: Option<f64>) -> Self {
        self.scroll_target = y;
        self
    }

    /// Message produced when the user clicks a column header or cell.
    #[must_use]
    pub fn on_select(mut self, f: impl Fn(usize) -> Message + 'a) -> Self {
        self.on_select = Some(Box::new(f));
        self
    }

    /// Marks the column the rows are sorted by.
    #[must_use]
    pub const fn sort(mut self, sort: Option<(usize, SortOrder)>) -> Self {
        self.sort = sort;
        self
    }

    /// Message produced when the user clicks the sort button at the right
    /// end of a column header. Without it, headers show no sort button.
    #[must_use]
    pub fn on_sort(mut self, f: impl Fn(usize) -> Message + 'a) -> Self {
        self.on_sort = Some(Box::new(f));
        self
    }

    /// Message produced when the pointer moves onto a header, onto a cell
    /// whose value is cut off, or off both.
    #[must_use]
    pub fn on_hover(mut self, f: impl Fn(Option<Hover>) -> Message + 'a) -> Self {
        self.on_hover = Some(Box::new(f));
        self
    }

    /// Message produced by a right press on a header, row number or cell,
    /// to open a context menu for it.
    #[must_use]
    pub fn on_context(mut self, f: impl Fn(Hit) -> Message + 'a) -> Self {
        self.on_context = Some(Box::new(f));
        self
    }

    /// What a hover card would show for `hit`.
    fn hover_target(&self, hit: Option<Hit>) -> Option<Hover> {
        match hit? {
            Hit::Header(c) => Some(Hover::Header(c)),
            Hit::Cell(row, c) => {
                let value = self.page.row(row)?.get(c)?.as_deref()?;
                let width = self.layout_widths.get(c)? - 2.0 * self.metrics.cell_padding;
                (value.chars().count() > max_chars(width, self.metrics.cell_text))
                    .then_some(Hover::Cell(row, c))
            }
            _ => None,
        }
    }

    /// Whether viewport point `(px, py)` is on the sort button of `column`.
    fn on_sort_button(&self, layout: &Layout, column: usize, px: f32) -> bool {
        self.on_sort.is_some()
            && self
                .place(column)
                .and_then(|d| layout.column_end(d, self.view))
                .is_some_and(|end| px >= end - SORT_ZONE && px < end)
    }

    fn layout(&self, size: Size) -> Layout {
        let shown = self.shown();
        Layout {
            metrics: self.metrics,
            widths: shown
                .iter()
                .map(|&c| self.layout_widths.get(c).copied().unwrap_or(0.0))
                .collect(),
            frozen: self.frozen.min(shown.len()),
            rows: self.rows,
            width: size.width,
            height: size.height,
        }
    }

    /// Wraps the grid in a canvas element filling its container.
    #[must_use]
    pub fn into_element(self) -> Element<'a, Message> {
        // Clip so partially visible columns never paint outside the grid.
        iced::widget::container(
            canvas::Canvas::new(self)
                .width(Length::Fill)
                .height(Length::Fill),
        )
        .clip(true)
        .into()
    }

    /// Scrolls by a wheel or touchpad `delta`.
    fn wheel(&self, layout: &Layout, delta: ScrollDelta) -> Option<Action<Message>> {
        let (dx, dy, notch) = match delta {
            ScrollDelta::Lines { x, y } => (
                f64::from(x) * self.metrics.row_height * LINES_PER_NOTCH,
                f64::from(y) * self.metrics.row_height * LINES_PER_NOTCH,
                true,
            ),
            ScrollDelta::Pixels { x, y } => (f64::from(x), f64::from(y), false),
        };
        let smooth = notch && self.on_wheel.is_some();
        let base = if smooth {
            self.scroll_target.unwrap_or(self.view.y)
        } else {
            self.view.y
        };
        #[allow(clippy::cast_possible_truncation, reason = "pixel deltas are small")]
        let next = layout.clamp(View {
            y: base - dy,
            x: self.view.x - dx as f32,
        });
        if next
            == (View {
                y: base,
                ..self.view
            })
        {
            None
        } else if smooth {
            self.on_wheel
                .as_ref()
                .map(|f| Action::publish(f(next)).and_capture())
        } else {
            self.scrolled(next)
        }
    }

    /// A left press at viewport point `p`.
    fn left_press(&self, state: &mut State, layout: &Layout, p: Point) -> Option<Action<Message>> {
        match self.hit(layout, p) {
            Hit::Header(c) if self.on_sort_button(layout, c, p.x) => self
                .on_sort
                .as_ref()
                .map(|f| Action::publish(f(c)).and_capture()),
            Hit::Header(c) => {
                if self.on_move.is_some() {
                    state.pressed = Some((c, p.x));
                }
                self.select(c)
            }
            Hit::Cell(r, c) if self.on_cell.is_some() => self
                .on_cell
                .as_ref()
                .map(|f| Action::publish(f(r, c)).and_capture()),
            Hit::Cell(_, c) => self.select(c),
            Hit::VerticalScrollbar => {
                let (top, h) = layout.vertical_thumb(self.view)?;
                let grab = if (top..top + h).contains(&p.y) {
                    p.y - top
                } else {
                    h / 2.0
                };
                state.dragging = Some(grab);
                let next = layout.view_for_thumb(p.y - grab, self.view);
                self.scrolled(next)
            }
            Hit::Corner | Hit::Gutter(_) | Hit::Nothing => None,
        }
    }

    fn scrolled(&self, next: View) -> Option<Action<Message>> {
        self.on_scroll
            .as_ref()
            .map(|f| Action::publish(f(next)).and_capture())
    }

    fn select(&self, column: usize) -> Option<Action<Message>> {
        self.on_select
            .as_ref()
            .map(|f| Action::publish(f(column)).and_capture())
    }
}

/// Interaction state owned by the canvas.
#[derive(Debug, Default)]
pub struct State {
    hover: Option<Hit>,
    /// Offset between the cursor and the thumb top while dragging.
    dragging: Option<f32>,
    /// Whether the cursor is on a header's sort button.
    on_sort: bool,
    /// A header pressed: its column and where, in viewport x.
    pressed: Option<(usize, f32)>,
    /// Where a dragged header is, in viewport x, once it moves.
    moving: Option<f32>,
}

impl<Message> canvas::Program<Message> for DataGrid<'_, Message> {
    type State = State;

    fn update(
        &self,
        state: &mut State,
        event: &Event,
        bounds: Rectangle,
        cursor: Cursor,
    ) -> Option<Action<Message>> {
        let layout = self.layout(bounds.size());
        let local = cursor.position_in(bounds);
        match event {
            Event::Window(window::Event::RedrawRequested(_)) if self.reveal => {
                let (row, column) = self.cell?;
                self.scrolled(layout.reveal(row, self.place(column)?, self.view))
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) if local.is_some() => {
                self.wheel(&layout, *delta)
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                if let (Some(grab), Some(p)) = (state.dragging, cursor.position()) {
                    let next = layout.view_for_thumb(p.y - bounds.y - grab, self.view);
                    return self.scrolled(next);
                }
                if let (Some((_, from)), Some(p)) = (state.pressed, cursor.position()) {
                    let x = p.x - bounds.x;
                    if state.moving.is_some() || (x - from).abs() > DRAG_START {
                        state.moving = Some(x);
                        return Some(Action::request_redraw().and_capture());
                    }
                }
                let hover = local.map(|p| self.hit(&layout, p));
                let on_sort = match (hover, local) {
                    (Some(Hit::Header(c)), Some(p)) => self.on_sort_button(&layout, c, p.x),
                    _ => false,
                };
                if hover == state.hover && on_sort == state.on_sort {
                    return None;
                }
                let target = self.hover_target(hover);
                let moved = target != self.hover_target(state.hover);
                state.hover = hover;
                state.on_sort = on_sort;
                match self.on_hover.as_ref() {
                    Some(f) if moved => Some(Action::publish(f(target))),
                    _ => Some(Action::request_redraw()),
                }
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                self.left_press(state, &layout, local?)
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)) => {
                let p = local?;
                let hit = self.hit(&layout, p);
                match hit {
                    Hit::Header(_) | Hit::Cell(..) | Hit::Gutter(_) => self
                        .on_context
                        .as_ref()
                        .map(|f| Action::publish(f(hit)).and_capture()),
                    _ => None,
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                let pressed = state.pressed.take();
                if let (Some((column, _)), Some(x)) = (pressed, state.moving.take()) {
                    let to = layout.drop_slot(x, self.view);
                    return self
                        .on_move
                        .as_ref()
                        .map(|f| Action::publish(f(column, to)));
                }
                state.dragging.take().map(|_| Action::request_redraw())
            }
            Event::Mouse(mouse::Event::CursorLeft) => {
                state.on_sort = false;
                let hit = state.hover.take()?;
                let target = self.hover_target(Some(hit));
                match self.on_hover.as_ref() {
                    Some(f) if target.is_some() => Some(Action::publish(f(None))),
                    _ => Some(Action::request_redraw()),
                }
            }
            _ => None,
        }
    }

    fn draw(
        &self,
        state: &State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: Cursor,
    ) -> Vec<Geometry> {
        let layout = self.layout(bounds.size());
        let mut frame = Frame::new(renderer, bounds.size());
        let painter = Painter {
            grid: self,
            size: bounds.size(),
            layout: &layout,
            shown: self.shown(),
            state,
        };
        painter.paint(&mut frame);
        vec![frame.into_geometry()]
    }

    fn mouse_interaction(
        &self,
        state: &State,
        bounds: Rectangle,
        cursor: Cursor,
    ) -> mouse::Interaction {
        if state.dragging.is_some() || state.moving.is_some() {
            return mouse::Interaction::Grabbing;
        }
        match state.hover {
            Some(Hit::Header(_)) if cursor.is_over(bounds) => mouse::Interaction::Pointer,
            _ => mouse::Interaction::default(),
        }
    }
}

/// Draws one frame of the grid.
struct Painter<'g, 'a, Message> {
    grid: &'g DataGrid<'a, Message>,
    /// Full canvas size (clipped sub-frames report only their own size).
    size: Size,
    layout: &'g Layout,
    /// The columns shown, left to right.
    shown: Vec<usize>,
    state: &'g State,
}

impl<Message> Painter<'_, '_, Message> {
    fn t(&self) -> &Tokens {
        &self.grid.tokens
    }

    fn paint(&self, frame: &mut Frame) {
        let size = frame.size();
        frame.fill_rectangle(Point::ORIGIN, size, self.t().bg_base);
        let gutter = self.layout.gutter_width();
        let header = self.layout.metrics.header_height;
        let body = Rectangle::new(
            Point::new(gutter, header),
            Size::new(size.width - gutter, size.height - header),
        );
        frame.with_clip(body, |f| self.body(f, gutter, header));
        frame.with_clip(
            Rectangle::new(Point::ORIGIN, Size::new(gutter, size.height)),
            |f| self.gutter(f, gutter),
        );
        frame.with_clip(
            Rectangle::new(
                Point::new(gutter, 0.0),
                Size::new(size.width - gutter, header),
            ),
            |f| {
                self.header(f, gutter);
            },
        );
        self.corner(frame, gutter, header);
        self.frozen_edge(frame);
        self.drop_marker(frame);
        self.scrollbar(frame);
        self.round_corners(frame);
    }

    /// The span of viewport x that column `place` shows in: the frozen
    /// columns' or the scrolling ones'.
    fn region(&self, place: usize) -> (f32, f32) {
        let scroll_left = self.layout.scroll_left();
        if place < self.layout.frozen {
            (self.layout.gutter_width(), scroll_left)
        } else {
            (scroll_left, self.size.width)
        }
    }

    /// The columns on screen as `(place, x, width)`: the scrolling ones
    /// first, then the frozen ones, which draw over them.
    fn on_screen(&self) -> Vec<(usize, f32, f32)> {
        let widths = &self.layout.widths;
        let (cols, x0) = self.layout.visible_columns(self.grid.view);
        let mut out = Vec::with_capacity(cols.len() + self.layout.frozen);
        let mut x = self.layout.scroll_left() + x0;
        for d in cols {
            out.push((d, x, widths[d]));
            x += widths[d];
        }
        let mut x = self.layout.gutter_width();
        for (d, &w) in widths.iter().enumerate().take(self.layout.frozen) {
            out.push((d, x, w));
            x += w;
        }
        out
    }

    /// The part of column `column` (by index) on screen, as `(x, width)`.
    fn span(&self, column: usize) -> Option<(f32, f32)> {
        let place = self.grid.place(column)?;
        let x = self.layout.column_x(place, self.grid.view)?;
        let w = self.layout.widths.get(place)?;
        let (left, right) = self.region(place);
        let (start, end) = (x.max(left), (x + w).min(right));
        (end > start).then_some((start, end - start))
    }

    /// The line between the frozen columns and the rest.
    fn frozen_edge(&self, frame: &mut Frame) {
        if self.layout.frozen == 0 {
            return;
        }
        let bottom = self
            .layout
            .row_y(self.layout.rows, self.grid.view)
            .clamp(self.layout.metrics.header_height, self.size.height);
        frame.fill_rectangle(
            Point::new(self.layout.scroll_left() - 1.0, 0.0),
            Size::new(1.0, bottom),
            self.t().text_faint,
        );
    }

    /// While a header is dragged: where it would land, and the header
    /// under the cursor.
    fn drop_marker(&self, frame: &mut Frame) {
        let (Some(x), Some((column, _))) = (self.state.moving, self.state.pressed) else {
            return;
        };
        let t = *self.t();
        let m = self.layout.metrics;
        let view = self.grid.view;
        let slot = self.layout.drop_slot(x, view);
        let edge = match self.layout.column_x(slot, view) {
            Some(edge) => edge,
            None => slot
                .checked_sub(1)
                .and_then(|last| self.layout.column_end(last, view))
                .unwrap_or_else(|| self.layout.gutter_width()),
        };
        let bottom = self
            .layout
            .row_y(self.layout.rows, view)
            .clamp(m.header_height, self.size.height);
        frame.fill_rectangle(
            Point::new(edge - 1.0, 0.0),
            Size::new(2.0, bottom),
            t.accent,
        );
        let (Some(col), Some(place)) = (self.grid.columns.get(column), self.grid.place(column))
        else {
            return;
        };
        let w = self.layout.widths.get(place).copied().unwrap_or(0.0);
        let ghost = Rectangle::new(
            Point::new(x - w / 2.0, 4.0),
            Size::new(w, m.header_height - 8.0),
        );
        let path = Path::rounded_rectangle(ghost.position(), ghost.size(), 4.0.into());
        frame.fill(&path, with_alpha(t.bg_raised, 0.92));
        frame.stroke(
            &path,
            canvas::Stroke::default()
                .with_color(t.accent)
                .with_width(1.0),
        );
        frame.fill_text(Text {
            content: ellipsize(
                &col.name,
                max_chars(w - 2.0 * m.cell_padding, fonts::BODY * 0.95),
            )
            .into_owned(),
            position: Point::new(ghost.x + m.cell_padding, ghost.center_y()),
            color: t.text,
            size: fonts::BODY.into(),
            font: fonts::UI_MEDIUM,
            align_y: Vertical::Center,
            ..Text::default()
        });
    }

    fn body(&self, frame: &mut Frame, gutter: f32, header: f32) {
        let t = *self.t();
        let view = self.grid.view;
        let rh = self.layout.metrics.row_height;
        #[allow(clippy::cast_possible_truncation, reason = "row height is small")]
        let rh32 = rh as f32;
        let width = self.size.width;
        let columns = self.on_screen();
        let hover_row = match self.state.hover {
            Some(Hit::Cell(r, _) | Hit::Gutter(r)) => Some(r),
            _ => None,
        };

        // The selected column is tinted over the row stripes, so it reads as
        // one even band.
        let selected = self.grid.selected.and_then(|sel| self.span(sel));
        for row in self.layout.visible_rows(view) {
            let y = self.layout.row_y(row, view);
            if row % 2 == 1 {
                frame.fill_rectangle(Point::new(gutter, y), Size::new(width, rh32), t.bg_stripe);
            }
            if hover_row == Some(row) {
                frame.fill_rectangle(
                    Point::new(gutter, y),
                    Size::new(width, rh32),
                    with_alpha(t.bg_hover, 0.8),
                );
            }
            if let Some((x, w)) = selected {
                frame.fill_rectangle(Point::new(x, y), Size::new(w, rh32), t.accent_soft);
            }
            // Text ignores clip regions, so a row cut off by an edge
            // shows only its background; scrolling reveals its values.
            if !self.text_fits(y) {
                continue;
            }
            let cells = self.grid.page.row(row);
            for &(d, x, w) in &columns {
                let c = self.shown[d];
                let (left, right) = self.region(d);
                // Text is not clipped by the renderer, so draw it only inside
                // the visible part of the cell.
                let Some((vx, vw)) = visible_span(x, w, left, right) else {
                    continue;
                };
                let area = Rectangle::new(Point::new(vx, y), Size::new(vw, rh32));
                match cells {
                    Some(cells) => {
                        let value = cells.get(c).and_then(Option::as_deref);
                        self.cell(frame, value, self.grid.columns.get(c), area);
                    }
                    None => self.placeholder(frame, (row, c), area),
                }
            }
        }
        self.separators(frame, &columns, header);
        self.current_cell(frame);
    }

    /// The current cell: a deeper tint and an accent outline, over the
    /// separators.
    fn current_cell(&self, frame: &mut Frame) {
        let Some((row, col)) = self.grid.cell else {
            return;
        };
        let Some((x, w)) = self.span(col) else {
            return;
        };
        let t = *self.t();
        #[allow(clippy::cast_possible_truncation, reason = "row height is small")]
        let rh = self.layout.metrics.row_height as f32;
        let y = self.layout.row_y(row, self.grid.view);
        let area = Rectangle::new(Point::new(x, y), Size::new(w - 1.0, rh));
        frame.fill_rectangle(area.position(), area.size(), with_alpha(t.accent, 0.18));
        frame.stroke(
            &Path::rectangle(
                Point::new(area.x + 0.5, area.y + 0.5),
                Size::new(area.width - 1.0, area.height - 1.0),
            ),
            canvas::Stroke::default()
                .with_color(t.accent)
                .with_width(1.0),
        );
    }

    /// Column separators down to the last row, and a note when there are no
    /// rows at all.
    fn separators(&self, frame: &mut Frame, columns: &[(usize, f32, f32)], header: f32) {
        let t = *self.t();
        let view = self.grid.view;
        let gutter = self.layout.gutter_width();
        let width = self.size.width;
        #[allow(clippy::cast_possible_truncation, reason = "row height is small")]
        let rh32 = self.layout.metrics.row_height as f32;
        let bottom = self
            .layout
            .row_y(self.layout.rows, view)
            .clamp(header, self.size.height);
        for &(d, x, w) in columns {
            let (left, _) = self.region(d);
            if x + w - 1.0 < left {
                continue;
            }
            frame.fill_rectangle(
                Point::new(x + w - 1.0, header),
                Size::new(1.0, bottom - header),
                with_alpha(t.border, 0.55),
            );
        }
        if self.layout.rows == 0 {
            let m = self.layout.metrics;
            frame.fill_text(Text {
                content: "No rows".to_owned(),
                position: Point::new(gutter + (width - gutter) / 2.0, header + rh32 * 1.5),
                color: t.text_faint,
                size: m.cell_text.into(),
                font: fonts::UI,
                align_x: TextAlign::Center,
                align_y: Vertical::Center,
                ..Text::default()
            });
        }
    }

    /// Whether the text of a row starting at `y` lies wholly between the
    /// header and the bottom edge. Text draws above every fill, so the
    /// header's background cannot hide a row scrolled partly under it.
    fn text_fits(&self, y: f32) -> bool {
        let m = self.layout.metrics;
        let middle = y + row_center(m);
        middle - m.cell_text / 2.0 >= m.header_height
            && middle + m.cell_text / 2.0 <= self.size.height
    }

    fn cell(
        &self,
        frame: &mut Frame,
        value: Option<&str>,
        column: Option<&Column>,
        area: Rectangle,
    ) {
        let tokens = self.t();
        let metrics = self.layout.metrics;
        let numeric = column.is_some_and(|c| c.kind.is_numeric());
        let (content, color) = value.map_or(("null", tokens.text_faint), |v| (v, tokens.text));
        let max_chars = max_chars(area.width - 2.0 * metrics.cell_padding, metrics.cell_text);
        let (px, align) = if numeric && value.is_some() {
            (area.x + area.width - metrics.cell_padding, TextAlign::Right)
        } else {
            (area.x + metrics.cell_padding, TextAlign::Left)
        };
        let m = metrics;
        frame.fill_text(Text {
            content: ellipsize(content, max_chars).into_owned(),
            position: Point::new(px, area.y + row_center(m)),
            color,
            size: m.cell_text.into(),
            font: fonts::MONO,
            align_x: align,
            align_y: Vertical::Center,
            ..Text::default()
        });
    }

    fn placeholder(&self, frame: &mut Frame, (row, col): (u64, usize), area: Rectangle) {
        // Deterministic pseudo-random widths so loading rows look organic.
        let seed = row.wrapping_mul(0x9E37_79B9_7F4A_7C15)
            ^ (col as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        #[allow(clippy::cast_precision_loss, reason = "a fraction in [0.35, 0.85)")]
        let frac = 0.35 + (seed % 50) as f32 / 100.0;
        let metrics = self.layout.metrics;
        let bar = Path::rounded_rectangle(
            Point::new(
                area.x + metrics.cell_padding,
                area.y + row_center(metrics) - 4.0,
            ),
            Size::new((area.width - 2.0 * metrics.cell_padding) * frac, 8.0),
            4.0.into(),
        );
        frame.fill(&bar, self.t().bg_hover);
    }

    fn gutter(&self, frame: &mut Frame, gutter: f32) {
        let t = *self.t();
        let m = self.layout.metrics;
        let h = self.size.height;
        frame.fill_rectangle(Point::ORIGIN, Size::new(gutter, h), t.bg_panel);
        frame.fill_rectangle(Point::new(gutter - 1.0, 0.0), Size::new(1.0, h), t.border);
        for row in self.layout.visible_rows(self.grid.view) {
            let y = self.layout.row_y(row, self.grid.view);
            if !self.text_fits(y) {
                continue;
            }
            frame.fill_text(Text {
                content: (row + 1).to_string(),
                position: Point::new(gutter - m.cell_padding, y + row_center(m)),
                color: t.text_faint,
                size: (m.cell_text - 1.0).into(),
                font: fonts::MONO,
                align_x: TextAlign::Right,
                align_y: Vertical::Center,
                ..Text::default()
            });
        }
    }

    fn header(&self, frame: &mut Frame, gutter: f32) {
        let t = *self.t();
        let m = self.layout.metrics;
        let w_total = self.size.width;
        frame.fill_rectangle(
            Point::ORIGIN,
            Size::new(w_total, m.header_height),
            t.bg_panel,
        );
        let frozen = self.layout.frozen;
        for (d, x, w) in self.on_screen() {
            if d == 0 && frozen > 0 {
                // The scrolling headers stop at the frozen ones.
                let width = self.layout.scroll_left() - gutter;
                frame.fill_rectangle(
                    Point::new(gutter, 0.0),
                    Size::new(width, m.header_height),
                    t.bg_panel,
                );
            }
            let c = self.shown[d];
            if let Some(col) = self.grid.columns.get(c) {
                self.header_cell(frame, c, col, (x, w), self.region(d));
            }
        }
        frame.fill_rectangle(
            Point::new(0.0, m.header_height - 1.0),
            Size::new(w_total, 1.0),
            t.border,
        );
    }

    fn header_cell(
        &self,
        frame: &mut Frame,
        index: usize,
        col: &Column,
        (x, w): (f32, f32),
        (left, right): (f32, f32),
    ) {
        let tokens = *self.t();
        let metrics = self.layout.metrics;
        if self.grid.selected == Some(index) {
            frame.fill_rectangle(
                Point::new(x, 0.0),
                Size::new(w, metrics.header_height),
                tokens.accent_soft,
            );
            frame.fill_rectangle(
                Point::new(x, metrics.header_height - 2.0),
                Size::new(w, 2.0),
                tokens.accent,
            );
        } else if self.state.hover == Some(Hit::Header(index)) {
            frame.fill_rectangle(
                Point::new(x, 0.0),
                Size::new(w, metrics.header_height),
                tokens.bg_hover,
            );
        }
        frame.fill_rectangle(
            Point::new(x + w - 1.0, 8.0),
            Size::new(1.0, metrics.header_height - 16.0),
            tokens.border,
        );
        let Some((x, w)) = visible_span(x, w, left, right) else {
            return;
        };
        frame.fill_text(Text {
            content: Icon::for_kind(col.kind).codepoint().to_string(),
            position: Point::new(x + metrics.cell_padding, 15.0),
            color: tokens.text_faint,
            size: 12.0.into(),
            font: fonts::ICONS,
            align_y: Vertical::Center,
            ..Text::default()
        });
        let sort_room = self.sort_button(frame, index, (x, w));
        let name_chars = max_chars(
            w - 2.0 * metrics.cell_padding - 18.0 - sort_room,
            fonts::BODY * 0.95,
        );
        frame.fill_text(Text {
            content: ellipsize(&col.name, name_chars).into_owned(),
            position: Point::new(x + metrics.cell_padding + 18.0, 15.0),
            color: tokens.text,
            size: fonts::BODY.into(),
            font: fonts::UI_MEDIUM,
            align_y: Vertical::Center,
            ..Text::default()
        });
        frame.fill_text(Text {
            content: ellipsize(
                &col.dtype,
                max_chars(w - 2.0 * metrics.cell_padding, fonts::SMALL * 0.9),
            )
            .into_owned(),
            position: Point::new(x + metrics.cell_padding, 33.0),
            color: tokens.text_faint,
            size: fonts::SMALL.into(),
            font: fonts::UI,
            align_y: Vertical::Center,
            ..Text::default()
        });
    }

    /// Draws the sort arrow of column `index` ending at `x + w`: the
    /// direction when sorted, a faint hint on hover. Returns the width the
    /// column name must leave free.
    fn sort_button(&self, frame: &mut Frame, index: usize, (x, w): (f32, f32)) -> f32 {
        let tokens = *self.t();
        let sorted = self.grid.sort.filter(|(c, _)| *c == index).map(|(_, o)| o);
        let hovered = self.state.hover == Some(Hit::Header(index));
        let (icon, color) = match sorted {
            Some(SortOrder::Ascending) => (Icon::ArrowUp, tokens.accent),
            Some(SortOrder::Descending) => (Icon::ArrowDown, tokens.accent),
            None if hovered && self.grid.on_sort.is_some() => (
                Icon::ArrowUpDown,
                if self.state.on_sort {
                    tokens.text
                } else {
                    tokens.text_faint
                },
            ),
            None => {
                return if self.grid.on_sort.is_some() {
                    SORT_ROOM
                } else {
                    0.0
                };
            }
        };
        let center = Point::new(x + w - SORT_ZONE / 2.0 - 2.0, 15.0);
        if self.state.on_sort && hovered {
            frame.fill(
                &Path::rounded_rectangle(
                    Point::new(center.x - 10.0, center.y - 10.0),
                    Size::new(20.0, 20.0),
                    4.0.into(),
                ),
                with_alpha(tokens.text, 0.1),
            );
        }
        frame.fill_text(Text {
            content: icon.codepoint().to_string(),
            position: center,
            color,
            size: 12.0.into(),
            font: fonts::ICONS,
            align_x: TextAlign::Center,
            align_y: Vertical::Center,
            ..Text::default()
        });
        SORT_ROOM
    }

    fn corner(&self, frame: &mut Frame, gutter: f32, header: f32) {
        let t = self.t();
        frame.fill_rectangle(Point::ORIGIN, Size::new(gutter, header), t.bg_panel);
        frame.fill_rectangle(
            Point::new(0.0, header - 1.0),
            Size::new(gutter, 1.0),
            t.border,
        );
        frame.fill_rectangle(
            Point::new(gutter - 1.0, 0.0),
            Size::new(1.0, header),
            t.border,
        );
    }

    fn round_corners(&self, frame: &mut Frame) {
        let Some((r, outside)) = self.grid.corners else {
            return;
        };
        let (w, h) = (self.size.width, self.size.height);
        for (corner, start, end) in [
            (Point::new(0.0, h), Point::new(0.0, h - r), Point::new(r, h)),
            (Point::new(w, h), Point::new(w - r, h), Point::new(w, h - r)),
        ] {
            let mask = Path::new(|p| {
                p.move_to(corner);
                p.line_to(start);
                p.arc_to(corner, end, r);
                p.close();
            });
            frame.fill(&mask, outside);
        }
    }

    fn scrollbar(&self, frame: &mut Frame) {
        let Some((top, height)) = self.layout.vertical_thumb(self.grid.view) else {
            return;
        };
        let active =
            self.state.dragging.is_some() || self.state.hover == Some(Hit::VerticalScrollbar);
        let (width, alpha) = if active { (8.0, 0.75) } else { (5.0, 0.45) };
        let thumb = Path::rounded_rectangle(
            Point::new(self.size.width - width - 3.0, top + 2.0),
            Size::new(width, height - 4.0),
            (width / 2.0).into(),
        );
        frame.fill(&thumb, with_alpha(self.t().text_faint, alpha));
    }
}

/// The part of `[x, x + w)` inside `[left, right)`, if wide enough to hold
/// any text.
fn visible_span(x: f32, w: f32, left: f32, right: f32) -> Option<(f32, f32)> {
    let start = x.max(left);
    let end = (x + w).min(right);
    (end - start >= 24.0).then_some((start, end - start))
}

fn row_center(m: Metrics) -> f32 {
    #[allow(clippy::cast_possible_truncation, reason = "row height is small")]
    let rh = m.row_height as f32;
    rh / 2.0
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped non-negative; widths are at most a few thousand pixels"
)]
fn max_chars(width: f32, font_size: f32) -> usize {
    // A little slack: a column sized for n characters must fit n, though
    // its drawn width, (x + w) - x, can come out a hair under w.
    (width / (font_size * fonts::MONO_ADVANCE) + 1e-3).max(0.0) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_column_fits_the_value_it_was_sized_for() {
        let m = Metrics::default();
        let columns = [Column {
            name: "borough".into(),
            dtype: "str".into(),
            kind: dataworks_data::ColumnKind::Text,
        }];
        for value in ["Staten Island", "Manhattan", "x"] {
            let page = Page {
                offset: 0,
                rows: vec![vec![Some(value.into())]],
            };
            let w = auto_widths(&columns, &page, m)[0];
            // Wherever the column sits: its drawn width is (x + w) - x.
            for i in 0..200_u8 {
                let x = 40.0 + f32::from(i) * 13.37;
                let (_, vw) = visible_span(x, w, 0.0, 10_000.0).unwrap();
                let fits = max_chars(vw - 2.0 * m.cell_padding, m.cell_text);
                assert!(fits >= value.chars().count(), "{value} at {x}: {fits}");
            }
        }
    }

    #[test]
    fn spans_clamp_to_viewport() {
        assert_eq!(
            visible_span(0.0, 100.0, 50.0, 500.0),
            Some((50.0, 50.0)),
            "cut on the left"
        );
        assert_eq!(
            visible_span(450.0, 100.0, 50.0, 500.0),
            Some((450.0, 50.0)),
            "cut on the right"
        );
        assert_eq!(
            visible_span(100.0, 100.0, 50.0, 500.0),
            Some((100.0, 100.0)),
            "fully visible"
        );
        assert_eq!(
            visible_span(490.0, 100.0, 50.0, 500.0),
            None,
            "too thin for text"
        );
        assert_eq!(max_chars(76.0, 12.5), 10, "monospace fit");
        assert_eq!(max_chars(-5.0, 12.5), 0, "negative width");
    }
}
