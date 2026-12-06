// SPDX-License-Identifier: Apache-2.0
//! The open right-click menu, and the small prompt some of its items ask
//! (a file name, or whether to delete).

use dataworks_ui::appear::{Anchor, appear};
use dataworks_ui::{fonts, menu, style};
use iced::widget::{Space, button, column, container, mouse_area, opaque, stack, text_input};
use iced::{Border, Color, Length, Padding, Shadow, Theme, Vector};

use super::{El, INSET, TextSize, dialog_buttons, label};
use crate::app::{App, MenuEvent, Message, PROMPT_INPUT, PromptEvent};

/// Width of the prompt card.
const PROMPT_WIDTH: f32 = 340.0;
/// The prompt's distance from the top of the window, as Go to Line.
const PROMPT_TOP: f32 = 84.0;

/// The open menu over the window, closed by a press anywhere else.
pub(super) fn overlay(app: &App) -> El<'_> {
    let Some(m) = &app.menus.open else {
        return Space::new().into();
    };
    // Choosing any item closes the menu, whatever the item does.
    let entries: Vec<_> = app
        .menu_entries()
        .into_iter()
        .map(|e| match e {
            menu::Entry::Item(mut item) => {
                item.on_press = item.on_press.map(|m| match m {
                    Message::Menu(_) => m,
                    other => Message::Menu(MenuEvent::Chose(Box::new(other))),
                });
                menu::Entry::Item(item)
            }
            separator @ menu::Entry::Separator => separator,
        })
        .collect();
    let size = menu::size(&entries);
    let at = match m.under {
        Some(button) => menu::place_under(button, size, app.window),
        None => menu::place(m.at, size, app.window),
    };
    let shown = app.overlay_shown();
    let card = appear(
        menu::view(app.tokens.faded(shown), entries, m.selected),
        shown,
        Anchor::TopLeft,
        None,
    );
    let closer = mouse_area(Space::new().width(Length::Fill).height(Length::Fill))
        .on_press(Message::Menu(MenuEvent::Close))
        .on_middle_press(Message::Menu(MenuEvent::Close));
    stack![
        closer,
        container(opaque(card)).padding(Padding {
            top: at.y,
            left: at.x,
            ..Padding::ZERO
        }),
    ]
    .into()
}

/// The prompt of a menu item, below the toolbar like Go to Line.
pub(super) fn prompt(app: &App) -> El<'_> {
    let shown = app.overlay_shown();
    let t = app.tokens.faded(shown);
    let Some(a) = &app.menus.prompt else {
        return Space::new().into();
    };
    let title = label(a.prompt.title(), TextSize::Body, t.text).font(fonts::UI_SEMIBOLD);
    let mut body = column![title].spacing(10);
    if a.prompt.wants_name() {
        let field = text_input("Name", &a.text)
            .id(PROMPT_INPUT)
            .on_input(|s| Message::Prompt(PromptEvent::Input(s)))
            .on_submit(Message::Prompt(PromptEvent::Submit))
            .size(fonts::BODY)
            .padding([6.0, 8.0])
            .style(move |_: &Theme, status| text_input::Style {
                background: t.bg_canvas.into(),
                border: Border {
                    color: match (&a.error, status) {
                        (Some(_), _) => t.danger,
                        (None, text_input::Status::Focused { .. }) => t.accent,
                        _ => t.border,
                    },
                    width: 1.0,
                    radius: style::RADIUS_SM.into(),
                },
                icon: t.text_faint,
                placeholder: t.text_faint,
                value: t.text,
                selection: t.accent_soft,
            });
        body = body.push(field);
    } else {
        body = body.push(label(a.prompt.detail(), TextSize::Body, t.text_dim));
    }
    if let Some(e) = &a.error {
        body = body.push(label(e.as_str(), TextSize::Small, t.danger));
    }
    let (yes, danger) = a.prompt.yes();
    body = body.push(dialog_buttons(
        app.chrome.os,
        prompt_button(app, yes, PromptEvent::Submit, true, danger),
        vec![prompt_button(
            app,
            "Cancel",
            PromptEvent::Cancel,
            false,
            false,
        )],
    ));
    let card = container(body)
        .padding([12.0, INSET])
        .width(PROMPT_WIDTH)
        .style(move |_: &Theme| container::Style {
            background: Some(t.bg_raised.into()),
            border: Border {
                color: t.border,
                width: 1.0,
                radius: style::RADIUS_ISLAND.into(),
            },
            shadow: Shadow {
                color: Color::from_rgba(0.0, 0.0, 0.0, 0.3 * shown),
                offset: Vector::new(0.0, 6.0),
                blur_radius: 20.0,
            },
            ..container::Style::default()
        });
    let scrim = mouse_area(Space::new().width(Length::Fill).height(Length::Fill))
        .on_press(Message::Prompt(PromptEvent::Cancel));
    stack![
        scrim,
        container(opaque(appear(card, shown, Anchor::Top, None)))
            .center_x(Length::Fill)
            .padding(Padding {
                top: PROMPT_TOP,
                ..Padding::ZERO
            }),
    ]
    .into()
}

fn prompt_button<'a>(
    app: &'a App,
    title: &'a str,
    event: PromptEvent,
    primary: bool,
    danger: bool,
) -> El<'a> {
    let t = app.tokens.faded(app.overlay_shown());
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
    .on_press(Message::Prompt(event));
    match (primary, danger) {
        (true, true) => b
            .style(move |theme, status| {
                let mut s = style::primary(t)(theme, status);
                s.background = Some(t.danger.into());
                s
            })
            .into(),
        (true, false) => b.style(style::primary(t)).into(),
        _ => b.style(style::secondary(t)).into(),
    }
}
