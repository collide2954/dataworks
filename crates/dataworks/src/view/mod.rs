// SPDX-License-Identifier: Apache-2.0
//! Rendering: turns [`App`] state into widgets.
//!
//! The window follows JetBrains' Islands layout: a main toolbar and status bar
//! on the window canvas, tool-window stripes along both edges, and rounded
//! islands for the tool windows and the editor.

mod background;
mod clean;
mod console;
mod editor;
mod help;
mod inspector;
mod menu;
mod navigate;
mod popup;
mod preview;
mod settings;
mod split;
mod switcher;
mod toolbar;
mod tools;
pub(crate) mod welcome;

use dataworks_platform::Platform;
use dataworks_ui::splitter::{Axis, Splitter};
use dataworks_ui::{Icon, Tokens, fonts, hover, style};
use iced::widget::text::Span;
use iced::widget::{
    Space, button, column, container, mouse_area, rich_text, row, span, stack, text, tooltip,
};
use iced::window::Direction;
use iced::{Alignment, Border, Color, Element, Font, Length, Theme, mouse};

use crate::app::{App, Language, MenuEvent, MenuTarget, Message, TabContent};
use crate::tools::Side;

/// Horizontal inset of text inside islands: headers, trees, lists and toolbars
/// all start on this line.
const INSET: f32 = 14.0;

type El<'a> = Element<'a, Message>;

/// The root view.
pub(crate) fn view(app: &App) -> El<'_> {
    let t = app.tokens;
    let content = match &app.welcome {
        Some(w) => welcome::welcome(app, w),
        None => workbench(app),
    };
    let mut layers = stack![container(content).style(style::surface(t.bg_canvas))];
    if app.popup.is_some() {
        layers = layers.push(popup::search_everywhere(app));
    }
    if app.go_to.is_some() {
        layers = layers.push(popup::go_to_line(app));
    }
    if app.nav.popup.is_some() {
        layers = layers.push(navigate::popup(app));
    }
    if app.keys.switcher.is_some() {
        layers = layers.push(switcher::switcher(app));
    }
    if app.dialog.is_some() {
        layers = layers.push(settings::dialog(app));
    }
    if app.help.is_some() {
        layers = layers.push(help::window(app));
    }
    if app.motions.balloon.is_some() {
        layers = layers.push(tools::balloon(app));
    }
    if app.menus.prompt.is_some() {
        layers = layers.push(menu::prompt(app));
    }
    if app.menus.open.is_some() {
        layers = layers.push(menu::overlay(app));
    }
    if !(app.chrome.native_buttons || app.maximized) {
        layers = layers.push(resize_edges());
    }
    // The arrow over buttons and the hand only over links, as on a desktop.
    dataworks_ui::cursor::desktop(dataworks_ui::menu::right_clicks(layers, |at| {
        Message::Menu(MenuEvent::Pointer(at))
    }))
}

/// `content`, opening the menu for `target` on a right press.
fn with_menu<'a>(content: impl Into<El<'a>>, target: MenuTarget) -> El<'a> {
    mouse_area(content)
        .on_right_press(Message::Menu(MenuEvent::Open(target)))
        .into()
}

/// The main window with a project open: toolbar, islands and status bar.
fn workbench(app: &App) -> El<'_> {
    let t = app.tokens;
    let gap = style::ISLAND_GAP;
    // The gaps between islands are splitters: drag them to resize.
    let split = |side: Side, axis: Axis| {
        Splitter::new(
            axis,
            gap,
            t,
            move |moved| Message::Split(side, moved),
            Message::SplitDone,
        )
        .into_element()
    };
    let sizes = app.fitted();
    let mut body = row![tools::left_stripe(app), Space::new().width(gap)];
    if let Some(tool) = app.tools.left {
        body = body
            .push(
                island(t, tools::tool_window(app, tool))
                    .width(sizes.left * app.side_shown(Side::Left)),
            )
            .push(split(Side::Left, Axis::Horizontal));
    }
    let mut center = column![island(t, editor::editor(app))];
    if let Some(tool) = app.tools.bottom {
        center = center.push(split(Side::Bottom, Axis::Vertical)).push(
            island(t, tools::tool_window(app, tool))
                .height(sizes.bottom * app.side_shown(Side::Bottom)),
        );
    }
    body = body.push(center.width(Length::Fill));
    if let Some(tool) = app.tools.right {
        body = body.push(split(Side::Right, Axis::Horizontal)).push(
            island(t, tools::tool_window(app, tool))
                .width(sizes.right * app.side_shown(Side::Right)),
        );
    }
    body = body
        .push(Space::new().width(gap))
        .push(tools::right_stripe(app));
    column![
        toolbar::main_toolbar(app),
        body.height(Length::Fill),
        status_bar(app)
    ]
    .into()
}

fn island(t: Tokens, content: El<'_>) -> container::Container<'_, Message> {
    container(content)
        .width(Length::Fill)
        .height(Length::Fill)
        .clip(true)
        .style(style::island(t, t.bg_base))
}

fn hline<'a>(t: Tokens) -> El<'a> {
    container(Space::new())
        .width(Length::Fill)
        .height(1)
        .style(style::divider(t))
        .into()
}

/// The two interface text sizes. Labels take one of these rather than a
/// number, so the type scale cannot drift.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TextSize {
    /// [`fonts::BODY`]: most text.
    Body,
    /// [`fonts::SMALL`]: status bar, details and hints.
    Small,
}

impl TextSize {
    const fn px(self) -> f32 {
        match self {
            Self::Body => fonts::BODY,
            Self::Small => fonts::SMALL,
        }
    }
}

/// The icon of the file at `path`, `size` units square: the data glyph of
/// a data file or database, colored as the Project tree colors them, else
/// the file's type icon. A console shows the console icon.
fn file_glyph<'a>(t: Tokens, path: &std::path::Path, console: bool, size: f32) -> El<'a> {
    use dataworks_data::{ColumnKind, Format};
    use dataworks_ui::filetype::FileType;
    // Type icons fill their 16-unit square; glyphs leave a margin, so type
    // icons draw a little larger, and every icon sits in the same square
    // so the names beside them line up.
    let typed = size + 2.0;
    let icon: El<'a> = if console {
        FileType::Console.view(typed, t.appearance).into()
    } else if dataworks_sql::names::is_database(path) {
        Icon::Database.view(size).color(t.accent).into()
    } else {
        match Format::from_path(path) {
            Some(f) => {
                let color = if f.is_random_access() {
                    t.accent
                } else {
                    t.kind_color(ColumnKind::Float)
                };
                Icon::for_file(Some(f)).view(size).color(color).into()
            }
            None => FileType::of(path).view(typed, t.appearance).into(),
        }
    };
    container(icon)
        .width(typed)
        .height(typed)
        .center_x(typed)
        .center_y(typed)
        .into()
}

fn label<'a>(s: impl text::IntoFragment<'a>, size: TextSize, color: Color) -> text::Text<'a> {
    text(s).size(size.px()).color(color).font(fonts::UI)
}

/// One line of `s` that ends in `…` where it would overflow its space,
/// instead of being cut off mid-letter.
fn fitted<'a>(s: String, size: TextSize, color: Color) -> El<'a> {
    let line = container(iced::widget::responsive(move |area| {
        // Inter averages about 0.55 em per character; err on the short side.
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a small, non-negative character count"
        )]
        let max = (area.width / (size.px() * 0.58)).floor().max(0.0) as usize;
        label(
            dataworks_ui::grid::ellipsize(&s, max).into_owned(),
            size,
            color,
        )
        .wrapping(text::Wrapping::None)
        .into()
    }));
    line.height(size.px() * LINE).into()
}

/// Line height of [`fitted`] text, in ems.
const LINE: f32 = 1.4;

/// A small square icon button.
fn icon_button<'a>(t: Tokens, icon: Icon, size: f32, msg: Option<Message>) -> El<'a> {
    let b = button(container(icon.view(14.0)).center(Length::Fill))
        .width(size)
        .height(size)
        .padding(0);
    hover::ghost(b, t, false, msg)
}

/// A button that opens `target`'s menu under it, named by a tooltip that
/// hides while a menu is open, as JetBrains IDEs hide it once the popup
/// shows.
fn menu_button<'a>(app: &App, icon: Icon, size: f32, target: MenuTarget, title: &'a str) -> El<'a> {
    let t = app.tokens;
    let b = dataworks_ui::menu::opens_below(
        icon_button(t, icon, size, Some(Message::Menu(MenuEvent::Open(target)))),
        |b| Message::Menu(MenuEvent::Below(b)),
    );
    if app.menus.open.is_some() {
        b
    } else {
        tip(t, b, title, None, tooltip::Position::Bottom)
    }
}

/// Wraps `content` in a JetBrains-style tooltip: a title and an optional
/// shortcut in a dimmer color.
/// How long the pointer rests on a button before its tooltip shows, so
/// tooltips do not flicker past as the pointer crosses the toolbar.
const TIP_DELAY: std::time::Duration = std::time::Duration::from_millis(400);

/// A button's tooltip: its name, then its shortcut, if any, in a card.
fn tip<'a>(
    t: Tokens,
    content: impl Into<El<'a>>,
    title: &'a str,
    shortcut: Option<String>,
    position: tooltip::Position,
) -> El<'a> {
    let mut body = row![label(title, TextSize::Body, t.text)].spacing(10);
    if let Some(s) = shortcut {
        body = body.push(label(s, TextSize::Body, t.text_faint));
    }
    tooltip(
        content,
        container(body).padding([5, 9]).style(style::card(t)),
        position,
    )
    .gap(6)
    .delay(TIP_DELAY)
    .into()
}

/// `text` with the characters at `at` (by index) marked, as JetBrains IDEs
/// mark what a search matched.
pub(super) fn marked<'a>(t: Tokens, text: &str, at: &[usize], color: Color, font: Font) -> El<'a> {
    if at.is_empty() {
        return label(text.to_owned(), TextSize::Body, color)
            .font(font)
            .into();
    }
    let mut spans: Vec<Span<'a, (), Font>> = Vec::new();
    let mut run = String::new();
    let mut run_marked = false;
    let push = |spans: &mut Vec<Span<'a, (), Font>>, run: &mut String, hit: bool| {
        if run.is_empty() {
            return;
        }
        let s = span(std::mem::take(run));
        spans.push(if hit {
            s.color(t.text)
                .background(dataworks_ui::theme::with_alpha(t.warning, 0.32))
                .border(Border {
                    radius: 2.0.into(),
                    ..Border::default()
                })
        } else {
            s.color(color)
        });
    };
    for (i, ch) in text.chars().enumerate() {
        let hit = at.contains(&i);
        if hit != run_marked {
            push(&mut spans, &mut run, run_marked);
            run_marked = hit;
        }
        run.push(ch);
    }
    push(&mut spans, &mut run, run_marked);
    rich_text(spans)
        .font(font)
        .size(fonts::BODY)
        .wrapping(text::Wrapping::None)
        .into()
}

/// A dialog's buttons at its right, in the platform's order: the default
/// one first on Windows and Linux (OK, Cancel, Apply) and last on macOS,
/// as JetBrains IDEs place them.
pub(super) fn dialog_buttons<'a>(os: Platform, default: El<'a>, rest: Vec<El<'a>>) -> El<'a> {
    let mut buttons = rest;
    if os.default_button_last() {
        buttons.push(default);
    } else {
        buttons.insert(0, default);
    }
    row![Space::new().width(Length::Fill)]
        .extend(buttons)
        .spacing(8)
        .align_y(Alignment::Center)
        .into()
}

/// The Stop glyph: a small filled square, as JetBrains IDEs draw it.
pub(super) fn stop_square<'a>(color: Color, size: f32) -> El<'a> {
    container(Space::new().width(size).height(size))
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

/// One quiet centered line for an empty tool window or editor, as in
/// JetBrains IDEs ("Nothing to show").
fn empty_state<'a>(t: Tokens, message: impl text::IntoFragment<'a>) -> El<'a> {
    container(label(message, TextSize::Body, t.text_faint).center())
        .padding(INSET)
        .center(Length::Fill)
        .into()
}

// ---------------------------------------------------------------- status bar

/// The latest error, on one line. A click shows the whole message in the
/// Console and dismisses it, as the status bar message does in JetBrains
/// IDEs.
fn notice(t: Tokens, n: &str) -> El<'_> {
    let line = row![
        Icon::CircleAlert.view(12.0).color(t.danger),
        label(
            editor::sentence(n.lines().next().unwrap_or_default()),
            TextSize::Small,
            t.danger
        )
    ]
    .spacing(5)
    .align_y(Alignment::Center);
    tip(
        t,
        hover::ghost(
            button(line).padding([1.0, 4.0]),
            t,
            false,
            Some(Message::ShowNotice),
        ),
        "Show in Console",
        None,
        tooltip::Position::Top,
    )
}

fn status_bar(app: &App) -> El<'_> {
    let t = app.tokens;
    let item = |s: String| -> El<'_> { label(s, TextSize::Small, t.text_dim).into() };
    let mut left = row![breadcrumbs(app)]
        .spacing(16)
        .align_y(Alignment::Center);
    if let Some(n) = &app.notice {
        left = left.push(notice(t, n));
    }
    // JetBrains order: caret, line ending, encoding, indent, then the
    // interpreter, or the SQL dialect for SQL.
    let mut right = row![].spacing(16).align_y(Alignment::Center);
    if let Some(work) = background::background(app) {
        right = right.push(work);
    }
    let mut last = interpreter(app);
    let mut sql = false;
    match app.active_tab().map(|tab| &tab.content) {
        Some(TabContent::Table(table)) => {
            if let Some(f) = table.dataset.format() {
                right = right.push(item(f.to_string()));
            }
        }
        Some(TabContent::Document(doc)) => {
            let (line, column) = doc.position();
            let position = button(label(
                caret(&doc.editor, line, column),
                TextSize::Small,
                t.text_dim,
            ))
            .padding([1, 4])
            .style(style::ghost(t, false))
            .on_press(Message::GoTo(crate::app::GoToEvent::Open));
            right = right.push(tip(
                t,
                position,
                "Go to Line:Column",
                app.keymap.shortcut(crate::keymap::Command::GoToLine),
                tooltip::Position::Top,
            ));
            right = right.push(item(doc.line_ending().to_owned()));
            right = right.push(item("UTF-8".to_owned()));
            right = right.push(item(indent()));
            if doc.language == Language::Sql {
                "DuckDB".clone_into(&mut last);
                sql = true;
            }
        }
        Some(TabContent::Console(console)) => {
            let (line, column) = console
                .editor
                .line_column(console.editor.selections().primary().head);
            right = right.push(item(caret(&console.editor, line + 1, column + 1)));
            right = right.push(item("LF".to_owned()));
            right = right.push(item("UTF-8".to_owned()));
            right = right.push(item(indent()));
            "DuckDB".clone_into(&mut last);
            sql = true;
        }
        _ => {}
    }
    right = right.push(if sql {
        item(last)
    } else {
        // The interpreter opens the toolbar widget's menu, above it.
        dataworks_ui::menu::opens_below(
            button(label(last, TextSize::Small, t.text_dim))
                .padding([1, 4])
                .style(style::ghost(t, false))
                .on_press(Message::Menu(MenuEvent::Open(
                    MenuTarget::InterpreterWidget,
                ))),
            |b| Message::Menu(MenuEvent::Below(b)),
        )
    });
    container(
        row![left, Space::new().width(Length::Fill), right]
            .align_y(Alignment::Center)
            .padding([0, 12]),
    )
    .height(28)
    .center_y(28)
    .width(Length::Fill)
    .into()
}

/// The caret position, with the size of the selection if there is one.
fn caret(editor: &dataworks_editor::Editor, line: usize, column: usize) -> String {
    match crate::app::selection_summary(editor) {
        Some(size) => format!("{line}:{column} ({size})"),
        None => format!("{line}:{column}"),
    }
}

/// The indent the editor inserts.
fn indent() -> String {
    format!("{} spaces", dataworks_editor::text::TAB_WIDTH)
}

/// The environment shown in the status bar and the run widget.
fn interpreter(app: &App) -> String {
    match &app.pixi {
        Some(Ok(_)) => "pixi: default".to_owned(),
        Some(Err(_)) => "pixi: invalid manifest".to_owned(),
        None => "No interpreter".to_owned(),
    }
}

/// `project › folder › file` for the active tab.
fn breadcrumbs(app: &App) -> El<'_> {
    let t = app.tokens;
    let mut parts = vec![app.explorer.name()];
    if let Some(tab) = app.active_tab()
        && matches!(tab.content, TabContent::Console(_))
    {
        // Console files live in .dataworks/; show them as JetBrains does.
        parts.push("Consoles".to_owned());
        parts.push(format!("{}.sql", tab.title));
    } else if let Some(tab) = app.active_tab() {
        parts.extend(
            app.explorer
                .relative(&tab.path)
                .split('/')
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
        );
    }
    let last = parts.len() - 1;
    let mut r = row![].spacing(4).align_y(Alignment::Center);
    for (i, p) in parts.into_iter().enumerate() {
        if i > 0 {
            r = r.push(Icon::ChevronRight.view(10.0).color(t.text_faint));
        }
        r = r.push(label(
            p,
            TextSize::Small,
            if i == last { t.text } else { t.text_dim },
        ));
    }
    r.into()
}

/// Invisible resize handles along the window edges (undecorated windows).
fn resize_edges<'a>() -> El<'a> {
    use mouse::Interaction as I;
    const B: f32 = 5.0;
    let edge = |d: Direction, w: Length, h: Length, cursor: I| -> El<'a> {
        mouse_area(Space::new().width(w).height(h))
            .on_press(Message::ResizeFrom(d))
            .interaction(cursor)
            .into()
    };
    let fixed = Length::Fixed(B);
    column![
        row![
            edge(
                Direction::NorthWest,
                fixed,
                fixed,
                I::ResizingDiagonallyDown
            ),
            edge(Direction::North, Length::Fill, fixed, I::ResizingVertically),
            edge(Direction::NorthEast, fixed, fixed, I::ResizingDiagonallyUp),
        ],
        row![
            edge(
                Direction::West,
                fixed,
                Length::Fill,
                I::ResizingHorizontally
            ),
            Space::new().width(Length::Fill).height(Length::Fill),
            edge(
                Direction::East,
                fixed,
                Length::Fill,
                I::ResizingHorizontally
            ),
        ]
        .height(Length::Fill),
        row![
            edge(Direction::SouthWest, fixed, fixed, I::ResizingDiagonallyUp),
            edge(Direction::South, Length::Fill, fixed, I::ResizingVertically),
            edge(
                Direction::SouthEast,
                fixed,
                fixed,
                I::ResizingDiagonallyDown
            ),
        ],
    ]
    .into()
}

/// Formats an integer with thousands separators.
/// `n` with its noun, e.g. "1 row" or "1,250 rows".
pub(crate) fn count(n: impl TryInto<u64>, one: &str, many: &str) -> String {
    let n = n.try_into().unwrap_or(u64::MAX);
    format!("{} {}", thousands(n), if n == 1 { one } else { many })
}

pub(crate) fn thousands(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::{app, open_now, workspace};
    use crate::args::Args;
    use crate::keymap::Command;
    use crate::search::Scope;
    use crate::tools::Tool;
    use dataworks_platform::Platform;
    use iced_test::simulator::Simulator;

    #[test]
    fn counts_with_nouns() {
        assert_eq!(count(1_u64, "row", "rows"), "1 row", "one");
        assert_eq!(count(0_usize, "row", "rows"), "0 rows", "none");
        assert_eq!(count(1_250_u64, "row", "rows"), "1,250 rows", "many");
    }

    #[test]
    fn number_formatting() {
        assert_eq!(thousands(0), "0", "zero");
        assert_eq!(thousands(999), "999", "no separator");
        assert_eq!(thousands(1_000), "1,000", "one separator");
        assert_eq!(thousands(12_345_678), "12,345,678", "many");
    }

    fn render(a: &App) {
        render_as(a, "");
    }

    /// Renders `a`, saving the picture as `name` in `$DW_SNAPSHOT_DIR` if
    /// that is set (for reviewing states the command line cannot reach).
    fn render_as(a: &App, name: &str) {
        let settings = iced::Settings {
            default_font: fonts::UI,
            fonts: fonts::ALL.iter().map(|f| (*f).into()).collect(),
            ..iced::Settings::default()
        };
        let mut ui = Simulator::with_size(settings, iced::Size::new(1280.0, 800.0), view(a));
        let snap = ui.snapshot(&a.tokens.iced_theme()).unwrap();
        if let Some(dir) = std::env::var_os("DW_SNAPSHOT_DIR").filter(|_| !name.is_empty()) {
            snap.matches_image(std::path::PathBuf::from(dir).join(name))
                .unwrap();
        }
    }

    fn profile_all(a: &mut App, id: crate::app::TabId) {
        for col in [0, 1] {
            let p = a.active_table().unwrap().dataset.profile(col).unwrap();
            let _task = a.update(Message::SelectColumn(id, col));
            let _task = a.update(Message::Profiled(id, col, Ok(p)));
            render(a); // numeric and categorical inspector
        }
    }

    /// A workspace with a pixi manifest declaring tasks, and three text
    /// files, opened with the Packages tool window showing.
    fn pixi_workspace() -> (tempfile::TempDir, App) {
        let d = workspace();
        std::fs::write(
            d.path().join("pixi.toml"),
            "[workspace]\nname = \"w\"\nchannels = [\"conda-forge\"]\nplatforms = []\n\
             [dependencies]\ntzdata = \"*\"\n[tasks]\n\
             hello = { cmd = \"echo hi\", description = \"Say hi\" }\n\
             all = { depends-on = [\"hello\"] }\n[feature.docs.tasks]\ndocs = \"mkdocs build\"\n",
        )
        .unwrap();
        for (name, text) in [
            ("a.py", "def f():\n    return True  # c\n"),
            ("q.sql", "select 1\n"),
            ("n.txt", "plain\n"),
        ] {
            std::fs::write(d.path().join(name), text).unwrap();
        }
        let a = app(Args {
            workspace: Some(d.path().into()),
            tool: Some(Tool::Packages),
            ..Args::default()
        });
        (d, a)
    }

    /// Renders the Packages tool window with tasks and a lock in every
    /// install state.
    #[test]
    fn renders_environments() {
        use crate::app::{EnvEvent, EnvJob, read_env};
        let (d, mut a) = pixi_workspace();
        render(&a); // tasks, no lock yet
        let _task = a.update(Message::Env(EnvEvent::Lock));
        render(&a); // solving
        a.env_job = None;
        let platform = dataworks_env::current_platform().unwrap();
        std::fs::write(
            d.path().join("pixi.lock"),
            crate::app::tests::LOCK.replace("PLATFORM", platform),
        )
        .unwrap();
        let _task = a.update(Message::Env(EnvEvent::Loaded(read_env(d.path()))));
        render(&a); // not installed
        for p in [(0, 0), (1, 2)] {
            a.env_job = Some(EnvJob::Installing(dataworks_env::Progress {
                fetched: p.0,
                linked: p.0,
                total: p.1,
            }));
            render(&a); // preparing, installing
        }
        a.env_job = None;
        let meta = dataworks_env::prefix(d.path(), "default").join("conda-meta");
        std::fs::create_dir_all(&meta).unwrap();
        std::fs::write(meta.join("tzdata-2025a-h78e105d_0.json"), "{}").unwrap();
        let _task = a.update(Message::Env(EnvEvent::Loaded(read_env(d.path()))));
        render(&a); // up to date
        std::fs::write(meta.join("tzdata-2024a-h78e105d_0.json"), "{}").unwrap();
        std::fs::remove_file(meta.join("tzdata-2025a-h78e105d_0.json")).unwrap();
        let _task = a.update(Message::Env(EnvEvent::Loaded(read_env(d.path()))));
        render(&a); // changed
        let _task = a.update(Message::Env(EnvEvent::Loaded(Err("broken".into()))));
        render(&a); // unreadable
    }

    /// Renders the inspector for a text column with repeated values.
    #[test]
    fn renders_most_frequent_values() {
        let d = workspace();
        std::fs::write(d.path().join("c.csv"), "kind\ncash\ncard\ncard\napp\n").unwrap();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        let id = open_now(&mut a, d.path().join("c.csv"));
        let p = a.active_table().unwrap().dataset.profile(0).unwrap();
        let _task = a.update(Message::SelectColumn(id, 0));
        let _task = a.update(Message::Profiled(id, 0, Ok(p)));
        render(&a);
    }

    /// Renders `a` with the pointer resting at `at` long enough for a hover
    /// card to show.
    fn render_hovering(a: &App, at: iced::Point, name: &str) {
        let settings = iced::Settings {
            default_font: fonts::UI,
            fonts: fonts::ALL.iter().map(|f| (*f).into()).collect(),
            ..iced::Settings::default()
        };
        let mut ui = Simulator::with_size(settings, iced::Size::new(1280.0, 800.0), view(a));
        let moved = || iced::Event::Mouse(mouse::Event::CursorMoved { position: at });
        ui.point_at(at);
        let _statuses = ui.simulate([moved()]);
        std::thread::sleep(crate::app::PREVIEW_DELAY + std::time::Duration::from_millis(50));
        let _statuses = ui.simulate([moved()]);
        let snap = ui.snapshot(&a.tokens.iced_theme()).unwrap();
        if let Some(dir) = std::env::var_os("DW_SNAPSHOT_DIR").filter(|_| !name.is_empty()) {
            snap.matches_image(std::path::PathBuf::from(dir).join(name))
                .unwrap();
        }
    }

    /// Renders the hover cards of a data file and of a tab.
    #[test]
    fn renders_hover_previews() {
        use std::fmt::Write as _;
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("taxi-insights");
        std::fs::create_dir(&root).unwrap();
        let path = root.join("trips.csv");
        let mut csv = String::from(
            "trip_id,borough,distance_km,fare_usd,tip_usd,passengers,payment,rating,is_shared\n",
        );
        for (i, b) in ["Manhattan", "Brooklyn", "Queens", "Bronx"]
            .iter()
            .enumerate()
        {
            let _ok = writeln!(
                csv,
                "{i},{b},{}.4,{}.25,1.5,{},card,4.{i},false",
                i + 2,
                i * 3 + 9,
                i % 3 + 1
            );
        }
        std::fs::write(&path, csv).unwrap();
        let mut a = app(Args {
            workspace: Some(root),
            ..Args::default()
        });
        let preview = crate::app::read_preview(&path).unwrap();
        let _task = a.update(Message::Preview(crate::app::PreviewEvent::Loaded(
            path.clone(),
            Ok(preview),
        )));
        render_hovering(&a, iced::Point::new(150.0, 88.0), "hover-file");
        open_now(&mut a, path);
        render_hovering(&a, iced::Point::new(380.0, 56.0), "hover-tab");
        a.settings.previews = false;
        render_hovering(&a, iced::Point::new(380.0, 56.0), "");
    }

    /// Renders the hover cards of a column header and of a cut-off cell.
    #[test]
    fn renders_grid_hover_cards() {
        use std::fmt::Write as _;

        use dataworks_ui::grid::Hover;
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("taxi-insights");
        std::fs::create_dir(&root).unwrap();
        let path = root.join("events.csv");
        let mut csv = String::from("id,borough,payload\n");
        for (i, b) in ["Manhattan", "Brooklyn", "Manhattan", "Queens", "Manhattan"]
            .iter()
            .enumerate()
        {
            let _ok = writeln!(
                csv,
                "{i},{b},\"{{\"\"event\"\": \"\"pickup\"\", \"\"zone\"\": {{\"\"id\"\": {i}, \"\"name\"\": \"\"{b} Midtown\"\"}}, \"\"tags\"\": [\"\"airport\"\", \"\"night\"\"]}}\""
            );
        }
        std::fs::write(&path, csv).unwrap();
        let mut a = app(Args {
            workspace: Some(root),
            ..Args::default()
        });
        let id = open_now(&mut a, path);
        crate::app::summarize_now(&mut a, id, 1);
        let _task = a.update(Message::Preview(crate::app::PreviewEvent::Grid(
            id,
            Some(Hover::Header(1)),
        )));
        render_hovering(&a, iced::Point::new(520.0, 124.0), "hover-header");
        let _task = a.update(Message::Preview(crate::app::PreviewEvent::Grid(
            id,
            Some(Hover::Cell(0, 2)),
        )));
        render_hovering(&a, iced::Point::new(700.0, 168.0), "hover-cell");
    }

    /// Renders the hover card of a column named in a SQL console.
    #[test]
    fn renders_sql_hover_cards() {
        use std::fmt::Write as _;

        use crate::app::{SqlEvent, start, state_dir};
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("taxi-insights");
        std::fs::create_dir(&root).unwrap();
        let path = root.join("trips.csv");
        let mut csv = String::from("trip_id,borough,fare_usd\n");
        for i in 0..400_u32 {
            let borough = ["Manhattan", "Brooklyn", "Queens", "Bronx"][(i % 4) as usize];
            let fare = 6.0 + f64::from((i * 37) % 23) * 1.75 + f64::from(i % 5) * 0.5;
            let _ok = writeln!(csv, "{i},{borough},{fare:.2}");
        }
        std::fs::write(&path, csv).unwrap();
        let mut a = app(Args {
            workspace: Some(root.clone()),
            ..Args::default()
        });
        let started = start(&state_dir(Some(&root)), std::slice::from_ref(&path));
        let _task = a.update(Message::Sql(SqlEvent::Started(started)));
        let _task = a.update(Message::Command(Command::NewConsole));
        let console = a.active.unwrap();
        let text = "SELECT borough, avg(fare_usd) AS fare\nFROM trips\nGROUP BY borough";
        for action in [
            dataworks_editor::Action::SelectAll,
            dataworks_editor::Action::Insert(text.into()),
        ] {
            let _task = a.update(Message::Sql(SqlEvent::Edit(console, action)));
        }
        let start_of = text.find("fare_usd").unwrap();
        let _task = a.update(Message::Preview(crate::app::PreviewEvent::Code(
            console,
            Some(start_of..start_of + "fare_usd".len()),
        )));
        let dataset = dataworks_data::Dataset::open(&path).unwrap();
        let profile = dataset.profile(2).map_err(|e| e.to_string());
        let _task = a.update(Message::Preview(crate::app::PreviewEvent::ColumnRead(
            path,
            "fare_usd".into(),
            profile,
        )));
        assert!(a.code_target().is_some(), "resolves");
        render_hovering(&a, iced::Point::new(565.0, 125.0), "hover-sql");
    }

    /// Renders the Clean tool window in every state.
    #[test]
    fn renders_the_clean_window() {
        use crate::app::tests::{finish, ready};
        use crate::app::{Action, CleanEvent, FilterEvent, FilterField};
        let (_d, mut a, id) = ready();
        let clean = |a: &mut App, event: CleanEvent| {
            let _task = a.update(Message::Clean(event));
            finish(a, id);
        };
        let _task = a.update(Message::Command(Command::Tool(Tool::Clean)));
        render(&a); // no column selected
        let _task = a.update(Message::SelectColumn(id, 1));
        clean(&mut a, CleanEvent::Start(Action::Convert));
        render_as(&a, "clean-convert"); // types to convert to
        clean(
            &mut a,
            CleanEvent::Convert(dataworks_sql::recipe::Type::Text),
        );
        clean(&mut a, CleanEvent::Start(Action::RemoveDuplicates));
        clean(&mut a, CleanEvent::Toggle(id, 1));
        clean(&mut a, CleanEvent::Start(Action::Split));
        clean(&mut a, CleanEvent::Input(1, "99".into()));
        clean(&mut a, CleanEvent::Submit);
        render_as(&a, "clean-form"); // a text column, a form with an error, steps
        let _task = a.update(Message::Filter(FilterEvent::Edit(
            id,
            FilterField::Condition,
            "nope = 1".into(),
        )));
        let _task = a.update(Message::Filter(FilterEvent::Apply(id)));
        finish(&mut a, id);
        render_as(&a, "clean-error"); // a failed query
        let _task = a.update(Message::CloseTab(id));
        render(&a); // no table
    }

    /// Renders file tabs and the Run tool window in every state.
    #[test]
    fn renders_documents_and_runs() {
        use crate::app::{FindEvent, Run, RunEvent, RunLine, RunStatus, RunTarget};
        let (d, mut a) = pixi_workspace();
        for name in ["a.py", "q.sql", "n.txt"] {
            open_now(&mut a, d.path().join(name));
            render(&a); // Python, SQL and plain documents
        }
        let first = a.active.unwrap();
        for i in 0..6 {
            let p = d.path().join(format!("notes_number_{i}.txt"));
            std::fs::write(&p, "x\n").unwrap();
            open_now(&mut a, p);
        }
        render(&a); // more tabs than fit: Show Hidden Tabs
        a.active = Some(first);
        render(&a); // the active tab first, the rest hidden
        let _task = a.update(Message::GoTo(crate::app::GoToEvent::Open));
        render(&a); // Go to Line
        let _task = a.update(Message::GoTo(crate::app::GoToEvent::Close));
        let _task = a.update(Message::Find(FindEvent::Open));
        render(&a); // find bar, empty
        for query in ["plain", "zzz"] {
            let _task = a.update(Message::Find(FindEvent::Input(query.into())));
            render(&a); // results, none
        }
        let _task = a.update(Message::Find(FindEvent::Input("plain".into())));
        let _task = a.update(Message::Find(FindEvent::Next));
        render(&a); // 1/1
        let _task = a.update(Message::Find(FindEvent::OpenReplace));
        let _task = a.update(Message::Find(FindEvent::ReplaceInput("tip".into())));
        render(&a); // the replace row
        let _task = a.update(Message::Find(FindEvent::Close));
        let _task = a.update(Message::Command(Command::Tool(Tool::Run)));
        render(&a); // nothing run yet
        let mut run = Run {
            target: RunTarget::Task("hello".into()),
            lines: Vec::new(),
            status: RunStatus::Running,
            started: a.now,
            command: Some("echo hi".into()),
            handle: None,
        };
        run.lines.push(RunLine::new("out".into(), false));
        a.run = Some(run);
        let _task = a.update(Message::Run(RunEvent::Output(RunLine::new(
            r#"  File "a.py", line 2, in f"#.into(),
            true,
        ))));
        let took = std::time::Duration::from_millis(1500);
        for status in [
            RunStatus::Running,
            RunStatus::Exited(Some(0), took),
            RunStatus::Exited(Some(2), took),
            RunStatus::Exited(None, took),
            RunStatus::Stopped,
            RunStatus::Failed("no python".into()),
        ] {
            a.run.as_mut().unwrap().status = status;
            render(&a); // every way a run ends
        }
    }

    /// Renders the Welcome screen: first run, recent projects, both forms.
    #[test]
    fn renders_welcome() {
        use crate::app::WelcomeEvent;
        let d = tempfile::tempdir().unwrap();
        let mut a = app(Args {
            config: Some(d.path().into()),
            ..Args::default()
        });
        render(&a); // first run
        a.recent.touch(d.path());
        if let Some(h) = crate::app::home() {
            a.recent.touch(&h.join("p"));
        }
        render(&a); // recent projects
        for e in [
            WelcomeEvent::ShowOpen,
            WelcomeEvent::Edit(crate::app::FormField::Path, "/missing/x".into()),
            WelcomeEvent::Submit, // not a folder: error
            WelcomeEvent::ShowNew,
            WelcomeEvent::Created(Err("exists".into())),
            WelcomeEvent::Search("zzz".into()),
            WelcomeEvent::ShowClone,
            WelcomeEvent::Edit(
                crate::app::FormField::Url,
                "https://example.com/t.git".into(),
            ),
            WelcomeEvent::Submit, // cloning…
        ] {
            let _task = a.update(Message::Welcome(e));
            render(&a);
        }
        assert!(a.welcome.is_some(), "still on the Welcome screen");
    }

    /// Renders both Settings pages, with and without a config folder.
    #[test]
    fn renders_settings() {
        use crate::app::{SettingsEvent, SettingsPage};
        for (config, motion) in [(None, None), (Some(".".into()), Some(true))] {
            let mut a = app(Args {
                config,
                dialog: Some(crate::args::StartDialog::Settings),
                ..Args::default()
            });
            let _task = a.update(Message::Settings(SettingsEvent::SystemMotion(motion)));
            render(&a);
            let _task = a.update(Message::Settings(SettingsEvent::Page(SettingsPage::Keymap)));
            render(&a);
        }
        let mut a = app(Args::default());
        let _task = a.update(Message::Settings(SettingsEvent::Open));
        let _task = a.update(Message::Settings(SettingsEvent::SystemMotion(Some(false))));
        render(&a);
        for query in ["tab", "zzz"] {
            let _task = a.update(Message::Settings(SettingsEvent::Search(query.into())));
            render(&a); // filtered shortcuts, then nothing found
        }
    }

    /// Renders every Help page, with and without crash reports, with each
    /// platform's shortcuts.
    #[test]
    fn renders_help() {
        use crate::app::{HelpEvent, HelpPage};
        let d = tempfile::tempdir().unwrap();
        let crashes = d.path().join("crashes");
        std::fs::create_dir_all(&crashes).unwrap();
        std::fs::write(crashes.join("crash-001796493480-000000000.txt"), "boom").unwrap();
        for (config, platform) in [
            (None, Platform::MacOs),
            (Some(d.path().into()), Platform::Linux),
        ] {
            let mut a = app(Args {
                config,
                chrome: Some(platform),
                ..Args::default()
            });
            render(&a); // a notification with an action
            for page in HelpPage::ALL {
                let _task = a.update(Message::Help(HelpEvent::Open(page)));
                render(&a);
            }
        }
    }

    /// Renders a SQL console and every kind of query result.
    #[test]
    fn renders_sql_consoles_and_results() {
        use crate::app::{Completing, SqlEvent, TabContent, execute, start, state_dir};
        let d = workspace();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        render(&a); // console before the engine starts
        let started = start(&state_dir(Some(d.path())), &[d.path().join("t.csv")]);
        let _task = a.update(Message::Sql(SqlEvent::Started(started)));
        let _task = a.update(Message::Command(Command::NewConsole));
        let console = a.active.unwrap();
        let _task = a.update(Message::Command(Command::Tool(Tool::Results)));
        render(&a); // console, empty results
        for sql in [
            "SELECT 'cash' AS payment, 3 AS trips UNION ALL SELECT 'card', -2",
            "SELECT * FROM t",
            "CREATE TABLE z AS SELECT 1",
            "SELECT (",
        ] {
            let _task = a.update(Message::Sql(SqlEvent::Run(console)));
            let id = a.active_result.unwrap();
            render(&a); // running
            let engine_result = a
                .sql_engine_for_tests()
                .map_or_else(|| Err("no engine".to_owned()), |e| execute(&e, sql));
            let _task = a.update(Message::Sql(SqlEvent::Done(id, engine_result)));
            render(&a); // rows, done, or error
            let _task = a.update(Message::ToggleChart(id));
            render(&a); // a chart, when the result can be one
        }
        let _task = a.update(Message::Command(Command::Tool(Tool::Clean)));
        render(&a); // a result cannot be cleaned
        assert!(
            a.results
                .iter()
                .any(|r| matches!(r.content, TabContent::Table(_))),
            "a table result rendered"
        );
        let _task = a.update(Message::Sql(SqlEvent::Complete(console, Completing::Open)));
        render(&a); // completion popup
        for _ in 0..12 {
            let _task = a.update(Message::Sql(SqlEvent::Complete(console, Completing::Down)));
        }
        render(&a); // popup scrolled to the selection
        a.sql.failed = true;
        a.notice = Some("cannot open t.py: the file is not there\nmore".into());
        let _task = a.update(Message::Command(Command::NewConsole));
        render(&a); // engine unavailable, and an error in the status bar
        let mut starting = app(Args::default());
        let _task = starting.update(Message::Command(Command::NewConsole));
        let _task = starting.update(Message::Command(Command::ToggleTheme));
        render(&starting); // starting, light
    }

    /// The completion popup of a Python file: under the word, above it at
    /// the bottom of the editor, and a hint when there is no console.
    #[test]
    fn renders_runtime_completion() {
        use crate::app::{Completing, CompletionPopup, TabContent};
        use dataworks_protocol::{CompletionItem, CompletionKind};
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("a.py");
        std::fs::write(&file, "x = 1\n".repeat(200)).unwrap();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        let id = open_now(&mut a, file);
        let _task = a.update(Message::CompleteDocument(id, Completing::Open));
        render(&a); // the hint: no console yet
        let kinds = [
            CompletionKind::Variable,
            CompletionKind::Function,
            CompletionKind::Method,
            CompletionKind::Module,
            CompletionKind::Class,
            CompletionKind::Column,
            CompletionKind::Keyword,
            CompletionKind::Parameter,
            CompletionKind::Other,
        ];
        let items: Vec<CompletionItem> = kinds
            .iter()
            .cycle()
            .take(12)
            .enumerate()
            .map(|(i, &kind)| CompletionItem {
                label: format!("name{i}"),
                kind,
                detail: (i % 2 == 0).then(|| "int".to_owned()),
                insert_text: None,
            })
            .collect();
        for line in [0, 30] {
            for tab in a.tabs.iter_mut().filter(|t| t.id == id) {
                if let TabContent::Document(doc) = &mut tab.content {
                    doc.completion = Some(CompletionPopup::of(items.clone(), line, 2));
                }
            }
            render(&a); // below the word near the top, above it lower down
        }
        for _ in 0..11 {
            let _task = a.update(Message::CompleteDocument(id, Completing::Down));
        }
        let _task = a.update(Message::CompleteDocument(id, Completing::Up));
        render(&a); // scrolled to the selection
        let _task = a.update(Message::CompleteDocument(id, Completing::Accept));
        assert!(
            a.document(id).is_some_and(|d| d.completion.is_none()),
            "accepted"
        );
    }

    #[test]
    fn renders_quick_documentation() {
        use crate::app::{QuickDocCard, TabContent};
        use dataworks_protocol::{DocItem, DocSection, Documentation, TextRange};
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("a.R");
        std::fs::write(&file, "x <- 1\n".repeat(200)).unwrap();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        let id = open_now(&mut a, file);
        let _task = a.update(Message::QuickDoc(id));
        render(&a); // the hint: no console yet
        let doc = |definition: &str, source: Option<&str>| Documentation {
            name: "mean".into(),
            range: TextRange::new(0, 4),
            definition: definition.into(),
            source: source.map(Into::into),
            summary: "Arithmetic Mean".into(),
            sections: vec![
                DocSection {
                    title: String::new(),
                    text: "Generic function.\n\nSecond paragraph.".into(),
                    items: Vec::new(),
                },
                DocSection {
                    title: "Arguments".into(),
                    text: String::new(),
                    items: vec![DocItem {
                        name: "x".into(),
                        text: "An R object.".into(),
                    }],
                },
            ],
        };
        let cards = [
            (doc("mean(x, ...)", Some("base")), 0),
            (doc("class Counter(iterable=None)", None), 30),
            (doc("module os", Some("os")), 120),
            (doc("trips: data.frame", None), 199),
            (doc("trips", None), 5),
        ];
        for (shown, line) in cards {
            for tab in a.tabs.iter_mut().filter(|t| t.id == id) {
                if let TabContent::Document(doc) = &mut tab.content {
                    doc.quick_doc = Some(QuickDocCard {
                        doc: Some(shown.clone()),
                        hint: None,
                        line,
                        column: 0,
                    });
                }
            }
            render(&a);
        }
        let _task = a.update(Message::CloseQuickDoc(id));
        assert!(
            a.document(id).is_some_and(|d| d.quick_doc.is_none()),
            "closed"
        );
    }

    /// SQL editors underline what the linter found and count it in the
    /// inspection widget, whose arrows step through the findings.
    #[test]
    fn renders_sql_problems() {
        use crate::app::SqlEvent;
        use dataworks_editor::Action;
        let d = tempfile::tempdir().unwrap();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        let _task = a.update(Message::Command(Command::NewConsole));
        let id = a.active.unwrap();
        let _task = a.update(Message::Sql(SqlEvent::Edit(id, Action::SelectAll)));
        let text = "SELECT 1\nWHERE a = NULL\n    AND b = 2";
        let _task = a.update(Message::Sql(SqlEvent::Edit(
            id,
            Action::Insert(text.into()),
        )));
        assert_eq!(a.problems_in(id).count(), 1, "found");
        let mut ui = Simulator::with_size(
            iced::Settings::default(),
            iced::Size::new(1100.0, 640.0),
            view(&a),
        );
        assert!(ui.find("1").is_ok(), "counted");
        let _snap = ui.snapshot(&a.tokens.iced_theme()).unwrap();
    }

    /// After a zoom, the editor says its new font size and offers a reset.
    #[test]
    fn zoom_shows_its_size_with_a_reset() {
        let d = workspace();
        std::fs::write(d.path().join("a.py"), "def f(x):\n    return x * 2\n").unwrap();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        a.motion = false;
        let _id = open_now(&mut a, d.path().join("a.py"));
        for _ in 0..3 {
            let _task = a.update(Message::Command(Command::IncreaseFontSize));
        }
        render_as(&a, "zoom");
        let settings = iced::Settings {
            default_font: fonts::UI,
            fonts: fonts::ALL.iter().map(|f| (*f).into()).collect(),
            ..iced::Settings::default()
        };
        let mut ui =
            Simulator::with_size(settings.clone(), iced::Size::new(1280.0, 800.0), view(&a));
        assert!(ui.find("Font size: 16 pt").is_ok());
        ui.click("Reset to 13 pt").unwrap();
        assert!(
            ui.into_messages()
                .any(|m| matches!(m, Message::Command(Command::ResetFontSize)))
        );
        let _task = a.update(Message::Command(Command::ResetFontSize));
        let mut ui = Simulator::with_size(settings, iced::Size::new(1280.0, 800.0), view(&a));
        assert!(ui.find("Font size: 13 pt").is_ok(), "still says the size");
        assert!(ui.find("Reset to 13 pt").is_err(), "nothing to reset");
    }

    /// A pinned tab shows a pin where others close; the preview tab is
    /// in italics; and its menu offers to pin or unpin.
    #[test]
    fn renders_pinned_and_preview_tabs() {
        use crate::app::TabEvent;
        let d = workspace();
        for n in ["fares.py", "trips.sql", "notes.md"] {
            std::fs::write(d.path().join(n), "x\n").unwrap();
        }
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        a.motion = false;
        let fares = open_now(&mut a, d.path().join("fares.py"));
        let _sql = open_now(&mut a, d.path().join("trips.sql"));
        let _task = a.update(Message::Tab(TabEvent::Pin(fares)));
        let _task = a.update(Message::Tab(TabEvent::TreeClick(d.path().join("notes.md"))));
        assert!(a.tabs[2].preview && a.tabs[0].pinned);
        let _task = a.update(Message::Menu(MenuEvent::Open(MenuTarget::Tab(fares))));
        render_as(&a, "tabs");
        let settings = iced::Settings {
            default_font: fonts::UI,
            fonts: fonts::ALL.iter().map(|f| (*f).into()).collect(),
            ..iced::Settings::default()
        };
        let mut ui = Simulator::with_size(settings, iced::Size::new(1280.0, 800.0), view(&a));
        assert!(ui.find("Unpin Tab").is_ok() && ui.find("Close All but Pinned").is_ok());
    }

    /// The Project tree with the keyboard: the selection lit with the
    /// accent and speed search marking what it found; then the Switcher.
    #[test]
    fn renders_tree_focus_and_the_switcher() {
        use crate::app::tests::{named, typed};
        use iced::keyboard::key::Named;
        let d = workspace();
        std::fs::create_dir(d.path().join("data")).unwrap();
        for n in ["fares.py", "trips.sql", "data/taxi.csv", "data/zones.csv"] {
            std::fs::write(d.path().join(n), "a\n1\n").unwrap();
        }
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            chrome: Some(Platform::Linux),
            ..Args::default()
        });
        a.motion = false;
        let _fares = open_now(&mut a, d.path().join("fares.py"));
        let _sql = open_now(&mut a, d.path().join("trips.sql"));
        let _task = a.update(Message::Key(crate::app::tests::chord_press('1', true)));
        let _task = a.update(named(Named::ArrowDown));
        for c in ["z", "o", "n"] {
            let _task = a.update(typed(c));
        }
        assert!(a.tree_focused() && a.keys.tree.search == "zon");
        render_as(&a, "tree-focus");
        let _task = a.update(named(Named::Escape));
        let _task = a.update(named(Named::Escape));
        render_as(&a, "tree-unfocused");
        let _task = a.update(Message::Command(Command::Switcher));
        assert!(a.keys.switcher.is_some());
        render_as(&a, "switcher");
        let settings = iced::Settings {
            default_font: fonts::UI,
            fonts: fonts::ALL.iter().map(|f| (*f).into()).collect(),
            ..iced::Settings::default()
        };
        let mut ui = Simulator::with_size(settings, iced::Size::new(1280.0, 800.0), view(&a));
        assert!(ui.find("Open Tabs").is_ok() && ui.find("Alt+1").is_ok());
    }

    /// Opens the menu for `target`, renders it, then chooses each item it
    /// offers in turn (reopening the menu first), rendering what follows.
    /// Items that start other programs are left out.
    fn choose_every_item(a: &mut App, target: &MenuTarget, name: &str) {
        use crate::app::MenuEvent;
        use dataworks_ui::menu::Entry;
        let open = |a: &mut App| {
            let _task = a.update(Message::Menu(MenuEvent::Pointer(iced::Point::new(
                400.0, 200.0,
            ))));
            let _task = a.update(Message::Menu(MenuEvent::Open(target.clone())));
        };
        open(a);
        render_as(a, name);
        let messages: Vec<Message> = a
            .menu_entries()
            .into_iter()
            .filter_map(|e| match e {
                Entry::Item(i) => i.on_press,
                Entry::Separator => None,
            })
            .filter(|m| {
                !matches!(
                    m,
                    Message::Menu(MenuEvent::Reveal(_))
                        | Message::Command(
                            Command::Run
                                | Command::RunCell
                                | Command::RunCellAndAdvance
                                | Command::RunSelection
                        )
                )
            })
            .collect();
        assert!(!messages.is_empty(), "{name} offers something");
        for m in messages {
            open(a);
            let _task = a.update(m);
            render(a);
            // Leave any prompt or popup the item opened.
            let _task = a.update(Message::Prompt(crate::app::PromptEvent::Cancel));
            let _task = a.update(Message::Menu(MenuEvent::Close));
        }
    }

    /// Every menu: the Project tree's, a tab's, the editor's and a grid's
    /// header and cell menus, each item chosen.
    #[test]
    fn every_menu_item_does_its_part() {
        use crate::app::tests::Prompt;
        use crate::app::{MenuEvent, PromptEvent};
        let (d, mut a, table) = crate::app::tests::ready();
        a.motion = false;
        std::fs::create_dir(d.path().join("sub")).unwrap();
        std::fs::write(d.path().join("a.py"), "# %% One\nx = 1\n# %% Two\ny = 2\n").unwrap();
        std::fs::write(d.path().join("q.sql"), "SELECT 1;\n").unwrap();
        let py = open_now(&mut a, d.path().join("a.py"));
        let sql = open_now(&mut a, d.path().join("q.sql"));
        let root = d.path().to_path_buf();
        // The grid's first: the tab menu closes tabs.
        for (target, name) in [
            (MenuTarget::Header(table, 1), "menu-header"),
            (MenuTarget::Cell(table, 2, 1), "menu-cell"),
            (MenuTarget::Tree(root.join("a.py")), "menu-tree-file"),
            (MenuTarget::Tree(root.join("sub")), "menu-tree-folder"),
            (MenuTarget::Tree(root.clone()), "menu-tree-root"),
            (MenuTarget::Editor(py), "menu-editor-py"),
            (MenuTarget::Editor(sql), "menu-editor-sql"),
            (MenuTarget::Tab(sql), "menu-tab"),
        ] {
            let _task = a.update(Message::Open(match &target {
                MenuTarget::Header(..) | MenuTarget::Cell(..) => root.join("t.csv"),
                _ => root.join("q.sql"),
            }));
            choose_every_item(&mut a, &target, name);
        }
        // A button's menu, flipped to line up with its right edge.
        let button =
            iced::Rectangle::new(iced::Point::new(1240.0, 40.0), iced::Size::new(26.0, 26.0));
        let _task = a.update(Message::Menu(MenuEvent::Below(button)));
        let _task = a.update(Message::Menu(MenuEvent::Open(MenuTarget::ToolWindow(
            Tool::Project,
        ))));
        render_as(&a, "menu-under-button");
        let _task = a.update(Message::Menu(MenuEvent::Close));
        // Prompts: a move, and a name that is taken.
        let ask = |a: &mut App, p| {
            let _task = a.update(Message::Menu(MenuEvent::Ask(p)));
        };
        ask(&mut a, Prompt::Move(root.join("a.py"), root.join("sub")));
        render_as(&a, "prompt-move");
        let _task = a.update(Message::Prompt(PromptEvent::Cancel));
        ask(&mut a, Prompt::NewFile(root));
        let _task = a.update(Message::Prompt(PromptEvent::Input("q.sql".into())));
        let _task = a.update(Message::Prompt(PromptEvent::Submit));
        assert!(a.menus.prompt.as_ref().is_some_and(|p| p.error.is_some()));
        render_as(&a, "prompt-error");
    }

    /// Recent Files, File Structure and Find in Files, in each state they
    /// show: filled, filtered, empty, and with matches or none.
    #[test]
    fn renders_the_navigation_popups() {
        use crate::app::NavEvent;
        let d = workspace();
        std::fs::write(
            d.path().join("fares.py"),
            "\"\"\"Fares.\"\"\"\n\n# %% Load\nTRIPS = 1\n\n\nclass Meter:\n    def tick(self):\n        return 1  # fare\n\n\ndef total(x):\n    return x\n",
        )
        .unwrap();
        std::fs::write(
            d.path().join("q.sql"),
            "WITH t AS (SELECT 1)\nCREATE TABLE fares AS SELECT * FROM t;\nCREATE VIEW v AS SELECT 1;\n",
        )
        .unwrap();
        std::fs::write(d.path().join("notes.md"), "# Notes\n\n## Fares\n").unwrap();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            chrome: Some(Platform::Linux),
            ..Args::default()
        });
        a.motion = false;
        let _task = a.update(Message::Command(Command::RecentFiles));
        render_as(&a, "nav-recent-empty");
        let _task = a.update(Message::Nav(NavEvent::Close));
        for name in ["notes.md", "q.sql", "fares.py"] {
            let _tab = open_now(&mut a, d.path().join(name));
        }
        let _task = a.update(Message::Command(Command::RecentFiles));
        render_as(&a, "nav-recent");
        let _task = a.update(Message::Nav(NavEvent::Input("q".into())));
        render_as(&a, "nav-recent-filtered");
        let _task = a.update(Message::Nav(NavEvent::Input("zzz".into())));
        render(&a);
        let _task = a.update(Message::Nav(NavEvent::Close));
        for name in ["fares.py", "q.sql", "notes.md"] {
            let _tab = open_now(&mut a, d.path().join(name));
            let _task = a.update(Message::Command(Command::FileStructure));
            render_as(&a, &format!("nav-structure-{name}"));
            let _task = a.update(Message::Nav(NavEvent::Input("zzz".into())));
            render(&a);
            let _task = a.update(Message::Nav(NavEvent::Close));
        }
        let _task = a.update(Message::Command(Command::FindInFiles));
        render_as(&a, "nav-find-reading");
        let files: Vec<_> = a
            .files
            .iter()
            .map(|f| (f.path.clone(), f.relative.clone()))
            .collect();
        let sources = std::sync::Arc::from(crate::textsearch::sources(&files, &[]));
        let _task = a.update(Message::Nav(NavEvent::Read(sources)));
        render(&a);
        let _task = a.update(Message::Nav(NavEvent::Input("fare".into())));
        assert_ne!(a.nav_items().len(), 0, "fare is found");
        render_as(&a, "nav-find");
        let _task = a.update(Message::Nav(NavEvent::Scrolled(30.0)));
        let _task = a.update(Message::Nav(NavEvent::MatchCase));
        render(&a);
        let _task = a.update(Message::Nav(NavEvent::Input("nothing here".into())));
        render(&a);
    }

    /// A split editor shows both groups and a divider; a dragged tab
    /// lights the edge it would split the editor at.
    #[test]
    fn renders_plots_in_the_python_console() {
        use crate::app::{ConsoleEntry, Plot, Session, SessionStatus};
        let d = workspace();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        a.motion = false;
        let _csv = open_now(&mut a, d.path().join("t.csv"));
        let _task = a.update(Message::Command(Command::Tool(Tool::Python)));
        a.layout.bottom = 420.0;
        let png = crate::app::plot::tests::png_of(1200, 560, png::ColorType::Rgb, &[53, 116, 240]);
        let plot = Plot::decode(png).unwrap();
        let id = plot.handle.id();
        let mut s = Session::new(crate::app::Lang::Python);
        s.status = SessionStatus::Ready;
        s.version = Some("3.13.1".into());
        s.push(ConsoleEntry::Input {
            title: "plots.py: People per borough".into(),
            code: "fig, ax = plt.subplots()\nax.bar(boroughs, people)".into(),
        });
        s.push(ConsoleEntry::Plot(plot));
        a.consoles.python = Some(s);
        render_as(&a, "python-plot");
        let _task = a.update(Message::Menu(MenuEvent::Open(MenuTarget::Plot(id))));
        let labels: Vec<String> = a
            .menu_entries()
            .iter()
            .filter_map(|e| match e {
                dataworks_ui::menu::Entry::Item(i) => Some(i.label.clone()),
                dataworks_ui::menu::Entry::Separator => None,
            })
            .collect();
        assert_eq!(labels, ["Save Image As…", "Clear Console"]);
        render_as(&a, "python-plot-menu");
    }

    /// The console with no session, starting, running, exited, a long
    /// input, output, a traceback and variables, frames among them.
    #[test]
    fn renders_the_python_console_states() {
        use crate::app::{ConsoleEntry, Session, SessionStatus};
        use dataworks_protocol::message::Variable;
        let d = workspace();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        a.motion = false;
        let _csv = open_now(&mut a, d.path().join("t.csv"));
        let _task = a.update(Message::Command(Command::Tool(Tool::Python)));
        a.layout.bottom = 420.0;
        render_as(&a, "python-none");
        let mut s = Session::new(crate::app::Lang::Python);
        render_as_with(&mut a, &mut s, "python-starting");
        s.status = SessionStatus::Ready;
        s.running = 1;
        let code: Vec<String> = (0..10).map(|i| format!("x{i} = {i}")).collect();
        s.push(ConsoleEntry::Input {
            title: "a.py: setup".into(),
            code: code.join("\n"),
        });
        s.push(ConsoleEntry::Input {
            title: "a.py: nine".into(),
            code: code[..9].join("\n"),
        });
        s.push(ConsoleEntry::Output {
            text: "hello\n".into(),
            error: false,
        });
        s.push(ConsoleEntry::Output {
            text: "careful\n".into(),
            error: true,
        });
        s.push(ConsoleEntry::Result("42".into()));
        s.push(ConsoleEntry::Error(vec![
            "Traceback (most recent call last):".into(),
            "  File \"a.py\", line 3, in <module>".into(),
            "ZeroDivisionError: division by zero".into(),
        ]));
        s.push(ConsoleEntry::Note("Restarted".into()));
        s.variables = vec![
            Variable {
                name: "df".into(),
                type_name: "polars.DataFrame".into(),
                summary: "3 × 2".into(),
                shape: vec![3, 2],
                is_frame: true,
            },
            Variable {
                name: "n".into(),
                type_name: "int".into(),
                summary: "42".into(),
                shape: Vec::new(),
                is_frame: false,
            },
        ];
        render_as_with(&mut a, &mut s, "python-running");
        s.running = 0;
        s.version = Some("3.13.1".into());
        render_as_with(&mut a, &mut s, "python-ready");
        s.status = SessionStatus::Exited;
        render_as_with(&mut a, &mut s, "python-exited");
    }

    /// A lint finding in the Problems list, and a SQL console's engine
    /// starting and failing, on Windows and macOS.
    #[test]
    fn renders_problems_and_console_states() {
        for platform in [Platform::Windows, Platform::MacOs] {
            let d = workspace();
            let mut a = app(Args {
                workspace: Some(d.path().into()),
                chrome: Some(platform),
                ..Args::default()
            });
            a.motion = false;
            let _task = a.update(Message::Command(Command::NewConsole));
            let id = a.active.unwrap();
            let _task = a.update(Message::Sql(crate::app::SqlEvent::Edit(
                id,
                dataworks_editor::Action::Insert("SELECT * FROM t WHERE x = NULL".into()),
            )));
            std::fs::create_dir(d.path().join("sub")).unwrap();
            let q = d.path().join("sub/q.sql");
            std::fs::write(&q, "SELECT 1 WHERE 1 = NULL;\nSELECT 2 WHERE 2 <> NULL;\n").unwrap();
            let qid = open_now(&mut a, q);
            let _task = a.update(Message::Command(Command::FindAction));
            let _task = a.update(Message::SearchClose);
            let _task = a.update(Message::Command(Command::Tool(Tool::Problems)));
            assert_eq!(a.lints.problems.len(), 3);
            render_as(&a, "problems-lint");
            let _task = a.update(Message::FoldProblems(qid));
            render_as(&a, "problems-folded");
            a.sql.failed = true;
            render_as(&a, "console-failed");
        }
    }

    /// Renders `s` as the console's session, then takes it back.
    fn render_as_with(a: &mut App, s: &mut crate::app::Session, name: &str) {
        a.consoles.python = Some(std::mem::replace(
            s,
            crate::app::Session::new(crate::app::Lang::Python),
        ));
        render_as(a, name);
        *s = a.consoles.python.take().unwrap();
    }

    #[test]
    fn renders_the_split_editor_and_drop_edges() {
        use crate::app::{SplitAxis, SplitEvent, TabEvent};
        let d = workspace();
        std::fs::write(
            d.path().join("fares.py"),
            "def fare(trip):\n    return trip.total\n",
        )
        .unwrap();
        std::fs::write(
            d.path().join("trips.sql"),
            "SELECT * FROM trips\nWHERE fare > 10;\n",
        )
        .unwrap();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        a.motion = false;
        let fares = open_now(&mut a, d.path().join("fares.py"));
        let _csv = open_now(&mut a, d.path().join("t.csv"));
        let sql = open_now(&mut a, d.path().join("trips.sql"));
        let _task = a.update(Message::Tab(TabEvent::Press(fares)));
        let enter = |z| Message::Tab(TabEvent::Split(SplitEvent::Enter(z)));
        let _task = a.update(enter(SplitAxis::Right));
        render_as(&a, "split-drop");
        let _task = a.update(Message::Tab(TabEvent::Release));
        assert!(a.editors.split.is_some());
        render_as(&a, "split");
        let _task = a.update(Message::Tab(TabEvent::Press(sql)));
        let _task = a.update(Message::Tab(TabEvent::Release));
        let _task = a.update(Message::Command(Command::SplitDown));
        render_as(&a, "split-down");
    }

    /// Pins a notification balloon's pixels and its place in the corner.
    #[test]
    fn balloon_matches_golden() {
        use crate::app::{Level, Notification};
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("demo");
        std::fs::create_dir(&root).unwrap();
        let mut a = app(Args {
            workspace: Some(root),
            chrome: Some(Platform::Linux),
            ..Args::default()
        });
        "~/demo".clone_into(&mut a.explorer.location);
        a.motion = false;
        let before = a.notifications.len();
        a.notifications.push(Notification {
            level: Level::Warning,
            title: "pixi environment is out of date".to_owned(),
            body: "pixi.lock was written for an older pixi.toml.".to_owned(),
            action: Some(("Show Packages", Command::Tool(Tool::Packages))),
        });
        a.announce(before);
        assert!(a.motions.balloon.is_some());
        let settings = iced::Settings {
            default_font: fonts::UI,
            fonts: fonts::ALL.iter().map(|f| (*f).into()).collect(),
            ..iced::Settings::default()
        };
        let mut ui = Simulator::with_size(settings, iced::Size::new(1100.0, 640.0), view(&a));
        let snap = ui.snapshot(&a.tokens.iced_theme()).unwrap();
        if let Some(dir) = std::env::var_os("DW_SNAPSHOT_DIR") {
            snap.matches_image(std::path::PathBuf::from(dir).join("balloon"))
                .unwrap();
        }
        if cfg!(target_os = "linux") {
            let golden =
                std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/snapshots/balloon");
            assert!(
                snap.matches_hash(golden).unwrap(),
                "balloon pixels changed (see tests/snapshots)"
            );
        }
        ui.click("Show Packages").unwrap();
        assert!(
            ui.into_messages().any(|m| matches!(
                m,
                Message::Balloon(crate::app::BalloonEvent::Act(Command::Tool(Tool::Packages)))
            )),
            "its action runs"
        );
    }

    /// Pins the SQL completion popup's pixels and placement under the word.
    /// Compared on Linux only; delete the file and rerun to accept a change.
    #[test]
    fn completion_popup_matches_golden() {
        use crate::app::{SqlEvent, start, state_dir};
        use dataworks_editor::Action;
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("demo");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join("trips.csv"), "id,fare,fee\n1,2.5,0.5\n").unwrap();
        let mut a = app(Args {
            workspace: Some(root.clone()),
            chrome: Some(Platform::Linux),
            ..Args::default()
        });
        // The temporary folder differs on every run.
        "~/demo".clone_into(&mut a.explorer.location);
        // Still frames only: the status bar's bar sweeps by the clock.
        a.motion = false;
        let started = start(&state_dir(Some(&root)), &[root.join("trips.csv")]);
        let _task = a.update(Message::Sql(SqlEvent::Started(started)));
        let _task = a.update(Message::Command(Command::Tool(Tool::Console)));
        let _task = a.update(Message::Command(Command::NewConsole));
        let id = a.active.unwrap();
        let _task = a.update(Message::Sql(SqlEvent::Edit(id, Action::SelectAll)));
        for ch in "SELECT *\nFROM trips\nWHERE f".chars() {
            let _task = a.update(Message::Sql(SqlEvent::Edit(
                id,
                Action::Insert(ch.to_string()),
            )));
        }
        let settings = iced::Settings {
            default_font: fonts::UI,
            fonts: fonts::ALL.iter().map(|f| (*f).into()).collect(),
            ..iced::Settings::default()
        };
        let mut ui = Simulator::with_size(settings, iced::Size::new(1100.0, 640.0), view(&a));
        let snap = ui.snapshot(&a.tokens.iced_theme()).unwrap();
        if let Some(dir) = std::env::var_os("DW_SNAPSHOT_DIR") {
            snap.matches_image(std::path::PathBuf::from(dir).join("completion"))
                .unwrap();
        }
        if cfg!(target_os = "linux") {
            let golden =
                std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/snapshots/completion");
            assert!(
                snap.matches_hash(golden).unwrap(),
                "completion pixels changed (see tests/snapshots)"
            );
        }
    }

    /// Pins the Search Everywhere popup's pixels (shadow, sections, rows).
    /// Compared on Linux only, like the widget goldens; delete the file and
    /// re-run to regenerate after an intentional change.
    #[test]
    fn search_popup_matches_golden() {
        let d = tempfile::tempdir().unwrap();
        // A fixed folder name: the project name is drawn in the toolbar.
        let root = d.path().join("demo");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join("trips.csv"), "id,fare\n1,2.5\n").unwrap();
        std::fs::write(root.join("totals.py"), "").unwrap();
        let mut a = app(Args {
            workspace: Some(root),
            chrome: Some(Platform::Linux),
            ..Args::default()
        });
        // The temporary folder differs on every run.
        "~/demo".clone_into(&mut a.explorer.location);
        // Still frames only: the status bar's bar sweeps by the clock.
        a.motion = false;
        // The console shows wall-clock timings; hide it.
        let _task = a.update(Message::Command(Command::Tool(Tool::Console)));
        let _task = a.update(Message::Command(Command::SearchEverywhere));
        let _task = a.update(Message::SearchInput("t".into()));
        let _task = a.update(Message::Frame(a.now + std::time::Duration::from_secs(1)));
        let settings = iced::Settings {
            default_font: fonts::UI,
            fonts: fonts::ALL.iter().map(|f| (*f).into()).collect(),
            ..iced::Settings::default()
        };
        let mut ui = Simulator::with_size(settings, iced::Size::new(1100.0, 640.0), view(&a));
        let snap = ui.snapshot(&a.tokens.iced_theme()).unwrap();
        if let Some(dir) = std::env::var_os("DW_SNAPSHOT_DIR") {
            snap.matches_image(std::path::PathBuf::from(dir).join("popup"))
                .unwrap();
        }
        if cfg!(target_os = "linux") {
            let golden =
                std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/snapshots/popup");
            assert!(
                snap.matches_hash(golden).unwrap(),
                "popup pixels changed (see tests/snapshots)"
            );
        }
    }

    /// Renders the whole window headlessly in every major state.
    /// Renders every state of the window with `platform`'s chrome and
    /// `theme`.
    fn render_states(platform: Platform, theme: &str) {
        let d = workspace();
        std::fs::write(
            d.path().join("pixi.toml"),
            "[workspace]\nname = \"w\"\nchannels = [\"conda-forge\"]\n[dependencies]\npython = \"3.13.*\"\n[pypi-dependencies]\nrich = \"*\"\n[feature.test.dependencies]\npytest = \"*\"\n",
        )
        .unwrap();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            chrome: Some(platform),
            theme: Some(theme.into()),
            ..Args::default()
        });
        render(&a); // welcome screen, empty inspector
        let id = open_now(&mut a, d.path().join("t.csv"));
        let _task = a.update(Message::SelectColumn(id, 0));
        render(&a); // profiling in progress
        profile_all(&mut a, id);
        a.log(crate::app::Level::Warning, "careful".into());
        a.log(crate::app::Level::Error, "something happened".into());
        for tool in [
            Tool::Database,
            Tool::Packages,
            Tool::Problems,
            Tool::Notifications,
        ] {
            let _task = a.update(Message::Command(Command::Tool(tool)));
        }
        let _task = a.update(Message::ToggleTable(d.path().join("t.csv")));
        let cols = crate::app::tests::index(&d);
        let _task = a.update(Message::Indexed(Ok(cols)));
        render(&a); // database, packages, problems, notifications
        for scope in Scope::ALL {
            let _task = a.update(Message::Command(Command::SearchEverywhere));
            let _task = a.update(Message::SearchScope(scope));
            render(&a); // popup, empty query
            let _task = a.update(Message::SearchInput("t".into()));
            render(&a); // popup with results
        }
        let _task = a.update(Message::SearchInput("zzzqqq".into()));
        render(&a); // popup, nothing found
        let _task = a.update(Message::SearchClose);
        for tool in [Tool::Terminal, Tool::Packages, Tool::Database] {
            let _task = a.update(Message::Command(Command::Tool(tool)));
        }
        open_now(&mut a, d.path().join("notes.md"));
        render(&a); // text preview, terminal, closed left tool
        open_now(&mut a, d.path().join("missing.csv"));
        render(&a); // failure
        let _task = a.update(Message::Open(d.path().join("loading.csv")));
        render(&a); // loading
        let _task = a.update(Message::Command(Command::HideAllTools));
        let _task = a.update(Message::TitleBar(
            dataworks_ui::titlebar::Action::ToggleMaximize,
        ));
        render(&a); // maximized, no tool windows
    }

    // One test per window chrome, run in parallel: rendering on the CPU is
    // slow on CI runners. Every theme renders with the Linux chrome.
    #[test]
    fn renders_every_state_linux() {
        for theme in ["dark", "light", "high-contrast-light"] {
            render_states(Platform::Linux, theme);
        }
    }

    #[test]
    fn renders_every_state_macos() {
        render_states(Platform::MacOs, "light");
    }

    #[test]
    fn renders_every_state_windows() {
        render_states(Platform::Windows, "dark");
    }

    #[test]
    fn renders_bare_workspaces() {
        // A workspace without pixi or git, and a broken manifest.
        let bare = tempfile::tempdir().unwrap();
        let mut a = app(Args {
            workspace: Some(bare.path().into()),
            ..Args::default()
        });
        let _task = a.update(Message::Command(Command::Tool(Tool::Packages)));
        render(&a);
        std::fs::write(bare.path().join("pixi.toml"), "[[[").unwrap();
        let mut a = app(Args {
            workspace: Some(bare.path().into()),
            ..Args::default()
        });
        let _task = a.update(Message::Command(Command::Tool(Tool::Packages)));
        let _task = a.update(Message::Command(Command::Tool(Tool::Database)));
        render(&a);
    }
}
