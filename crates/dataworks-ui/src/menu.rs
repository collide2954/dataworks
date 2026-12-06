// SPDX-License-Identifier: Apache-2.0
//! Context menus, drawn as in the JetBrains New UI: a raised, rounded
//! popup of 28 px rows, each with an optional icon, its name and its
//! shortcut, with thin separators between groups.
//!
//! [`right_clicks`] wraps the whole window and reports where each right
//! press lands, so the parts that open a menu only say which one.

use iced::advanced::layout;
use iced::advanced::mouse;
use iced::advanced::overlay;
use iced::advanced::renderer;
use iced::advanced::widget::{Operation, Tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget};
use iced::widget::{Space, button, column, container, row, text};
use iced::{
    Alignment, Background, Border, Color, Element, Event, Length, Padding, Point, Rectangle,
    Shadow, Size, Theme, Vector,
};

use crate::icon::Icon;
use crate::theme::{Tokens, with_alpha};
use crate::{fonts, style};

/// Height of one item.
pub const ITEM_HEIGHT: f32 = 28.0;
/// Space around the items, inside the border.
pub const PADDING: f32 = 6.0;
/// Height a separator takes, with its margins.
pub const SEPARATOR_HEIGHT: f32 = 9.0;
/// The narrowest a menu is drawn.
pub const MIN_WIDTH: f32 = 200.0;
/// The widest a menu is drawn; longer names are cut.
pub const MAX_WIDTH: f32 = 380.0;

/// One action in a menu.
#[derive(Debug, Clone)]
pub struct Item<Message> {
    /// What it does, in title case as in JetBrains menus.
    pub label: String,
    /// Shown at the left, in the item's color.
    pub icon: Option<Icon>,
    /// The key that does the same, shown at the right.
    pub shortcut: Option<String>,
    /// What choosing it sends; `None` shows it dimmed.
    pub on_press: Option<Message>,
    /// Red, for actions that destroy something.
    pub danger: bool,
}

impl<Message> Item<Message> {
    /// An item that sends `message`.
    pub fn new(label: impl Into<String>, message: Message) -> Self {
        Self {
            label: label.into(),
            icon: None,
            shortcut: None,
            on_press: Some(message),
            danger: false,
        }
    }

    /// An item shown dimmed, doing nothing.
    pub fn disabled(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            icon: None,
            shortcut: None,
            on_press: None,
            danger: false,
        }
    }

    /// Sets the icon.
    #[must_use]
    pub const fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Sets the shortcut shown, if there is one.
    #[must_use]
    pub fn shortcut(mut self, shortcut: Option<String>) -> Self {
        self.shortcut = shortcut.filter(|s| !s.is_empty());
        self
    }

    /// Marks it as destructive.
    #[must_use]
    pub const fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    /// Only enabled when `on` holds.
    #[must_use]
    pub fn enabled(mut self, on: bool) -> Self {
        if !on {
            self.on_press = None;
        }
        self
    }
}

/// A row of a menu.
#[derive(Debug, Clone)]
pub enum Entry<Message> {
    /// An action.
    Item(Item<Message>),
    /// A line between groups.
    Separator,
}

impl<Message> From<Item<Message>> for Entry<Message> {
    fn from(item: Item<Message>) -> Self {
        Self::Item(item)
    }
}

/// Removes separators at either end and doubled ones, so menus built from
/// optional groups never show a stray line.
#[must_use]
pub fn tidy<Message>(entries: Vec<Entry<Message>>) -> Vec<Entry<Message>> {
    let mut out: Vec<Entry<Message>> = Vec::with_capacity(entries.len());
    for e in entries {
        if matches!(e, Entry::Separator) && matches!(out.last(), None | Some(Entry::Separator)) {
            continue;
        }
        out.push(e);
    }
    if matches!(out.last(), Some(Entry::Separator)) {
        out.pop();
    }
    out
}

/// The indexes of the entries that can be chosen, in order: what the arrow
/// keys move through.
#[must_use]
pub fn choosable<Message>(entries: &[Entry<Message>]) -> Vec<usize> {
    entries
        .iter()
        .enumerate()
        .filter(|(_, e)| {
            matches!(
                e,
                Entry::Item(Item {
                    on_press: Some(_),
                    ..
                })
            )
        })
        .map(|(i, _)| i)
        .collect()
}

/// The size `entries` are drawn at.
#[must_use]
pub fn size<Message>(entries: &[Entry<Message>]) -> Size {
    let mut height = 2.0 * PADDING + 2.0;
    let mut width: f32 = MIN_WIDTH;
    // Inter and the shortcut font average about 7 px a character at 13 px.
    for e in entries {
        match e {
            Entry::Item(item) => {
                height += ITEM_HEIGHT;
                let chars = item.label.chars().count()
                    + item.shortcut.as_ref().map_or(0, |s| s.chars().count() + 6);
                #[allow(clippy::cast_precision_loss, reason = "a few dozen characters")]
                let w = chars as f32 * 7.0 + 2.0 * PADDING + 60.0;
                width = width.max(w);
            }
            Entry::Separator => height += SEPARATOR_HEIGHT,
        }
    }
    Size::new(width.min(MAX_WIDTH), height)
}

/// Where a menu of `size` opens under `button` in a window of `window`:
/// its left edge under the button's, or, where it would not fit, its right
/// edge under the button's, as JetBrains IDEs align a button's menu.
/// Where there is no room below (a status bar button), it opens above.
#[must_use]
pub fn place_under(button: Rectangle, size: Size, window: Size) -> Point {
    let below = Point::new(button.x, button.y + button.height);
    let mut at = place(below, size, window);
    if at.x < below.x {
        at.x = (button.x + button.width - size.width).max(4.0);
    }
    if at.y < below.y {
        at.y = (button.y - size.height).max(4.0);
    }
    at
}

/// Where a menu of `size` opens for a press at `at` in a window of
/// `window`: below and right of the pointer, flipped up or left where it
/// would not fit, and never off screen.
#[must_use]
pub fn place(at: Point, size: Size, window: Size) -> Point {
    const MARGIN: f32 = 4.0;
    let x = if at.x + size.width + MARGIN > window.width {
        (at.x - size.width).max(MARGIN)
    } else {
        at.x
    };
    let y = if at.y + size.height + MARGIN > window.height {
        (at.y - size.height).max(MARGIN)
    } else {
        at.y
    };
    Point::new(x, y)
}

/// Draws `entries`; `selected` is the entry the arrow keys rest on.
#[must_use]
pub fn view<'a, Message: Clone + 'a>(
    t: Tokens,
    entries: Vec<Entry<Message>>,
    selected: Option<usize>,
) -> Element<'a, Message> {
    let width = size(&entries).width;
    let rows = entries.into_iter().enumerate().map(|(i, e)| match e {
        Entry::Separator => container(
            container(Space::new())
                .width(Length::Fill)
                .height(1)
                .style(style::divider(t)),
        )
        .padding([4.0, 8.0])
        .into(),
        Entry::Item(item) => item_view(t, item, selected == Some(i)),
    });
    container(column(rows))
        .padding(PADDING)
        .width(width)
        .style(move |_: &Theme| container::Style {
            background: Some(t.bg_raised.into()),
            border: Border {
                color: t.border,
                width: 1.0,
                radius: style::RADIUS_MD.into(),
            },
            shadow: Shadow {
                // Faded tokens fade the shadow too.
                color: Color::from_rgba(0.0, 0.0, 0.0, 0.28 * t.bg_raised.a),
                offset: Vector::new(0.0, 4.0),
                blur_radius: 14.0,
            },
            ..container::Style::default()
        })
        .into()
}

fn item_view<'a, Message: Clone + 'a>(
    t: Tokens,
    item: Item<Message>,
    selected: bool,
) -> Element<'a, Message> {
    let enabled = item.on_press.is_some();
    let color = match (enabled, item.danger) {
        (false, _) => t.text_faint,
        (true, true) => t.danger,
        (true, false) => t.text,
    };
    let icon: Element<'a, Message> = match item.icon {
        Some(icon) => icon
            .view(14.0)
            .color(if enabled && !item.danger {
                t.text_dim
            } else {
                color
            })
            .width(16)
            .into(),
        None => Space::new().width(16).into(),
    };
    let shortcut: Element<'a, Message> = match item.shortcut {
        Some(s) => text(s)
            .size(fonts::SMALL)
            .color(t.text_faint)
            .wrapping(text::Wrapping::None)
            .into(),
        None => Space::new().into(),
    };
    let content = row![
        icon,
        text(item.label)
            .size(fonts::BODY)
            .color(color)
            .wrapping(text::Wrapping::None)
            .width(Length::Fill),
        shortcut,
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    button(container(content).center_y(Length::Fill))
        .width(Length::Fill)
        .height(ITEM_HEIGHT)
        .padding(Padding::from([0.0, 8.0]))
        .style(move |_, status| {
            let lit = enabled
                && (selected
                    || matches!(status, button::Status::Hovered | button::Status::Pressed));
            button::Style {
                background: lit.then(|| Background::Color(with_alpha(t.accent, 0.32))),
                text_color: color,
                border: Border {
                    radius: 4.0.into(),
                    ..Border::default()
                },
                ..button::Style::default()
            }
        })
        .on_press_maybe(item.on_press)
        .into()
}

/// Wraps `content`, sending `on_press` with the window position of every
/// right press before the widgets below see it.
pub fn right_clicks<'a, Message: Clone + 'a>(
    content: impl Into<Element<'a, Message>>,
    on_press: impl Fn(Point) -> Message + 'a,
) -> Element<'a, Message> {
    Element::new(RightClicks {
        content: content.into(),
        on_press: Box::new(move |r: Rectangle| on_press(r.position())),
        below: false,
    })
}

/// Wraps a button that opens a menu, sending `on_press` with its bounds in
/// the window, which the menu goes under (see [`place_under`]), when the
/// left button goes down on it.
pub fn opens_below<'a, Message: Clone + 'a>(
    content: impl Into<Element<'a, Message>>,
    on_press: impl Fn(Rectangle) -> Message + 'a,
) -> Element<'a, Message> {
    Element::new(RightClicks {
        content: content.into(),
        on_press: Box::new(on_press),
        below: true,
    })
}

struct RightClicks<'a, Message> {
    content: Element<'a, Message>,
    /// Sent with the bounds pressed: the widget's, or, for a right press,
    /// the pointer's position and no size.
    on_press: Box<dyn Fn(Rectangle) -> Message + 'a>,
    /// A left press on it, reporting its bounds, rather than a right press
    /// anywhere.
    below: bool,
}

impl<Message: Clone> Widget<Message, Theme, iced::Renderer> for RightClicks<'_, Message> {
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
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)) if !self.below => {
                if let Some(at) = cursor.position() {
                    shell.publish((self.on_press)(Rectangle::new(at, Size::ZERO)));
                }
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
                if self.below && cursor.is_over(layout.bounds()) =>
            {
                shell.publish((self.on_press)(layout.bounds()));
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
    fn tidies_separators() {
        let e = tidy::<()>(vec![
            Entry::Separator,
            Item::new("a", ()).into(),
            Entry::Separator,
            Entry::Separator,
            Item::disabled("b").into(),
            Entry::Separator,
        ]);
        assert_eq!(e.len(), 3, "{e:?}");
        assert!(matches!(e[1], Entry::Separator));
        assert_eq!(choosable(&e), [0], "not the dimmed one");
    }

    #[test]
    fn sizes_and_places_menus() {
        let e: Vec<Entry<()>> = vec![Item::new("Copy", ()).into(), Entry::Separator];
        let s = size(&e);
        let near = |a: f32, b: f32| (a - b).abs() < 0.01;
        assert!(near(s.width, MIN_WIDTH), "short names");
        assert!(near(
            s.height,
            ITEM_HEIGHT + SEPARATOR_HEIGHT + 2.0 * PADDING + 2.0
        ));
        let long = [Entry::Item(Item::new("x".repeat(200), ()))];
        assert!(near(size(&long).width, MAX_WIDTH), "capped");

        let window = Size::new(800.0, 600.0);
        let menu = Size::new(200.0, 100.0);
        assert_eq!(
            place(Point::new(10.0, 10.0), menu, window),
            Point::new(10.0, 10.0)
        );
        assert_eq!(
            place(Point::new(700.0, 550.0), menu, window),
            Point::new(500.0, 450.0),
            "flipped"
        );
        let button = Rectangle::new(Point::new(700.0, 10.0), Size::new(30.0, 30.0));
        assert_eq!(
            place_under(button, menu, window),
            Point::new(530.0, 40.0),
            "right edges line up"
        );
        let button = Rectangle::new(Point::new(100.0, 10.0), Size::new(30.0, 30.0));
        assert_eq!(place_under(button, menu, window), Point::new(100.0, 40.0));
        let low = Rectangle::new(Point::new(100.0, 570.0), Size::new(30.0, 24.0));
        assert_eq!(
            place_under(low, menu, window),
            Point::new(100.0, 470.0),
            "above, where there is no room below"
        );
        let tall = Size::new(200.0, 700.0);
        assert_eq!(
            place(Point::new(10.0, 300.0), tall, window).y,
            4.0,
            "on screen"
        );
    }
}
