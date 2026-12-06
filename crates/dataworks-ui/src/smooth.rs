// SPDX-License-Identifier: Apache-2.0
//! Smooth wheel scrolling for lists. iced's scrollable jumps 60 pixels per
//! wheel notch; [`wheel`] wraps one so each notch glides there over a few
//! frames instead, as JetBrains IDEs scroll. Touchpads, which already send
//! pixels, Ctrl or ⌘ with the wheel (zoom), and reduced motion pass straight
//! through.

use std::time::{Duration, Instant};

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer;
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Shell, Widget, overlay};
use iced::keyboard::{self, Modifiers};
use iced::mouse::{self, ScrollDelta};
use iced::{Element, Event, Length, Point, Rectangle, Size, Theme, Vector, window};

use crate::hover::motion_on;

/// Pixels a wheel notch scrolls, as iced's scrollable.
const LINE: f32 = 60.0;
/// How quickly a glide settles: the time constant of its ease-out.
const SETTLE: Duration = Duration::from_millis(45);
/// The longest step a glide takes in one frame, after a stall.
const MAX_FRAME: Duration = Duration::from_millis(50);

/// Wraps a scrollable so wheel notches glide.
pub fn wheel<'a, Message: 'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    Element::new(Smooth {
        content: content.into(),
    })
}

struct Smooth<'a, Message> {
    content: Element<'a, Message>,
}

/// A glide in progress.
#[derive(Debug, Clone, Copy, Default)]
struct Glide {
    /// Pixels still to scroll, as a wheel's pixel delta.
    left: Vector,
    /// Where the pointer was at the last notch.
    at: Point,
    /// The last frame.
    last: Option<Instant>,
    mods: Modifiers,
}

impl Glide {
    /// Adds a notch of `x`, `y` lines at `at`.
    fn notch(&mut self, x: f32, y: f32, at: Point) {
        // Shift turns a vertical wheel horizontal; macOS has done so already.
        let (x, y) = if self.mods.shift() && !cfg!(target_os = "macos") {
            (y, x)
        } else {
            (x, y)
        };
        self.left += Vector::new(x, y) * LINE;
        self.at = at;
    }

    /// The part of the glide to scroll in the frame at `now`.
    fn step(&mut self, now: Instant) -> Option<Vector> {
        if self.left.x == 0.0 && self.left.y == 0.0 {
            self.last = None;
            return None;
        }
        let dt = self
            .last
            .map_or(Duration::from_millis(16), |l| {
                now.saturating_duration_since(l)
            })
            .min(MAX_FRAME);
        self.last = Some(now);
        let share = 1.0 - (-dt.as_secs_f32() / SETTLE.as_secs_f32()).exp();
        let mut step = self.left * share;
        let rest = self.left - step;
        if rest.x.abs() < 0.5 && rest.y.abs() < 0.5 {
            step = self.left;
        }
        self.left -= step;
        Some(step)
    }

    const fn is_moving(&self) -> bool {
        self.left.x != 0.0 || self.left.y != 0.0
    }
}

impl<Message> Widget<Message, Theme, iced::Renderer> for Smooth<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Glide>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Glide::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let glide = tree.state.downcast_mut::<Glide>();
        match event {
            Event::Keyboard(keyboard::Event::ModifiersChanged(m)) => glide.mods = *m,
            Event::Mouse(mouse::Event::WheelScrolled {
                delta: ScrollDelta::Lines { x, y },
            }) if motion_on() && !glide.mods.control() && !glide.mods.logo() => {
                if let Some(at) = cursor.position_over(layout.bounds()) {
                    glide.notch(*x, *y, at);
                    shell.capture_event();
                    shell.request_redraw();
                    return;
                }
            }
            Event::Window(window::Event::RedrawRequested(now)) => {
                if let Some(step) = glide.step(*now) {
                    let at = glide.at;
                    if glide.is_moving() {
                        shell.request_redraw();
                    }
                    let scrolled = Event::Mouse(mouse::Event::WheelScrolled {
                        delta: ScrollDelta::Pixels {
                            x: step.x,
                            y: step.y,
                        },
                    });
                    self.content.as_widget_mut().update(
                        &mut tree.children[0],
                        &scrolled,
                        layout,
                        mouse::Cursor::Available(at),
                        renderer,
                        clipboard,
                        shell,
                        viewport,
                    );
                }
            }
            _ => {}
        }
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, iced::Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_notch_glides_the_whole_way() {
        let mut g = Glide::default();
        let t0 = Instant::now();
        g.notch(0.0, -1.0, Point::ORIGIN);
        let mut total = 0.0;
        let mut frames = 0;
        let mut now = t0;
        while let Some(step) = g.step(now) {
            total += step.y;
            frames += 1;
            now += Duration::from_millis(16);
            assert!(frames < 60, "settles");
        }
        assert!((total + LINE).abs() < 1e-3, "all of it: {total}");
        assert!(frames > 3, "over several frames: {frames}");
        assert!(!g.is_moving());
    }

    #[test]
    fn the_first_frame_moves_least_after_the_start() {
        let mut g = Glide::default();
        let t0 = Instant::now();
        g.notch(0.0, 2.0, Point::ORIGIN);
        let first = g.step(t0).unwrap().y;
        let second = g.step(t0 + Duration::from_millis(16)).unwrap().y;
        assert!(
            first > second && second > 0.0,
            "eases out: {first} {second}"
        );
        // A stall does not jump past the glide.
        let late = g.step(t0 + Duration::from_secs(5)).unwrap().y;
        assert!(late < 2.0 * LINE);
    }

    #[test]
    fn shift_scrolls_sideways() {
        let mut g = Glide {
            mods: Modifiers::SHIFT,
            ..Glide::default()
        };
        g.notch(0.0, 1.0, Point::ORIGIN);
        if cfg!(target_os = "macos") {
            assert!(g.left.y > 0.0);
        } else {
            assert!(g.left.x > 0.0 && g.left.y == 0.0);
        }
    }
}
