// SPDX-License-Identifier: Apache-2.0
//! A card that shows when the pointer rests on one part of a widget.
//!
//! iced's tooltip times the rest from when the pointer enters the widget,
//! so one tooltip over a whole grid would show its card at once on the next
//! cell. [`Rest`] takes a key naming what the pointer is on; the wait
//! starts again whenever the key changes, and the card opens beside the
//! pointer, kept inside the window.

use std::time::{Duration, Instant};

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{self, Widget, tree};
use iced::advanced::{Clipboard, Shell, mouse, overlay, renderer};
use iced::{Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector, window};

/// Space between the pointer and the card.
const OFFSET: Vector = Vector::new(12.0, 18.0);

/// `content`, with `card` beside the pointer once it has rested on the
/// same `key` for `delay`. No card, no wait.
pub struct Rest<'a, Message> {
    content: Element<'a, Message>,
    card: Element<'a, Message>,
    has_card: bool,
    key: u64,
    delay: Duration,
}

impl<'a, Message: 'a> Rest<'a, Message> {
    /// `content` with `card` for what the pointer rests on, named by `key`.
    pub fn new(
        content: impl Into<Element<'a, Message>>,
        card: Option<Element<'a, Message>>,
        key: u64,
        delay: Duration,
    ) -> Self {
        let has_card = card.is_some();
        Self {
            content: content.into(),
            card: card.unwrap_or_else(|| iced::widget::Space::new().into()),
            has_card,
            key,
            delay,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
enum State {
    /// No card wanted.
    #[default]
    Idle,
    /// Resting on `key` since `at`.
    Waiting { key: u64, at: Instant },
    /// The card is open, placed for the pointer at `at`.
    Open { key: u64, at: Point },
}

impl<Message> Widget<Message, Theme, Renderer> for Rest<'_, Message> {
    fn children(&self) -> Vec<widget::Tree> {
        vec![
            widget::Tree::new(&self.content),
            widget::Tree::new(&self.card),
        ]
    }

    fn diff(&self, tree: &mut widget::Tree) {
        tree.diff_children(&[self.content.as_widget(), self.card.as_widget()]);
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut widget::Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn update(
        &mut self,
        tree: &mut widget::Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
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
        if !matches!(
            event,
            Event::Mouse(_) | Event::Window(window::Event::RedrawRequested(_))
        ) {
            return;
        }
        let state = tree.state.downcast_mut::<State>();
        let next = self.next(
            *state,
            cursor.position_over(layout.bounds()),
            Instant::now(),
        );
        if let State::Waiting { at, .. } = next {
            shell.request_redraw_at(at + self.delay);
        }
        if matches!(*state, State::Open { .. }) != matches!(next, State::Open { .. }) {
            shell.invalidate_layout();
            shell.request_redraw();
        }
        *state = next;
    }

    fn mouse_interaction(
        &self,
        tree: &widget::Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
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
        tree: &widget::Tree,
        renderer: &mut Renderer,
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
        tree: &'b mut widget::Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        let state = *tree.state.downcast_ref::<State>();
        let [content_tree, card_tree] = tree.children.as_mut_slice() else {
            return None;
        };
        let content = self.content.as_widget_mut().overlay(
            content_tree,
            layout,
            renderer,
            viewport,
            translation,
        );
        let card = match state {
            State::Open { key, at } if self.has_card && key == self.key => {
                Some(overlay::Element::new(Box::new(Card {
                    element: &mut self.card,
                    tree: card_tree,
                    at: at + translation,
                })))
            }
            _ => None,
        };
        match (content, card) {
            (None, None) => None,
            (content, card) => Some(
                overlay::Group::with_children(content.into_iter().chain(card).collect()).overlay(),
            ),
        }
    }

    fn operate(
        &mut self,
        tree: &mut widget::Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn widget::Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }
}

impl<Message> Rest<'_, Message> {
    /// The state after an event with the pointer at `over` (if over the
    /// content) at time `now`.
    fn next(&self, state: State, over: Option<Point>, now: Instant) -> State {
        let Some(over) = over.filter(|_| self.has_card) else {
            return State::Idle;
        };
        match state {
            State::Waiting { key, at } if key == self.key => {
                if now.duration_since(at) >= self.delay {
                    State::Open { key, at: over }
                } else {
                    state
                }
            }
            State::Open { key, .. } if key == self.key => state,
            _ if self.delay.is_zero() => State::Open {
                key: self.key,
                at: over,
            },
            _ => State::Waiting {
                key: self.key,
                at: now,
            },
        }
    }
}

impl<'a, Message: 'a> From<Rest<'a, Message>> for Element<'a, Message> {
    fn from(rest: Rest<'a, Message>) -> Self {
        Element::new(rest)
    }
}

/// The open card.
struct Card<'a, 'b, Message> {
    element: &'b mut Element<'a, Message>,
    tree: &'b mut widget::Tree,
    /// The pointer, in window coordinates.
    at: Point,
}

impl<Message> overlay::Overlay<Message, Theme, Renderer> for Card<'_, '_, Message> {
    fn layout(&mut self, renderer: &Renderer, bounds: Size) -> layout::Node {
        let node = self.element.as_widget_mut().layout(
            self.tree,
            renderer,
            &layout::Limits::new(Size::ZERO, bounds),
        );
        let size = node.size();
        node.move_to(place(self.at, size, bounds))
    }

    fn draw(
        &self,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
    ) {
        self.element.as_widget().draw(
            self.tree,
            renderer,
            theme,
            style,
            layout,
            cursor,
            &Rectangle::with_size(Size::INFINITE),
        );
    }
}

/// Where a card of `size` opens for the pointer at `at` in a window of
/// `bounds`: below and to the right, or above and to the left where there
/// is no room, and never outside the window.
fn place(at: Point, size: Size, bounds: Size) -> Point {
    let x = if at.x + OFFSET.x + size.width <= bounds.width {
        at.x + OFFSET.x
    } else {
        at.x - OFFSET.x - size.width
    };
    let y = if at.y + OFFSET.y + size.height <= bounds.height {
        at.y + OFFSET.y
    } else {
        at.y - OFFSET.y - size.height
    };
    Point::new(
        x.clamp(0.0, (bounds.width - size.width).max(0.0)),
        y.clamp(0.0, (bounds.height - size.height).max(0.0)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rest(card: bool, key: u64) -> Rest<'static, ()> {
        let card = card.then(|| iced::widget::text("card").into());
        Rest::new(
            iced::widget::text("content"),
            card,
            key,
            Duration::from_millis(500),
        )
    }

    #[test]
    fn waits_on_one_key() {
        let t0 = Instant::now();
        let p = Some(Point::new(5.0, 5.0));
        let r = rest(true, 1);
        let waiting = r.next(State::Idle, p, t0);
        assert_eq!(waiting, State::Waiting { key: 1, at: t0 }, "starts waiting");
        let early = t0 + Duration::from_millis(100);
        assert_eq!(r.next(waiting, p, early), waiting, "still waiting");
        let late = t0 + Duration::from_millis(600);
        let open = r.next(waiting, p, late);
        assert_eq!(
            open,
            State::Open {
                key: 1,
                at: Point::new(5.0, 5.0)
            },
            "opens"
        );
        assert_eq!(
            r.next(open, Some(Point::new(9.0, 9.0)), late),
            open,
            "stays put"
        );
        // Another key: the wait starts again.
        let other = rest(true, 2);
        assert_eq!(
            other.next(open, p, late),
            State::Waiting { key: 2, at: late }
        );
        // No card, or the pointer gone: idle.
        assert_eq!(rest(false, 1).next(waiting, p, late), State::Idle);
        assert_eq!(r.next(open, None, late), State::Idle);
        // No delay: open at once.
        let now = Rest::<()>::new(
            iced::widget::text("c"),
            Some(iced::widget::text("card").into()),
            3,
            Duration::ZERO,
        );
        assert!(matches!(
            now.next(State::Idle, p, t0),
            State::Open { key: 3, .. }
        ));
    }

    #[test]
    fn places_cards_inside_the_window() {
        let window = Size::new(800.0, 600.0);
        let card = Size::new(200.0, 100.0);
        assert_eq!(
            place(Point::new(100.0, 100.0), card, window),
            Point::new(112.0, 118.0),
            "below and right"
        );
        assert_eq!(
            place(Point::new(700.0, 550.0), card, window),
            Point::new(488.0, 432.0),
            "above and left near the corner"
        );
        assert_eq!(
            place(Point::new(10.0, 10.0), Size::new(900.0, 700.0), window),
            Point::ORIGIN,
            "too big: pinned to the corner"
        );
    }
}
