// SPDX-License-Identifier: Apache-2.0
//! The code editor widget: a view of a [`dataworks_editor::Editor`].
//!
//! It draws only the rows on screen, on a monospace grid: the gutter with
//! line numbers and fold markers, the current lines, selections, the
//! highlighted text and every caret. Input becomes editor [`Action`]s the
//! app applies; scrolling changes the editor's view directly, since it is
//! only a position. Keys follow the JetBrains keymaps ([`keys`]).

pub mod keys;
mod paint;

use std::ops::Range;

use dataworks_editor::{Action, Click, Editor, Tag};
use iced::advanced::clipboard::{self, Clipboard};
use iced::advanced::input_method::{self, InputMethod};
use iced::advanced::layout::{self, Layout};
use iced::advanced::mouse;
use iced::advanced::widget::{self, Widget, operation, tree};
use iced::advanced::{Shell, renderer, text};
use iced::keyboard;
use iced::time::{Duration, Instant};
use iced::window;
use iced::{Color, Element, Event, Font, Length, Point, Rectangle, Size, Vector};

use crate::fonts;
use crate::motion::{self, Tween};
use crate::theme::{Syntax, Tokens, mix, with_alpha};
pub use keys::{Command, Press};

/// What the app does with a key press before the editor sees it.
#[derive(Debug, Clone)]
pub enum Binding<Message> {
    /// The editor's own handling.
    Default,
    /// Sends `Message` instead.
    Custom(Message),
    /// Leaves the key alone, for the app's own shortcuts.
    Ignore,
}

/// The editor's colors.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Palette {
    /// Plain code.
    pub text: Color,
    /// Code colors.
    pub syntax: Syntax,
    /// Line numbers.
    pub line_number: Color,
    /// The caret line's number.
    pub line_number_current: Color,
    /// Behind the caret lines.
    pub current_line: Color,
    /// Behind selected text.
    pub selection: Color,
    /// The carets.
    pub caret: Color,
    /// Fold markers and the folded-text placeholder.
    pub fold: Color,
    /// Behind the folded-text placeholder.
    pub fold_background: Color,
    /// Indent guides.
    pub guide: Color,
    /// The guide of the caret's block.
    pub guide_active: Color,
    /// The wavy line under problems.
    pub problem: Color,
    /// Cell run markers.
    pub run: Color,
    /// The line between cells.
    pub separator: Color,
    /// Behind the bracket at the caret and the one matching it.
    pub bracket: Color,
    /// Behind what the find bar found.
    pub found: Color,
}

impl Palette {
    /// The palette for `t`.
    #[must_use]
    pub fn new(t: Tokens) -> Self {
        Self {
            text: t.text,
            syntax: t.syntax(),
            line_number: t.text_faint,
            line_number_current: t.text_dim,
            current_line: with_alpha(t.text, 0.04),
            selection: t.accent_soft,
            caret: t.text,
            fold: t.text_dim,
            fold_background: mix(t.bg_base, t.text, 0.08),
            guide: with_alpha(t.text, 0.08),
            guide_active: with_alpha(t.text, 0.24),
            problem: t.warning,
            run: t.success,
            separator: t.border,
            bracket: mix(t.bg_base, t.accent, 0.3),
            found: with_alpha(t.warning, 0.32),
        }
    }

    /// The color of code tagged `tag`.
    #[must_use]
    pub const fn color(&self, tag: Tag) -> Color {
        let s = &self.syntax;
        match tag {
            Tag::Keyword => s.keyword,
            Tag::String => s.string,
            Tag::Escape => s.escape,
            Tag::Number => s.number,
            Tag::Constant | Tag::Property => s.constant,
            Tag::Comment => s.comment,
            Tag::Function => s.function,
            Tag::Builtin => s.builtin,
            Tag::Type => s.kind,
            Tag::Operator | Tag::Parameter | Tag::Punctuation => self.text,
        }
    }
}

/// Sizes of the editor's grid.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Metrics {
    /// The text size.
    pub size: f32,
    /// The height of a row.
    pub line_height: f32,
    /// Space above the first row.
    pub padding_top: f32,
    /// Whether to show the gutter.
    pub gutter: bool,
}

impl Default for Metrics {
    fn default() -> Self {
        Self {
            size: fonts::BODY,
            line_height: (fonts::BODY * 1.6).round(),
            padding_top: 6.0,
            gutter: true,
        }
    }
}

/// Space before the line numbers.
const GUTTER_LEFT: f32 = 12.0;
/// Space between the line numbers and the fold markers.
const NUMBER_GAP: f32 = 8.0;
/// The fold marker column.
const FOLD_WIDTH: f32 = 14.0;
/// Space between the gutter and the text.
const TEXT_GAP: f32 = 8.0;
/// Space before the text without a gutter.
const NO_GUTTER: f32 = 8.0;
/// Caret width.
const CARET_WIDTH: f32 = 2.0;
/// Rows scrolled per wheel notch.
const WHEEL_ROWS: f32 = 3.0;
/// How long the caret stays shown, then hidden.
const BLINK: Duration = Duration::from_millis(500);

/// Where things are, for one layout.
#[derive(Debug, Clone, Copy)]
struct Grid {
    bounds: Rectangle,
    cell: f32,
    line: f32,
    top: f32,
    numbers_x: f32,
    digits: usize,
    fold_x: f32,
    text_x: f32,
    gutter: bool,
}

impl Grid {
    fn new(bounds: Rectangle, metrics: Metrics, lines: usize) -> Self {
        let cell = metrics.size * fonts::MONO_ADVANCE;
        let digits = lines.to_string().len().max(2);
        let numbers_x = bounds.x + GUTTER_LEFT;
        #[allow(clippy::cast_precision_loss, reason = "a handful of digits")]
        let fold_x = numbers_x + digits as f32 * cell + NUMBER_GAP;
        let text_x = if metrics.gutter {
            fold_x + FOLD_WIDTH + TEXT_GAP
        } else {
            bounds.x + NO_GUTTER
        };
        Self {
            bounds,
            cell,
            line: metrics.line_height,
            top: bounds.y + metrics.padding_top,
            numbers_x,
            digits,
            fold_x,
            text_x,
            gutter: metrics.gutter,
        }
    }

    /// The rows and columns that fit.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "non-negative and small"
    )]
    fn fits(&self) -> (usize, usize) {
        let rows = ((self.bounds.y + self.bounds.height - self.top) / self.line)
            .floor()
            .max(1.0);
        let columns = ((self.bounds.x + self.bounds.width - self.text_x) / self.cell)
            .floor()
            .max(1.0);
        (rows as usize, columns as usize)
    }

    /// The display row and the nearest column boundary at `p`, from the view's
    /// `top` row and `left` column.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to non-negative first"
    )]
    fn at(&self, p: Point, top: usize, left: usize) -> (usize, usize) {
        let row = ((p.y - self.top) / self.line).floor();
        let row = if row < 0.0 {
            top.saturating_sub(1)
        } else {
            top + row as usize
        };
        let column = ((p.x - self.text_x) / self.cell).round().max(0.0) as usize;
        (row, left + column)
    }

    /// The display row and column of the character cell under `p`, if `p`
    /// is on the text.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "checked non-negative"
    )]
    fn cell_under(&self, p: Point, top: usize, left: usize) -> Option<(usize, usize)> {
        let row = ((p.y - self.top) / self.line).floor();
        let column = ((p.x - self.text_x) / self.cell).floor();
        (row >= 0.0 && column >= 0.0).then(|| (top + row as usize, left + column as usize))
    }

    fn in_gutter(&self, p: Point) -> bool {
        self.gutter && p.x < self.text_x - TEXT_GAP / 2.0
    }

    fn in_fold_column(&self, p: Point) -> bool {
        self.gutter && p.x >= self.fold_x && p.x < self.fold_x + FOLD_WIDTH
    }
}

/// The top-left corner of character `column` of `line` in an editor laid
/// out with `metrics`, from the widget's own top-left, as scrolled now.
/// Popups such as completion place themselves with it.
#[must_use]
#[allow(clippy::cast_precision_loss, reason = "screen positions")]
pub fn cell_origin(editor: &Editor, metrics: Metrics, line: usize, column: usize) -> Point {
    let grid = Grid::new(
        Rectangle::with_size(Size::INFINITE),
        metrics,
        editor.line_count(),
    );
    let x = dataworks_editor::text::display_column(
        editor.rope().line(line.min(editor.line_count() - 1)),
        column,
    );
    let row = editor.folds().row_of(line);
    Point::new(
        grid.text_x + (x as f32 - editor.view.left() as f32) * grid.cell,
        grid.top + (row as f32 - editor.view.top() as f32) * grid.line,
    )
}

/// The caret blink, while focused.
#[derive(Debug, Clone, Copy)]
struct Focus {
    since: Instant,
    now: Instant,
    window_focused: bool,
}

impl Focus {
    fn now() -> Self {
        let now = Instant::now();
        Self {
            since: now,
            now,
            window_focused: true,
        }
    }

    /// How opaque the carets are now, `0..=1`.
    fn caret_alpha(&self, smooth: bool) -> f32 {
        if !self.window_focused {
            return 0.0;
        }
        blink(self.now - self.since, smooth).0
    }
}

/// How long a smooth caret takes to fade out or in.
const BLINK_FADE: Duration = Duration::from_millis(150);

/// The caret's opacity `elapsed` after it was last placed, and how long it
/// stays at that opacity (zero while fading, so every frame is drawn).
///
/// A smooth caret, as in JetBrains IDEs, stays on for a blink, fades out,
/// stays off, then fades back in, all in two blinks; otherwise it is on for
/// a blink and off for the next.
fn blink(elapsed: Duration, smooth: bool) -> (f32, Duration) {
    let period = 2 * BLINK;
    let nanos = elapsed.as_nanos() % period.as_nanos();
    let at = Duration::from_nanos(u64::try_from(nanos).unwrap_or(0));
    if !smooth {
        return if at < BLINK {
            (1.0, BLINK.saturating_sub(at))
        } else {
            (0.0, period.saturating_sub(at))
        };
    }
    let off_start = BLINK + BLINK_FADE;
    let fade_in = period.saturating_sub(BLINK_FADE);
    let eased = |t: Duration| {
        #[allow(clippy::cast_possible_truncation, reason = "0..=1")]
        let x = (t.as_secs_f64() / BLINK_FADE.as_secs_f64()).clamp(0.0, 1.0) as f32;
        // Smoothstep: no jolt at either end.
        x * x * (3.0 - 2.0 * x)
    };
    if at < BLINK {
        (1.0, BLINK.saturating_sub(at))
    } else if at < off_start {
        (1.0 - eased(at.saturating_sub(BLINK)), Duration::ZERO)
    } else if at < fade_in {
        (0.0, fade_in.saturating_sub(at))
    } else {
        (eased(at.saturating_sub(fade_in)), Duration::ZERO)
    }
}

/// The widget's own state.
#[derive(Debug, Default)]
struct State {
    focus: Option<Focus>,
    last_click: Option<mouse::Click>,
    dragging: bool,
    preedit: Option<input_method::Preedit>,
    /// Wheel movement not yet a whole row or column.
    partial: Vector,
    /// The word under the pointer.
    hover: Option<Range<usize>>,
    modifiers: keyboard::Modifiers,
    /// The text gliding to where a wheel scroll put it.
    glide: Option<Glide>,
    /// The matching brackets last found, for the revision and caret they
    /// were found at.
    brackets: std::cell::Cell<Option<Brackets>>,
}

/// Matching brackets found for one revision and caret.
#[derive(Debug, Clone, Copy)]
struct Brackets {
    revision: u64,
    caret: usize,
    found: Option<(usize, usize)>,
}

/// A wheel scroll in motion: the view's top row has already moved, and the
/// text is drawn `offset` rows from it, easing to zero.
#[derive(Debug, Clone, Copy)]
struct Glide {
    offset: Tween,
    /// The top row the glide ends at; if the view moved some other way, the
    /// glide is dropped.
    top: usize,
}

impl State {
    /// The bracket at the primary caret and its match, found again only
    /// when the text or the caret moved.
    fn brackets_of(&self, editor: &Editor) -> Option<(usize, usize)> {
        let revision = editor.revision();
        let caret = editor.selections().primary().head;
        if let Some(b) = self.brackets.get()
            && b.revision == revision
            && b.caret == caret
        {
            return b.found;
        }
        let found = if self.focus.is_some() {
            editor.matching_brackets()
        } else {
            None
        };
        self.brackets.set(Some(Brackets {
            revision,
            caret,
            found,
        }));
        found
    }

    /// How many rows from the view's `top` the text is drawn at `now`.
    #[allow(clippy::cast_possible_truncation, reason = "a few rows")]
    fn glide_offset(&self, top: usize, now: Instant) -> f32 {
        self.glide
            .filter(|g| g.top == top)
            .map_or(0.0, |g| g.offset.value(now) as f32)
    }

    /// Glides from where the text is drawn now, as the view's top row
    /// moves from `before` to `after`.
    #[allow(clippy::cast_precision_loss, reason = "screen rows")]
    fn glide(&mut self, before: usize, after: usize, now: Instant) {
        if before == after {
            return;
        }
        let from = f64::from(self.glide_offset(before, now)) + before as f64 - after as f64;
        let mut offset = Tween::settled(from, now);
        offset.go(0.0, now, motion::STANDARD);
        self.glide = Some(Glide { offset, top: after });
    }

    fn is_gliding(&self, now: Instant) -> bool {
        self.glide.is_some_and(|g| g.offset.is_animating(now))
    }
}

impl operation::Focusable for State {
    fn is_focused(&self) -> bool {
        self.focus.is_some()
    }

    fn focus(&mut self) {
        self.focus = Some(Focus::now());
    }

    fn unfocus(&mut self) {
        self.focus = None;
        self.dragging = false;
    }
}

/// The app's look at key presses before the editor's own handling.
type KeyBinding<'a, Message> = Box<dyn Fn(Press<'_>) -> Binding<Message> + 'a>;

/// Makes a message from the line of a cell whose run marker was clicked.
type OnRunCell<'a, Message> = Box<dyn Fn(usize) -> Message + 'a>;

/// Makes a message from the word under the pointer.
type OnHover<'a, Message> = Box<dyn Fn(Option<Range<usize>>) -> Message + 'a>;

/// Makes a message from a zoom: wheel notches, positive to enlarge.
type OnZoom<'a, Message> = Box<dyn Fn(f32) -> Message + 'a>;

/// Wheel movement in pixels that counts as one notch (trackpads).
const PIXELS_PER_NOTCH: f32 = 50.0;

/// A code editor showing `editor`.
pub struct CodeEditor<'a, Message> {
    editor: &'a Editor,
    on_action: Box<dyn Fn(Action) -> Message + 'a>,
    key_binding: Option<KeyBinding<'a, Message>>,
    on_hover: Option<OnHover<'a, Message>>,
    problems: Vec<Range<usize>>,
    found: Vec<Range<usize>>,
    cells: Vec<usize>,
    on_run_cell: Option<OnRunCell<'a, Message>>,
    on_zoom: Option<OnZoom<'a, Message>>,
    id: Option<widget::Id>,
    palette: Palette,
    metrics: Metrics,
    font: Font,
    width: Length,
    height: Length,
    motion: bool,
}

impl<'a, Message> CodeEditor<'a, Message> {
    /// A view of `editor` that sends actions through `on_action`.
    pub fn new(editor: &'a Editor, on_action: impl Fn(Action) -> Message + 'a) -> Self {
        Self {
            editor,
            on_action: Box::new(on_action),
            key_binding: None,
            on_hover: None,
            problems: Vec::new(),
            found: Vec::new(),
            cells: Vec::new(),
            on_run_cell: None,
            on_zoom: None,
            id: None,
            palette: Palette::new(Tokens::DARK),
            metrics: Metrics::default(),
            font: fonts::MONO,
            motion: true,
            width: Length::Fill,
            height: Length::Fill,
        }
    }

    /// Sets the id, to focus it by.
    #[must_use]
    pub fn id(mut self, id: impl Into<widget::Id>) -> Self {
        self.id = Some(id.into());
        self
    }

    /// Lets the app see key presses first.
    #[must_use]
    pub fn key_binding(mut self, f: impl Fn(Press<'_>) -> Binding<Message> + 'a) -> Self {
        self.key_binding = Some(Box::new(f));
        self
    }

    /// Message produced when the pointer moves onto a word, with its
    /// characters, or off it.
    #[must_use]
    pub fn on_hover(mut self, f: impl Fn(Option<Range<usize>>) -> Message + 'a) -> Self {
        self.on_hover = Some(Box::new(f));
        self
    }

    /// Underlines `problems`, characters of the text in order of start.
    #[must_use]
    pub fn problems(mut self, problems: Vec<Range<usize>>) -> Self {
        self.problems = problems;
        self
    }

    /// Lights `found`, characters of the text in order of start, as
    /// JetBrains IDEs light what the find bar matched.
    #[must_use]
    pub fn found(mut self, found: Vec<Range<usize>>) -> Self {
        self.found = found;
        self
    }

    /// Marks cells starting on `lines` (in order): a run marker in the
    /// gutter that sends `on_run` with the line, and a line above each.
    #[must_use]
    pub fn cells(mut self, lines: Vec<usize>, on_run: impl Fn(usize) -> Message + 'a) -> Self {
        self.cells = lines;
        self.on_run_cell = Some(Box::new(on_run));
        self
    }

    /// Message produced by Ctrl+wheel (Cmd+wheel on macOS) with the
    /// notches turned, positive away from the user; without it the wheel
    /// scrolls whatever the modifiers.
    #[must_use]
    pub fn on_zoom(mut self, f: impl Fn(f32) -> Message + 'a) -> Self {
        self.on_zoom = Some(Box::new(f));
        self
    }

    /// Sets the colors.
    #[must_use]
    pub const fn palette(mut self, palette: &Palette) -> Self {
        self.palette = *palette;
        self
    }

    /// Sets the sizes.
    #[must_use]
    pub const fn metrics(mut self, metrics: Metrics) -> Self {
        self.metrics = metrics;
        self
    }

    /// Whether the caret fades as it blinks and the wheel glides; off under
    /// reduced motion.
    #[must_use]
    pub const fn motion(mut self, on: bool) -> Self {
        self.motion = on;
        self
    }

    /// Sets the height.
    #[must_use]
    pub fn height(mut self, height: impl Into<Length>) -> Self {
        self.height = height.into();
        self
    }

    fn grid(&self, bounds: Rectangle) -> Grid {
        Grid::new(bounds, self.metrics, self.editor.line_count())
    }

    /// Fits the view to `bounds` and scrolls to the caret if it moved.
    fn fit(&self, bounds: Rectangle) {
        let (rows, columns) = self.grid(bounds).fits();
        self.editor.view.resize(rows, columns);
        self.editor.follow();
    }

    /// A left press: runs a cell from its gutter mark, folds, or places the
    /// caret.
    fn pressed(
        &self,
        state: &mut State,
        grid: &Grid,
        bounds: Rectangle,
        cursor: mouse::Cursor,
        shell: &mut Shell<'_, Message>,
    ) {
        let Some(p) = cursor.position_over(bounds) else {
            if state.focus.is_some() {
                state.focus = None;
                shell.request_redraw();
            }
            return;
        };
        state.focus = Some(Focus::now());
        let (row, column) = grid.at(p, self.editor.view.top(), self.editor.view.left());
        let row = row.min(self.editor.rows().saturating_sub(1));
        let line = self.editor.folds().line_of(row);
        if grid.in_fold_column(p)
            && self.cells.binary_search(&line).is_ok()
            && let Some(on_run) = &self.on_run_cell
        {
            shell.publish(on_run(line));
            shell.capture_event();
            return;
        }
        let click = mouse::Click::new(p, mouse::Button::Left, state.last_click);
        state.last_click = Some(click);
        let action = if grid.in_fold_column(p)
            && (self.editor.folds().is_folded(line)
                || dataworks_editor::foldable(self.editor.rope(), line))
        {
            Action::ToggleFold(line)
        } else {
            state.dragging = true;
            let kind = if grid.in_gutter(p) {
                Click::Line
            } else {
                match click.kind() {
                    mouse::click::Kind::Single => Click::Caret,
                    mouse::click::Kind::Double => Click::Word,
                    mouse::click::Kind::Triple => Click::Line,
                }
            };
            let modifiers = state.modifiers;
            Action::Click {
                row,
                column,
                kind,
                extend: modifiers.shift() && !modifiers.alt(),
                add: modifiers.shift() && modifiers.alt(),
            }
        };
        shell.publish((self.on_action)(action));
        shell.capture_event();
    }

    fn mouse(
        &self,
        state: &mut State,
        event: &mouse::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
        shell: &mut Shell<'_, Message>,
    ) {
        let grid = self.grid(bounds);
        let view = &self.editor.view;
        match event {
            mouse::Event::ButtonPressed(mouse::Button::Left) => {
                self.pressed(state, &grid, bounds, cursor, shell);
            }
            // As in JetBrains IDEs: a right click outside the selection
            // moves the caret there first; the menu is opened above.
            mouse::Event::ButtonPressed(mouse::Button::Right) => {
                let Some(p) = cursor.position_over(bounds) else {
                    return;
                };
                state.focus = Some(Focus::now());
                let (row, column) = grid.at(p, view.top(), view.left());
                if !grid.in_gutter(p) && !self.editor.in_selection(row, column) {
                    shell.publish((self.on_action)(Action::Click {
                        row,
                        column,
                        kind: Click::Caret,
                        extend: false,
                        add: false,
                    }));
                }
            }
            mouse::Event::CursorMoved { position } if state.dragging => {
                let (row, column) = grid.at(*position, view.top(), view.left());
                shell.publish((self.on_action)(Action::Drag { row, column }));
            }
            mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft => {
                self.hovered(state, &grid, cursor.position_over(bounds), shell);
            }
            mouse::Event::ButtonReleased(mouse::Button::Left) => state.dragging = false,
            mouse::Event::WheelScrolled { delta }
                if cursor.is_over(bounds) && state.modifiers.command() =>
            {
                if let Some(on_zoom) = &self.on_zoom {
                    let notches = match *delta {
                        mouse::ScrollDelta::Lines { y, .. } => y,
                        mouse::ScrollDelta::Pixels { y, .. } => y / PIXELS_PER_NOTCH,
                    };
                    shell.publish(on_zoom(notches));
                    shell.capture_event();
                } else {
                    self.wheel(state, view, &grid, *delta, shell);
                }
            }
            mouse::Event::WheelScrolled { delta } if cursor.is_over(bounds) => {
                self.wheel(state, view, &grid, *delta, shell);
            }
            _ => {}
        }
    }
}

impl<Message> CodeEditor<'_, Message> {
    /// Scrolls by a wheel `delta`, sideways with Shift.
    fn wheel(
        &self,
        state: &mut State,
        view: &dataworks_editor::View,
        grid: &Grid,
        delta: mouse::ScrollDelta,
        shell: &mut Shell<'_, Message>,
    ) {
        let (x, y) = match delta {
            mouse::ScrollDelta::Lines { x, y } => (-x * WHEEL_ROWS, -y * WHEEL_ROWS),
            mouse::ScrollDelta::Pixels { x, y } => (-x / grid.cell, -y / grid.line),
        };
        let (x, y) = if state.modifiers.shift() {
            (y, x)
        } else {
            (x, y)
        };
        state.partial += Vector::new(x, y);
        let whole = Vector::new(state.partial.x.trunc(), state.partial.y.trunc());
        state.partial -= whole;
        let before = view.top();
        #[allow(clippy::cast_possible_truncation, reason = "a few rows")]
        {
            view.scroll(whole.y as isize, self.editor.rows());
            view.scroll_columns(whole.x as isize);
        }
        if self.motion {
            state.glide(before, view.top(), Instant::now());
        }
        shell.request_redraw();
        shell.capture_event();
    }

    /// Tells the app when the pointer, now at `p`, moves onto another word.
    fn hovered(
        &self,
        state: &mut State,
        grid: &Grid,
        p: Option<Point>,
        shell: &mut Shell<'_, Message>,
    ) {
        let Some(on_hover) = &self.on_hover else {
            return;
        };
        let view = &self.editor.view;
        let word = p
            .filter(|p| !grid.in_gutter(*p))
            .and_then(|p| grid.cell_under(p, view.top(), view.left()))
            .and_then(|(row, column)| self.editor.word_under(row, column));
        if word != state.hover {
            state.hover.clone_from(&word);
            shell.publish(on_hover(word));
        }
    }

    fn key(
        &self,
        state: &mut State,
        press: Press<'_>,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
    ) {
        let binding = self
            .key_binding
            .as_ref()
            .map_or(Binding::Default, |f| f(press));
        let command = match binding {
            Binding::Ignore => return,
            Binding::Custom(message) => {
                shell.publish(message);
                shell.capture_event();
                return;
            }
            Binding::Default => keys::command(press, cfg!(target_os = "macos")),
        };
        let Some(command) = command else {
            return;
        };
        let publish =
            |shell: &mut Shell<'_, Message>, action| shell.publish((self.on_action)(action));
        match command {
            Command::Edit(action) => publish(shell, action),
            Command::Copy | Command::Cut => {
                let selected = self.editor.selected_text();
                let whole_lines = selected.is_empty();
                let text = if whole_lines {
                    let (line, _) = self
                        .editor
                        .line_column(self.editor.selections().primary().head);
                    format!("{}\n", self.editor.line(line))
                } else {
                    selected
                };
                clipboard.write(clipboard::Kind::Standard, text);
                if command == Command::Cut {
                    publish(
                        shell,
                        if whole_lines {
                            Action::DeleteLines
                        } else {
                            Action::Delete
                        },
                    );
                }
            }
            Command::Paste => {
                if let Some(text) = clipboard.read(clipboard::Kind::Standard) {
                    publish(shell, Action::Paste(text));
                }
            }
        }
        if let Some(focus) = &mut state.focus {
            focus.since = Instant::now();
        }
        shell.capture_event();
    }

    /// The caret's place on screen, for the input method's window.
    fn input_method<'b>(&self, state: &'b State, bounds: Rectangle) -> InputMethod<&'b str> {
        let Some(Focus {
            window_focused: true,
            ..
        }) = state.focus
        else {
            return InputMethod::Disabled;
        };
        let editor = self.editor;
        let (line, column) = editor.line_column(editor.selections().primary().head);
        let origin = cell_origin(editor, self.metrics, line, column);
        let position = bounds.position() + Vector::new(origin.x, origin.y);
        InputMethod::Enabled {
            cursor: Rectangle::new(position, Size::new(1.0, self.metrics.line_height)),
            purpose: input_method::Purpose::Normal,
            preedit: state.preedit.as_ref().map(input_method::Preedit::as_ref),
        }
    }

    fn window(
        state: &mut State,
        event: &window::Event,
        smooth: bool,
        shell: &mut Shell<'_, Message>,
    ) {
        let Some(focus) = &mut state.focus else {
            return;
        };
        match event {
            window::Event::Unfocused => focus.window_focused = false,
            window::Event::Focused => {
                focus.window_focused = true;
                focus.since = Instant::now();
                shell.request_redraw();
            }
            window::Event::RedrawRequested(now) if focus.window_focused => {
                focus.now = *now;
                let (_, wait) = blink(focus.now - focus.since, smooth);
                if wait.is_zero() {
                    shell.request_redraw();
                } else {
                    shell.request_redraw_at(focus.now + wait);
                }
            }
            _ => {}
        }
    }

    fn input(
        state: &mut State,
        event: &input_method::Event,
        shell: &mut Shell<'_, Message>,
        on_action: &dyn Fn(Action) -> Message,
    ) {
        if state.focus.is_none() {
            return;
        }
        match event {
            input_method::Event::Opened => state.preedit = Some(input_method::Preedit::new()),
            input_method::Event::Closed => state.preedit = None,
            input_method::Event::Preedit(content, selection) => {
                state.preedit = Some(input_method::Preedit {
                    content: content.clone(),
                    selection: selection.clone(),
                    text_size: None,
                });
            }
            input_method::Event::Commit(text) => {
                shell.publish(on_action(Action::Insert(text.clone())));
                shell.capture_event();
            }
        }
        shell.request_redraw();
    }
}

impl<Message, Theme, Renderer> Widget<Message, Theme, Renderer> for CodeEditor<'_, Message>
where
    Renderer: text::Renderer<Font = Font>,
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(self.width, self.height)
    }

    fn layout(
        &mut self,
        _tree: &mut widget::Tree,
        _renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let node = layout::atomic(limits, self.width, self.height);
        self.fit(Rectangle::new(Point::ORIGIN, node.size()));
        node
    }

    fn update(
        &mut self,
        tree: &mut widget::Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<State>();
        let bounds = layout.bounds();
        match event {
            Event::Window(event) => {
                Self::window(state, event, self.motion, shell);
                if let window::Event::RedrawRequested(now) = event {
                    if state.is_gliding(*now) {
                        shell.request_redraw();
                    }
                    shell.request_input_method(&self.input_method(state, bounds));
                    // A big file's parse goes on a slice per frame.
                    if self.editor.is_parsing() {
                        shell.publish((self.on_action)(Action::Parse));
                    }
                }
            }
            Event::Mouse(event) => self.mouse(state, event, bounds, cursor, shell),
            Event::InputMethod(event) => Self::input(state, event, shell, &*self.on_action),
            Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) => {
                state.modifiers = *modifiers;
            }
            Event::Keyboard(keyboard::Event::KeyPressed {
                key,
                physical_key,
                modifiers,
                text,
                ..
            }) if state.focus.is_some() => {
                state.modifiers = *modifiers;
                let press = Press {
                    key,
                    physical: *physical_key,
                    modifiers: *modifiers,
                    text: text.as_deref(),
                };
                self.key(state, press, clipboard, shell);
            }
            _ => {}
        }
    }

    fn draw(
        &self,
        tree: &widget::Tree,
        renderer: &mut Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_ref::<State>();
        let bounds = layout.bounds();
        self.fit(bounds);
        let caret = state.focus.map_or(0.0, |f| f.caret_alpha(self.motion));
        let hover_gutter = cursor
            .position_over(bounds)
            .is_some_and(|p| self.grid(bounds).in_gutter(p));
        paint::paint(
            renderer,
            &paint::Scene {
                editor: self.editor,
                grid: self.grid(bounds),
                palette: &self.palette,
                metrics: self.metrics,
                font: self.font,
                caret,
                offset: state.glide_offset(self.editor.view.top(), Instant::now()),
                hover_gutter,
                problems: &self.problems,
                found: &self.found,
                cells: &self.cells,
                brackets: state.brackets_of(self.editor),
            },
        );
    }

    fn mouse_interaction(
        &self,
        tree: &widget::Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &Renderer,
    ) -> mouse::Interaction {
        let state = tree.state.downcast_ref::<State>();
        let bounds = layout.bounds();
        match cursor.position_over(bounds) {
            Some(p) if self.grid(bounds).in_gutter(p) => mouse::Interaction::Pointer,
            Some(_) => mouse::Interaction::Text,
            None if state.dragging => mouse::Interaction::Text,
            None => mouse::Interaction::None,
        }
    }

    fn operate(
        &mut self,
        tree: &mut widget::Tree,
        layout: Layout<'_>,
        _renderer: &Renderer,
        operation: &mut dyn widget::Operation,
    ) {
        let state = tree.state.downcast_mut::<State>();
        operation.focusable(self.id.as_ref(), layout.bounds(), state);
    }
}

impl<'a, Message, Theme, Renderer> From<CodeEditor<'a, Message>>
    for Element<'a, Message, Theme, Renderer>
where
    Message: 'a,
    Renderer: text::Renderer<Font = Font> + 'a,
{
    fn from(editor: CodeEditor<'a, Message>) -> Self {
        Self::new(editor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wheel_scrolls_glide_into_place() {
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        let mut s = State::default();
        assert!(s.glide_offset(0, t0).abs() < f32::EPSILON, "still");
        s.glide(10, 13, t0);
        assert!(
            (s.glide_offset(13, t0) + 3.0).abs() < 1e-4,
            "starts where it was"
        );
        assert!(s.is_gliding(ms(50)));
        let mid = s.glide_offset(13, ms(50));
        assert!(mid > -3.0 && mid < 0.0, "part way: {mid}");
        // Another notch mid-glide carries on from where the text is.
        s.glide(13, 16, ms(50));
        assert!((s.glide_offset(16, ms(50)) - (mid - 3.0)).abs() < 1e-4);
        assert!(s.glide_offset(16, ms(400)).abs() < f32::EPSILON, "lands");
        assert!(!s.is_gliding(ms(400)));
        // The view moving some other way (a jump to a line) drops the glide.
        s.glide(16, 12, ms(400));
        assert!(s.glide_offset(40, ms(410)).abs() < f32::EPSILON);
    }

    #[test]
    fn carets_blink_and_fade() {
        let ms = Duration::from_millis;
        assert_eq!(blink(ms(0), false), (1.0, BLINK));
        assert_eq!(blink(ms(600), false), (0.0, ms(400)));
        let (on, wait) = blink(ms(100), true);
        assert!((on - 1.0).abs() < f32::EPSILON && wait == ms(400), "on");
        let (mid, wait) = blink(ms(575), true);
        assert!(
            (mid - 0.5).abs() < 0.01 && wait.is_zero(),
            "fading out: {mid}"
        );
        let (off, wait) = blink(ms(700), true);
        assert!(
            off.abs() < f32::EPSILON && wait == ms(150),
            "off until the fade in"
        );
        let (rising, _) = blink(ms(900), true);
        assert!(rising > 0.0 && rising < 1.0, "fading in");
        assert!(
            (blink(ms(2100), true).0 - 1.0).abs() < f32::EPSILON,
            "repeats"
        );
    }
}
