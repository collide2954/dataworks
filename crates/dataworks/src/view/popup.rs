// SPDX-License-Identifier: Apache-2.0
//! The Search Everywhere popup (Double Shift).

use dataworks_data::Format;
use dataworks_ui::{Icon, Tokens, fonts, style};
use iced::widget::{
    Space, button, column, container, mouse_area, opaque, row, scrollable, text, text_input,
};
use iced::{Alignment, Border, Color, Length, Padding, Shadow, Theme, Vector};

use super::{El, INSET, hline, label};
use crate::app::{App, Message, SEARCH_INPUT};
use crate::keymap::Command;
use crate::search::{Hit, Scope, Target};

/// Popup width.
const WIDTH: f32 = 680.0;
/// Inner padding of a scope tab.
const TAB_PAD: f32 = 8.0;
/// Gap between the card edge and a result's highlight; result text still
/// starts on the shared [`INSET`] line.
const ROW_MARGIN: f32 = 6.0;
/// Distance from the window top to the popup.
const TOP: f32 = 84.0;
/// How far the popup drifts down while appearing.
const SETTLE: f32 = 8.0;

pub(super) fn search_everywhere(app: &App) -> El<'_> {
    let Some(popup) = &app.popup else {
        return Space::new().into();
    };
    // Appears with a short fade and a small downward settle.
    #[allow(clippy::cast_possible_truncation, reason = "0..=1")]
    let shown = app.popup_fade.value(app.now) as f32;
    let t = app.tokens.faded(shown);
    let hits = app.search_hits();
    let tabs = Scope::ALL
        .into_iter()
        .map(|s| scope_tab(t, s, s == popup.scope));
    let header = row(tabs)
        .push(Space::new().width(Length::Fill))
        .push(label("Tab switches scope", 11.5, t.text_faint))
        .spacing(2)
        .align_y(Alignment::Center)
        .padding(Padding {
            top: 6.0,
            bottom: 6.0,
            left: INSET - TAB_PAD,
            right: INSET,
        });
    let input = search_input(t, &popup.query);
    let body: El<'_> = if hits.is_empty() {
        container(label("Nothing found", 13.0, t.text_faint))
            .center_x(Length::Fill)
            .padding(28)
            .into()
    } else {
        scrollable(results(app, t, &hits, popup.selected, popup.scope))
            .height(Length::Shrink)
            .into()
    };
    let footer = row![
        label("↑↓ navigate · Enter open · Esc close", 11.5, t.text_faint),
        Space::new().width(Length::Fill),
        label(format!("{} results", hits.len()), 11.5, t.text_faint),
    ]
    .padding([7.0, INSET]);
    let card = container(column![
        header,
        hline(t),
        input,
        hline(t),
        container(body).max_height(420),
        hline(t),
        footer
    ])
    .width(WIDTH)
    .style(move |_: &Theme| container::Style {
        background: Some(t.bg_raised.into()),
        border: Border {
            color: t.border,
            width: 1.0,
            radius: 12.0.into(),
        },
        shadow: Shadow {
            color: Color::from_rgba(0.0, 0.0, 0.0, 0.45 * shown),
            offset: Vector::new(0.0, 12.0),
            blur_radius: 40.0,
        },
        ..container::Style::default()
    });
    // Clicking anywhere outside the popup closes it, as in JetBrains IDEs.
    let scrim = mouse_area(Space::new().width(Length::Fill).height(Length::Fill))
        .on_press(Message::SearchClose);
    iced::widget::stack![
        scrim,
        container(opaque(card))
            .center_x(Length::Fill)
            .padding(Padding {
                top: TOP - SETTLE * (1.0 - shown),
                ..Padding::ZERO
            }),
    ]
    .into()
}

fn search_input(t: Tokens, query: &str) -> El<'_> {
    text_input("Type to search files, columns and actions", query)
        .id(SEARCH_INPUT)
        .on_input(Message::SearchInput)
        .font(fonts::UI)
        .size(14.0)
        .padding([10.0, INSET])
        .icon(text_input::Icon {
            font: fonts::ICONS,
            code_point: Icon::Search.codepoint(),
            size: Some(14.0.into()),
            spacing: 10.0,
            side: text_input::Side::Left,
        })
        .style(move |_: &Theme, _| text_input::Style {
            background: Color::TRANSPARENT.into(),
            border: Border::default(),
            icon: t.text_faint,
            placeholder: t.text_faint,
            value: t.text,
            selection: t.accent_soft,
        })
        .into()
}

fn scope_tab<'a>(t: Tokens, scope: Scope, active: bool) -> El<'a> {
    let underline =
        container(Space::new().height(2).width(Length::Fill)).style(move |_: &Theme| {
            container::Style {
                background: active.then_some(t.accent.into()),
                border: Border {
                    radius: 1.0.into(),
                    ..Border::default()
                },
                ..container::Style::default()
            }
        });
    button(
        column![
            text(scope.label())
                .size(12.5)
                .font(if active {
                    fonts::UI_SEMIBOLD
                } else {
                    fonts::UI_MEDIUM
                })
                .color(if active { t.text } else { t.text_dim }),
            underline,
        ]
        .spacing(4)
        .width(Length::Shrink),
    )
    .padding([4.0, TAB_PAD])
    .style(style::ghost(t, false))
    .on_press(Message::SearchScope(scope))
    .into()
}

fn results<'a>(app: &'a App, t: Tokens, hits: &[Hit], selected: usize, scope: Scope) -> El<'a> {
    let mut col = column![].spacing(1).padding([6.0, ROW_MARGIN]);
    let mut section = None;
    for (i, hit) in hits.iter().enumerate() {
        if scope == Scope::All && section != Some(hit.section) {
            section = Some(hit.section);
            col = col.push(
                container(label(hit.section.label(), 11.0, t.text_faint).font(fonts::UI_SEMIBOLD))
                    .padding(Padding {
                        left: INSET - ROW_MARGIN,
                        right: INSET - ROW_MARGIN,
                        top: if i == 0 { 2.0 } else { 8.0 },
                        bottom: 3.0,
                    }),
            );
        }
        col = col.push(result_row(app, t, hit, i, i == selected));
    }
    col.into()
}

fn result_row<'a>(app: &'a App, t: Tokens, hit: &Hit, index: usize, selected: bool) -> El<'a> {
    let (icon, color, trailing) = match &hit.target {
        Target::File(path) => {
            let format = Format::from_path(path);
            let color = if format.is_some() {
                t.accent
            } else {
                t.text_faint
            };
            (Icon::for_file(format), color, hit.detail.clone())
        }
        Target::Column { .. } => {
            let kind = hit.kind.unwrap_or(dataworks_data::ColumnKind::Other);
            (Icon::for_kind(kind), t.kind_color(kind), hit.detail.clone())
        }
        Target::Action(c) => (
            command_icon(*c, app),
            t.text_dim,
            app.keymap.shortcut(*c).unwrap_or_default(),
        ),
    };
    let content = row![
        icon.view(14.0).color(color),
        label(hit.title.clone(), 13.0, t.text),
        Space::new().width(Length::Fill),
        label(trailing, 12.0, t.text_faint),
    ]
    .spacing(10)
    .align_y(Alignment::Center);
    button(container(content).center_y(Length::Fill))
        .width(Length::Fill)
        .height(30)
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
        .on_press(Message::SearchPick(index))
        .into()
}

/// The icon shown next to an action.
fn command_icon(c: Command, app: &App) -> Icon {
    match c {
        Command::SearchEverywhere => Icon::Search,
        Command::GoToFile => Icon::File,
        Command::GoToColumn => Icon::Table,
        Command::FindAction => Icon::Command,
        Command::Tool(tool) => tool.icon(),
        Command::HideAllTools => Icon::Maximize,
        Command::CloseTab => Icon::Close,
        Command::NextTab => Icon::ChevronRight,
        Command::PreviousTab => Icon::ChevronDown,
        Command::ToggleTheme => match app.appearance() {
            dataworks_ui::Appearance::Dark => Icon::Sun,
            dataworks_ui::Appearance::Light => Icon::Moon,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::Args;
    use crate::tools::Tool;

    #[test]
    fn every_command_has_an_icon() {
        let mut a = crate::app::tests::app(Args::default());
        for c in Command::ALL {
            let _icon = command_icon(c, &a);
        }
        let _task = a.update(Message::Command(Command::ToggleTheme));
        assert_eq!(
            command_icon(Command::ToggleTheme, &a),
            Icon::Moon,
            "light shows moon"
        );
        assert_eq!(
            command_icon(Command::Tool(Tool::Console), &a),
            Tool::Console.icon(),
            "tools"
        );
    }
}
