// SPDX-License-Identifier: Apache-2.0
//! The Help window (F1): pages on the left, like Settings.

use dataworks_platform::Platform;
use dataworks_ui::{Icon, Tokens, brand, fonts, style};
use iced::widget::{Space, button, column, container, row, scrollable, text};
use iced::{Alignment, Color, Length};

use super::settings::{heading, hint, modal, nav_item};
use super::{El, INSET, TextSize, hline, icon_button, label};
use crate::app::{App, HelpEvent, HelpPage, Message, REPOSITORY};
use crate::crash;
use crate::keymap::Command;

/// Window size.
const WIDTH: f32 = 760.0;
const HEIGHT: f32 = 520.0;
/// Width of the page list.
const NAV: f32 = 188.0;
/// Size of the logo on the About page.
const LOGO: f32 = 72.0;
/// Size of the product name on the About page.
const NAME: f32 = 20.0;

pub(super) fn window(app: &App) -> El<'_> {
    let Some(help) = &app.help else {
        return Space::new().into();
    };
    let page = help.page;
    let t = app.tokens;
    let header = row![
        brand::logo(18.0),
        text("Help")
            .size(fonts::BODY + 1.0)
            .font(fonts::UI_SEMIBOLD)
            .color(t.text),
        Space::new().width(Length::Fill),
        icon_button(t, Icon::Close, 24.0, Some(Message::Help(HelpEvent::Close))),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .padding([10.0, INSET]);
    let nav = column(
        HelpPage::ALL
            .into_iter()
            .map(|p| nav_item(t, p.label(), p == page, Message::Help(HelpEvent::Open(p)))),
    )
    .spacing(2)
    .padding(8)
    .width(NAV);
    let body = match page {
        HelpPage::GettingStarted => getting_started(app),
        HelpPage::Shortcuts => shortcuts(app),
        HelpPage::Report => report(app, &help.crashes),
        HelpPage::About => about(app),
    };
    let content = row![
        container(nav)
            .height(Length::Fill)
            .style(style::surface(t.bg_panel)),
        container(Space::new().width(1).height(Length::Fill)).style(style::divider(t)),
        dataworks_ui::smooth::wheel(
            scrollable(container(body).padding([18.0, 24.0]).width(Length::Fill))
                .height(Length::Fill)
        ),
    ]
    .height(Length::Fill);
    modal(
        t,
        app.overlay_shown(),
        column![header, hline(t), content].into(),
        (WIDTH, HEIGHT),
        Message::Help(HelpEvent::Close),
    )
}

/// A shortcut as a key cap.
fn keys<'a>(t: Tokens, keys: String) -> El<'a> {
    container(label(keys, TextSize::Small, t.text_dim).font(fonts::MONO))
        .padding([2.0, 6.0])
        .style(style::badge(t.text_dim))
        .into()
}

/// A link-like button.
fn link(t: Tokens, title: &str, msg: Message) -> El<'_> {
    dataworks_ui::cursor::link(
        button(label(title, TextSize::Body, t.accent))
            .padding([2.0, 0.0])
            .style(|_: &iced::Theme, _| button::Style::default())
            .on_press(msg),
    )
}

fn web(url: String) -> Message {
    Message::Help(HelpEvent::Link(url))
}

fn action(t: Tokens, title: &str, event: HelpEvent, primary: bool) -> El<'_> {
    let b = button(label(
        title,
        TextSize::Body,
        if primary { Color::WHITE } else { t.text },
    ))
    .padding([6.0, 14.0])
    .on_press(Message::Help(event));
    if primary {
        b.style(style::primary(t)).into()
    } else {
        b.style(style::secondary(t)).into()
    }
}

fn getting_started(app: &App) -> El<'_> {
    let t = app.tokens;
    let key = |c: Command| app.keymap.shortcut(c).unwrap_or_default();
    let run_statement = if app.platform() == Platform::MacOs {
        "⌘⏎"
    } else {
        "Ctrl+Enter"
    };
    let steps = [
        (
            Icon::FolderOpen,
            "Open a folder",
            "CSV, Parquet, Excel, JSON and Arrow files open as tables. Click a column \
             header to profile the column. Type after WHERE or ORDER BY above the grid \
             to filter or sort."
                .to_owned(),
        ),
        (
            Icon::Database,
            "Ask with SQL",
            format!(
                "{} opens a SQL console. Each table in the folder is a view there. \
                 {run_statement} runs the statement at the caret, and the results \
                 open below.",
                key(Command::NewConsole)
            ),
        ),
        (
            Icon::Play,
            "Run Python",
            format!(
                "{} runs the current file in the folder's pixi environment. \
                 Errors link back to the line. In a file split by # %% lines, \
                 {} runs the cell at the caret in the Python Console.",
                key(Command::Run),
                key(Command::RunCell)
            ),
        ),
        (
            Icon::Search,
            "Find anything",
            format!(
                "{} searches files, columns and actions. {} searches actions only.",
                key(Command::SearchEverywhere),
                key(Command::FindAction)
            ),
        ),
    ];
    let cards = steps.into_iter().map(|(icon, title, body)| {
        row![
            container(icon.view(16.0).color(t.accent))
                .center(32)
                .style(style::badge(t.accent)),
            column![
                label(title, TextSize::Body, t.text).font(fonts::UI_SEMIBOLD),
                label(body, TextSize::Body, t.text_dim),
            ]
            .spacing(4)
            .width(Length::Fill),
        ]
        .spacing(14)
        .into()
    });
    column![
        heading(t, "Getting started"),
        Space::new().height(8),
        column(cards).spacing(18),
        Space::new().height(8),
        link(
            t,
            "Learn the shortcuts",
            Message::Help(HelpEvent::Open(HelpPage::Shortcuts))
        ),
    ]
    .spacing(8)
    .into()
}

/// The shortcuts worth learning first, grouped.
const GROUPS: [(&str, &[Command]); 4] = [
    (
        "Find",
        &[
            Command::SearchEverywhere,
            Command::FindAction,
            Command::GoToFile,
            Command::GoToColumn,
            Command::GoToLine,
            Command::Find,
            Command::Replace,
        ],
    ),
    (
        "Edit",
        &[
            Command::CommentLine,
            Command::DuplicateLine,
            Command::MoveLineUp,
            Command::MoveLineDown,
            Command::ReformatCode,
            Command::Undo,
            Command::Redo,
        ],
    ),
    ("Run", &[Command::NewConsole, Command::Run, Command::Stop]),
    (
        "Windows",
        &[
            Command::Tool(crate::tools::Tool::Project),
            Command::Tool(crate::tools::Tool::Results),
            Command::HideAllTools,
            Command::NextTab,
            Command::CloseTab,
            Command::OpenSettings,
            Command::Help,
        ],
    ),
];

fn shortcuts(app: &App) -> El<'_> {
    let t = app.tokens;
    let mac = app.platform() == Platform::MacOs;
    let editor = [
        (
            "Run the SQL statement at the caret",
            if mac { "⌘⏎" } else { "Ctrl+Enter" },
        ),
        ("Complete a name or column", "Ctrl+Space"),
        (
            "Show documentation for the name at the caret",
            if mac { "⌃Q" } else { "Ctrl+Q" },
        ),
        ("Add a caret", if mac { "⌥Click" } else { "Alt+Click" }),
    ];
    let line = |name: &'static str, shortcut: String| -> El<'_> {
        row![
            label(name, TextSize::Body, t.text),
            Space::new().width(Length::Fill),
            keys(t, shortcut),
        ]
        .align_y(Alignment::Center)
        .padding([5.0, 4.0])
        .into()
    };
    let mut out = column![].spacing(4);
    for (title, commands) in GROUPS {
        out = out.push(heading(t, title));
        for &c in commands {
            if let Some(s) = app.keymap.shortcut(c) {
                out = out.push(line(c.label(), s));
            }
        }
        out = out.push(Space::new().height(10));
    }
    out = out.push(heading(t, "In the editor"));
    for (name, shortcut) in editor {
        out = out.push(line(name, shortcut.to_owned()));
    }
    out.push(Space::new().height(10))
        .push(link(
            t,
            "Every shortcut is in Settings, under Keymap",
            Message::Command(Command::OpenSettings),
        ))
        .into()
}

fn report<'a>(app: &'a App, crashes: &'a [std::path::PathBuf]) -> El<'a> {
    let t = app.tokens;
    let mut out = column![
        heading(t, "Report a problem"),
        label(
            "Open an issue on GitHub to report a bug or ask for a change. The \
             version and OS are filled in. Check them before you submit.",
            TextSize::Body,
            t.text_dim
        ),
        row![action(t, "Report on GitHub", HelpEvent::Report(None), true)],
        Space::new().height(14),
        heading(t, "Crash reports"),
    ]
    .spacing(10);
    if crashes.is_empty() {
        out = out.push(hint(
            t,
            "No crash reports. If DataWorks quits unexpectedly, it saves a report \
             on this computer and lists it here.",
        ));
    }
    for path in crashes.iter().take(5) {
        let when = crash::written(path).unwrap_or_else(|| path.display().to_string());
        out = out.push(
            container(
                row![
                    Icon::CircleAlert.view(14.0).color(t.danger),
                    label(when, TextSize::Body, t.text).width(Length::Fill),
                    action(t, "Show", HelpEvent::ShowReport(path.clone()), false),
                    action(t, "Report…", HelpEvent::Report(Some(path.clone())), true),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            )
            .padding([8.0, 12.0])
            .style(style::card(t)),
        );
    }
    out = out.push(hint(
        t,
        "Reports stay on this computer until you send one. A report has the \
         version, the OS, the error message and where in the code it happened. \
         Use Show to read it before you send it.",
    ));
    out.into()
}

fn about(app: &App) -> El<'_> {
    let t = app.tokens;
    column![
        brand::logo(LOGO),
        text("DataWorks")
            .size(NAME)
            .font(fonts::UI_SEMIBOLD)
            .color(t.text),
        label(crash::version_line(), TextSize::Body, t.text_dim),
        label(
            "An IDE for working with data in SQL and Python.",
            TextSize::Body,
            t.text_dim
        ),
        Space::new().height(6),
        row![
            link(t, "Source code", web(REPOSITORY.to_owned())),
            link(t, "Releases", web(format!("{REPOSITORY}/releases"))),
            link(t, "License", web(format!("{REPOSITORY}/blob/main/LICENSE"))),
        ]
        .spacing(18),
        Space::new().height(10),
        label(
            "Apache License 2.0. Built with Rust, iced, DuckDB and Polars.",
            TextSize::Small,
            t.text_faint
        )
        .align_x(Alignment::Center),
    ]
    .spacing(8)
    .align_x(Alignment::Center)
    .width(Length::Fill)
    .into()
}
