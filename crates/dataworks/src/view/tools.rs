// SPDX-License-Identifier: Apache-2.0
//! Tool-window stripes and the contents of every tool window.

use std::path::{Path, PathBuf};

use dataworks_ui::{Icon, Tokens, fonts, hover, style};
use iced::widget::{
    Space, button, column, container, mouse_area, opaque, rich_text, row, scrollable, span, stack,
    text, tooltip::Position,
};
use iced::{Alignment, Border, Color, Length, Padding, Shadow, Theme, Vector};

use super::{
    El, INSET, TextSize, clean, count, editor, empty_state, fitted, hline, icon_button, inspector,
    label, thousands, tip,
};
use crate::app::focus::TREE;
use crate::app::{
    App, BalloonEvent, EnvEvent, EnvJob, ExportEvent, Level, MenuEvent, MenuTarget, Message,
    PreviewEvent, Run, RunEvent, RunStatus, TabContent, TableRef, TreeDragEvent, speed_match,
};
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
        stripe_button(app, Tool::Results),
        stripe_button(app, Tool::Run),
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
            stripe_button(app, Tool::Clean),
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
    let b = hover::fade(b, if open { Color::TRANSPARENT } else { t.bg_hover }, 7.0);
    let badge = match tool {
        Tool::Problems if app.problem_count() > 0 => Some(t.danger),
        Tool::Notifications if app.notifications.len() > app.read_notifications => Some(t.accent),
        _ => None,
    };
    let content: El<'_> = match badge {
        Some(color) => stack![b, container(dot(color)).align_right(30).padding([3, 3])].into(),
        None => b,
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
        // The hover highlight fades in beneath (see `hover::fade`).
        (false, button::Status::Pressed) => Some(t.bg_hover),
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
    let body = match tool {
        Tool::Project => project(app),
        Tool::Database => database(app),
        Tool::Packages => packages(app),
        Tool::Console => console(app),
        Tool::Results => results(app),
        Tool::Run => run_view(app),
        Tool::Python => super::console::console(app, crate::app::Lang::Python),
        Tool::R => super::console::console(app, crate::app::Lang::R),
        Tool::Problems => problems(app),
        Tool::Terminal => empty_state(t, "There is no built-in terminal yet"),
        Tool::Inspector => inspector::inspector(app),
        Tool::Clean => clean::clean(app),
        Tool::Notifications => notifications(app),
    };
    let mut header = row![label(tool.title(), TextSize::Body, t.text).font(fonts::UI_SEMIBOLD)]
        .spacing(8)
        .align_y(Alignment::Center);
    let count = app.problem_count();
    if tool == Tool::Problems && count > 0 {
        header = header.push(label(count.to_string(), TextSize::Body, t.text_dim));
    }
    if tool == Tool::Project && app.tree_focused() && !app.keys.tree.search.is_empty() {
        header = header.push(speed_search(app));
    }
    header = header
        .push(Space::new().width(Length::Fill))
        .push(super::menu_button(
            app,
            Icon::More,
            24.0,
            MenuTarget::ToolWindow(tool),
            "Options",
        ))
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

/// How a tree row is lit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lit {
    No,
    /// Selected in a tree with the keyboard focus: the accent.
    Focused,
    /// Selected in a tree without it: gray.
    Unfocused,
}

/// The gray of a selection without the keyboard focus.
fn unfocused_selection(t: Tokens) -> Color {
    dataworks_ui::theme::with_alpha(t.text, 0.09)
}

/// A clickable tree row: `depth` levels of indent, then `content`.
fn tree_button(
    t: Tokens,
    depth: usize,
    content: iced::widget::Row<'_, Message>,
    lit: Lit,
    msg: Message,
) -> El<'_> {
    let row = button(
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
    .height(crate::app::focus::TREE_ROW)
    .padding([0.0, INSET - LIST_PAD]);
    match lit {
        Lit::No => hover::ghost(row, t, false, Some(msg)),
        Lit::Focused => hover::ghost(row, t, true, Some(msg)),
        Lit::Unfocused => row
            .style(move |_: &Theme, _| button::Style {
                background: Some(unfocused_selection(t).into()),
                text_color: t.text,
                border: Border {
                    radius: style::RADIUS_SM.into(),
                    ..Border::default()
                },
                ..button::Style::default()
            })
            .on_press(msg)
            .into(),
    }
}

// ---------------------------------------------------------------- project

fn project(app: &App) -> El<'_> {
    let mut rows = column![]
        .padding([0.0, LIST_PAD])
        .spacing(crate::app::focus::TREE_GAP);
    let target = app.drop_folder();
    let open = match &app.explorer.root {
        Some(root) => {
            rows = rows.push(draggable(app, root, target.as_deref(), root_row(app, root)));
            app.explorer.is_expanded(root)
        }
        None => true,
    };
    if open {
        rows = rows.extend(
            app.explorer
                .visible("")
                .into_iter()
                .map(|n| draggable(app, &n.path, target.as_deref(), tree_row(app, n))),
        );
    }
    dataworks_ui::smooth::wheel(
        scrollable(rows)
            .id(TREE)
            .on_scroll(|v| Message::TreeScrolled(v.absolute_offset().y, v.bounds().height))
            .height(Length::Fill),
    )
}

/// A tree row the pointer is followed over, for dragging; lit as the
/// drop target when a drag would move into it.
fn draggable<'a>(app: &App, path: &Path, target: Option<&Path>, row: El<'a>) -> El<'a> {
    let t = app.tokens;
    let row: El<'a> = if target == Some(path) {
        container(row)
            .style(move |_: &Theme| container::Style {
                background: Some(dataworks_ui::theme::with_alpha(t.accent, 0.14).into()),
                border: Border {
                    color: t.accent,
                    width: 1.0,
                    radius: style::RADIUS_SM.into(),
                },
                ..container::Style::default()
            })
            .into()
    } else {
        row
    };
    mouse_area(row)
        .on_enter(Message::TreeDrag(TreeDragEvent::Enter(path.to_path_buf())))
        .on_exit(Message::TreeDrag(TreeDragEvent::Leave(path.to_path_buf())))
        .into()
}

/// How the row for `path` is lit: the tree's selection, or with nothing
/// selected yet, the active file.
fn lit(app: &App, path: &Path) -> Lit {
    let selected = match &app.keys.tree.selected {
        Some(p) => p == path,
        None => app.active_tab().is_some_and(|t| t.path == path),
    };
    match (selected, app.tree_focused()) {
        (false, _) => Lit::No,
        (true, true) => Lit::Focused,
        (true, false) => Lit::Unfocused,
    }
}

/// A tree row's name, the part speed search found marked.
fn tree_name<'a>(app: &App, name: &'a str, color: Color, font: iced::Font) -> El<'a> {
    let t = app.tokens;
    let found = app
        .tree_focused()
        .then(|| speed_match(name, &app.keys.tree.search))
        .flatten();
    let Some(found) = found else {
        return label(name, TextSize::Body, color).font(font).into();
    };
    let start = name[..found.start].chars().count();
    let at: Vec<usize> = (start..start + name[found].chars().count()).collect();
    super::marked(t, name, &at, color, font)
}

/// What speed search is looking for, beside the tool window's title; red
/// when nothing shown matches.
fn speed_search(app: &App) -> El<'_> {
    let t = app.tokens;
    let query = &app.keys.tree.search;
    let found = app
        .tree_rows()
        .iter()
        .any(|r| speed_match(r.name, query).is_some());
    let field = container(
        row![
            Icon::Search.view(13.0).color(t.text_faint),
            label(query, TextSize::Body, if found { t.text } else { t.danger })
                .wrapping(text::Wrapping::None),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding([2.0, 8.0])
    .style(move |_: &Theme| container::Style {
        background: Some(t.bg_raised.into()),
        border: Border {
            color: if found { t.accent } else { t.danger },
            width: 1.0,
            radius: style::RADIUS_SM.into(),
        },
        ..container::Style::default()
    });
    field.into()
}

/// A folder's chevron, which opens or closes it on a single click.
fn chevron_button<'a>(t: Tokens, chevron: Icon, dir: &Path) -> El<'a> {
    mouse_area(chevron.view(12.0).color(t.text_faint).width(CHEVRON))
        .on_press(Message::ToggleFolder(dir.to_path_buf()))
        .into()
}

/// The project itself, as JetBrains IDEs show it: its name in bold, then
/// where it is on disk.
fn root_row<'a>(app: &'a App, root: &'a Path) -> El<'a> {
    let t = app.tokens;
    let open = app.explorer.is_expanded(root);
    let (chevron, folder) = if open {
        (Icon::ChevronDown, Icon::FolderOpen)
    } else {
        (Icon::ChevronRight, Icon::Folder)
    };
    let row = tree_button(
        t,
        0,
        row![
            chevron_button(t, chevron, root),
            container(folder.view(14.0).color(t.text_dim))
                .width(16)
                .height(16)
                .center_x(16)
                .center_y(16),
            tree_name(app, app.explorer.root_name(), t.text, fonts::UI_SEMIBOLD),
            label(&app.explorer.location, TextSize::Body, t.text_faint)
                .wrapping(text::Wrapping::None),
        ],
        lit(app, root),
        Message::Tab(crate::app::TabEvent::TreeClick(root.to_path_buf())),
    );
    super::with_menu(row, MenuTarget::Tree(root.to_path_buf()))
}

fn tree_row<'a>(app: &'a App, n: &'a Node) -> El<'a> {
    let t = app.tokens;
    let (chevron, icon): (Option<Icon>, El<'a>) = if n.is_dir {
        let open = app.explorer.is_expanded(&n.path);
        let (chevron, folder) = if open {
            (Icon::ChevronDown, Icon::FolderOpen)
        } else {
            (Icon::ChevronRight, Icon::Folder)
        };
        let icon = container(folder.view(14.0).color(t.text_dim))
            .width(16)
            .height(16)
            .center_x(16)
            .center_y(16);
        (Some(chevron), icon.into())
    } else {
        (None, super::file_glyph(t, &n.path, false, 14.0))
    };
    let chevron: El<'_> = chevron.map_or_else(
        || Space::new().width(CHEVRON).into(),
        |c| chevron_button(t, c, &n.path),
    );
    // A click selects; files open in the preview tab, and a double click
    // keeps them or opens a folder.
    let msg = Message::Tab(crate::app::TabEvent::TreeClick(n.path.clone()));
    // One level below the root row.
    let row = tree_button(
        t,
        n.depth + 1,
        row![chevron, icon, tree_name(app, &n.name, t.text, fonts::UI)],
        lit(app, &n.path),
        msg,
    );
    let menu = Message::Menu(MenuEvent::Open(MenuTarget::Tree(n.path.clone())));
    // No cards over the rows a drag passes.
    if n.is_dir || n.format.is_none() || app.tree_dragging() {
        return mouse_area(row).on_right_press(menu).into();
    }
    // A data file: a card with its columns and first rows.
    let row = mouse_area(row)
        .on_enter(Message::Preview(PreviewEvent::Hover(n.path.clone())))
        .on_right_press(menu);
    super::preview::hover(
        app,
        row,
        || super::preview::file_card(app, &n.path, &n.name),
        Position::Right,
    )
}

// ---------------------------------------------------------------- database

/// Groups consecutive indexed columns by file.
fn by_file(columns: &[IndexedColumn]) -> Vec<&[IndexedColumn]> {
    columns.chunk_by(|a, b| a.path == b.path).collect()
}

fn database(app: &App) -> El<'_> {
    let t = app.tokens;
    if app.columns.is_empty() && !app.sql.views.iter().any(|v| v.database) {
        return empty_state(t, "No data sources");
    }
    let source = app.workspace_source();
    let open = app.expanded_tables.contains(source);
    let mut rows = column![tree_button(
        t,
        0,
        row![
            (if open {
                Icon::ChevronDown
            } else {
                Icon::ChevronRight
            })
            .view(12.0)
            .color(t.text_faint),
            Icon::Database.view(14.0).color(t.accent),
            label("workspace", TextSize::Body, t.text),
            label("DuckDB", TextSize::Body, t.text_faint),
        ],
        Lit::No,
        Message::ToggleTable(source.to_path_buf()),
    )]
    .spacing(1);
    let mut groups = if open {
        by_file(&app.columns)
    } else {
        Vec::new()
    };
    groups.sort_by_cached_key(|g| g.first().map(|c| table_name(app, c).to_lowercase()));
    for group in groups {
        rows = table_rows(app, group, rows);
    }
    for db in app.sql.views.iter().filter(|v| v.database) {
        rows = database_rows(app, &db.name, &db.path, rows);
    }
    dataworks_ui::smooth::wheel(scrollable(rows.padding([0.0, LIST_PAD])).height(Length::Fill))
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
    let name = table_name(app, first);
    let menu = table_menu(None, name.clone(), Some(first.path.clone()));
    let row = tree_button(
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
            Icon::Table.view(14.0).color(t.accent),
            label(name, TextSize::Body, t.text),
        ],
        Lit::No,
        Message::ToggleTable(first.path.clone()),
    );
    // The same card as the file's row in the Project tree.
    let row = mouse_area(row)
        .on_enter(Message::Preview(PreviewEvent::Hover(first.path.clone())))
        .on_right_press(menu);
    rows = rows.push(super::preview::hover(
        app,
        row,
        || super::preview::file_card(app, &first.path, &first.file),
        Position::Right,
    ));
    if open {
        for c in group {
            rows = rows.push(column_row(t, 2, c.kind, &c.name, &c.dtype));
        }
    }
    rows
}

/// Opens the menu of a table in the Database tool window.
fn table_menu(database: Option<String>, name: String, file: Option<PathBuf>) -> Message {
    Message::Menu(MenuEvent::Open(MenuTarget::Table(TableRef {
        database,
        name,
        file,
    })))
}

/// The name SQL knows the file of `column` by: its view, else its stem.
fn table_name(app: &App, column: &IndexedColumn) -> String {
    app.sql.view_for(&column.path).map_or_else(
        || {
            Path::new(&column.file)
                .file_stem()
                .map_or_else(|| column.file.clone(), |s| s.to_string_lossy().into_owned())
        },
        str::to_owned,
    )
}

/// A column in the Database tool window: its kind, name and type.
fn column_row<'a>(
    t: Tokens,
    depth: usize,
    kind: dataworks_data::ColumnKind,
    name: &'a str,
    dtype: &'a str,
) -> El<'a> {
    row![
        indent(depth),
        Space::new().width(CHEVRON),
        Icon::for_kind(kind).view(14.0).color(t.text_faint),
        label(name, TextSize::Body, t.text),
        label(dtype, TextSize::Body, t.text_faint),
    ]
    .spacing(6)
    .align_y(Alignment::Center)
    .height(26)
    .padding([0.0, INSET - LIST_PAD])
    .into()
}

/// A DuckDB database file attached as `name`, as a data source of its own
/// beside the workspace, as in JetBrains IDEs: its tables, and their
/// columns when expanded.
fn database_rows<'a>(
    app: &'a App,
    name: &'a str,
    path: &'a Path,
    mut rows: iced::widget::Column<'a, Message>,
) -> iced::widget::Column<'a, Message> {
    let t = app.tokens;
    let chevron = |open: bool| {
        (if open {
            Icon::ChevronDown
        } else {
            Icon::ChevronRight
        })
        .view(12.0)
        .color(t.text_faint)
    };
    let open = app.expanded_tables.contains(path);
    rows = rows.push(tree_button(
        t,
        0,
        row![
            chevron(open),
            Icon::Database.view(14.0).color(t.accent),
            label(name, TextSize::Body, t.text),
            label("DuckDB", TextSize::Body, t.text_faint),
        ],
        Lit::No,
        Message::ToggleTable(path.to_path_buf()),
    ));
    if !open {
        return rows;
    }
    let tables = app
        .sql
        .catalog
        .iter()
        .filter(|table| table.database.as_deref() == Some(name));
    for table in tables {
        // Expansion is kept by path: the file, then the table's name.
        let key = path.join(&table.name);
        let open = app.expanded_tables.contains(&key);
        let row = tree_button(
            t,
            1,
            row![
                chevron(open),
                Icon::Table.view(14.0).color(t.accent),
                label(&table.name, TextSize::Body, t.text),
            ],
            Lit::No,
            Message::ToggleTable(key),
        );
        let menu = table_menu(Some(name.to_owned()), table.name.clone(), None);
        rows = rows.push(mouse_area(row).on_right_press(menu));
        if open {
            for c in &table.columns {
                rows = rows.push(column_row(t, 2, c.kind(), &c.name, &c.dtype));
            }
        }
    }
    rows
}

// ---------------------------------------------------------------- packages

fn packages(app: &App) -> El<'_> {
    let t = app.tokens;
    match &app.pixi {
        None => empty_state(t, "No pixi.toml in this project"),
        Some(Err(e)) => empty_state(t, format!("Cannot read pixi.toml: {e}")),
        Some(Ok(m)) => manifest_view(app, m),
    }
}

/// The default environment's state against `pixi.lock`, and its locked
/// packages, or a hint when there is no lock yet.
fn locked_view(app: &App) -> Option<El<'_>> {
    let t = app.tokens;
    let info = match &app.env {
        Some(Ok(info)) => info,
        Some(Err(e)) => {
            return Some(
                container(label(
                    format!("Cannot read the environment: {e}"),
                    TextSize::Small,
                    t.danger,
                ))
                .padding([6.0, INSET])
                .into(),
            );
        }
        None => return None,
    };
    let name = dataworks_env::DEFAULT_ENVIRONMENT;
    let (Some(lock), Some(drift)) = (&info.lock, info.drift(name)) else {
        return Some(
            row![
                label(
                    "No pixi.lock for this platform yet: versions are not pinned.",
                    TextSize::Small,
                    t.text_faint,
                )
                .width(Length::Fill),
                lock_action(app, "Create Lock File"),
            ]
            .spacing(GAP)
            .align_y(Alignment::Center)
            .padding([6.0, INSET])
            .into(),
        );
    };
    let env = lock.environment(name)?;
    let (icon, color, status) = env_status(t, env, &drift);
    let header = column![
        row![
            icon.view(14.0).color(color),
            column![
                label(
                    format!("{name} ({})", lock.platform),
                    TextSize::Body,
                    t.text
                ),
                label(status, TextSize::Small, t.text_dim),
            ]
            .spacing(2),
        ]
        .spacing(GAP)
        .align_y(Alignment::Center),
        row![
            Space::new().width(Length::Fill),
            lock_action(app, "Update Lock File"),
            install_action(app, &drift),
        ]
        .spacing(GAP)
        .align_y(Alignment::Center),
    ]
    .spacing(6)
    .padding([6.0, INSET]);
    // Marking every row is noise when nothing is installed yet.
    let marks = !drift.missing.is_empty() && drift.missing.len() < conda_count(env);
    let rows = env
        .packages
        .iter()
        .map(|p| package_row(t, p, &drift, marks));
    Some(column![header, hline(t), column(rows).padding([4, 0])].into())
}

/// The icon, color and text summing up how `env` differs from its lock.
fn env_status(
    t: Tokens,
    env: &dataworks_env::LockedEnvironment,
    drift: &dataworks_env::Drift,
) -> (Icon, Color, String) {
    if drift.is_empty() {
        (
            Icon::CircleCheck,
            t.success,
            format!(
                "Up to date, {}",
                count(env.packages.len(), "package", "packages")
            ),
        )
    } else if drift.missing.len() == conda_count(env) {
        (
            Icon::CircleAlert,
            t.warning,
            format!(
                "Not installed, {}",
                count(drift.missing.len(), "package", "packages")
            ),
        )
    } else {
        (
            Icon::CircleAlert,
            t.warning,
            format!(
                "{} to install, {} to update, {} extra",
                drift.missing.len(),
                drift.changed.len(),
                drift.extra.len()
            ),
        )
    }
}

/// "Install" while the environment differs from its lock, progress while
/// installing.
fn install_action<'a>(app: &App, drift: &dataworks_env::Drift) -> El<'a> {
    let t = app.tokens;
    match app.env_job {
        Some(EnvJob::Installing(p)) => label(
            if p.total == 0 {
                "Preparing…".to_owned()
            } else {
                format!("Installing {}/{}", p.linked, p.total)
            },
            TextSize::Small,
            t.accent,
        )
        .into(),
        None if !drift.is_empty() => button(label("Install", TextSize::Small, Color::WHITE))
            .padding([3.0, 10.0])
            .style(style::primary(t))
            .on_press(Message::Env(EnvEvent::Install))
            .into(),
        Some(EnvJob::Locking) | None => Space::new().into(),
    }
}

/// Solves `pixi.toml` into `pixi.lock`, or shows that a solve is running.
fn lock_action<'a>(app: &App, text: &'a str) -> El<'a> {
    let t = app.tokens;
    if app.env_job == Some(EnvJob::Locking) {
        return label("Solving…", TextSize::Small, t.accent).into();
    }
    button(label(text, TextSize::Small, t.text))
        .padding([3.0, 10.0])
        .style(style::secondary(t))
        .on_press(Message::Env(EnvEvent::Lock))
        .into()
}

/// How many conda packages `env` locks.
fn conda_count(env: &dataworks_env::LockedEnvironment) -> usize {
    env.packages
        .iter()
        .filter(|p| p.kind == dataworks_env::Kind::Conda)
        .count()
}

/// One locked package: name, version (the build in a tooltip) and, with
/// `marks`, whether it is missing or changed.
fn package_row<'a>(
    t: Tokens,
    p: &'a dataworks_env::LockedPackage,
    drift: &dataworks_env::Drift,
    marks: bool,
) -> El<'a> {
    let state = if p.kind == dataworks_env::Kind::PyPi {
        ("PyPI", t.text_faint)
    } else if marks && drift.missing.contains(&p.name) {
        ("missing", t.warning)
    } else if drift.changed.contains(&p.name) {
        ("changed", t.warning)
    } else {
        ("", t.text_faint)
    };
    let version = label(&p.version, TextSize::Body, t.text_dim);
    let version = match p.build.as_deref() {
        Some(build) => tip(t, version, build, None, Position::Left),
        None => version.into(),
    };
    let mut r = row![
        Icon::Package.view(14.0).color(t.text_faint),
        container(label(&p.name, TextSize::Body, t.text))
            .width(Length::Fill)
            .clip(true),
        version,
    ];
    if !state.0.is_empty() {
        r = r.push(label(state.0, TextSize::Small, state.1));
    }
    r.spacing(GAP)
        .align_y(Alignment::Center)
        .height(26)
        .padding([0.0, INSET])
        .into()
}

fn manifest_view<'a>(app: &'a App, m: &'a PixiManifest) -> El<'a> {
    let t = app.tokens;
    let rows = m.packages.iter().map(|p| {
        let name = row![
            label(&p.name, TextSize::Body, t.text).wrapping(text::Wrapping::None),
            label(&p.spec, TextSize::Body, t.text_faint).wrapping(text::Wrapping::None),
        ]
        .spacing(GAP);
        let mut r = row![
            Icon::Package.view(14.0).color(t.text_faint),
            container(name).width(Length::Fill).clip(true),
        ]
        .spacing(GAP)
        .align_y(Alignment::Center);
        let mut origin = Vec::new();
        if p.source == Source::PyPi {
            origin.push("PyPI");
        }
        if let Some(f) = &p.feature {
            origin.push(f.as_str());
        }
        if !origin.is_empty() {
            r = r.push(label(origin.join(", "), TextSize::Small, t.text_faint));
        }
        r.height(26).padding([0.0, INSET]).into()
    });
    let summary = format!(
        "{} on {}",
        m.channels.join(", "),
        if m.platforms.is_empty() {
            "the current platform".to_owned()
        } else {
            m.platforms.join(", ")
        }
    );
    let mut body = column![
        container(label(
            "Declared in pixi.toml",
            TextSize::Small,
            t.text_faint
        ))
        .padding([6.0, INSET]),
        column(rows).padding(Padding {
            bottom: 4.0,
            ..Padding::ZERO
        }),
    ];
    if !m.tasks.is_empty() {
        body = body.push(hline(t)).push(tasks_view(app, m));
    }
    if let Some(locked) = locked_view(app) {
        body = body.push(hline(t)).push(locked);
    }
    column![
        container(fitted(summary, TextSize::Small, t.text_dim)).padding(Padding {
            left: INSET,
            right: INSET,
            top: 0.0,
            bottom: 8.0
        }),
        hline(t),
        dataworks_ui::smooth::wheel(scrollable(body).height(Length::Fill)),
    ]
    .into()
}

/// The manifest's tasks, each with a Run button; the command shows beside
/// the name, the description in a tooltip.
fn tasks_view<'a>(app: &'a App, m: &'a PixiManifest) -> El<'a> {
    let t = app.tokens;
    let rows = m.tasks.iter().map(|task| {
        let play = hover::ghost(
            button(container(Icon::Play.view(12.0).color(t.success)).center(18)).padding(2),
            t,
            false,
            Some(Message::Run(RunEvent::Task(task.name.clone()))),
        );
        let what = task
            .cmd
            .clone()
            .unwrap_or_else(|| format!("runs {}", task.depends_on.join(", ")));
        let mut r = row![
            tip(t, play, "Run Task", None, Position::Right),
            label(&task.name, TextSize::Body, t.text),
            fitted(what, TextSize::Body, t.text_faint),
        ]
        .spacing(GAP)
        .align_y(Alignment::Center);
        if let Some(f) = &task.feature {
            r = r.push(label(f, TextSize::Small, t.text_faint));
        }
        let r: El<'a> = r
            .height(26)
            .padding(Padding {
                left: INSET - 4.0,
                right: INSET,
                ..Padding::ZERO
            })
            .into();
        match &task.description {
            Some(d) => tip(t, r, d, None, Position::Bottom),
            None => r,
        }
    });
    column![
        container(label("Tasks", TextSize::Small, t.text_faint)).padding([6.0, INSET]),
        column(rows).padding(Padding {
            bottom: 4.0,
            ..Padding::ZERO
        }),
    ]
    .into()
}

/// Copy, export and chart buttons for result `id`.
fn result_actions(t: Tokens, id: crate::app::TabId, table: &crate::app::Table) -> El<'static> {
    let action = |icon: Icon, color, active, message, title: &'static str| {
        tip(
            t,
            hover::ghost(
                button(icon.view(14.0).color(color)).padding(4),
                t,
                active,
                Some(message),
            ),
            title,
            None,
            Position::Left,
        )
    };
    let mut actions = row![
        action(
            Icon::Copy,
            t.text_dim,
            false,
            Message::Export(ExportEvent::Copy(id)),
            "Copy as Tab-Separated Text",
        ),
        action(
            Icon::FileSpreadsheet,
            t.text_dim,
            false,
            Message::Export(ExportEvent::Start(id)),
            "Export to CSV or Parquet…",
        ),
    ]
    .spacing(4)
    .align_y(Alignment::Center);
    if crate::app::bars(table).is_some() {
        let color = if table.chart { t.accent } else { t.text_dim };
        let title = if table.chart {
            "Show Table"
        } else {
            "Show Chart"
        };
        actions = actions.push(action(
            Icon::ChartColumn,
            color,
            table.chart,
            Message::ToggleChart(id),
            title,
        ));
    }
    actions.into()
}

// ---------------------------------------------------------------- results

fn results(app: &App) -> El<'_> {
    let t = app.tokens;
    let Some(active) = app.active_result() else {
        return empty_state(t, "Run a query in a SQL console to see its results here");
    };
    let tabs = app.results.iter().map(|r| {
        editor::tab_button(
            t,
            r,
            r.id == active.id,
            Message::SelectResult(r.id),
            Message::CloseResult(r.id),
        )
    });
    let mut strip = row(tabs).spacing(4).align_y(Alignment::Center);
    let TabContent::Table(table) = &active.content else {
        return results_body(app, active, strip);
    };
    strip = strip
        .push(Space::new().width(Length::Fill))
        .push(result_actions(t, active.id, table));
    results_body(app, active, strip)
}

fn results_body<'a>(
    app: &'a App,
    active: &'a crate::app::Tab,
    strip: iced::widget::Row<'a, Message>,
) -> El<'a> {
    let t = app.tokens;
    let body: El<'_> = match &active.content {
        TabContent::Table(table) if table.chart => match crate::app::bars(table) {
            Some(b) => chart_view(t, b),
            None => editor::grid(app, active.id, table),
        },
        TabContent::Table(table) => column![
            editor::filter_bar(t, active.id, table),
            hline(t),
            editor::grid(app, active.id, table)
        ]
        .into(),
        TabContent::Failed(e) => dataworks_ui::smooth::wheel(
            scrollable(
                container(label(e, TextSize::Body, t.danger).font(fonts::MONO))
                    .padding([4.0, INSET]),
            )
            .height(Length::Fill),
        ),
        TabContent::Done(msg) => empty_state(t, msg.as_str()),
        TabContent::Loading if !editor::loading_shows(app) => {
            Space::new().width(Length::Fill).height(Length::Fill).into()
        }
        TabContent::Loading | TabContent::Document(_) | TabContent::Console(_) => {
            empty_state(t, "Running…")
        }
    };
    column![
        container(strip.height(32)).padding(Padding {
            left: INSET - 8.0,
            right: INSET,
            top: 0.0,
            bottom: 4.0,
        }),
        hline(t),
        body,
    ]
    .into()
}

/// Width of the label column of a bar chart.
const BAR_LABEL: f32 = 160.0;

/// A result as horizontal bars: label, bar (negative values in red),
/// value.
fn chart_view<'a>(t: Tokens, b: crate::app::Bars) -> El<'a> {
    let scale = b
        .rows
        .iter()
        .map(|(_, v, _)| v.abs())
        .fold(0.0_f64, f64::max)
        .max(f64::MIN_POSITIVE);
    let rows = b.rows.into_iter().map(move |(name, v, shown)| {
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "0..=1000"
        )]
        let filled = ((v.abs() / scale) * 1000.0).round() as u16;
        let color = if v < 0.0 { t.danger } else { t.accent };
        let shown = match shown.parse::<u64>() {
            Ok(n) => thousands(n),
            Err(_) => shown,
        };
        let bar = container(Space::new())
            .width(Length::FillPortion(filled.max(1)))
            .height(14)
            .style(move |_: &Theme| container::Style {
                background: Some(color.into()),
                border: Border {
                    radius: 3.0.into(),
                    ..Border::default()
                },
                ..container::Style::default()
            });
        row![
            container(label(name, TextSize::Body, t.text))
                .width(BAR_LABEL)
                .clip(true),
            {
                // A zero portion would collapse the row: only pad short bars.
                let rest = 1000_u16.saturating_sub(filled);
                let mut track = row![bar].width(Length::Fill);
                if rest > 0 {
                    track = track.push(Space::new().width(Length::FillPortion(rest)));
                }
                track
            },
            container(label(shown, TextSize::Body, t.text_dim).font(fonts::MONO))
                .width(90)
                .align_right(90),
        ]
        .spacing(GAP)
        .align_y(Alignment::Center)
        .height(24)
        .into()
    });
    let title = format!("{} by {}", b.value_column, b.label_column);
    column![
        container(label(title, TextSize::Small, t.text_faint)).padding([6.0, INSET]),
        dataworks_ui::smooth::wheel(
            scrollable(column(rows).padding(Padding {
                left: INSET,
                right: INSET,
                top: 0.0,
                bottom: 10.0,
            }))
            .height(Length::Fill)
        ),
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
            label(stamp, TextSize::Small, t.text_faint).font(fonts::MONO),
            label(&l.text, TextSize::Small, color).font(fonts::MONO),
        ]
        .spacing(12)
        .into()
    });
    dataworks_ui::smooth::wheel(
        scrollable(column(lines).spacing(4).padding(Padding {
            left: INSET,
            right: INSET,
            top: 0.0,
            bottom: 10.0,
        }))
        .anchor_bottom()
        .height(Length::Fill)
        .width(Length::Fill),
    )
}

/// The latest run: what ran and how it ended, Rerun and Stop, and its
/// output, standard error in red.
fn run_view(app: &App) -> El<'_> {
    let t = app.tokens;
    let Some(run) = &app.run else {
        let hint = match app.keymap.shortcut(Command::Run) {
            Some(key) => format!("Run a Python file with {key}"),
            None => "Run a Python file".to_owned(),
        };
        return empty_state(t, hint);
    };
    let name = run.target.title();
    let (status, color) = match &run.status {
        RunStatus::Running => ("Running…".to_owned(), t.accent),
        RunStatus::Exited(Some(0), took) => (
            format!("Finished in {:.1} s", took.as_secs_f64()),
            t.success,
        ),
        RunStatus::Exited(code, took) => (
            match code {
                Some(c) => format!("Exited with code {c} after {:.1} s", took.as_secs_f64()),
                None => format!("Killed after {:.1} s", took.as_secs_f64()),
            },
            t.danger,
        ),
        RunStatus::Stopped => ("Stopped".to_owned(), t.warning),
        RunStatus::Failed(e) => (e.clone(), t.danger),
    };
    let running = run.status == RunStatus::Running;
    let action = |glyph: El<'static>, message: Option<Message>| {
        button(container(glyph).center(14))
            .padding(4)
            .style(style::ghost(t, false))
            .on_press_maybe(message)
    };
    let bar = row![
        action(
            Icon::RotateCcw.view(13.0).color(t.success).into(),
            Some(Message::Run(RunEvent::Rerun))
        ),
        action(
            super::stop_square(if running { t.danger } else { t.text_faint }, 10.0),
            running.then_some(Message::Run(RunEvent::Stop))
        ),
        label(name, TextSize::Body, t.text),
        label(status, TextSize::Small, color),
    ]
    .spacing(GAP)
    .align_y(Alignment::Center)
    .padding([0.0, INSET - 4.0]);
    column![bar, run_output(t, run)].spacing(4).into()
}

/// The command line, faint, then the output: standard error in red,
/// traceback frames as links.
fn run_output(t: Tokens, run: &Run) -> El<'_> {
    let lines = run.lines.iter().map(|l| {
        let color = if l.error { t.danger } else { t.text };
        let Some((range, link)) = &l.link else {
            return label(&l.text, TextSize::Small, color)
                .font(fonts::MONO)
                .into();
        };
        let part = |r: std::ops::Range<usize>| span(&l.text[r]).color(color);
        dataworks_ui::cursor::link(
            rich_text([
                part(0..range.start),
                span(&l.text[range.clone()])
                    .color(t.accent)
                    .underline(true)
                    .link(link.clone()),
                part(range.end..l.text.len()),
            ])
            .size(TextSize::Small.px())
            .font(fonts::MONO)
            .on_link_click(|link| Message::Run(RunEvent::Open(link))),
        )
    });
    let command = run.command.as_deref().map(|c| {
        label(c, TextSize::Small, t.text_faint)
            .font(fonts::MONO)
            .into()
    });
    dataworks_ui::smooth::wheel(
        scrollable(
            column(command.into_iter().chain(lines))
                .spacing(2)
                .padding(Padding {
                    left: INSET,
                    right: INSET,
                    top: 4.0,
                    bottom: 10.0,
                }),
        )
        .anchor_bottom()
        .height(Length::Fill)
        .width(Length::Fill),
    )
}

fn problems(app: &App) -> El<'_> {
    let t = app.tokens;
    if app.problem_count() == 0 {
        return empty_state(t, "No problems");
    }
    // What the linter found, under the file it is in, as in JetBrains
    // IDEs: the file, its folder and how many, then each finding with its
    // line, a click away from its code.
    let mut code: Vec<El<'_>> = Vec::new();
    for tab in &app.tabs {
        let found: Vec<_> = app
            .lints
            .problems
            .iter()
            .filter(|p| p.tab == tab.id)
            .collect();
        if found.is_empty() {
            continue;
        }
        code.push(problem_file(app, tab, found.len()));
        if app.lints.folded.contains(&tab.id) {
            continue;
        }
        for p in found {
            code.push(
                button(
                    row![
                        level_icon(t, Level::Warning),
                        finding(t, &p.message, p.line),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center)
                    .height(26),
                )
                .padding(Padding {
                    left: LIST_PAD + CHEVRON + 6.0,
                    right: LIST_PAD,
                    ..Padding::ZERO
                })
                .width(Length::Fill)
                .style(style::ghost(t, false))
                .on_press(Message::ShowProblem(p.tab, p.range.clone()))
                .into(),
            );
        }
    }
    let logged = app.log.iter().filter(|l| l.level != Level::Info).map(|l| {
        row![
            level_icon(t, l.level),
            label(&l.text, TextSize::Body, t.text)
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .height(26)
        .padding([0.0, LIST_PAD])
        .into()
    });
    dataworks_ui::smooth::wheel(
        scrollable(column(code.into_iter().chain(logged)).padding([0.0, INSET - LIST_PAD]))
            .height(Length::Fill),
    )
}

/// The row of a file with problems: its icon, name, folder and how many.
fn problem_file<'a>(app: &'a App, tab: &'a crate::app::Tab, found: usize) -> El<'a> {
    let t = app.tokens;
    let console = matches!(tab.content, TabContent::Console(_));
    // A console's file is DataWorks' own; its folder says nothing.
    let folder = (!console)
        .then(|| tab.path.parent())
        .flatten()
        .zip(app.explorer.root.as_deref())
        .and_then(|(dir, root)| dir.strip_prefix(root).ok())
        .map_or_else(String::new, |dir| dir.display().to_string());
    let chevron = if app.lints.folded.contains(&tab.id) {
        Icon::ChevronRight
    } else {
        Icon::ChevronDown
    };
    let header = row![
        chevron.view(12.0).color(t.text_faint).width(CHEVRON),
        super::file_glyph(t, &tab.path, console, 14.0),
        label(tab.title.as_str(), TextSize::Body, t.text),
        label(folder, TextSize::Body, t.text_faint),
        label(
            count(found, "problem", "problems"),
            TextSize::Body,
            t.text_faint
        ),
    ]
    .spacing(6)
    .align_y(Alignment::Center)
    .height(26);
    // A click folds or unfolds the file's findings.
    button(header)
        .padding([0.0, LIST_PAD])
        .width(Length::Fill)
        .style(style::ghost(t, false))
        .on_press(Message::FoldProblems(tab.id))
        .into()
}

/// A finding's message, cut to fit, and its line just after it.
fn finding<'a>(t: Tokens, message: &str, line: usize) -> El<'a> {
    let message = message.to_owned();
    let at = format!(":{line}");
    let size = TextSize::Body;
    container(iced::widget::responsive(move |area| {
        // As in `fitted`: about 0.58 em a character, on the short side.
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_precision_loss,
            reason = "a small, non-negative character count"
        )]
        let max = ((area.width / (size.px() * 0.58)).floor().max(0.0) as usize)
            .saturating_sub(at.len() + 1);
        row![
            label(
                dataworks_ui::grid::ellipsize(&message, max).into_owned(),
                size,
                t.text
            )
            .wrapping(text::Wrapping::None),
            label(at.clone(), size, t.text_faint).wrapping(text::Wrapping::None),
        ]
        .spacing(6)
        .into()
    }))
    .height(size.px() * super::LINE)
    .into()
}

// ---------------------------------------------------------------- notifications

fn notifications(app: &App) -> El<'_> {
    let t = app.tokens;
    if app.notifications.is_empty() {
        return empty_state(t, "No notifications");
    }
    let cards = app.notifications.iter().enumerate().map(|(i, n)| {
        notification_card(t, n, Message::DismissNotification(i), Message::Command)
            .style(style::card(t))
            .into()
    });
    dataworks_ui::smooth::wheel(
        scrollable(column(cards).spacing(8).padding([0.0, INSET - LIST_PAD])).height(Length::Fill),
    )
}

/// Width of a notification balloon.
const BALLOON_WIDTH: f32 = 360.0;
/// How far a balloon slides as it comes and goes.
const BALLOON_SLIDE: f32 = 24.0;

/// The notification balloon in the bottom-right corner, above the status
/// bar and beside the right stripe, sliding in from the right as it fades
/// in.
pub(super) fn balloon(app: &App) -> El<'_> {
    let Some(b) = &app.motions.balloon else {
        return Space::new().into();
    };
    let shown = app.balloon_shown();
    let t = app.tokens.faded(shown);
    let card = notification_card(t, &b.note, Message::Balloon(BalloonEvent::Close), |c| {
        Message::Balloon(BalloonEvent::Act(c))
    })
    .width(BALLOON_WIDTH)
    .style(move |theme: &Theme| {
        let mut s = style::card(t)(theme);
        s.shadow = Shadow {
            color: Color::from_rgba(0.0, 0.0, 0.0, 0.3 * shown),
            offset: Vector::new(0.0, 4.0),
            blur_radius: 16.0,
        };
        s
    });
    container(opaque(card))
        .align_right(Length::Fill)
        .align_bottom(Length::Fill)
        .padding(Padding {
            right: STRIPE + 6.0 - BALLOON_SLIDE * (1.0 - shown),
            bottom: 28.0 + 6.0,
            ..Padding::ZERO
        })
        .into()
}

/// A notification: its level's icon, title, body and action, and a close
/// button sending `close`; its action sends `act` with its command.
pub(super) fn notification_card(
    t: Tokens,
    n: &crate::app::Notification,
    close: Message,
    act: fn(Command) -> Message,
) -> container::Container<'_, Message> {
    let close = icon_button(t, Icon::Close, 20.0, Some(close));
    let (icon, color) = match n.level {
        Level::Info => (Icon::Info, t.accent),
        Level::Warning => (Icon::AlertTriangle, t.warning),
        Level::Error => (Icon::CircleX, t.danger),
    };
    // Centered on the title's line.
    let icon = container(icon.view(16.0).color(color)).center_y(fonts::BODY * 1.3);
    container(
        row![
            icon,
            column![
                label(&n.title, TextSize::Body, t.text).font(fonts::UI_SEMIBOLD),
                label(&n.body, TextSize::Body, t.text_dim),
            ]
            .push(n.action.map(|(title, command)| {
                button(label(title, TextSize::Body, t.accent))
                    .padding([2.0, 0.0])
                    .style(|_: &Theme, _| button::Style::default())
                    .on_press(act(command))
            }))
            .spacing(4)
            .width(Length::Fill),
            close,
        ]
        .spacing(10),
    )
    .padding(12)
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
            kind: dataworks_data::ColumnKind::Text,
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
        assert!(
            stripe_style(t, false, button::Status::Hovered)
                .background
                .is_none(),
            "hover fades in beneath"
        );
        assert_eq!(
            stripe_style(t, false, button::Status::Pressed).background,
            Some(t.bg_hover.into()),
            "press"
        );
        assert!(
            stripe_style(t, false, button::Status::Active)
                .background
                .is_none(),
            "idle"
        );
    }
}
