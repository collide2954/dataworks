// SPDX-License-Identifier: Apache-2.0
//! A splitter: the gap between two islands, dragged to resize them.
//!
//! The splitter reports how far the cursor has moved since the press, not
//! per-move deltas, so a size the app clamps never drifts away from the
//! cursor. It draws nothing until hovered or dragged, then a thin accent
//! line, as in JetBrains IDEs.

use iced::mouse::{self, Cursor, Interaction};
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, Path};
use iced::{Element, Length, Point, Rectangle, Renderer, Size, Theme};

use crate::Tokens;

/// Which way a splitter moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    /// A vertical bar between side-by-side islands, dragged left and right.
    Horizontal,
    /// A horizontal bar between stacked islands, dragged up and down.
    Vertical,
}

impl Axis {
    const fn along(self, p: Point) -> f32 {
        match self {
            Self::Horizontal => p.x,
            Self::Vertical => p.y,
        }
    }
}

/// Splitter interaction state.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct State {
    /// Where the drag started, along the axis.
    pressed: Option<f32>,
    hovered: bool,
}

/// A draggable gap between islands.
pub struct Splitter<'a, Message> {
    axis: Axis,
    thickness: f32,
    tokens: Tokens,
    on_drag: Box<dyn Fn(f32) -> Message + 'a>,
    on_release: Message,
}

impl<'a, Message: Clone + 'a> Splitter<'a, Message> {
    /// A splitter `thickness` wide. `on_drag` receives the distance moved
    /// since the press (positive is right or down); `on_release` ends a drag.
    pub fn new(
        axis: Axis,
        thickness: f32,
        tokens: Tokens,
        on_drag: impl Fn(f32) -> Message + 'a,
        on_release: Message,
    ) -> Self {
        Self {
            axis,
            thickness,
            tokens,
            on_drag: Box::new(on_drag),
            on_release,
        }
    }

    /// The splitter as an element.
    pub fn into_element(self) -> Element<'a, Message> {
        let (w, h) = match self.axis {
            Axis::Horizontal => (Length::Fixed(self.thickness), Length::Fill),
            Axis::Vertical => (Length::Fill, Length::Fixed(self.thickness)),
        };
        canvas::Canvas::new(self).width(w).height(h).into()
    }
}

impl<Message: Clone> canvas::Program<Message> for Splitter<'_, Message> {
    type State = State;

    fn update(
        &self,
        state: &mut State,
        event: &Event,
        bounds: Rectangle,
        cursor: Cursor,
    ) -> Option<Action<Message>> {
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let p = cursor.position_over(bounds)?;
                state.pressed = Some(self.axis.along(p));
                Some(Action::request_redraw().and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) => {
                if let Some(start) = state.pressed {
                    let moved = self.axis.along(*position) - start;
                    return Some(Action::publish((self.on_drag)(moved)).and_capture());
                }
                let hovered = cursor.is_over(bounds);
                (hovered != state.hovered).then(|| {
                    state.hovered = hovered;
                    Action::request_redraw()
                })
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                state.pressed.take()?;
                state.hovered = cursor.is_over(bounds);
                Some(Action::publish(self.on_release.clone()))
            }
            Event::Mouse(mouse::Event::CursorLeft) if state.pressed.is_none() => {
                state.hovered.then(|| {
                    state.hovered = false;
                    Action::request_redraw()
                })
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
        if !state.hovered && state.pressed.is_none() {
            return Vec::new();
        }
        let mut frame = Frame::new(renderer, bounds.size());
        let line = 2.0;
        let rect = match self.axis {
            Axis::Horizontal => Rectangle::new(
                Point::new((bounds.width - line) / 2.0, 0.0),
                Size::new(line, bounds.height),
            ),
            Axis::Vertical => Rectangle::new(
                Point::new(0.0, (bounds.height - line) / 2.0),
                Size::new(bounds.width, line),
            ),
        };
        frame.fill(
            &Path::rectangle(rect.position(), rect.size()),
            self.tokens.accent,
        );
        vec![frame.into_geometry()]
    }

    fn mouse_interaction(&self, state: &State, bounds: Rectangle, cursor: Cursor) -> Interaction {
        if state.pressed.is_some() || cursor.is_over(bounds) {
            match self.axis {
                Axis::Horizontal => Interaction::ResizingHorizontally,
                Axis::Vertical => Interaction::ResizingVertically,
            }
        } else {
            Interaction::None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::widget::canvas::Program;

    #[derive(Debug, Clone, PartialEq)]
    enum Msg {
        Drag(f32),
        Done,
    }

    fn splitter(axis: Axis) -> Splitter<'static, Msg> {
        Splitter::new(axis, 6.0, Tokens::DARK, Msg::Drag, Msg::Done)
    }

    fn mouse(e: mouse::Event) -> Event {
        Event::Mouse(e)
    }

    fn published(action: Option<Action<Msg>>) -> Option<Msg> {
        action.and_then(|a| a.into_inner().0)
    }

    #[test]
    fn drags_report_distance_from_the_press() {
        let s = splitter(Axis::Horizontal);
        let bounds = Rectangle::new(Point::new(100.0, 0.0), Size::new(6.0, 400.0));
        let mut state = State::default();
        let over = Cursor::Available(Point::new(103.0, 50.0));
        let press = mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
        assert!(
            s.update(&mut state, &press, bounds, over).is_some(),
            "pressed"
        );
        assert_eq!(state.pressed, Some(103.0), "start recorded");
        assert_eq!(
            s.mouse_interaction(&state, bounds, Cursor::Unavailable),
            Interaction::ResizingHorizontally,
            "resize cursor while dragging"
        );
        for (x, want) in [(150.0, 47.0), (90.0, -13.0)] {
            let moved = mouse(mouse::Event::CursorMoved {
                position: Point::new(x, 300.0),
            });
            let far = Cursor::Available(Point::new(x, 300.0));
            assert_eq!(
                published(s.update(&mut state, &moved, bounds, far)),
                Some(Msg::Drag(want)),
                "distance since the press, even off the splitter"
            );
        }
        let release = mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
        assert_eq!(
            published(s.update(&mut state, &release, bounds, over)),
            Some(Msg::Done),
            "released"
        );
        assert!(
            state.pressed.is_none() && state.hovered,
            "idle, still hovered"
        );
        assert!(
            s.update(&mut state, &release, bounds, over).is_none(),
            "a stray release does nothing"
        );
    }

    #[test]
    #[expect(clippy::float_cmp, reason = "coordinates are exact")]
    fn hover_and_presses_elsewhere() {
        let s = splitter(Axis::Vertical);
        let bounds = Rectangle::new(Point::new(0.0, 200.0), Size::new(500.0, 6.0));
        let mut state = State::default();
        let away = Cursor::Available(Point::new(10.0, 10.0));
        let press = mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
        assert!(
            s.update(&mut state, &press, bounds, away).is_none(),
            "press elsewhere"
        );
        let onto = Point::new(10.0, 202.0);
        let moved = mouse(mouse::Event::CursorMoved { position: onto });
        assert!(
            s.update(&mut state, &moved, bounds, Cursor::Available(onto))
                .is_some(),
            "hover redraws"
        );
        assert!(state.hovered, "hovered");
        assert!(
            s.update(&mut state, &moved, bounds, Cursor::Available(onto))
                .is_none(),
            "no change, no redraw"
        );
        assert_eq!(
            s.mouse_interaction(&state, bounds, Cursor::Available(onto)),
            Interaction::ResizingVertically,
            "vertical resize cursor"
        );
        assert_eq!(
            s.mouse_interaction(&state, bounds, away),
            Interaction::None,
            "normal cursor away"
        );
        let left = mouse(mouse::Event::CursorLeft);
        assert!(
            s.update(&mut state, &left, bounds, away).is_some(),
            "leaving redraws"
        );
        assert!(
            s.update(&mut state, &left, bounds, away).is_none(),
            "already left"
        );
        let other = Event::Keyboard(iced::keyboard::Event::ModifiersChanged(
            iced::keyboard::Modifiers::empty(),
        ));
        assert!(
            s.update(&mut state, &other, bounds, away).is_none(),
            "other events"
        );
        assert_eq!(Axis::Vertical.along(onto), 202.0, "vertical axis reads y");
    }
}
