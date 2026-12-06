// SPDX-License-Identifier: Apache-2.0
//! Hover highlights that fade in and out instead of snapping.
//!
//! iced draws a button's style from its status alone, with no notion of
//! time, so the highlight is drawn here instead: [`fade`] wraps a button
//! styled with [`style::quiet`](crate::style::quiet) (no hover background
//! of its own) and draws the hover background beneath it, at an opacity
//! that follows the pointer over [`motion::FAST`] in and
//! [`motion::STANDARD`] out.
//!
//! Whether highlights move at all is a process-wide preference
//! ([`set_motion`]), off until the app turns it on, so screenshots, tests
//! and reduced motion see highlights change at once.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use iced::advanced::layout;
use iced::advanced::mouse;
use iced::advanced::overlay;
use iced::advanced::renderer::{self, Quad, Renderer as _};
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget};
use iced::{Border, Color, Element, Event, Length, Rectangle, Size, Theme, Vector, window};

use iced::widget::Button;

use crate::motion::{self, Tween};
use crate::{Tokens, style};

static MOTION: AtomicBool = AtomicBool::new(false);

/// Turns fading highlights on or off for the whole process.
pub fn set_motion(on: bool) {
    MOTION.store(on, Ordering::Relaxed);
}

pub(crate) fn motion_on() -> bool {
    MOTION.load(Ordering::Relaxed)
}

/// How lit a highlight is, following the pointer.
#[derive(Debug, Clone, Copy, Default)]
pub struct Level {
    hovered: bool,
    tween: Option<Tween>,
}

impl Level {
    /// Notes whether the pointer is over the widget at `now`; returns
    /// whether that changed.
    pub fn set(&mut self, hovered: bool, now: Instant, motion: bool) -> bool {
        if hovered == self.hovered {
            return false;
        }
        self.hovered = hovered;
        let to = if hovered { 1.0 } else { 0.0 };
        let tween = self
            .tween
            .get_or_insert_with(|| Tween::settled(1.0 - to, now));
        if motion {
            let duration = if hovered {
                motion::FAST
            } else {
                motion::STANDARD
            };
            tween.go(to, now, duration);
        } else {
            tween.jump(to);
        }
        true
    }

    /// The highlight's opacity at `now`, `0..=1`.
    #[must_use]
    pub fn value(&self, now: Instant) -> f32 {
        #[allow(clippy::cast_possible_truncation, reason = "0..=1")]
        self.tween
            .map_or(0.0, |t| t.value(now).clamp(0.0, 1.0) as f32)
    }

    /// Whether the highlight is still changing at `now`.
    #[must_use]
    pub fn is_animating(&self, now: Instant) -> bool {
        self.tween.is_some_and(|t| t.is_animating(now))
    }
}

/// A borderless button whose hover highlight fades: [`style::ghost`]
/// drawn with [`fade`], pressing `on_press`. An `active` button stays lit,
/// and one with nothing to do never lights.
///
/// [`style::ghost`]: crate::style::ghost
pub fn ghost<'a, Message: Clone + 'a>(
    button: Button<'a, Message>,
    t: Tokens,
    active: bool,
    on_press: Option<Message>,
) -> Element<'a, Message> {
    let lit = !active && on_press.is_some();
    let b = button
        .style(style::quiet(t, active))
        .on_press_maybe(on_press);
    fade(
        b,
        if lit { t.bg_hover } else { Color::TRANSPARENT },
        style::RADIUS_SM,
    )
}

/// A tab whose hover highlight fades, as [`ghost`].
pub fn tab<'a, Message: Clone + 'a>(
    button: Button<'a, Message>,
    t: Tokens,
    active: bool,
    on_press: Message,
) -> Element<'a, Message> {
    let color = if active {
        Color::TRANSPARENT
    } else {
        t.bg_hover
    };
    let b = button.style(style::quiet_tab(t, active)).on_press(on_press);
    fade(b, color, style::RADIUS_SM)
}

/// Wraps `content`, drawing `color` with corner `radius` beneath it while
/// the pointer is over it.
pub fn fade<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    color: Color,
    radius: f32,
) -> Element<'a, Message> {
    Element::new(Fade {
        content: content.into(),
        color,
        radius,
    })
}

struct Fade<'a, Message> {
    content: Element<'a, Message>,
    color: Color,
    radius: f32,
}

impl<Message> Widget<Message, Theme, iced::Renderer> for Fade<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Level>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Level::default())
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
        let level = tree.state.downcast_mut::<Level>();
        let now = match event {
            Event::Window(window::Event::RedrawRequested(now)) => *now,
            _ => Instant::now(),
        };
        let over = cursor.is_over(layout.bounds());
        if level.set(over, now, motion_on()) || level.is_animating(now) {
            shell.request_redraw();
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
        let lit = tree.state.downcast_ref::<Level>().value(Instant::now());
        if lit > 0.0 {
            renderer.fill_quad(
                Quad {
                    bounds: layout.bounds(),
                    border: Border {
                        radius: self.radius.into(),
                        ..Border::default()
                    },
                    ..Quad::default()
                },
                Color {
                    a: self.color.a * lit,
                    ..self.color
                },
            );
        }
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
    use std::time::Duration;

    use super::*;

    #[test]
    fn highlights_follow_the_pointer() {
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        let mut l = Level::default();
        assert!(l.value(t0) < f32::EPSILON, "unlit at first");
        assert!(!l.set(false, t0, true), "nothing changed");
        assert!(l.set(true, t0, true), "entered");
        assert!(l.value(t0) < 0.01 && l.is_animating(ms(10)), "fades in");
        let half = l.value(ms(60));
        assert!(half > 0.3 && half < 1.0, "part way: {half}");
        assert!((l.value(ms(120)) - 1.0).abs() < 1e-6, "lit");
        assert!(l.set(false, ms(200), true), "left");
        assert!(l.value(ms(250)) > 0.0, "fades out more slowly");
        assert!(l.value(ms(360)) < f32::EPSILON, "gone");

        // Leaving half way fades out from where it was, without a jump.
        l.set(true, ms(400), true);
        let at = l.value(ms(430));
        l.set(false, ms(430), true);
        assert!((l.value(ms(430)) - at).abs() < 1e-6);
    }

    #[test]
    fn without_motion_highlights_snap() {
        let t0 = Instant::now();
        let mut l = Level::default();
        l.set(true, t0, false);
        assert!((l.value(t0) - 1.0).abs() < 1e-6 && !l.is_animating(t0));
        l.set(false, t0, false);
        assert!(l.value(t0) < f32::EPSILON);
    }
}
