// SPDX-License-Identifier: Apache-2.0
//! The main toolbar (title bar): project, branch and run widgets, like the
//! JetBrains New UI.

use dataworks_platform::Platform;
use dataworks_ui::titlebar::TitleBar;
use dataworks_ui::{Icon, Tokens, fonts, hover};
use iced::widget::{Space, button, container, row, text, tooltip::Position};
use iced::{Alignment, Border, Color, Length, Theme};

use super::{El, TextSize, icon_button, interpreter, label, tip};
use crate::app::{App, Language, Message, RunEvent, RunStatus, TabContent};
use crate::keymap::Command;
use crate::tools::Tool;

/// Initials inside the 20 px project tile.
const TILE_TEXT: f32 = 10.0;

/// Tile colors for the project widget, picked by project name.
const TILE_COLORS: [u32; 6] = [
    0x35_74_F0, 0x2F_A4_A9, 0x95_5A_E0, 0xE0_88_55, 0x5F_B8_65, 0xD5_56_8B,
];

pub(super) fn main_toolbar(app: &App) -> El<'_> {
    let t = app.tokens;
    // No left padding: the first control is centered over the tool-window stripe.
    let mut leading = row![]
        .spacing(2)
        .align_y(Alignment::Center)
        .padding(iced::Padding {
            right: 6.0,
            ..iced::Padding::ZERO
        });
    if app.platform() != Platform::MacOs {
        // Windows and Linux: the main menu lives behind a hamburger button.
        leading = leading.push(tip(
            t,
            icon_button(
                t,
                Icon::Menu,
                30.0,
                Some(Message::Command(Command::FindAction)),
            ),
            "Main Menu",
            None,
            Position::Bottom,
        ));
    }
    let shortcut = |c| app.keymap.shortcut(c);
    leading = leading
        .push(tip(
            t,
            project_widget(app),
            "Project",
            shortcut(Command::Tool(Tool::Project)),
            Position::Bottom,
        ))
        .push(branch_widget(app));
    let trailing = row![
        run_widget(app),
        Space::new().width(10),
        tip(
            t,
            icon_button(
                t,
                Icon::Search,
                30.0,
                Some(Message::Command(Command::SearchEverywhere))
            ),
            "Search Everywhere",
            shortcut(Command::SearchEverywhere),
            Position::Bottom,
        ),
        tip(
            t,
            icon_button(
                t,
                Icon::Settings,
                30.0,
                Some(Message::Command(Command::OpenSettings))
            ),
            "Settings",
            shortcut(Command::OpenSettings),
            Position::Bottom,
        ),
        Space::new().width(6),
    ]
    .spacing(2)
    .align_y(Alignment::Center);
    TitleBar::new(&app.chrome, t)
        .maximized(app.maximized)
        .leading(leading)
        .trailing(trailing)
        .view(Message::TitleBar)
}

/// The Git branch, or a note that the project has no repository.
fn branch_widget(app: &App) -> El<'_> {
    let t = app.tokens;
    let branch = widget_button(
        t,
        row![
            Icon::GitBranch.view(13.0).color(t.text_dim),
            label(
                app.branch
                    .clone()
                    .unwrap_or_else(|| "Version control".to_owned()),
                TextSize::Body,
                t.text
            ),
            Icon::ChevronDown.view(10.0).color(t.text_faint),
        ],
        None,
    );
    let tip_title = if app.branch.is_some() {
        "Git Branch"
    } else {
        "No Git repository"
    };
    tip(t, branch, tip_title, None, Position::Bottom)
}

/// A borderless toolbar widget button (project, branch, environment).
fn widget_button(
    t: Tokens,
    content: iced::widget::Row<'_, Message>,
    on_press: Option<Message>,
) -> El<'_> {
    hover::ghost(
        button(content.spacing(7).align_y(Alignment::Center)).padding([5, 8]),
        t,
        false,
        on_press,
    )
}

fn project_widget(app: &App) -> El<'_> {
    let t = app.tokens;
    let name = app.explorer.name();
    let color = tile_color(&name);
    let tile = container(
        text(initials(&name))
            .size(TILE_TEXT)
            .font(fonts::UI_SEMIBOLD)
            .color(Color::WHITE),
    )
    .center_x(20)
    .center_y(20)
    .style(move |_: &Theme| container::Style {
        background: Some(color.into()),
        border: Border {
            radius: 5.0.into(),
            ..Border::default()
        },
        ..container::Style::default()
    });
    widget_button(
        t,
        row![
            tile,
            text(name)
                .size(fonts::BODY)
                .font(fonts::UI_SEMIBOLD)
                .color(t.text),
            Icon::ChevronDown.view(10.0).color(t.text_faint),
        ],
        Some(Message::Command(Command::Tool(Tool::Project))),
    )
}

fn run_widget(app: &App) -> El<'_> {
    let t = app.tokens;
    // Green when the default environment matches pixi.lock, amber when it
    // does not, faint without a usable manifest.
    let drifted = matches!(&app.env, Some(Ok(info))
        if info.drift(dataworks_env::DEFAULT_ENVIRONMENT).is_some_and(|d| !d.is_empty()));
    let color = match &app.pixi {
        Some(Ok(_)) if drifted => t.warning,
        Some(Ok(_)) => t.success,
        _ => t.text_faint,
    };
    let env = widget_button(
        t,
        row![
            Icon::Box.view(13.0).color(color),
            label(interpreter(app), TextSize::Body, t.text),
            Icon::ChevronDown.view(10.0).color(t.text_faint),
        ],
        Some(Message::Command(Command::Tool(Tool::Packages))),
    );
    let (run, stop) = run_buttons(app);
    // Debug lights up once language agents land (milestone 3).
    let debug = tip(
        t,
        container(Icon::Bug.view(14.0).color(t.text_faint)).center(30),
        "Debug",
        None,
        Position::Bottom,
    );
    let env = tip(
        t,
        env,
        "Python Interpreter",
        app.keymap.shortcut(Command::Tool(Tool::Packages)),
        Position::Bottom,
    );
    let more = tip(
        t,
        icon_button(t, Icon::More, 30.0, None),
        "More Actions",
        None,
        Position::Bottom,
    );
    row![env, run]
        .push(stop)
        .push(debug)
        .push(more)
        .spacing(2)
        .align_y(Alignment::Center)
        .width(Length::Shrink)
        .into()
}

/// Run, or Rerun and Stop while something runs, as in JetBrains IDEs.
fn run_buttons(app: &App) -> (El<'_>, Option<El<'_>>) {
    let t = app.tokens;
    let runnable = app.active_tab().is_some_and(
        |tab| matches!(&tab.content, TabContent::Document(d) if d.language != Language::Plain),
    );
    let running = app
        .run
        .as_ref()
        .is_some_and(|r| r.status == RunStatus::Running);
    let (icon, title, press) = if running {
        (
            Icon::RotateCcw,
            "Rerun",
            Some(Message::Run(RunEvent::Rerun)),
        )
    } else {
        (
            Icon::Play,
            "Run Current File",
            runnable.then_some(Message::Run(RunEvent::Start)),
        )
    };
    let run = tip(
        t,
        hover::ghost(
            button(
                container(icon.view(15.0).color(if press.is_some() {
                    t.success
                } else {
                    t.text_faint
                }))
                .center(22),
            )
            .padding(4),
            t,
            false,
            press,
        ),
        title,
        app.keymap.shortcut(Command::Run),
        Position::Bottom,
    );
    let stop: Option<El<'_>> = running.then(|| {
        tip(
            t,
            hover::ghost(
                button(container(stop_square(t.danger)).center(22)).padding(4),
                t,
                false,
                Some(Message::Run(RunEvent::Stop)),
            ),
            "Stop",
            app.keymap.shortcut(Command::Stop),
            Position::Bottom,
        )
    });
    (run, stop)
}

/// The Stop glyph: a small filled square, as JetBrains IDEs draw it.
fn stop_square<'a>(color: Color) -> El<'a> {
    container(Space::new().width(11).height(11))
        .style(move |_: &Theme| container::Style {
            background: Some(color.into()),
            border: Border {
                radius: 2.0.into(),
                ..Border::default()
            },
            ..container::Style::default()
        })
        .into()
}

/// Up to two initials: the first letters of the first two words of `name`.
pub(super) fn initials(name: &str) -> String {
    let mut words = name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty());
    let first: Vec<char> = words.next().map_or_default(|w| w.chars().collect());
    let second = words.next().and_then(|w| w.chars().next());
    let picked: String = match (first.as_slice(), second) {
        ([], _) => "?".to_owned(),
        ([a, ..], Some(b)) => [*a, b].iter().collect(),
        (letters, None) => letters.iter().take(2).collect(),
    };
    picked.to_uppercase()
}

/// A stable tile color for `name`.
pub(super) fn tile_color(name: &str) -> Color {
    let sum = name.bytes().fold(0_usize, |acc, b| {
        acc.wrapping_mul(31).wrapping_add(usize::from(b))
    });
    let hex = TILE_COLORS[sum % TILE_COLORS.len()];
    let [_, r, g, b] = hex.to_be_bytes();
    Color::from_rgb8(r, g, b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_initials() {
        assert_eq!(initials("taxi-insights"), "TI", "two words");
        assert_eq!(initials("dataworks"), "DA", "one word");
        assert_eq!(initials("x"), "X", "single letter");
        assert_eq!(initials("my cool_project"), "MC", "first two words");
        assert_eq!(initials("--"), "?", "no letters");
        assert_eq!(initials(""), "?", "empty");
    }

    #[test]
    fn tile_colors_are_stable() {
        assert_eq!(
            tile_color("taxi-insights"),
            tile_color("taxi-insights"),
            "deterministic"
        );
        let distinct: std::collections::HashSet<String> = ["a", "b", "c", "d", "e", "f", "g", "h"]
            .iter()
            .map(|n| format!("{:?}", tile_color(n)))
            .collect();
        assert!(distinct.len() > 3, "names spread over the palette");
    }
}
