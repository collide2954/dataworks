// SPDX-License-Identifier: Apache-2.0
//! Overlays arriving: a card that scales up from 97 % and settles a few
//! pixels into place while it fades in.
//!
//! iced has no opacity for a whole subtree, so the fade is either done by
//! the caller (drawing with [`Tokens::faded`](crate::Tokens::faded)
//! colors) or by a *veil*: a quad of the card's own background drawn over
//! it, clearing as the card arrives, so its contents fade in.
//!
//! Only drawing moves: layout and events see the card where it lands, so a
//! click during the 160 ms the motion takes still hits what it should.

use iced::advanced::layout;
use iced::advanced::mouse;
use iced::advanced::overlay;
use iced::advanced::renderer::{self, Quad, Renderer as _};
use iced::advanced::widget::{Operation, Tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget};
use iced::{
    Border, Color, Element, Event, Length, Point, Rectangle, Size, Theme, Transformation, Vector,
};

/// How far below its place a card starts, in logical pixels.
const SETTLE: f32 = 6.0;
/// The scale a card starts at.
const START_SCALE: f32 = 0.97;

/// The point a card grows from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Anchor {
    /// Its top-left corner: menus opened at the pointer.
    TopLeft,
    /// The middle of its top edge: dialogs and popups below the toolbar.
    Top,
}

/// Wraps `content`, drawn `progress` (`0..=1`, eased) of the way into
/// place. `veil` is the card's background and corner radius, to fade its
/// contents in.
pub fn appear<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    progress: f32,
    anchor: Anchor,
    veil: Option<(Color, f32)>,
) -> Element<'a, Message> {
    Element::new(Appear {
        content: content.into(),
        progress: progress.clamp(0.0, 1.0),
        anchor,
        veil,
    })
}

struct Appear<'a, Message> {
    content: Element<'a, Message>,
    progress: f32,
    anchor: Anchor,
    veil: Option<(Color, f32)>,
}

/// The transformation that draws a card with `bounds` `progress` of the
/// way into place, growing from `anchor`.
#[must_use]
pub fn transformation(bounds: Rectangle, progress: f32, anchor: Anchor) -> Transformation {
    let scale = START_SCALE + (1.0 - START_SCALE) * progress;
    let origin = match anchor {
        Anchor::TopLeft => Point::new(bounds.x, bounds.y),
        Anchor::Top => Point::new(bounds.center_x(), bounds.y),
    };
    let settle = SETTLE * (1.0 - progress);
    Transformation::translate(origin.x, origin.y + settle)
        * Transformation::scale(scale)
        * Transformation::translate(-origin.x, -origin.y)
}

impl<Message> Widget<Message, Theme, iced::Renderer> for Appear<'_, Message> {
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
        if self.progress >= 1.0 {
            self.content.as_widget().draw(
                &tree.children[0],
                renderer,
                theme,
                style,
                layout,
                cursor,
                viewport,
            );
            return;
        }
        let card = layout.bounds();
        let transform = transformation(card, self.progress, self.anchor);
        renderer.with_layer(*viewport, |renderer| {
            renderer.with_transformation(transform, |renderer| {
                self.content.as_widget().draw(
                    &tree.children[0],
                    renderer,
                    theme,
                    style,
                    layout,
                    cursor,
                    viewport,
                );
                if let Some((color, radius)) = self.veil {
                    let veil = Color {
                        a: color.a * (1.0 - self.progress),
                        ..color
                    };
                    renderer.with_layer(card, |renderer| {
                        renderer.fill_quad(
                            Quad {
                                bounds: card,
                                border: Border {
                                    radius: radius.into(),
                                    ..Border::default()
                                },
                                ..Quad::default()
                            },
                            veil,
                        );
                    });
                }
            });
        });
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
    fn cards_settle_into_place() {
        let card = Rectangle::new(Point::new(100.0, 50.0), Size::new(200.0, 100.0));
        let landed = transformation(card, 1.0, Anchor::Top);
        let corner = Point::new(100.0, 50.0) * landed;
        assert!((corner.x - 100.0).abs() < 1e-3 && (corner.y - 50.0).abs() < 1e-3);

        let start = transformation(card, 0.0, Anchor::TopLeft);
        let corner = Point::new(100.0, 50.0) * start;
        assert!((corner.x - 100.0).abs() < 1e-3, "grows from its corner");
        assert!((corner.y - 56.0).abs() < 1e-3, "starts lower");
        let far = Point::new(300.0, 150.0) * start;
        assert!(far.x < 300.0 && far.y < 156.0, "smaller");

        let top = transformation(card, 0.0, Anchor::Top);
        let middle = Point::new(200.0, 50.0) * top;
        assert!((middle.x - 200.0).abs() < 1e-3, "grows from its top middle");
    }
}
