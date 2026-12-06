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

/// The highlights of `lines`, asking once per run of consecutive lines.
fn highlights(editor: &Editor, lines: &[usize]) -> Vec<Vec<Span>> {
    let mut out = Vec::with_capacity(lines.len());
    let mut i = 0;
    while i < lines.len() {
        let mut j = i + 1;
        while j < lines.len() && lines[j] == lines[j - 1] + 1 {
            j += 1;
        }
        out.extend(editor.highlight(lines[i]..lines[j - 1] + 1));
        i = j;
    }
    out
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
                let range = s.range();
                // Ending before this line, or starting on the next one.
                if range.is_empty() || range.end < start || range.start > end {
                    continue;
                }
                let from = display_column(text, range.start.max(start) - start);
                let to = if range.end > end {
                    display_width(text) + 1
                } else {
                    display_column(text, range.end - start)
                };
                Self::fill(r, self.rect(self.x(from), self.x(to)), palette.selection);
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
