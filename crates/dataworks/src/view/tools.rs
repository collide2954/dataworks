// SPDX-License-Identifier: Apache-2.0
//! Tool-window stripes and the contents of every tool window.

use std::path::Path;

use dataworks_data::ColumnKind;
use dataworks_ui::{Icon, Tokens, fonts, style};
use iced::widget::{
    Space, button, column, container, row, scrollable, stack, text, tooltip::Position,
};
use iced::{Alignment, Border, Color, Length, Padding, Theme};

use super::{El, INSET, empty_state, hline, icon_button, inspector, label, tip};
use crate::app::{App, Level, Message};
use crate::explorer::Node;
use crate::keymap::Command;
use crate::search::IndexedColumn;
use crate::tools::Tool;
use crate::workspace::{PixiManifest, Source};

/// Width of a tool-window stripe.
const STRIPE: f32 = 40.0;

// ---------------------------------------------------------------- stripes

pub(super) fn left_stripe(app: &App) -> El<'_> {
    let top = column![
        stripe_button(app, Tool::Project),
        stripe_button(app, Tool::Database),
        stripe_button(app, Tool::Packages),
    ]
    .spacing(4);
    let bottom = column![
        stripe_button(app, Tool::Console),
        stripe_button(app, Tool::Problems),
        stripe_button(app, Tool::Terminal),
    ]
    .spacing(4);
    stripe(column![top, Space::new().height(Length::Fill), bottom])
}

pub(super) fn right_stripe(app: &App) -> El<'_> {
    stripe(
        column![
            stripe_button(app, Tool::Inspector),
            stripe_button(app, Tool::Notifications),
        ]
        .spacing(4),
    )
}

fn stripe(content: iced::widget::Column<'_, Message>) -> El<'_> {
    // Buttons are centered in the stripe; the first and last line up with the
    // top and bottom edges of the islands.
    container(content.width(Length::Fill).align_x(Alignment::Center))
        .width(STRIPE)
        .height(Length::Fill)
        .into()
}

fn stripe_button(app: &App, tool: Tool) -> El<'_> {
    let t = app.tokens;
    let open = app.tools.is_open(tool);
    let icon = tool
        .icon()
        .view(16.0)
        .color(if open { t.text } else { t.text_dim });
    let b = button(container(icon).center(Length::Fill))
        .width(30)
        .height(30)
        .padding(0)
        .style(move |_: &Theme, status| stripe_style(t, open, status))
        .on_press(Message::Command(Command::Tool(tool)));
    let badge = match tool {
        Tool::Problems if app.problem_count() > 0 => Some(t.danger),
        Tool::Notifications if !app.notifications.is_empty() => Some(t.accent),
        _ => None,
    };
    let content: El<'_> = match badge {
        Some(color) => stack![b, container(dot(color)).align_right(30).padding([3, 3])].into(),
        None => b.into(),
    };
    let side = if tool.side() == crate::tools::Side::Right {
        Position::Left
    } else {
        Position::Right
    };
    tip(
        t,
        content,
        tool.title(),
        app.keymap.shortcut(Command::Tool(tool)),
        side,
    )
}

fn stripe_style(t: Tokens, open: bool, status: button::Status) -> button::Style {
    let bg = match (open, status) {
        (true, _) => Some(t.bg_raised),
        (false, button::Status::Hovered | button::Status::Pressed) => Some(t.bg_hover),
        (false, _) => None,
    };
    button::Style {
        background: bg.map(Into::into),
        text_color: t.text,
        border: Border {
            radius: 7.0.into(),
            ..Border::default()
        },
        ..button::Style::default()
    }
}

fn dot<'a>(color: Color) -> El<'a> {
    container(Space::new().width(7).height(7))
        .style(move |_: &Theme| container::Style {
            background: Some(color.into()),
            border: Border {
                radius: 4.0.into(),
                ..Border::default()
            },
            ..container::Style::default()
        })
        .into()
}

// ---------------------------------------------------------------- tool windows

/// A tool window: header plus content.
pub(super) fn tool_window(app: &App, tool: Tool) -> El<'_> {
    let t = app.tokens;
    let (extra, body): (Option<El<'_>>, El<'_>) = match tool {
        Tool::Project => (Some(pixi_badge(app)), project(app)),
        Tool::Database => (None, database(app)),
        Tool::Packages => (Some(badge(t, "default", t.success)), packages(app)),
        Tool::Console => (None, console(app)),
        Tool::Problems => (Some(count_badge(t, app.problem_count())), problems(app)),
        Tool::Terminal => (
            None,
            empty_state(
                t,
                Icon::Terminal,
                "Terminal",
                "An integrated terminal running in the pixi environment arrives in M2.".to_owned(),
            ),
        ),
        Tool::Inspector => (None, inspector::inspector(app)),
        Tool::Notifications => (None, notifications(app)),
    };
    let mut header = row![label(tool.title(), 13.0, t.text).font(fonts::UI_SEMIBOLD)]
        .spacing(8)
        .align_y(Alignment::Center);
    if let Some(e) = extra {
        header = header.push(e);
    }
    header = header
        .push(Space::new().width(Length::Fill))
        .push(icon_button(t, Icon::More, 24.0, None))
        .push(tip(
            t,
            icon_button(
                t,
                Icon::Minimize,
                24.0,
                Some(Message::Command(Command::Tool(tool))),
            ),
            "Hide",
            None,
            Position::Bottom,
        ));
    column![
        container(header.padding(Padding {
            left: INSET,
            right: 6.0,
            top: 0.0,
            bottom: 0.0
        }))
        .height(38)
        .center_y(38),
        container(body).height(Length::Fill),
    ]
    .into()
}

fn badge(_t: Tokens, s: &str, color: Color) -> El<'_> {
    container(text(s).size(10.5).font(fonts::UI_MEDIUM))
        .padding([1, 6])
        .style(style::badge(color))
        .into()
}

fn count_badge<'a>(t: Tokens, n: usize) -> El<'a> {
    let color = if n == 0 { t.text_faint } else { t.danger };
    container(text(n.to_string()).size(10.5).font(fonts::UI_MEDIUM))
        .padding([1, 6])
        .style(style::badge(color))
        .into()
}

fn pixi_badge(app: &App) -> El<'_> {
    let t = app.tokens;
    let (color, msg) = if app.explorer.has_pixi {
        (t.success, "pixi")
    } else {
        (t.text_faint, "no pixi")
    };
    container(
        row![
            Icon::Box.view(10.0),
            text(msg).size(10.5).font(fonts::UI_MEDIUM)
        ]
        .spacing(4)
        .align_y(Alignment::Center),
    )
    .padding([1, 6])
    .style(style::badge(color))
    .into()
}

/// Padding around tree and list rows inside an island; row content starts
/// at [`INSET`] so it lines up with the tool-window title.
const LIST_PAD: f32 = 6.0;
/// Indent per tree level.
const INDENT: f32 = 16.0;
/// Width of a tree chevron, and the gap after it.
const CHEVRON: f32 = 12.0;
const GAP: f32 = 6.0;

fn indent<'a>(depth: usize) -> El<'a> {
    #[allow(clippy::cast_precision_loss, reason = "depth is at most 6")]
    let w = depth as f32 * INDENT;
    Space::new().width(w).into()
}

/// A clickable tree row: `depth` levels of indent, then `content`.
fn tree_button(
    t: Tokens,
    depth: usize,
    content: iced::widget::Row<'_, Message>,
    active: bool,
    msg: Message,
) -> El<'_> {
    button(
        row![
            indent(depth),
            content.spacing(GAP).align_y(Alignment::Center)
        ]
        // Buttons place content at the top: fill the row height so the
        // label sits centered in the highlight.
        .height(Length::Fill)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .height(26)
    .padding([0.0, INSET - LIST_PAD])
    .style(style::ghost(t, active))
    .on_press(msg)
    .into()
}

// ---------------------------------------------------------------- project

fn project(app: &App) -> El<'_> {
    let active = app.active_tab().map(|tab| tab.path.as_path());
    let rows = app
        .explorer
        .visible("")
        .into_iter()
        .map(|n| tree_row(app, n, active));
    scrollable(column(rows).padding([0.0, LIST_PAD]).spacing(1))
        .height(Length::Fill)
        .into()
}

fn tree_row<'a>(app: &'a App, n: &'a Node, active: Option<&Path>) -> El<'a> {
    let t = app.tokens;
    let is_active = active == Some(n.path.as_path());
    let (chevron, icon, icon_color) = if n.is_dir {
        let open = app.explorer.is_expanded(&n.path);
        (
            Some(if open {
                Icon::ChevronDown
            } else {
                Icon::ChevronRight
            }),
            if open { Icon::FolderOpen } else { Icon::Folder },
            t.text_dim,
        )
    } else {
        let color = match n.format {
            Some(f) if f.is_random_access() => t.accent,
            Some(_) => t.kind_color(ColumnKind::Float),
            None => t.text_faint,
        };
        (None, Icon::for_file(n.format), color)
    };
    let chevron: El<'_> = chevron.map_or_else(
        || Space::new().width(CHEVRON).into(),
        |c| c.view(12.0).color(t.text_faint).width(CHEVRON).into(),
    );
    let msg = if n.is_dir {
        Message::ToggleFolder(n.path.clone())
    } else {
        Message::Open(n.path.clone())
    };
    tree_button(
        t,
        n.depth,
        row![
            chevron,
            icon.view(14.0).color(icon_color),
            label(&n.name, 12.5, if is_active { t.text } else { t.text_dim }),
        ],
        is_active,
        msg,
    )
}

// ---------------------------------------------------------------- database

/// Groups consecutive indexed columns by file.
fn by_file(columns: &[IndexedColumn]) -> Vec<&[IndexedColumn]> {
    columns.chunk_by(|a, b| a.path == b.path).collect()
}

fn database(app: &App) -> El<'_> {
    let t = app.tokens;
    if app.columns.is_empty() {
        return empty_state(
            t,
            Icon::Database,
            "No tables yet",
            "Workspace datasets appear here as SQL tables once indexed.".to_owned(),
        );
    }
    let mut rows = column![tree_button(
        t,
        0,
        row![
            Icon::ChevronDown.view(12.0).color(t.text_faint),
            Icon::Database.view(14.0).color(t.accent),
            label("workspace", 12.5, t.text),
            label("DuckDB · auto-registered", 11.5, t.text_faint),
        ],
        false,
        Message::Command(Command::Tool(Tool::Database)),
    )]
    .spacing(1);
    for group in by_file(&app.columns) {
        rows = table_rows(app, group, rows);
    }
    column![
        scrollable(rows.padding([0.0, LIST_PAD])).height(Length::Fill),
        hline(t),
        container(label(
            "SQL console arrives in milestone 2",
            11.5,
            t.text_faint
        ))
        .padding([8.0, INSET]),
    ]
    .into()
}

/// A dataset in the Database tool window, with its columns when expanded.
fn table_rows<'a>(
    app: &'a App,
    group: &'a [IndexedColumn],
    mut rows: iced::widget::Column<'a, Message>,
) -> iced::widget::Column<'a, Message> {
    let t = app.tokens;
    let Some(first) = group.first() else {
        return rows;
    };
    let open = app.expanded_tables.contains(&first.path);
    let stem = Path::new(&first.file)
        .file_stem()
        .map_or_else(|| first.file.clone(), |s| s.to_string_lossy().into_owned());
    rows = rows.push(tree_button(
        t,
        1,
        row![
            (if open {
                Icon::ChevronDown
            } else {
                Icon::ChevronRight
            })
            .view(12.0)
            .color(t.text_faint),
            Icon::Table
                .view(14.0)
                .color(t.kind_color(ColumnKind::Integer)),
            label(stem, 12.5, t.text),
            label(format!("{} columns", group.len()), 11.5, t.text_faint),
        ],
        false,
        Message::ToggleTable(first.path.clone()),
    ));
    if open {
        for c in group {
            rows = rows.push(
                row![
                    indent(2),
                    Space::new().width(CHEVRON),
                    Icon::for_kind(c.kind)
                        .view(13.0)
                        .color(t.kind_color(c.kind)),
                    label(&c.name, 12.5, t.text_dim),
                    label(&c.dtype, 11.5, t.text_faint).font(fonts::MONO),
                ]
                .spacing(6)
                .align_y(Alignment::Center)
                .height(24)
                .padding([0.0, INSET - LIST_PAD]),
            );
        }
    }
    rows
}

// ---------------------------------------------------------------- packages

fn packages(app: &App) -> El<'_> {
    let t = app.tokens;
    match &app.pixi {
        None => empty_state(
            t,
            Icon::Package,
            "No pixi workspace",
            "Add a pixi.toml to manage this project's environments.".to_owned(),
        ),
        Some(Err(e)) => empty_state(t, Icon::CircleAlert, "pixi.toml is invalid", e.clone()),
        Some(Ok(m)) => manifest_view(t, m),
    }
}

fn manifest_view(t: Tokens, m: &PixiManifest) -> El<'_> {
    let mut meta = row![].spacing(6).align_y(Alignment::Center);
    for ch in &m.channels {
        meta = meta.push(badge(t, ch, t.accent));
    }
    if !m.platforms.is_empty() {
        meta = meta.push(label(
            format!("{} platforms", m.platforms.len()),
            11.5,
            t.text_faint,
        ));
    }
    for env in &m.environments {
        meta = meta.push(badge(t, env, t.text_dim));
    }
    let rows = m.packages.iter().map(|p| {
        let mut r = row![
            Icon::Package.view(13.0).color(if p.source == Source::PyPi {
                t.warning
            } else {
                t.success
            }),
            label(&p.name, 12.5, t.text),
        ]
        .spacing(7)
        .align_y(Alignment::Center);
        if p.source == Source::PyPi {
            r = r.push(badge(t, "pypi", t.warning));
        }
        if let Some(f) = &p.feature {
            r = r.push(badge(t, f, t.text_dim));
        }
        r.push(Space::new().width(Length::Fill))
            .push(label(&p.spec, 11.5, t.text_faint).font(fonts::MONO))
            .height(26)
            .padding([0.0, INSET])
            .into()
    });
    column![
        container(meta).padding(Padding {
            left: INSET,
            right: INSET,
            top: 0.0,
            bottom: 8.0
        }),
        hline(t),
        scrollable(column(rows).padding([4, 0])).height(Length::Fill),
    ]
    .into()
}

// ---------------------------------------------------------------- console & problems

fn level_icon(t: Tokens, level: Level) -> El<'static> {
    let (icon, color) = match level {
        Level::Info => (Icon::Info, t.text_faint),
        Level::Warning => (Icon::AlertTriangle, t.warning),
        Level::Error => (Icon::CircleX, t.danger),
    };
    icon.view(12.0).color(color).into()
}

fn console(app: &App) -> El<'_> {
    let t = app.tokens;
    let lines = app.log.iter().map(|l| {
        let secs = l.at.as_secs();
        let stamp = format!(
            "{:02}:{:02}.{:03}",
            secs / 60,
            secs % 60,
            l.at.subsec_millis()
        );
        let color = match l.level {
            Level::Info => t.text,
            Level::Warning => t.warning,
            Level::Error => t.danger,
        };
        row![
            label(stamp, 12.0, t.text_faint).font(fonts::MONO),
            level_icon(t, l.level),
            label(&l.text, 12.0, color).font(fonts::MONO),
        ]
        .spacing(10)
        .align_y(Alignment::Center)
        .into()
    });
    let prompt = row![
        label(">>>", 12.0, t.accent).font(fonts::MONO),
        label(
            "Python console: the agent arrives in milestone 3",
            12.0,
            t.text_faint
        )
        .font(fonts::MONO),
    ]
    .spacing(10);
    scrollable(column(lines).push(prompt).spacing(5).padding(Padding {
        left: INSET,
        right: INSET,
        top: 0.0,
        bottom: 10.0,
    }))
    .anchor_bottom()
    .height(Length::Fill)
    .width(Length::Fill)
    .into()
}

fn problems(app: &App) -> El<'_> {
    let t = app.tokens;
    if app.problem_count() == 0 {
        return empty_state(
            t,
            Icon::CircleCheck,
            "No problems found",
            "Errors and warnings show up here.".to_owned(),
        );
    }
    let rows = app.log.iter().filter(|l| l.level != Level::Info).map(|l| {
        row![level_icon(t, l.level), label(&l.text, 12.5, t.text)]
            .spacing(8)
            .align_y(Alignment::Center)
            .height(24)
            .into()
    });
    scrollable(column(rows).padding([0.0, INSET]))
        .height(Length::Fill)
        .into()
}

// ---------------------------------------------------------------- notifications

fn notifications(app: &App) -> El<'_> {
    let t = app.tokens;
    if app.notifications.is_empty() {
        return empty_state(
            t,
            Icon::Bell,
            "No notifications",
            "You're all caught up.".to_owned(),
        );
    }
    let cards = app.notifications.iter().enumerate().map(|(i, n)| {
        let close = icon_button(t, Icon::Close, 20.0, Some(Message::DismissNotification(i)));
        container(
            row![
                level_icon(t, n.level),
                column![
                    label(&n.title, 12.5, t.text).font(fonts::UI_SEMIBOLD),
                    label(&n.body, 12.0, t.text_dim),
                ]
                .spacing(4)
                .width(Length::Fill),
                close,
            ]
            .spacing(10),
        )
        .padding(12)
        .style(style::card(t))
        .into()
    });
    scrollable(column(cards).spacing(8).padding([0.0, INSET - LIST_PAD]))
        .height(Length::Fill)
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn groups_columns_by_file() {
        let col = |file: &str, index| IndexedColumn {
            path: PathBuf::from(file),
            file: file.to_owned(),
            index,
            name: format!("c{index}"),
            kind: ColumnKind::Text,
            dtype: "str".to_owned(),
        };
        let cols = [col("a", 0), col("a", 1), col("b", 0)];
        let groups = by_file(&cols);
        assert_eq!(groups.len(), 2, "two files");
        assert_eq!(groups[0].len(), 2, "a has two columns");
        assert!(by_file(&[]).is_empty(), "empty");
    }

    #[test]
    fn stripe_styles() {
        let t = Tokens::DARK;
        assert_eq!(
            stripe_style(t, true, button::Status::Active).background,
            Some(t.bg_raised.into()),
            "open"
        );
        assert_eq!(
            stripe_style(t, false, button::Status::Hovered).background,
            Some(t.bg_hover.into()),
            "hover"
        );
        assert!(
            stripe_style(t, false, button::Status::Active)
                .background
                .is_none(),
            "idle"
        );
    }
}
