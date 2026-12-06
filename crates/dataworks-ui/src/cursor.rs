// SPDX-License-Identifier: Apache-2.0
//! Desktop mouse cursors. iced shows a hand over every button, as a web page
//! does; a desktop IDE keeps the arrow over buttons, tabs, tree rows and
//! toolbars and shows the hand only over links. [`desktop`] wraps the whole
//! window to turn hands into arrows; [`link`] marks the links that keep it.

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer;
use iced::advanced::widget::{Operation, Tree, Widget};
use iced::advanced::{Clipboard, Shell, overlay};
use iced::mouse::{self, Interaction};
use iced::{Element, Event, Length, Rectangle, Size, Theme, Vector};

/// What [`link`] reports for a hand, and [`desktop`] shows as one: a cursor
/// nothing else in the app uses.
const LINK: Interaction = Interaction::Alias;

/// The cursor `content` asks for, as a desktop app shows it: the arrow
/// instead of a hand, except over a [`link`].
pub fn desktop<'a, Message: 'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    Element::new(Cursors {
        content: content.into(),
        map: desktop_cursor,
    })
}

/// Marks `content` as a link, keeping the hand over it inside [`desktop`].
pub fn link<'a, Message: 'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    Element::new(Cursors {
        content: content.into(),
        map: link_cursor,
    })
}

const fn desktop_cursor(i: Interaction) -> Interaction {
    match i {
        Interaction::Pointer => Interaction::Idle,
        LINK => Interaction::Pointer,
        other => other,
    }
}

const fn link_cursor(i: Interaction) -> Interaction {
    match i {
        Interaction::Pointer => LINK,
        other => other,
    }
}

/// Wraps `content`, changing only the cursor it asks for.
struct Cursors<'a, Message> {
    content: Element<'a, Message>,
    map: fn(Interaction) -> Interaction,
}

impl<Message> Widget<Message, Theme, iced::Renderer> for Cursors<'_, Message> {
    fn tag(&self) -> iced::advanced::widget::tree::Tag {
        self.content.as_widget().tag()
    }

    fn state(&self) -> iced::advanced::widget::tree::State {
        self.content.as_widget().state()
    }

    fn children(&self) -> Vec<Tree> {
        self.content.as_widget().children()
    }

    fn diff(&self, tree: &mut Tree) {
        self.content.as_widget().diff(tree);
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content.as_widget_mut().layout(tree, renderer, limits)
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
            .operate(tree, layout, renderer, operation);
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
            tree, event, layout, cursor, renderer, clipboard, shell, viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> Interaction {
        (self.map)(
            self.content
                .as_widget()
                .mouse_interaction(tree, layout, cursor, viewport, renderer),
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
        self.content
            .as_widget()
            .draw(tree, renderer, theme, style, layout, cursor, viewport);
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, iced::Renderer>> {
        // Overlays (menus, tooltips) draw above the window; their cursors
        // are theirs.
        self.content
            .as_widget_mut()
            .overlay(tree, layout, renderer, viewport, translation)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hands_only_over_links() {
        assert_eq!(desktop_cursor(Interaction::Pointer), Interaction::Idle);
        assert_eq!(
            desktop_cursor(link_cursor(Interaction::Pointer)),
            Interaction::Pointer
        );
        assert_eq!(
            desktop_cursor(Interaction::Text),
            Interaction::Text,
            "text stays"
        );
        assert_eq!(
            desktop_cursor(Interaction::ResizingHorizontally),
            Interaction::ResizingHorizontally
        );
        assert_eq!(link_cursor(Interaction::None), Interaction::None);
    }
}
