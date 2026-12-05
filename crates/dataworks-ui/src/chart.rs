// SPDX-License-Identifier: Apache-2.0
//! Small, fast charts drawn on the GPU canvas.

use iced::mouse::Cursor;
use iced::widget::canvas::{self, Frame, Geometry, Path};
use iced::{Color, Element, Length, Point, Rectangle, Renderer, Size, Theme};

use crate::theme::with_alpha;

/// A bar histogram, scaled to the tallest bin.
#[derive(Debug, Clone)]
pub struct Histogram {
    counts: Vec<u64>,
    color: Color,
    baseline: Color,
    growth: f32,
}

impl Histogram {
    /// Creates a histogram of `counts` drawn in `color`.
    #[must_use]
    pub fn new(counts: Vec<u64>, color: Color, baseline: Color) -> Self {
        Self {
            counts,
            color,
            baseline,
            growth: 1.0,
        }
    }

    /// Scales bar heights by `growth` (`0..=1`), for the grow-in animation.
    #[must_use]
    pub const fn growth(mut self, growth: f32) -> Self {
        self.growth = growth.clamp(0.0, 1.0);
        self
    }

    /// Bar rectangles `(x, y, w, h)` for a canvas of `size`.
    #[must_use]
    #[allow(clippy::cast_precision_loss, reason = "counts are scaled to pixels")]
    pub fn bars(&self, size: Size) -> Vec<Rectangle> {
        let n = self.counts.len();
        let max = self.counts.iter().copied().max().unwrap_or(0);
        if n == 0 || max == 0 {
            return Vec::new();
        }
        let slot = size.width / n as f32;
        let gap = (slot * 0.18).min(2.0);
        let usable = size.height - 1.0;
        self.counts
            .iter()
            .enumerate()
            .filter(|(_, c)| **c > 0)
            .map(|(i, c)| {
                let h = (*c as f32 / max as f32 * usable).max(1.5) * self.growth;
                Rectangle::new(
                    Point::new(i as f32 * slot + gap / 2.0, usable - h),
                    Size::new((slot - gap).max(1.0), h),
                )
            })
            .collect()
    }

    /// Wraps the histogram in a canvas element of the given height.
    #[must_use]
    pub fn into_element<'a, M: 'a>(self, height: f32) -> Element<'a, M> {
        canvas::Canvas::new(self)
            .width(Length::Fill)
            .height(height)
            .into()
    }
}

impl<M> canvas::Program<M> for Histogram {
    type State = ();

    fn draw(
        &self,
        (): &(),
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        _: Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        for r in self.bars(bounds.size()) {
            let bar = Path::rounded_rectangle(r.position(), r.size(), 1.5.into());
            frame.fill(&bar, with_alpha(self.color, 0.85));
        }
        frame.fill_rectangle(
            Point::new(0.0, bounds.height - 1.0),
            Size::new(bounds.width, 1.0),
            self.baseline,
        );
        vec![frame.into_geometry()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bars_scale_to_tallest_bin() {
        let h = Histogram::new(vec![1, 0, 4, 2], Color::WHITE, Color::BLACK);
        let bars = h.bars(Size::new(100.0, 41.0));
        assert_eq!(bars.len(), 3, "empty bins are skipped");
        assert!(
            (bars[1].height - 40.0).abs() < 1e-4,
            "max bin fills the height"
        );
        assert!((bars[0].height - 10.0).abs() < 1e-4, "proportional");
        assert!(
            bars.iter().all(|b| b.y + b.height <= 40.0 + 1e-4),
            "anchored to baseline"
        );
        assert!(bars[1].x > bars[0].x, "ordered left to right");
        assert!(
            Histogram::new(vec![], Color::WHITE, Color::BLACK)
                .bars(Size::new(1.0, 1.0))
                .is_empty(),
            "no bins"
        );
        assert!(
            Histogram::new(vec![0, 0], Color::WHITE, Color::BLACK)
                .bars(Size::new(1.0, 1.0))
                .is_empty(),
            "all zero"
        );
        let half = h.clone().growth(0.5).bars(Size::new(100.0, 41.0));
        assert!(
            (half[1].height - 20.0).abs() < 1e-4,
            "growth scales heights"
        );
        assert!(
            (half[1].y + half[1].height - 40.0).abs() < 1e-4,
            "growing bars stay on the baseline"
        );
        assert!(
            (h.clone().growth(7.0).bars(Size::new(100.0, 41.0))[1].height - 40.0).abs() < 1e-4,
            "growth clamped"
        );
        let _element: Element<'_, ()> = h.into_element(40.0);
    }
}
