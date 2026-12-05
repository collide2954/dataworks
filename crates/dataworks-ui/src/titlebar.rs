// SPDX-License-Identifier: Apache-2.0
//! Idiomatic custom title bars for macOS, Windows and Linux.

use dataworks_platform::{Chrome, Platform, WindowButton};
use iced::widget::{Space, button, container, mouse_area, row, stack};
use iced::{Alignment, Border, Color, Element, Length, Theme};

use crate::icon::Icon;
use crate::theme::{Tokens, mix};

/// Messages a title bar can emit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Begin a native window drag.
    Drag,
    /// Toggle maximized state (double-click or maximize button).
    ToggleMaximize,
    /// Minimize the window.
    Minimize,
    /// Close the window.
    Close,
}

/// Builder for a title bar.
pub struct TitleBar<'a, M> {
    chrome: &'a Chrome,
    tokens: Tokens,
    maximized: bool,
    /// Draw stand-in traffic lights (previewing macOS chrome elsewhere).
    simulate_native: bool,
    leading: Element<'a, M>,
    center: Element<'a, M>,
    trailing: Element<'a, M>,
    title: Option<Element<'a, M>>,
}

impl<'a, M: Clone + 'a> TitleBar<'a, M> {
    /// Creates an empty title bar for `chrome`.
    #[must_use]
    pub fn new(chrome: &'a Chrome, tokens: Tokens) -> Self {
        Self {
            chrome,
            tokens,
            maximized: false,
            simulate_native: chrome.native_buttons && Platform::current() != chrome.os,
            leading: Space::new().into(),
            center: Space::new().into(),
            trailing: Space::new().into(),
            title: None,
        }
    }

    /// Whether the window is currently maximized (selects the restore icon).
    #[must_use]
    pub const fn maximized(mut self, maximized: bool) -> Self {
        self.maximized = maximized;
        self
    }

    /// Content after the window controls / app icon.
    #[must_use]
    pub fn leading(mut self, e: impl Into<Element<'a, M>>) -> Self {
        self.leading = e.into();
        self
    }

    /// Content centered in the bar (e.g. the command palette).
    #[must_use]
    pub fn center(mut self, e: impl Into<Element<'a, M>>) -> Self {
        self.center = e.into();
        self
    }

    /// The window title where the OS puts it: centered on the whole window
    /// on macOS and Linux, after the leading content on Windows.
    #[must_use]
    pub fn title(mut self, e: impl Into<Element<'a, M>>) -> Self {
        self.title = Some(e.into());
        self
    }

    /// Content before the trailing window controls.
    #[must_use]
    pub fn trailing(mut self, e: impl Into<Element<'a, M>>) -> Self {
        self.trailing = e.into();
        self
    }

    /// Builds the element, mapping title bar actions with `on_action`.
    pub fn view(self, on_action: impl Fn(Action) -> M + 'a) -> Element<'a, M> {
        let c = self.chrome;
        let t = self.tokens;
        let mut bar = row![].align_y(Alignment::Center).height(c.height);

        if c.native_buttons {
            bar = bar.push(if self.simulate_native {
                traffic_lights(c.leading_inset)
            } else {
                Space::new().width(c.leading_inset).into()
            });
        } else {
            bar = bar.push(Space::new().width(c.leading_inset));
            for b in &c.buttons.left {
                bar = bar.push(caption_button(c, t, *b, self.maximized, &on_action));
            }
        }

        let centered = c.os != Platform::Windows;
        let (inline, overlay) = match self.title {
            Some(title) if centered => (None, Some(title)),
            title => (title, None),
        };
        bar = bar.push(self.leading);
        if let Some(title) = inline {
            bar = bar.push(container(title).padding([0.0, 12.0]));
        }
        bar = bar
            .push(Space::new().width(Length::Fill))
            .push(self.center)
            .push(Space::new().width(Length::Fill))
            .push(self.trailing);

        if !c.native_buttons {
            for b in &c.buttons.right {
                bar = bar.push(caption_button(c, t, *b, self.maximized, &on_action));
            }
            if c.os == Platform::Linux && !c.buttons.right.is_empty() {
                bar = bar.push(Space::new().width(6.0));
            }
        }

        // The title layer shows no controls, so presses reach the bar below.
        let content: Element<'a, M> = match overlay {
            Some(title) => stack![
                bar,
                container(title).center_x(Length::Fill).center_y(c.height),
            ]
            .into(),
            None => bar.into(),
        };
        let surface = container(content)
            .width(Length::Fill)
            .style(move |_: &Theme| container::Style {
                background: Some(t.bg_canvas.into()),
                border: Border::default(),
                ..container::Style::default()
            });
        mouse_area(surface)
            .on_press(on_action(Action::Drag))
            .on_double_click(on_action(Action::ToggleMaximize))
            .into()
    }
}

fn caption_button<'a, M: Clone + 'a>(
    chrome: &Chrome,
    t: Tokens,
    which: WindowButton,
    maximized: bool,
    on_action: &impl Fn(Action) -> M,
) -> Element<'a, M> {
    let (icon, action) = match which {
        WindowButton::Minimize => (Icon::Minimize, Action::Minimize),
        WindowButton::Maximize if maximized => (Icon::Restore, Action::ToggleMaximize),
        WindowButton::Maximize => (Icon::Maximize, Action::ToggleMaximize),
        WindowButton::Close => (Icon::Close, Action::Close),
    };
    let is_close = which == WindowButton::Close;
    if chrome.os == Platform::Windows {
        // Windows 11: flat full-height rectangles, red close on hover.
        let glyph = container(icon.view(if is_close { 15.0 } else { 13.0 })).center(Length::Fill);
        button(glyph)
            .width(chrome.button_width)
            .height(chrome.height)
            .padding(0)
            .style(move |_, status| windows_style(t, is_close, status))
            .on_press(on_action(action))
            .into()
    } else {
        // GNOME/Adwaita-like: small round buttons with a subtle fill.
        let glyph = container(icon.view(11.0)).center(Length::Fill);
        container(
            button(glyph)
                .width(22.0)
                .height(22.0)
                .padding(0)
                .style(move |_, status| linux_style(t, status))
                .on_press(on_action(action)),
        )
        .center_x(chrome.button_width)
        .into()
    }
}

fn windows_style(t: Tokens, is_close: bool, status: button::Status) -> button::Style {
    let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
    let (bg, fg) = match (is_close, hovered) {
        (true, true) => (Some(t.danger), Color::WHITE),
        (false, true) => (Some(t.bg_hover), t.text),
        (_, false) => (None, t.text_dim),
    };
    button::Style {
        background: bg.map(Into::into),
        text_color: fg,
        border: Border::default(),
        ..button::Style::default()
    }
}

fn linux_style(t: Tokens, status: button::Status) -> button::Style {
    let bg = match status {
        button::Status::Hovered => mix(t.bg_hover, t.text, 0.12),
        button::Status::Pressed => mix(t.bg_hover, t.text, 0.2),
        button::Status::Active | button::Status::Disabled => t.bg_hover,
    };
    button::Style {
        background: Some(bg.into()),
        text_color: t.text,
        border: Border {
            radius: 11.0.into(),
            ..Border::default()
        },
        ..button::Style::default()
    }
}

/// Stand-in macOS traffic lights, used only when previewing macOS chrome on
/// another OS (screenshots, design review). On macOS the OS draws the real ones.
fn traffic_lights<'a, M: 'a>(inset: f32) -> Element<'a, M> {
    let light = |color: Color| {
        container(Space::new().width(12.0).height(12.0)).style(move |_: &Theme| container::Style {
            background: Some(color.into()),
            border: Border {
                radius: 6.0.into(),
                ..Border::default()
            },
            ..container::Style::default()
        })
    };
    container(
        row![
            light(Color::from_rgb8(0xFF, 0x5F, 0x57)),
            light(Color::from_rgb8(0xFE, 0xBC, 0x2E)),
            light(Color::from_rgb8(0x28, 0xC8, 0x40)),
        ]
        .spacing(8),
    )
    .padding([0, 14])
    .width(inset)
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use dataworks_platform::ButtonLayout;

    #[test]
    fn builds_for_every_platform() {
        for os in Platform::ALL {
            for maximized in [false, true] {
                let layout = ButtonLayout::parse_gnome("close:minimize,maximize,close");
                let chrome = Chrome::for_os(os, layout);
                let bar: Element<'_, Action> = TitleBar::new(&chrome, Tokens::DARK)
                    .maximized(maximized)
                    .leading("DataWorks")
                    .center("search")
                    .trailing("env")
                    .title("Welcome")
                    .view(|a| a);
                drop(bar);
            }
        }
    }

    #[test]
    fn button_styles() {
        let t = Tokens::DARK;
        let close = windows_style(t, true, button::Status::Hovered);
        assert_eq!(close.background, Some(t.danger.into()), "close turns red");
        assert_eq!(close.text_color, Color::WHITE, "white glyph on red");
        let other = windows_style(t, false, button::Status::Hovered);
        assert_eq!(other.background, Some(t.bg_hover.into()), "neutral hover");
        assert!(
            windows_style(t, true, button::Status::Active)
                .background
                .is_none(),
            "flat idle"
        );
        for s in [
            button::Status::Active,
            button::Status::Hovered,
            button::Status::Pressed,
            button::Status::Disabled,
        ] {
            assert!(
                linux_style(t, s).background.is_some(),
                "round linux buttons are filled"
            );
        }
        assert_ne!(
            linux_style(t, button::Status::Hovered).background,
            linux_style(t, button::Status::Active).background,
            "hover feedback"
        );
    }
}
