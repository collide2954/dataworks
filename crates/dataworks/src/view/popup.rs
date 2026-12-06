// SPDX-License-Identifier: Apache-2.0
//! The Search Everywhere popup (Double Shift), and the Go to Line box.

use dataworks_ui::appear::{Anchor, appear};
use dataworks_ui::{Icon, Tokens, fonts, style};
use iced::widget::{
    Space, button, column, container, mouse_area, opaque, row, scrollable, text, text_input,
};
use iced::{Alignment, Border, Color, Length, Padding, Shadow, Theme, Vector};

use super::{El, INSET, TextSize, hline, label};
use crate::app::{App, GO_TO_INPUT, GoToEvent, Message, SEARCH_INPUT};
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
    let shown = app.motions.popup.value(app.now) as f32;
    let t = app.tokens.faded(shown);
    let hits = app.search_hits();
    let tabs = Scope::ALL
        .into_iter()
        .map(|s| scope_tab(t, s, s == popup.scope));
    let header = row(tabs)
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
        container(label("Nothing found", TextSize::Body, t.text_faint))
            .center_x(Length::Fill)
            .padding(28)
            .into()
    } else {
        dataworks_ui::smooth::wheel(
            scrollable(results(app, t, &hits, popup.selected, popup.scope)).height(Length::Shrink),
        )
    };
    let card = container(column![
        header,
        hline(t),
        input,
        hline(t),
        container(body).max_height(420),
    ])
    .width(WIDTH)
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

/// Width of the Go to Line box.
const GO_TO_WIDTH: f32 = 320.0;

/// Go to Line:Column: a small box under the toolbar, with the cursor's
/// line and the line count as a hint.
pub(super) fn go_to_line(app: &App) -> El<'_> {
    let shown = app.overlay_shown();
    let t = app.tokens.faded(shown);
    let Some(input) = &app.go_to else {
        return Space::new().into();
    };
    let hint = app.cursor_line().map_or_else(String::new, |(line, count)| {
        format!("Line {line} of {count}")
    });
    let field = text_input("line[:column]", input)
        .id(GO_TO_INPUT)
        .on_input(|s| Message::GoTo(GoToEvent::Input(s)))
        .on_submit(Message::GoTo(GoToEvent::Submit))
        .font(fonts::MONO)
        .size(fonts::BODY)
        .padding([6.0, 8.0])
        .style(move |_: &Theme, status| text_input::Style {
            background: t.bg_canvas.into(),
            border: Border {
                color: if matches!(status, text_input::Status::Focused { .. }) {
                    t.accent
                } else {
                    t.border
                },
                width: 1.0,
                radius: style::RADIUS_SM.into(),
            },
            icon: t.text_faint,
            placeholder: t.text_faint,
            value: t.text,
            selection: t.accent_soft,
        });
    let card = container(
        column![
            row![
                label("Go to Line:Column", TextSize::Body, t.text),
                Space::new().width(Length::Fill),
                label(hint, TextSize::Small, t.text_faint),
            ]
            .align_y(Alignment::Center),
            field,
        ]
        .spacing(10),
    )
    .padding([12.0, INSET])
    .width(GO_TO_WIDTH)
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
        .on_press(Message::GoTo(GoToEvent::Close));
    iced::widget::stack![
        scrim,
        container(opaque(appear(card, shown, Anchor::Top, None)))
            .center_x(Length::Fill)
            .padding(Padding {
                top: TOP,
                ..Padding::ZERO
            }),
    ]
    .into()
}

fn search_input(t: Tokens, query: &str) -> El<'_> {
    text_input("", query)
        .id(SEARCH_INPUT)
        .on_input(Message::SearchInput)
        .font(fonts::UI)
        .size(fonts::BODY)
        .padding([10.0, INSET])
        .icon(text_input::Icon {
            font: fonts::ICONS,
            code_point: Icon::Search.codepoint(),
            size: Some(fonts::BODY.into()),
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
                .size(fonts::BODY)
                .font(fonts::UI)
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
                container(label(hit.section.label(), TextSize::Small, t.text_faint)).padding(
                    Padding {
                        left: INSET - ROW_MARGIN,
                        right: INSET - ROW_MARGIN,
                        top: if i == 0 { 2.0 } else { 8.0 },
                        bottom: 3.0,
                    },
                ),
            );
        }
        col = col.push(result_row(app, t, hit, i, i == selected));
    }
    col.into()
}

fn result_row<'a>(app: &'a App, t: Tokens, hit: &Hit, index: usize, selected: bool) -> El<'a> {
    let (icon, trailing): (El<'a>, String) = match &hit.target {
        Target::File(path) => (super::file_glyph(t, path, false, 14.0), hit.detail.clone()),
        Target::Column { .. } => {
            let kind = hit.kind.unwrap_or(dataworks_data::ColumnKind::Other);
            (
                Icon::for_kind(kind).view(14.0).color(t.text_faint).into(),
                hit.detail.clone(),
            )
        }
        Target::Action(c) => (
            command_icon(*c, app).view(14.0).color(t.text_dim).into(),
            app.keymap.shortcut(*c).unwrap_or_default(),
        ),
    };
    let query = app.popup.as_ref().map_or("", |p| p.query.as_str());
    let at = crate::search::matched(query, &hit.title);
    let content = row![
        container(icon).center_x(16),
        super::marked(t, &hit.title, &at, t.text, fonts::UI),
        label(hit.note.clone(), TextSize::Small, t.text_faint),
        Space::new().width(Length::Fill),
        label(trailing, TextSize::Body, t.text_faint),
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
        Command::SearchEverywhere | Command::Find => Icon::Search,
        Command::FindInFiles => Icon::TextSearch,
        Command::RecentFiles => Icon::History,
        Command::FileStructure => Icon::ListTree,
        Command::Back => Icon::ArrowLeft,
        Command::Forward => Icon::ArrowRight,
        Command::GoToFile => Icon::File,
        Command::GoToColumn => Icon::Table,
        Command::GoToLine => Icon::Hash,
        Command::FindNext | Command::MoveLineDown => Icon::ArrowDown,
        Command::FindPrevious | Command::MoveLineUp => Icon::ArrowUp,
        Command::Replace => Icon::ArrowUpDown,
        Command::NextProblem | Command::PreviousProblem => Icon::AlertTriangle,
        Command::CommentLine | Command::ReformatCode => Icon::Code,
        Command::DuplicateLine => Icon::Layers,
        Command::FindAction => Icon::Command,
        Command::NewConsole => Icon::Database,
        Command::Tool(tool) => tool.icon(),
        Command::HideAllTools | Command::Unsplit => Icon::Maximize,
        Command::SaveAll => Icon::CircleCheck,
        Command::Run | Command::RunCell | Command::RunCellAndAdvance | Command::RunSelection => {
            Icon::Play
        }
        Command::Stop => Icon::CircleX,
        Command::CloseTab => Icon::Close,
        Command::SplitRight => Icon::Columns,
        Command::SplitDown => Icon::Rows,
        Command::MoveToOppositeGroup | Command::Switcher => Icon::ArrowLeftRight,
        Command::NextTab | Command::Redo => Icon::ChevronRight,
        Command::Undo => Icon::CornerDownLeft,
        Command::PreviousTab => Icon::ChevronDown,
        Command::ToggleTheme => match app.appearance() {
            dataworks_ui::Appearance::Dark => Icon::Sun,
            dataworks_ui::Appearance::Light => Icon::Moon,
        },
        Command::OpenSettings => Icon::Settings,
        Command::CloseProject => Icon::FolderOpen,
        Command::UpdateLockFile => Icon::Package,
        Command::InstallEnvironment => Icon::Download,
        Command::Help => Icon::CircleHelp,
        Command::ReportProblem => Icon::Bug,
        Command::About => Icon::Info,
        Command::IncreaseFontSize | Command::ExtendSelection => Icon::ZoomIn,
        Command::DecreaseFontSize | Command::ShrinkSelection => Icon::ZoomOut,
        Command::ResetFontSize => Icon::Type,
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
