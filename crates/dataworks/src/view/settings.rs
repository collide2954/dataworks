// SPDX-License-Identifier: Apache-2.0
//! The Settings dialog (Ctrl+Alt+S, ⌘, on macOS), after JetBrains IDEs:
//! pages on the left, the page on the right, OK / Cancel / Apply below.

use dataworks_ui::appear::{Anchor, appear};
use dataworks_ui::{Icon, Tokens, fonts, style};
use iced::widget::{
    Space, button, column, container, mouse_area, opaque, row, scrollable, text, text_input,
};
use iced::{Alignment, Border, Color, Length, Padding, Shadow, Theme, Vector};

use super::{El, INSET, TextSize, dialog_buttons, hline, label};
use crate::app::{
    App, Message, SETTINGS_SEARCH, SettingsDialog, SettingsEvent, SettingsPage, listed_commands,
};
use crate::settings::{Motion, THEMES, Theme as ColorTheme};

/// Dialog size.
const WIDTH: f32 = 780.0;
const HEIGHT: f32 = 540.0;
/// Width of the page list.
const NAV: f32 = 188.0;
/// Size of a theme preview.
const PREVIEW: (f32, f32) = (122.0, 78.0);

pub(super) fn dialog(app: &App) -> El<'_> {
    let Some(d) = &app.dialog else {
        return Space::new().into();
    };
    let t = app.tokens;
    // The same height and close button as the Help window's header.
    let header = row![
        text("Settings")
            .size(fonts::BODY + 1.0)
            .font(fonts::UI_SEMIBOLD)
            .color(t.text),
        Space::new().width(Length::Fill),
        super::icon_button(
            t,
            Icon::Close,
            24.0,
            Some(Message::Settings(SettingsEvent::Cancel))
        ),
    ]
    .align_y(Alignment::Center)
    .padding([10.0, INSET]);
    let pages: Vec<SettingsPage> = SettingsPage::ALL
        .into_iter()
        .filter(|p| p.matches(&d.query))
        .collect();
    let mut nav = column![search(t, &d.query), Space::new().height(4)]
        .spacing(2)
        .padding(8)
        .width(NAV);
    if pages.is_empty() {
        nav = nav.push(container(hint(t, "Nothing found")).padding([6.0, 10.0]));
    }
    for p in pages {
        nav = nav.push(nav_item(
            t,
            p.label(),
            p == d.page,
            Message::Settings(SettingsEvent::Page(p)),
        ));
    }
    let page = match d.page {
        SettingsPage::Appearance => appearance(app, d),
        SettingsPage::Keymap => keymap(app, &d.query),
    };
    let body = row![
        container(nav)
            .height(Length::Fill)
            .style(style::surface(t.bg_panel)),
        container(Space::new().width(1).height(Length::Fill)).style(style::divider(t)),
        dataworks_ui::smooth::wheel(
            scrollable(container(page).padding([18.0, 24.0]).width(Length::Fill))
                .height(Length::Fill)
        ),
    ]
    .height(Length::Fill);
    let footer = container(dialog_buttons(
        app.chrome.os,
        footer_button(t, "OK", SettingsEvent::Ok, true),
        vec![
            footer_button(t, "Cancel", SettingsEvent::Cancel, false),
            footer_button(t, "Apply", SettingsEvent::Apply, false),
        ],
    ))
    .padding([12.0, INSET]);
    modal(
        t,
        app.overlay_shown(),
        column![header, hline(t), body, hline(t), footer].into(),
        (WIDTH, HEIGHT),
        Message::Settings(SettingsEvent::Page(d.page)),
    )
}

/// A dialog card over the dimmed window; clicks on the dimmed part send
/// `scrim` (the window behind ignores the mouse). `shown` (`0..=1`) is how
/// far it has arrived: the dimming deepens as the card settles in.
pub(super) fn modal(
    t: Tokens,
    shown: f32,
    content: El<'_>,
    size: (f32, f32),
    scrim: Message,
) -> El<'_> {
    let card = container(content)
        .width(size.0)
        .height(size.1)
        .clip(true)
        .style(move |_: &Theme| container::Style {
            background: Some(t.bg_raised.into()),
            border: Border {
                color: t.border,
                width: 1.0,
                radius: style::RADIUS_ISLAND.into(),
            },
            shadow: Shadow {
                color: Color::from_rgba(0.0, 0.0, 0.0, 0.35 * shown),
                offset: Vector::new(0.0, 8.0),
                blur_radius: 28.0,
            },
            ..container::Style::default()
        });
    let dim = mouse_area(
        container(Space::new())
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_: &Theme| container::Style {
                background: Some(Color::from_rgba(0.0, 0.0, 0.0, 0.32 * shown).into()),
                ..container::Style::default()
            }),
    )
    .on_press(scrim);
    let card = appear(
        card,
        shown,
        Anchor::Top,
        Some((t.bg_raised, style::RADIUS_ISLAND)),
    );
    iced::widget::stack![dim, container(opaque(card)).center(Length::Fill)].into()
}

/// An entry in a dialog's page list.
pub(super) fn nav_item(t: Tokens, title: &str, active: bool, msg: Message) -> El<'_> {
    button(label(
        title,
        TextSize::Body,
        if active { t.text } else { t.text_dim },
    ))
    .width(Length::Fill)
    .padding([6.0, 10.0])
    .style(style::ghost(t, active))
    .on_press(msg)
    .into()
}

fn footer_button(t: Tokens, title: &str, event: SettingsEvent, primary: bool) -> El<'_> {
    let b = button(
        container(label(
            title,
            TextSize::Body,
            if primary { Color::WHITE } else { t.text },
        ))
        .center_x(Length::Fill),
    )
    .width(84)
    .padding([6.0, 12.0])
    .on_press(Message::Settings(event));
    if primary {
        b.style(style::primary(t)).into()
    } else {
        b.style(style::secondary(t)).into()
    }
}

pub(super) fn heading(t: Tokens, title: &str) -> El<'_> {
    text(title)
        .size(fonts::BODY)
        .font(fonts::UI_SEMIBOLD)
        .color(t.text)
        .into()
}

pub(super) fn hint<'a>(t: Tokens, s: impl text::IntoFragment<'a>) -> El<'a> {
    label(s, TextSize::Small, t.text_faint).into()
}

fn appearance<'a>(app: &'a App, d: &'a SettingsDialog) -> El<'a> {
    let t = app.tokens;
    let cards = row(app
        .themes
        .iter()
        .map(|theme| theme_card(t, theme, theme.id == d.draft.theme)))
    .spacing(12)
    .wrap()
    .vertical_spacing(12);
    let folder = app.config.as_ref().map_or_else(
        || "To add a theme, save a TOML file in the themes folder of the config folder.".to_owned(),
        |c| {
            format!(
                "To add a theme, save a TOML file in {}",
                super::welcome::tilde(&c.join(THEMES))
            )
        },
    );
    let system = match app.system_motion() {
        Some(true) => "The system asks for reduced motion.",
        Some(false) => "The system does not ask for reduced motion.",
        None => "The system does not say whether to reduce motion.",
    };
    let motions = segmented(
        t,
        Motion::ALL
            .into_iter()
            .map(|m| segment(t, m.label(), m == d.draft.motion, SettingsEvent::Motion(m)))
            .collect(),
    );
    column![
        heading(t, "Theme"),
        cards,
        hint(t, folder),
        Space::new().height(14),
        heading(t, "Reduce motion"),
        motions,
        hint(t, format!("Animations become instant changes. {system}")),
        Space::new().height(14),
        heading(t, "Hover previews"),
        segmented(
            t,
            vec![
                segment(t, "On", d.draft.previews, SettingsEvent::Previews(true)),
                segment(t, "Off", !d.draft.previews, SettingsEvent::Previews(false)),
            ]
        ),
        hint(
            t,
            "Rest the pointer on a data file or a tab to see what it holds."
        ),
    ]
    .spacing(10)
    .into()
}

/// A theme as a small picture of the IDE in its colors.
fn theme_card(t: Tokens, theme: &ColorTheme, selected: bool) -> El<'_> {
    let c = theme.tokens;
    let block = |w: Length, h: f32, color: Color, radius: f32| {
        container(Space::new().width(w).height(h)).style(move |_: &Theme| container::Style {
            background: Some(color.into()),
            border: Border {
                radius: radius.into(),
                ..Border::default()
            },
            ..container::Style::default()
        })
    };
    let lines = column![
        block(Length::Fixed(44.0), 5.0, c.accent, 2.0),
        block(Length::Fixed(64.0), 4.0, c.text_dim, 2.0),
        block(Length::Fixed(52.0), 4.0, c.text_faint, 2.0),
        block(Length::Fixed(58.0), 4.0, c.text_dim, 2.0),
    ]
    .spacing(6);
    let picture = container(
        row![
            container(
                column![
                    block(Length::Fixed(18.0), 4.0, c.text_faint, 2.0),
                    block(Length::Fixed(24.0), 4.0, c.text_faint, 2.0),
                ]
                .spacing(6)
            )
            .padding(6)
            .width(32)
            .height(Length::Fill)
            .style(style::island(c, c.bg_panel)),
            container(lines)
                .padding(8)
                .width(Length::Fill)
                .height(Length::Fill)
                .style(style::island(c, c.bg_base)),
        ]
        .spacing(4),
    )
    .padding(5)
    .width(PREVIEW.0)
    .height(PREVIEW.1)
    .style(move |_: &Theme| container::Style {
        background: Some(c.bg_canvas.into()),
        border: Border {
            color: if selected { t.accent } else { t.border },
            width: if selected { 2.0 } else { 1.0 },
            radius: style::RADIUS_MD.into(),
        },
        ..container::Style::default()
    });
    let mut name = row![label(
        theme.name.as_str(),
        TextSize::Small,
        if selected { t.text } else { t.text_dim }
    )]
    .spacing(6)
    .align_y(Alignment::Center);
    if selected {
        name = name.push(Icon::Check.view(12.0).color(t.accent));
    }
    button(column![picture, name].spacing(6))
        .padding(0)
        .style(|_: &Theme, _| button::Style::default())
        .on_press(Message::Settings(SettingsEvent::Theme(theme.id.clone())))
        .into()
}

/// Choices side by side in one outline, as a JetBrains segmented button.
fn segmented(t: Tokens, segments: Vec<El<'_>>) -> El<'_> {
    container(row(segments).spacing(2))
        .padding(2)
        .style(style::segmented(t))
        .into()
}

fn segment(t: Tokens, title: &str, active: bool, event: SettingsEvent) -> El<'_> {
    button(label(
        title,
        TextSize::Body,
        if active { t.text } else { t.text_dim },
    ))
    .padding([4.0, 12.0])
    .style(style::segment(t, active))
    .on_press(Message::Settings(event))
    .into()
}

fn search<'a>(t: Tokens, query: &str) -> El<'a> {
    text_input("Search", query)
        .id(SETTINGS_SEARCH)
        .on_input(|q| Message::Settings(SettingsEvent::Search(q)))
        .font(fonts::UI)
        .size(fonts::BODY)
        .padding([6.0, 8.0])
        .icon(text_input::Icon {
            font: fonts::ICONS,
            code_point: Icon::Search.codepoint(),
            size: Some(fonts::SMALL.into()),
            spacing: 6.0,
            side: text_input::Side::Left,
        })
        .style(style::search_field(t))
        .into()
}

fn keymap<'a>(app: &'a App, query: &str) -> El<'a> {
    let t = app.tokens;
    let rows = listed_commands(query).into_iter().map(|c| {
        let keys: El<'_> = match app.keymap.shortcut(c) {
            Some(s) => container(label(s, TextSize::Small, t.text_dim).font(fonts::MONO))
                .padding([2.0, 6.0])
                .style(style::badge(t.text_dim))
                .into(),
            None => Space::new().into(),
        };
        row![
            label(c.label(), TextSize::Body, t.text),
            Space::new().width(Length::Fill),
            keys,
        ]
        .align_y(Alignment::Center)
        .padding(Padding {
            top: 6.0,
            bottom: 6.0,
            left: 0.0,
            right: 4.0,
        })
        .into()
    });
    column![
        heading(t, "JetBrains keymap"),
        hint(t, "Shortcuts can't be changed yet."),
        Space::new().height(4),
        column(rows),
    ]
    .spacing(6)
    .into()
}
