// SPDX-License-Identifier: Apache-2.0
//! The Switcher (Ctrl+Tab): tool windows on the left, open tabs on the
//! right, the most recent first, and where the chosen tab's file is
//! beneath.

use dataworks_ui::{Tokens, fonts, style};
use iced::widget::{Space, button, column, container, mouse_area, opaque, row, text};
use iced::{Alignment, Border, Color, Length, Shadow, Theme, Vector};

use super::{El, INSET, TextSize, hline, label};
use crate::app::{
    App, Message, NAV_ROW, SWITCHER_TOOLS, SwitcherColumn, SwitcherEvent, TabContent,
};
use crate::keymap::Command;

/// Width of the tool window column.
const TOOLS_WIDTH: f32 = 240.0;
/// Width of the tab column.
const TABS_WIDTH: f32 = 340.0;
/// Gap between the card edge and a row's highlight.
const ROW_MARGIN: f32 = 6.0;

pub(super) fn switcher(app: &App) -> El<'_> {
    let Some(s) = app.keys.switcher else {
        return Space::new().into();
    };
    let t = app.tokens;
    let selected = |column| (s.column == column).then_some(s.selected);
    let tools = column(SWITCHER_TOOLS.iter().enumerate().map(|(i, &tool)| {
        let shortcut = app.keymap.shortcut(Command::Tool(tool)).unwrap_or_default();
        item(
            t,
            container(tool.icon().view(14.0).color(t.text_dim))
                .center(16)
                .into(),
            tool.title().to_owned(),
            shortcut,
            selected(SwitcherColumn::Tools) == Some(i),
            Message::Switcher(SwitcherEvent::Pick(SwitcherColumn::Tools, i)),
        )
    }));
    let recent = app.recent_tabs();
    let tabs = column(recent.iter().enumerate().filter_map(|(i, id)| {
        let tab = app.tabs.iter().find(|tab| tab.id == *id)?;
        let console = matches!(tab.content, TabContent::Console(_));
        Some(item(
            t,
            super::file_glyph(t, &tab.path, console, 14.0),
            tab.title.clone(),
            String::new(),
            selected(SwitcherColumn::Tabs) == Some(i),
            Message::Switcher(SwitcherEvent::Pick(SwitcherColumn::Tabs, i)),
        ))
    }));
    let tabs: El<'_> = if recent.is_empty() {
        container(label("No open tabs", TextSize::Body, t.text_faint))
            .padding([8.0, INSET])
            .into()
    } else {
        tabs.into()
    };
    let lists = row![
        section(t, "Tool Windows", tools.into(), TOOLS_WIDTH),
        section(t, "Open Tabs", tabs, TABS_WIDTH),
    ];
    let card = container(column![lists, hline(t), footer(app, s)])
        .width(TOOLS_WIDTH + TABS_WIDTH)
        .style(move |_: &Theme| container::Style {
            background: Some(t.bg_raised.into()),
            border: Border {
                color: t.border,
                width: 1.0,
                radius: style::RADIUS_ISLAND.into(),
            },
            shadow: Shadow {
                color: Color::from_rgba(0.0, 0.0, 0.0, 0.3),
                offset: Vector::new(0.0, 6.0),
                blur_radius: 20.0,
            },
            ..container::Style::default()
        });
    let scrim = mouse_area(Space::new().width(Length::Fill).height(Length::Fill))
        .on_press(Message::Switcher(SwitcherEvent::Close));
    iced::widget::stack![scrim, container(opaque(card)).center(Length::Fill)].into()
}

/// A column: its name, then its rows.
fn section<'a>(t: Tokens, name: &'a str, rows: El<'a>, width: f32) -> El<'a> {
    column![
        container(label(name, TextSize::Small, t.text_faint))
            .padding([0.0, INSET])
            .height(30)
            .center_y(30),
        container(rows).padding([0.0, ROW_MARGIN]),
        Space::new().height(ROW_MARGIN),
    ]
    .width(width)
    .into()
}

/// A row: an icon, a name and a shortcut, lit when chosen.
fn item(
    t: Tokens,
    icon: El<'_>,
    name: String,
    trailing: String,
    selected: bool,
    on_press: Message,
) -> El<'_> {
    let content = row![
        icon,
        text(name)
            .font(fonts::UI)
            .size(fonts::BODY)
            .color(t.text)
            .wrapping(text::Wrapping::None),
        Space::new().width(Length::Fill),
        label(trailing, TextSize::Body, t.text_faint).wrapping(text::Wrapping::None),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    button(container(content).center_y(Length::Fill).clip(true))
        .width(Length::Fill)
        .height(NAV_ROW)
        .padding([0.0, INSET - ROW_MARGIN])
        .style(move |_: &Theme, status| {
            let bg = if selected {
                Some(t.accent_soft)
            } else if matches!(status, button::Status::Hovered) {
                Some(t.bg_hover)
            } else {
                None
            };
            button::Style {
                background: bg.map(Into::into),
                text_color: t.text,
                border: Border {
                    radius: 6.0.into(),
                    ..Border::default()
                },
                ..button::Style::default()
            }
        })
        .on_press(on_press)
        .into()
}

/// Where the chosen tab's file is, or what the chosen tool window is.
fn footer(app: &App, s: crate::app::Switcher) -> El<'_> {
    let t = app.tokens;
    let place = match s.column {
        SwitcherColumn::Tools => SWITCHER_TOOLS
            .get(s.selected)
            .map(|tool| tool.title().to_owned()),
        SwitcherColumn::Tabs => app
            .recent_tabs()
            .get(s.selected)
            .and_then(|id| app.tabs.iter().find(|tab| tab.id == *id))
            .map(|tab| app.explorer.relative(&tab.path)),
    };
    container(
        label(place.unwrap_or_default(), TextSize::Body, t.text_faint)
            .wrapping(text::Wrapping::None),
    )
    .padding([0.0, INSET])
    .height(32)
    .center_y(32)
    .width(TOOLS_WIDTH + TABS_WIDTH)
    .clip(true)
    .into()
}
