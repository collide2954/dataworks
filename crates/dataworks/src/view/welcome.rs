// SPDX-License-Identifier: Apache-2.0
//! The Welcome screen, after JetBrains IDEs: recent projects on the right,
//! New Project and Open above them.

use std::path::Path;

use dataworks_platform::Platform;
use dataworks_ui::titlebar::TitleBar;
use dataworks_ui::{Icon, Tokens, brand, fonts, style};
use iced::widget::{Space, button, column, container, row, scrollable, text, text_input};
use iced::{Alignment, Border, Color, Length, Padding, Theme};

use super::toolbar::{initials, tile_color};
use super::{El, INSET, TextSize, dialog_buttons, icon_button, label};
use crate::app::{App, Form, FormField, Message, WELCOME_INPUT, Welcome, WelcomeEvent, home};
use crate::keymap::Command;

/// Width of the left column.
const SIDEBAR: f32 = 248.0;
/// The first-run greeting.
const HERO_TEXT: f32 = 20.0;
/// Initials in a project's 32 px tile.
const TILE_TEXT: f32 = 13.0;

pub(super) fn welcome<'a>(app: &'a App, w: &'a Welcome) -> El<'a> {
    let t = app.tokens;
    let bar = TitleBar::new(&app.chrome, t)
        .maximized(app.maximized)
        .title(label("Welcome to DataWorks", TextSize::Body, t.text_dim))
        .trailing(row![
            icon_button(
                t,
                Icon::Settings,
                30.0,
                Some(Message::Command(Command::OpenSettings))
            ),
            Space::new().width(6),
        ])
        .view(Message::TitleBar);
    let body = row![
        sidebar(t),
        container(projects(app, w))
            .padding(Padding {
                top: 20.0,
                bottom: 20.0,
                left: 28.0,
                right: 28.0,
            })
            .width(Length::Fill)
            .height(Length::Fill)
            .style(style::surface(t.bg_base)),
    ];
    column![bar, body.height(Length::Fill)].into()
}

fn sidebar<'a>(t: Tokens) -> El<'a> {
    let logo = brand::logo(36.0);
    let brand = row![
        logo,
        column![
            text("DataWorks")
                .size(fonts::BODY + 1.0)
                .font(fonts::UI_SEMIBOLD)
                .color(t.text),
            label(env!("CARGO_PKG_VERSION"), TextSize::Small, t.text_faint),
        ]
        .spacing(2),
    ]
    .spacing(12)
    .align_y(Alignment::Center);
    let item = |icon: Icon, title: &'a str, active: bool, msg: Message| {
        button(
            row![
                icon.view(14.0)
                    .color(if active { t.text } else { t.text_dim }),
                label(
                    title,
                    TextSize::Body,
                    if active { t.text } else { t.text_dim }
                ),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .padding([7.0, 10.0])
        .style(style::ghost(t, active))
        .on_press(msg)
    };
    container(
        column![
            brand,
            Space::new().height(18),
            item(
                Icon::Folder,
                "Projects",
                true,
                Message::Welcome(WelcomeEvent::Dismiss)
            ),
            item(
                Icon::Settings,
                "Customize",
                false,
                Message::Command(Command::OpenSettings)
            ),
            item(
                Icon::GraduationCap,
                "Learn",
                false,
                Message::Command(Command::Help)
            ),
        ]
        .spacing(2),
    )
    .padding([20.0, 14.0])
    .width(SIDEBAR)
    .height(Length::Fill)
    .style(style::surface(t.bg_panel))
    .into()
}

fn projects<'a>(app: &'a App, w: &'a Welcome) -> El<'a> {
    let t = app.tokens;
    let recent = app.recent_projects();
    let actions = row![
        action(
            t,
            "New Project",
            Icon::Package,
            WelcomeEvent::ShowNew,
            false
        ),
        action(t, "Open", Icon::FolderOpen, WelcomeEvent::ShowOpen, true),
        action(t, "Clone", Icon::GitBranch, WelcomeEvent::ShowClone, false),
    ]
    .spacing(8);
    let mut top = row![].spacing(12).align_y(Alignment::Center);
    if app.recent.projects.is_empty() {
        top = top.push(Space::new().width(Length::Fill));
    } else {
        top = top.push(field(
            t,
            "Search projects",
            &w.query,
            Icon::Search,
            WelcomeEvent::Search,
            w.form.is_none(),
        ));
    }
    let mut page = column![top.push(actions)].spacing(16);
    if let Some(form) = &w.form {
        page = page.push(form_card(
            t,
            app.chrome.os,
            form,
            w.error.as_deref(),
            w.busy.as_deref(),
        ));
    }
    page = page.push(if app.recent.projects.is_empty() {
        first_run(t)
    } else if recent.is_empty() {
        container(label("No projects match", TextSize::Body, t.text_faint))
            .padding(20)
            .center_x(Length::Fill)
            .into()
    } else {
        dataworks_ui::smooth::wheel(
            scrollable(column(recent.into_iter().map(|p| project_row(t, p))).spacing(2))
                .height(Length::Fill),
        )
    });
    page.into()
}

fn action(t: Tokens, title: &str, icon: Icon, event: WelcomeEvent, primary: bool) -> El<'_> {
    let color = if primary { Color::WHITE } else { t.text };
    let b = button(
        row![
            icon.view(13.0).color(color),
            label(title, TextSize::Body, color)
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .padding([6.0, 14.0])
    .on_press(Message::Welcome(event));
    if primary {
        b.style(style::primary(t)).into()
    } else {
        b.style(style::secondary(t)).into()
    }
}

/// A text field; `focused` gives it the focus id.
fn field<'a>(
    t: Tokens,
    placeholder: &'a str,
    value: &str,
    icon: Icon,
    on_input: impl Fn(String) -> WelcomeEvent + 'a,
    focused: bool,
) -> El<'a> {
    let mut input = text_input(placeholder, value)
        .on_input(move |s| Message::Welcome(on_input(s)))
        .on_submit(Message::Welcome(WelcomeEvent::Submit))
        .font(fonts::UI)
        .size(fonts::BODY)
        .padding([7.0, 10.0])
        .icon(text_input::Icon {
            font: fonts::ICONS,
            code_point: icon.codepoint(),
            size: Some(fonts::SMALL.into()),
            spacing: 8.0,
            side: text_input::Side::Left,
        })
        .style(style::search_field(t));
    if focused {
        input = input.id(WELCOME_INPUT);
    }
    input.into()
}

/// A form's title, fields and submit label.
fn form_fields(t: Tokens, form: &Form) -> (&'static str, El<'_>, &'static str) {
    match form {
        Form::Open { path } => (
            "Open a folder",
            row![
                field(t, "Folder", path, Icon::Folder, |s| WelcomeEvent::Edit(FormField::Path, s), true),
                browse(t, FormField::Path),
            ]
            .spacing(8)
            .into(),
            "Open",
        ),
        Form::New { name, location } => (
            "New pixi project",
            column![
                labelled(t, "Name", field(t, "untitled", name, Icon::Package, |s| {
                    WelcomeEvent::Edit(FormField::Name, s)
                }, true)),
                labelled(t, "Location", row![
                    field(t, "Folder", location, Icon::Folder, |s| {
                        WelcomeEvent::Edit(FormField::Location, s)
                    }, false),
                    browse(t, FormField::Location),
                ].spacing(8).into()),
                label(
                    "Creates pixi.toml (Python, Polars, DuckDB from conda-forge), data/ and a README.",
                    TextSize::Small,
                    t.text_faint,
                ),
            ]
            .spacing(10)
            .into(),
            "Create",
        ),
        Form::Clone { url, location } => (
            "Clone a Git repository",
            column![
                labelled(t, "URL", field(t, "https://github.com/you/project.git", url, Icon::GitBranch, |s| {
                    WelcomeEvent::Edit(FormField::Url, s)
                }, true)),
                labelled(t, "Location", row![
                    field(t, "Folder", location, Icon::Folder, |s| {
                        WelcomeEvent::Edit(FormField::Location, s)
                    }, false),
                    browse(t, FormField::Location),
                ].spacing(8).into()),
                label(
                    "Runs git clone into a folder named after the repository, then opens it.",
                    TextSize::Small,
                    t.text_faint,
                ),
            ]
            .spacing(10)
            .into(),
            "Clone",
        ),
    }
}

fn form_card<'a>(
    t: Tokens,
    os: Platform,
    form: &'a Form,
    error: Option<&'a str>,
    busy: Option<&'a str>,
) -> El<'a> {
    let (title, fields, submit) = form_fields(t, form);
    let mut body = column![
        text(title)
            .size(fonts::BODY)
            .font(fonts::UI_SEMIBOLD)
            .color(t.text),
        fields,
    ]
    .spacing(12);
    if let Some(e) = error {
        body = body.push(label(e, TextSize::Small, t.danger));
    }
    if let Some(b) = busy {
        body = body.push(label(b, TextSize::Small, t.text_dim));
    }
    body = body.push(dialog_buttons(
        os,
        button(label(submit, TextSize::Body, Color::WHITE))
            .padding([6.0, 14.0])
            .style(style::primary(t))
            .on_press(Message::Welcome(WelcomeEvent::Submit))
            .into(),
        vec![
            button(label("Cancel", TextSize::Body, t.text))
                .padding([6.0, 14.0])
                .style(style::secondary(t))
                .on_press(Message::Welcome(WelcomeEvent::Dismiss))
                .into(),
        ],
    ));
    container(body).padding(16).style(style::card(t)).into()
}

/// Opens the system folder picker for `field`.
fn browse<'a>(t: Tokens, field: FormField) -> El<'a> {
    button(label("Browse…", TextSize::Body, t.text))
        .padding([6.0, 12.0])
        .style(style::secondary(t))
        .on_press(Message::Welcome(WelcomeEvent::Browse(field)))
        .into()
}

fn labelled<'a>(t: Tokens, name: &'a str, input: El<'a>) -> El<'a> {
    row![
        container(label(name, TextSize::Body, t.text_dim)).width(72),
        input,
    ]
    .align_y(Alignment::Center)
    .into()
}

fn first_run<'a>(t: Tokens) -> El<'a> {
    container(
        column![
            Icon::FolderOpen.view(36.0).color(t.text_faint),
            text("Welcome to DataWorks")
                .size(HERO_TEXT)
                .font(fonts::UI_SEMIBOLD)
                .color(t.text),
            label(
                "Open a folder of data files, or start a new pixi project.",
                TextSize::Body,
                t.text_dim,
            ),
            label(
                "Tip: dataworks <folder> opens a project from the terminal.",
                TextSize::Small,
                t.text_faint,
            ),
        ]
        .spacing(10)
        .align_x(Alignment::Center),
    )
    .center(Length::Fill)
    .into()
}

fn project_row<'a>(t: Tokens, path: &Path) -> El<'a> {
    let name = path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    let color = tile_color(&name);
    let tile = container(
        text(initials(&name))
            .size(TILE_TEXT)
            .font(fonts::UI_SEMIBOLD)
            .color(Color::WHITE),
    )
    .center_x(32)
    .center_y(32)
    .style(move |_: &Theme| container::Style {
        background: Some(color.into()),
        border: Border {
            radius: 8.0.into(),
            ..Border::default()
        },
        ..container::Style::default()
    });
    let open = button(
        row![
            tile,
            column![
                text(name)
                    .size(fonts::BODY)
                    .font(fonts::UI_SEMIBOLD)
                    .color(t.text),
                label(tilde(path), TextSize::Small, t.text_faint),
            ]
            .spacing(2),
        ]
        .spacing(12)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([8.0, 10.0])
    .style(style::ghost(t, false))
    .on_press(Message::Welcome(WelcomeEvent::Open(path.to_path_buf())));
    // Remove from the list shows only over the row, as in JetBrains IDEs.
    let forget = container(icon_button(
        t,
        Icon::Close,
        26.0,
        Some(Message::Welcome(WelcomeEvent::Forget(path.to_path_buf()))),
    ))
    .align_right(Length::Fill)
    .center_y(Length::Fill)
    .padding(Padding {
        right: 10.0,
        ..Padding::ZERO
    });
    row![
        iced::widget::hover(open, forget),
        Space::new().width(INSET / 2.0),
    ]
    .align_y(Alignment::Center)
    .into()
}

/// `path` with the home folder shortened to `~`.
pub(crate) fn tilde(path: &Path) -> String {
    match home().and_then(|h| path.strip_prefix(h).ok().map(Path::to_path_buf)) {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Some(rest) => format!("~{}{}", std::path::MAIN_SEPARATOR, rest.display()),
        None => path.display().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortens_home() {
        let Some(h) = home() else { return };
        assert_eq!(tilde(&h), "~", "home itself");
        assert_eq!(
            tilde(&h.join("p")),
            format!("~{}p", std::path::MAIN_SEPARATOR),
            "inside home"
        );
        assert_eq!(tilde(Path::new("/elsewhere")), "/elsewhere", "outside");
    }
}
