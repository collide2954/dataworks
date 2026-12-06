// SPDX-License-Identifier: Apache-2.0
//! Painting the editor: only the rows on screen, and of those only the
//! columns on screen.

use std::ops::Range;

use dataworks_editor::text::{
    RopeSlice, TAB_WIDTH, char_width, content, display_column, display_width,
};
use dataworks_editor::{Editor, Guides, Selection, Span, foldable, guides};
use iced::advanced::renderer::{self, Quad};
use iced::advanced::text::{self, Text};
use iced::alignment::Vertical;
use iced::{Border, Color, Font, Pixels, Point, Rectangle, Size};

use super::{CARET_WIDTH, Grid, Metrics, Palette};
use crate::Icon;
use crate::fonts;

/// Everything a paint needs.
pub(super) struct Scene<'a> {
    pub editor: &'a Editor,
    pub grid: Grid,
    pub palette: &'a Palette,
    pub metrics: Metrics,
    pub font: Font,
    /// How opaque the carets are: `0` hidden, `1` shown, in between while
    /// a smooth blink fades.
    pub caret: f32,
    /// How many rows from the view's top the text is drawn, while a wheel
    /// scroll glides.
    pub offset: f32,
    /// Whether the pointer is over the gutter, which shows fold markers.
    pub hover_gutter: bool,
    /// Code to underline, characters in order of start.
    pub problems: &'a [Range<usize>],
    /// What the find bar matched, characters in order of start.
    pub found: &'a [Range<usize>],
    /// Lines cells start on, in order.
    pub cells: &'a [usize],
    /// The bracket at the caret and the one matching it.
    pub brackets: Option<(usize, usize)>,
}

/// The lines on screen, a row each, from the row drawn `offset` rows from
/// the view's top; and how far that first row is above the top edge, in
/// rows.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "screen rows, clamped to non-negative"
)]
fn lines_on_screen(editor: &Editor, rows: usize, offset: f32) -> (Vec<usize>, f32) {
    let at = (editor.view.top() as f32 + offset).max(0.0);
    let first = at.floor();
    let above = at - first;
    let first = first as usize;
    let end = (first + rows + 2).min(editor.rows());
    let lines = (first..end)
        .map(|row| editor.folds().line_of(row))
        .collect();
    (lines, above)
}

/// `lines`, in order, as runs of consecutive lines.
fn runs(lines: &[usize]) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = Vec::new();
    for &line in lines {
        match out.last_mut() {
            Some(run) if run.end == line => run.end += 1,
            _ => out.push(line..line + 1),
        }
    }
    out
}

/// The highlights of `lines`, asking once per run of consecutive lines.
fn highlights(editor: &Editor, lines: &[usize]) -> Vec<Vec<Span>> {
    let mut out = Vec::with_capacity(lines.len());
    for run in runs(lines) {
        out.extend(editor.highlight(run));
    }
    out
}

/// The display columns `range` selects on a line of `text`, characters
/// `start..end` of the whole text: through one past the end when it takes
/// the line break, `None` when it selects none of the line.
fn selected(
    text: RopeSlice<'_>,
    start: usize,
    end: usize,
    range: Range<usize>,
) -> Option<(usize, usize)> {
    // Empty, ending where this line starts or before, or starting on the
    // next one.
    if range.is_empty() || range.end <= start || range.start > end {
        return None;
    }
    let from = display_column(text, range.start.max(start) - start);
    let to = if range.end > end {
        display_width(text) + 1
    } else {
        display_column(text, range.end - start)
    };
    Some((from, to))
}

/// Paints the editor.
pub(super) fn paint<R: text::Renderer<Font = Font>>(r: &mut R, s: &Scene<'_>) {
    let (rows, _) = s.grid.fits();
    let (lines, above) = lines_on_screen(s.editor, rows, s.offset);
    let spans = highlights(s.editor, &lines);
    let caret_line = s
        .editor
        .rope()
        .char_to_line(s.editor.selections().primary().head);
    let guides = guides(s.editor.rope(), &lines, caret_line);
    r.with_layer(s.grid.bounds, |r| {
        #[allow(clippy::cast_precision_loss, reason = "screen rows")]
        for (i, (&line, spans)) in lines.iter().zip(&spans).enumerate() {
            let y = s.grid.top + (i as f32 - above) * s.grid.line;
            Row {
                scene: s,
                line,
                y,
                guides: &guides,
                levels: guides.levels[i],
            }
            .paint(r, spans);
        }
    });
}

/// Whether sorted `lines` holds `line`.
fn holds(lines: &[usize], line: usize) -> bool {
    lines.binary_search(&line).is_ok()
}

/// One row on screen.
struct Row<'a, 'b> {
    scene: &'b Scene<'a>,
    line: usize,
    y: f32,
    guides: &'b Guides,
    /// How many indent guides this row has.
    levels: usize,
}

impl Row<'_, '_> {
    /// The x of display column `column`.
    #[allow(clippy::cast_precision_loss, reason = "screen positions")]
    fn x(&self, column: usize) -> f32 {
        let left = self.scene.editor.view.left();
        self.scene.grid.text_x + (column as f32 - left as f32) * self.scene.grid.cell
    }

    fn rect(&self, x0: f32, x1: f32) -> Rectangle {
        Rectangle::new(
            Point::new(x0, self.y),
            Size::new((x1 - x0).max(0.0), self.scene.grid.line),
        )
    }

    fn fill<R: renderer::Renderer>(r: &mut R, bounds: Rectangle, color: Color) {
        r.fill_quad(
            Quad {
                bounds,
                ..Quad::default()
            },
            color,
        );
    }

    /// The selections touching this line.
    fn selections(&self) -> &[Selection] {
        let e = self.scene.editor;
        let start = e.rope().line_to_char(self.line);
        let end = e.rope().line_to_char((self.line + 1).min(e.line_count()));
        let all = e.selections().all();
        let first = all.partition_point(|s| s.range().end < start);
        let last = all.partition_point(|s| s.range().start <= end);
        &all[first..last.max(first)]
    }

    fn paint<R: text::Renderer<Font = Font>>(&self, r: &mut R, spans: &[Span]) {
        let e = self.scene.editor;
        let grid = &self.scene.grid;
        let palette = self.scene.palette;
        let start = e.rope().line_to_char(self.line);
        let text = content(e.rope().line(self.line));
        let end = start + text.len_chars();
        let selections = self.selections();
        let has_caret = selections.iter().any(|s| (start..=end).contains(&s.head));
        if has_caret {
            Self::fill(
                r,
                self.rect(grid.bounds.x, grid.bounds.x + grid.bounds.width),
                palette.current_line,
            );
        }
        let text_area = Rectangle::new(
            Point::new(grid.text_x - CARET_WIDTH, grid.bounds.y),
            Size::new(
                grid.bounds.x + grid.bounds.width - grid.text_x + CARET_WIDTH,
                grid.bounds.height,
            ),
        );
        r.with_layer(text_area, |r| {
            self.found(r, start, end, text);
            for s in selections {
                if let Some((from, to)) = selected(text, start, end, s.range()) {
                    Self::fill(r, self.rect(self.x(from), self.x(to)), palette.selection);
                }
            }
            self.brackets(r, start, end, text);
            self.guides(r);
            self.text(r, spans);
            self.problems(r, start, end, text);
            if e.folds().is_folded(self.line) {
                self.placeholder(r, display_width(text));
            }
            if self.scene.caret > 0.0 {
                let color =
                    crate::theme::with_alpha(palette.caret, palette.caret.a * self.scene.caret);
                for s in selections
                    .iter()
                    .filter(|s| (start..=end).contains(&s.head))
                {
                    let x = self.x(display_column(text, s.head - start));
                    Self::fill(
                        r,
                        self.rect(x - CARET_WIDTH / 2.0, x + CARET_WIDTH / 2.0),
                        color,
                    );
                }
            }
        });
        let cell = holds(self.scene.cells, self.line);
        if cell && self.line > 0 {
            Self::fill(
                r,
                Rectangle::new(
                    Point::new(grid.bounds.x, self.y),
                    Size::new(grid.bounds.width, 1.0),
                ),
                palette.separator,
            );
        }
        if grid.gutter {
            self.gutter(r, has_caret, cell);
        }
    }

    /// A box behind the bracket at the caret and the one matching it,
    /// where they are on this line (characters `start..end` of the text).
    fn brackets<R: renderer::Renderer>(
        &self,
        r: &mut R,
        start: usize,
        end: usize,
        text: RopeSlice<'_>,
    ) {
        let Some((a, b)) = self.scene.brackets else {
            return;
        };
        for at in [a, b].into_iter().filter(|p| (start..end).contains(p)) {
            let column = display_column(text, at - start);
            Self::fill(
                r,
                self.rect(self.x(column), self.x(column + 1)),
                self.scene.palette.bracket,
            );
        }
    }

    /// The indent guides, a hairline a little right of each level's
    /// column, as JetBrains IDEs draw them.
    fn guides<R: renderer::Renderer>(&self, r: &mut R) {
        let palette = self.scene.palette;
        for level in 0..self.levels {
            let column = level * TAB_WIDTH;
            let active = self
                .guides
                .active
                .as_ref()
                .is_some_and(|(c, lines)| *c == column && lines.contains(&self.line));
            let x = self.x(column).round() + 2.0;
            let color = if active {
                palette.guide_active
            } else {
                palette.guide
            };
            Self::fill(r, self.rect(x, x + 1.0), color);
        }
    }

    /// A box behind each find match on this line, characters
    /// `start..end` of the text.
    fn found<R: renderer::Renderer>(
        &self,
        r: &mut R,
        start: usize,
        end: usize,
        text: RopeSlice<'_>,
    ) {
        let found = self.scene.found;
        let first = found.partition_point(|f| f.end <= start);
        for f in found[first..].iter().take_while(|f| f.start < end) {
            let from = display_column(text, f.start.max(start) - start);
            let to = display_column(text, f.end.min(end) - start);
            Self::fill(
                r,
                self.rect(self.x(from), self.x(to)),
                self.scene.palette.found,
            );
        }
    }

    /// A wavy line under the problems on this line, characters
    /// `start..end` of the text.
    fn problems<R: renderer::Renderer>(
        &self,
        r: &mut R,
        start: usize,
        end: usize,
        text: RopeSlice<'_>,
    ) {
        let problems = self.scene.problems;
        let first = problems.partition_point(|p| p.end < start);
        for p in problems[first..].iter().take_while(|p| p.start <= end) {
            let from = display_column(text, p.start.max(start) - start);
            let to = display_column(text, p.end.min(end) - start).max(from + 1);
            self.wave(r, self.x(from), self.x(to));
        }
    }

    /// A zigzag two pixels high from `x0` to `x1` along the row's bottom.
    #[allow(clippy::cast_precision_loss, reason = "a few hundred pixels")]
    fn wave<R: renderer::Renderer>(&self, r: &mut R, x0: f32, x1: f32) {
        const STEPS: [f32; 4] = [0.0, 1.0, 2.0, 1.0];
        let base = self.y + self.scene.grid.line - 3.0;
        let x0 = x0.round();
        let mut i = 0;
        while x0 + (i as f32) < x1 {
            let bounds = Rectangle::new(
                Point::new(x0 + i as f32, base + STEPS[i % STEPS.len()] - 1.0),
                Size::new(1.0, 1.0),
            );
            Self::fill(r, bounds, self.scene.palette.problem);
            i += 1;
        }
    }

    /// Draws `content` at `x` on this row, in the code font or, for
    /// `icon`, the icon font.
    fn draw_text<R: text::Renderer<Font = Font>>(
        &self,
        r: &mut R,
        content: String,
        x: f32,
        color: Color,
        icon: bool,
    ) {
        let grid = &self.scene.grid;
        let size = self.scene.metrics.size;
        let (font, size) = if icon {
            (fonts::ICONS, size - 1.0)
        } else {
            (self.scene.font, size)
        };
        r.fill_text(
            Text {
                content,
                bounds: Size::new(f32::INFINITY, grid.line),
                size: Pixels(size),
                line_height: text::LineHeight::Absolute(Pixels(grid.line)),
                font,
                align_x: text::Alignment::Left,
                align_y: Vertical::Top,
                shaping: text::Shaping::Auto,
                wrapping: text::Wrapping::None,
            },
            Point::new(x, self.y),
            color,
            // The text's own extent: renderers clip to the layer only
            // where this leaves it, so the editor's bounds would let a
            // row below the editor draw outside it.
            Rectangle::new(
                Point::new(x, self.y),
                Size::new(grid.bounds.width, grid.line),
            ),
        );
    }

    /// The line's text in the columns on screen, a run per color.
    fn text<R: text::Renderer<Font = Font>>(&self, r: &mut R, spans: &[Span]) {
        let s = self.scene;
        let line = content(s.editor.rope().line(self.line));
        let left = s.editor.view.left();
        let right = left + s.editor.view.columns() + 1;
        let mut runs: Vec<(usize, String, Color)> = Vec::new();
        let mut spans = spans.iter().peekable();
        let mut column = 0;
        for (i, c) in line.chars().enumerate() {
            let w = char_width(c, column);
            if column >= right {
                break;
            }
            if column + w > left && column >= left {
                while spans.next_if(|sp| sp.range.end <= i).is_some() {}
                let color = spans
                    .peek()
                    .filter(|sp| sp.range.start <= i)
                    .map_or(s.palette.text, |sp| s.palette.color(sp.tag));
                let piece: String = if c == '\t' {
                    " ".repeat(w)
                } else {
                    c.to_string()
                };
                match runs.last_mut() {
                    Some((_, text, last)) if *last == color => text.push_str(&piece),
                    _ => runs.push((column, piece, color)),
                }
            }
            column += w;
        }
        for (column, text, color) in runs {
            if !text.trim().is_empty() {
                self.draw_text(r, text, self.x(column), color, false);
            }
        }
    }

    /// The box standing for folded lines, after the header's text.
    fn placeholder<R: text::Renderer<Font = Font>>(&self, r: &mut R, width: usize) {
        let s = self.scene;
        let x = self.x(width + 1);
        let inset = s.grid.line * 0.15;
        let bounds = Rectangle::new(
            Point::new(x, self.y + inset),
            Size::new(3.0 * s.grid.cell, s.grid.line - 2.0 * inset),
        );
        r.fill_quad(
            Quad {
                bounds,
                border: Border::default().rounded(3.0),
                ..Quad::default()
            },
            s.palette.fold_background,
        );
        self.draw_text(r, "...".into(), x, s.palette.fold, false);
    }

    fn gutter<R: text::Renderer<Font = Font>>(&self, r: &mut R, current: bool, cell: bool) {
        let s = self.scene;
        let g = &s.grid;
        let number = format!("{:>width$}", self.line + 1, width = g.digits);
        let color = if current {
            s.palette.line_number_current
        } else {
            s.palette.line_number
        };
        self.draw_text(r, number, g.numbers_x, color, false);
        let folded = s.editor.folds().is_folded(self.line);
        if cell && !folded {
            let x = g.fold_x + f32::midpoint(super::FOLD_WIDTH - s.metrics.size, 1.0);
            let play = Icon::Play.codepoint().to_string();
            self.draw_text(r, play, x, s.palette.run, true);
            return;
        }
        let marker = if folded {
            Some(Icon::ChevronRight)
        } else if s.hover_gutter && foldable(s.editor.rope(), self.line) {
            Some(Icon::ChevronDown)
        } else {
            None
        };
        if let Some(icon) = marker {
            let x = g.fold_x + f32::midpoint(super::FOLD_WIDTH - s.metrics.size, 1.0);
            self.draw_text(r, icon.codepoint().to_string(), x, s.palette.fold, true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{Tokens, with_alpha};
    use dataworks_editor::{Action, Language, Tag};
    use iced::advanced::image;
    use iced::{Background, Transformation};

    /// More draws than any row makes: a paint that never ends.
    const RUNAWAY: usize = 10_000;

    /// Text a paint drew.
    #[derive(Debug, Clone, PartialEq)]
    struct Drawn {
        content: String,
        at: Point,
        color: Color,
        font: Font,
        size: f32,
    }

    /// A renderer that keeps what is drawn on it.
    #[derive(Debug, Default)]
    struct Recorder {
        layers: Vec<Rectangle>,
        quads: Vec<(Rectangle, Color)>,
        texts: Vec<Drawn>,
    }

    impl Recorder {
        /// The bounds of the quads filled with `color`.
        fn colored(&self, color: Color) -> Vec<Rectangle> {
            self.quads
                .iter()
                .filter(|(_, c)| *c == color)
                .map(|(b, _)| *b)
                .collect()
        }
    }

    impl renderer::Renderer for Recorder {
        fn start_layer(&mut self, bounds: Rectangle) {
            self.layers.push(bounds);
        }

        fn end_layer(&mut self) {}

        fn start_transformation(&mut self, _transformation: Transformation) {}

        fn end_transformation(&mut self) {}

        fn fill_quad(&mut self, quad: Quad, background: impl Into<Background>) {
            let Background::Color(color) = background.into() else {
                panic!("the editor fills only with colors");
            };
            assert!(self.quads.len() < RUNAWAY, "runaway quads");
            self.quads.push((quad.bounds, color));
        }

        fn reset(&mut self, _new_bounds: Rectangle) {}

        fn allocate_image(
            &mut self,
            _handle: &image::Handle,
            _callback: impl FnOnce(Result<image::Allocation, image::Error>) + Send + 'static,
        ) {
        }
    }

    impl text::Renderer for Recorder {
        type Font = Font;
        type Paragraph = <iced::Renderer as text::Renderer>::Paragraph;
        type Editor = <iced::Renderer as text::Renderer>::Editor;

        const ICON_FONT: Font = Font::DEFAULT;
        const CHECKMARK_ICON: char = '0';
        const ARROW_DOWN_ICON: char = '0';
        const SCROLL_UP_ICON: char = '0';
        const SCROLL_DOWN_ICON: char = '0';
        const SCROLL_LEFT_ICON: char = '0';
        const SCROLL_RIGHT_ICON: char = '0';
        const ICED_LOGO: char = '0';

        fn default_font(&self) -> Font {
            Font::DEFAULT
        }

        fn default_size(&self) -> Pixels {
            Pixels(16.0)
        }

        fn fill_paragraph(&mut self, _: &Self::Paragraph, _: Point, _: Color, _: Rectangle) {
            panic!("the editor draws no paragraphs");
        }

        fn fill_editor(&mut self, _: &Self::Editor, _: Point, _: Color, _: Rectangle) {
            panic!("the editor draws no text editors");
        }

        fn fill_text(&mut self, text: Text, position: Point, color: Color, _clip: Rectangle) {
            assert!(self.texts.len() < RUNAWAY, "runaway text");
            self.texts.push(Drawn {
                content: text.content,
                at: position,
                color,
                font: text.font,
                size: text.size.0,
            });
        }
    }

    const METRICS: Metrics = Metrics {
        size: 10.0,
        line_height: 20.0,
        padding_top: 6.0,
        gutter: true,
    };

    static NO_GUIDES: Guides = Guides {
        levels: Vec::new(),
        active: None,
    };

    /// The y the rows under test are drawn at.
    const Y: f32 = 100.0;

    /// A palette whose every color is different.
    fn palette() -> Palette {
        let c = |n| Color::from_rgb8(n, 0, 0);
        Palette {
            text: c(1),
            line_number: c(2),
            line_number_current: c(3),
            current_line: c(4),
            selection: c(5),
            caret: c(6),
            fold: c(7),
            fold_background: c(8),
            guide: c(9),
            guide_active: c(10),
            problem: c(11),
            run: c(12),
            separator: c(13),
            bracket: c(14),
            found: c(15),
            ..Palette::new(Tokens::DARK)
        }
    }

    fn scene<'a>(editor: &'a Editor, palette: &'a Palette) -> Scene<'a> {
        let bounds = Rectangle::new(Point::new(10.0, 20.0), Size::new(400.0, 200.0));
        Scene {
            editor,
            grid: Grid::new(bounds, METRICS, editor.line_count()),
            palette,
            metrics: METRICS,
            font: Font::MONOSPACE,
            caret: 1.0,
            offset: 0.0,
            hover_gutter: false,
            problems: &[],
            found: &[],
            cells: &[],
            brackets: None,
        }
    }

    fn row<'a, 'b>(scene: &'b Scene<'a>, line: usize) -> Row<'a, 'b> {
        Row {
            scene,
            line,
            y: Y,
            guides: &NO_GUIDES,
            levels: 0,
        }
    }

    /// Everything `line` paints.
    fn painted(scene: &Scene<'_>, line: usize) -> Recorder {
        let mut r = Recorder::default();
        row(scene, line).paint(&mut r, &[]);
        r
    }

    /// Where display column `column` is drawn, worked out apart from
    /// [`Row::x`].
    #[allow(clippy::cast_precision_loss, reason = "test columns")]
    fn x(s: &Scene<'_>, column: usize) -> f32 {
        s.grid.text_x + (column as f32 - s.editor.view.left() as f32) * s.grid.cell
    }

    /// A row-high box from `x0` to `x1` on the row under test.
    fn span(s: &Scene<'_>, x0: f32, x1: f32) -> Rectangle {
        Rectangle::new(Point::new(x0, Y), Size::new(x1 - x0, s.grid.line))
    }

    /// Where the gutter's icons go.
    fn icon_x(s: &Scene<'_>) -> f32 {
        s.grid.fold_x + f32::midpoint(super::super::FOLD_WIDTH - METRICS.size, 1.0)
    }

    fn icon(s: &Scene<'_>, icon: Icon, color: Color) -> Drawn {
        Drawn {
            content: icon.codepoint().to_string(),
            at: Point::new(icon_x(s), Y),
            color,
            font: fonts::ICONS,
            size: METRICS.size - 1.0,
        }
    }

    #[test]
    fn runs_of_consecutive_lines() {
        assert_eq!(
            runs(&[2, 3, 4, 7, 9, 10]),
            vec![2..5, 7..8, 9..11],
            "three runs"
        );
        assert_eq!(runs(&[0]), vec![0..1], "one line");
        assert!(runs(&[]).is_empty(), "no lines");
        let e = Editor::new("x = 1\ny = 2\nz = 3\nw = 4\n", Language::Python);
        assert_eq!(
            highlights(&e, &[0, 2, 3]),
            [e.highlight(0..1), e.highlight(2..4)].concat(),
            "a line's highlights each"
        );
    }

    #[test]
    fn lines_from_a_gliding_offset() {
        let text: Vec<String> = (0..20).map(|i| i.to_string()).collect();
        let e = Editor::new(&text.join("\n"), Language::Plain);
        e.view.scroll_to(2, e.rows());
        let (lines, above) = lines_on_screen(&e, 3, 0.5);
        assert_eq!(lines, vec![2, 3, 4, 5, 6], "the rows that fit and two more");
        assert!(
            (above - 0.5).abs() < f32::EPSILON,
            "half a row above: {above}"
        );
        let (lines, above) = lines_on_screen(&e, 30, -1.5);
        assert_eq!(lines, (0..20).collect::<Vec<_>>(), "never past the end");
        assert!(
            (above - 0.5).abs() < f32::EPSILON,
            "half a row above: {above}"
        );
    }

    #[test]
    fn paint_places_rows_where_the_glide_is() {
        let e = Editor::new("a\nb\nc\nd\ne\nf", Language::Plain);
        e.view.scroll_to(2, e.rows());
        e.view.resize(8, 40);
        let p = palette();
        let s = Scene {
            offset: 0.5,
            ..scene(&e, &p)
        };
        let mut rec = Recorder::default();
        paint(&mut rec, &s);
        let grid = s.grid;
        let at = |content: &str| {
            rec.texts
                .iter()
                .find(|t| t.content == content)
                .map(|t| t.at)
        };
        assert_eq!(
            at("c"),
            Some(Point::new(x(&s, 0), grid.top + (0.0 - 0.5) * grid.line)),
            "the first row half above the top"
        );
        assert_eq!(
            at("d"),
            Some(Point::new(x(&s, 0), grid.top + (1.0 - 0.5) * grid.line)),
            "the next a row lower"
        );
        assert_eq!(at("b"), None, "rows above the view are not drawn");
        let text_area = Rectangle::new(
            Point::new(grid.text_x - CARET_WIDTH, grid.bounds.y),
            Size::new(
                grid.bounds.x + grid.bounds.width - grid.text_x + CARET_WIDTH,
                grid.bounds.height,
            ),
        );
        assert_eq!(
            rec.layers[..2],
            [grid.bounds, text_area],
            "the editor, then the text and carets of each row"
        );
    }

    #[test]
    fn selected_columns() {
        let e = Editor::new("12\nabc\nxy", Language::Plain);
        let text = content(e.rope().line(1));
        let on = |range| selected(text, 3, 6, range);
        assert_eq!(on(4..4), None, "a caret selects nothing");
        assert_eq!(on(0..2), None, "ends on a line before");
        assert_eq!(on(0..3), None, "ends where the line starts");
        assert_eq!(on(0..4), Some((0, 1)), "ends inside");
        assert_eq!(on(5..6), Some((2, 3)), "inside, to the end");
        assert_eq!(on(4..6), Some((1, 3)), "to the end, not the break");
        assert_eq!(on(6..8), Some((3, 4)), "just the break");
        assert_eq!(on(2..8), Some((0, 4)), "the whole line and its break");
        assert_eq!(on(7..8), None, "starts on the next line");
    }

    #[test]
    fn selection_fill() {
        let mut e = Editor::new("12\nabc\nxy", Language::Plain);
        e.select(4..8);
        let p = palette();
        let s = scene(&e, &p);
        assert_eq!(
            painted(&s, 1).colored(p.selection),
            vec![span(&s, x(&s, 1), x(&s, 4))],
            "from the anchor through the break"
        );
        assert_eq!(
            painted(&s, 2).colored(p.selection),
            vec![span(&s, x(&s, 0), x(&s, 1))],
            "on to the head"
        );
    }

    #[test]
    fn caret_at_a_line_start_marks_its_line() {
        let mut e = Editor::new("12\nabc\nxy", Language::Plain);
        e.select(3..3);
        let p = palette();
        let s = Scene {
            caret: 0.5,
            ..scene(&e, &p)
        };
        let grid = s.grid;
        let rec = painted(&s, 1);
        assert_eq!(
            rec.colored(p.current_line),
            vec![span(&s, grid.bounds.x, grid.bounds.x + grid.bounds.width)],
            "the caret's line"
        );
        assert!(
            rec.colored(p.selection).is_empty(),
            "a caret selects nothing"
        );
        let at = x(&s, 0);
        assert_eq!(
            rec.colored(with_alpha(p.caret, p.caret.a * 0.5)),
            vec![span(&s, at - CARET_WIDTH / 2.0, at + CARET_WIDTH / 2.0)],
            "the caret, half faded"
        );
        assert!(
            painted(&s, 0).colored(p.current_line).is_empty(),
            "not the line before"
        );
        let hidden = Scene {
            caret: 0.0,
            ..scene(&e, &p)
        };
        assert!(
            painted(&hidden, 1)
                .colored(with_alpha(p.caret, 0.0))
                .is_empty(),
            "no caret while it blinks off"
        );
    }

    #[test]
    fn cells_start_with_a_line_and_a_run_marker() {
        let e = Editor::new("a\nb\nc", Language::Plain);
        let p = palette();
        let s = Scene {
            cells: &[0, 2],
            ..scene(&e, &p)
        };
        let g = s.grid;
        let separator = Rectangle::new(Point::new(g.bounds.x, Y), Size::new(g.bounds.width, 1.0));
        assert!(
            painted(&s, 0).colored(p.separator).is_empty(),
            "no line above the first"
        );
        assert!(
            painted(&s, 1).colored(p.separator).is_empty(),
            "no line inside a cell"
        );
        assert_eq!(
            painted(&s, 2).colored(p.separator),
            vec![separator],
            "a line above the second cell"
        );
        let play = icon(&s, Icon::Play, p.run);
        assert!(painted(&s, 0).texts.contains(&play), "the first cell runs");
        assert!(painted(&s, 2).texts.contains(&play), "so does the second");
        assert!(
            !painted(&s, 1).texts.iter().any(|t| t.color == p.run),
            "no marker inside a cell"
        );
    }

    #[test]
    fn gutter_numbers_and_fold_markers() {
        let mut e = Editor::new("def f():\n    return 1\n\nx = 2\n", Language::Python);
        let p = palette();
        {
            let s = scene(&e, &p);
            let number = |current| {
                let mut r = Recorder::default();
                row(&s, 3).gutter(&mut r, current, false);
                r.texts
            };
            let numbered = |color| Drawn {
                content: " 4".into(),
                at: Point::new(s.grid.numbers_x, Y),
                color,
                font: s.font,
                size: METRICS.size,
            };
            assert_eq!(number(false), vec![numbered(p.line_number)], "a number");
            assert_eq!(
                number(true),
                vec![numbered(p.line_number_current)],
                "the caret line's number"
            );
            let hover = Scene {
                hover_gutter: true,
                ..scene(&e, &p)
            };
            let mut r = Recorder::default();
            row(&hover, 0).gutter(&mut r, false, false);
            assert_eq!(
                r.texts.get(1),
                Some(&icon(&s, Icon::ChevronDown, p.fold)),
                "a fold marker under the pointer"
            );
        }
        e.apply(Action::ToggleFold(0));
        let s = scene(&e, &p);
        let mut r = Recorder::default();
        row(&s, 0).gutter(&mut r, false, true);
        assert_eq!(
            r.texts.get(1),
            Some(&icon(&s, Icon::ChevronRight, p.fold)),
            "a folded cell shows it is folded, not its run marker"
        );
    }

    #[test]
    fn indent_guides() {
        let e = Editor::new("a\nb\nc", Language::Plain);
        let p = palette();
        let s = scene(&e, &p);
        let guides = Guides {
            levels: vec![],
            active: Some((TAB_WIDTH, 0..2)),
        };
        let drawn = |line| {
            let mut r = Recorder::default();
            Row {
                scene: &s,
                line,
                y: Y,
                guides: &guides,
                levels: 2,
            }
            .guides(&mut r);
            r.quads
        };
        let at = |column| {
            let x = x(&s, column).round() + 2.0;
            span(&s, x, x + 1.0)
        };
        assert_eq!(
            drawn(1),
            vec![(at(0), p.guide), (at(TAB_WIDTH), p.guide_active)],
            "the caret's block brighter"
        );
        assert_eq!(
            drawn(2),
            vec![(at(0), p.guide), (at(TAB_WIDTH), p.guide)],
            "outside the block"
        );
    }

    #[test]
    fn find_matches_on_a_line() {
        let e = Editor::new("0123456789\nabcdefghij\nxyz", Language::Plain);
        let p = palette();
        let found = [0..11, 13..15, 19..21, 21..23];
        let s = Scene {
            found: &found,
            ..scene(&e, &p)
        };
        assert_eq!(
            painted(&s, 1).colored(p.found),
            vec![span(&s, x(&s, 2), x(&s, 4)), span(&s, x(&s, 8), x(&s, 10))],
            "matches on the line, not those ending at its start or starting at its end"
        );
    }

    #[test]
    fn problems_on_a_line() {
        let e = Editor::new("0123456789\nabcdefghij\nxyz", Language::Plain);
        let p = palette();
        let problems = [0..5, 11..11, 13..15, 21..21, 22..23];
        let s = Scene {
            problems: &problems,
            ..scene(&e, &p)
        };
        let dots = |from, to| {
            let (x0, x1) = (x(&s, from).round(), x(&s, to));
            (0u8..)
                .map(move |i| x0 + f32::from(i))
                .take_while(move |x| *x < x1)
        };
        let expected: Vec<f32> = dots(0, 1).chain(dots(2, 4)).chain(dots(10, 11)).collect();
        let drawn: Vec<f32> = painted(&s, 1)
            .colored(p.problem)
            .iter()
            .map(|b| b.x)
            .collect();
        assert_eq!(
            drawn, expected,
            "a column for an empty problem at either end, and the problem inside"
        );
    }

    #[test]
    fn wave_zigzags_along_the_bottom() {
        let e = Editor::default();
        let p = palette();
        let s = scene(&e, &p);
        let mut r = Recorder::default();
        row(&s, 0).wave(&mut r, 10.4, 16.0);
        let base = Y + s.grid.line - 3.0;
        let expected: Vec<_> = [0.0, 1.0, 2.0, 1.0, 0.0, 1.0]
            .into_iter()
            .zip(10u8..)
            .map(|(dy, x)| {
                let dot = Point::new(f32::from(x), base + dy - 1.0);
                (Rectangle::new(dot, Size::new(1.0, 1.0)), p.problem)
            })
            .collect();
        assert_eq!(r.quads, expected, "a pixel a column, up and down");
    }

    #[test]
    fn text_on_screen_in_runs_of_a_color() {
        let e = Editor::new("a\u{301}bc\n日ab\nabcdef", Language::Plain);
        e.view.scroll_columns(1);
        e.view.resize(10, 2);
        let p = palette();
        let s = scene(&e, &p);
        let drawn = |line, spans: &[Span]| {
            let mut r = Recorder::default();
            row(&s, line).text(&mut r, spans);
            r.texts
                .into_iter()
                .map(|t| (t.content, t.at, t.color))
                .collect::<Vec<_>>()
        };
        let at = |column| Point::new(x(&s, column), Y);
        assert_eq!(
            drawn(2, &[]),
            vec![("bcd".into(), at(1), p.text)],
            "the columns that fit and one more, in one run"
        );
        let keyword = [Span {
            range: 2..3,
            tag: Tag::Keyword,
        }];
        assert_eq!(
            drawn(2, &keyword),
            vec![
                ("b".into(), at(1), p.text),
                ("c".into(), at(2), p.color(Tag::Keyword)),
                ("d".into(), at(3), p.text),
            ],
            "a run per color"
        );
        assert_eq!(
            drawn(0, &[]),
            vec![("bc".into(), at(1), p.text)],
            "not a zero-width mark at the left edge"
        );
        assert_eq!(
            drawn(1, &[]),
            vec![("ab".into(), at(2), p.text)],
            "not a wide character cut by the left edge"
        );
    }
}
