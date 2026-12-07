// SPDX-License-Identifier: Apache-2.0
//! The editor island: tabs and the active tab's content.

use std::time::Duration;

use dataworks_editor::Editor;
use dataworks_platform::Platform;
use dataworks_sql::complete::ItemKind;
use dataworks_ui::code::{Binding, CodeEditor, Metrics, Palette, Press, cell_origin};
use dataworks_ui::grid::{DataGrid, Hit};
use dataworks_ui::rest::Rest;
use dataworks_ui::{Icon, Tokens, fonts, hover, style};
use iced::keyboard::{Key, key::Named};
use iced::widget::{Space, button, column, container, row, text, text_input, tooltip::Position};
use iced::{Alignment, Color, Length, Padding, Theme};

use super::{El, INSET, TextSize, count, empty_state, hline, label, thousands, tip};
use crate::app::CompletionPopup;
use crate::app::{
    App, ColumnsEvent, Completing, Console, ConsoleEvent, Document, FIND_INPUT, FilterEvent,
    FilterField, Find, FindEvent, Group, Language, MenuEvent, MenuTarget, Message, PreviewEvent,
    REPLACE_INPUT, SqlEvent, Suggestions, Tab, TabContent, TabEvent, TabId, Table,
    completion_kind_name, console_editor_id,
};
use crate::keymap::{Chord, Command, Keymap};
use crate::tools::Tool;
use dataworks_protocol::CompletionKind;

/// Inner horizontal padding of a tab; the strip is inset so the first tab's
/// icon starts on the shared [`INSET`] line.
const TAB_PAD: f32 = 8.0;

/// Below this width the WHERE / ORDER BY bar leaves out the row count.
const NARROW_BAR: f32 = 600.0;

/// Width of the completion popup, its padding, and its rows' layout.
const SUGGESTIONS_WIDTH: f32 = 380.0;
const CARD_PAD: f32 = 4.0;
const ROW_PAD: f32 = 8.0;
const ICON_GAP: f32 = 8.0;

pub(super) fn editor(app: &App) -> El<'_> {
    if app.active_tab().is_none() {
        return welcome(app);
    }
    let body = match app.editors.split {
        Some(split) => super::split::groups(app, split.axis, split.ratio),
        None => group(app, Group::First),
    };
    if app.zoom.hint_shown(app.now) {
        iced::widget::stack![body, zoom_hint(app)].into()
    } else {
        body
    }
}

/// One tab group: its tabs, then the content of the tab it shows. While a
/// tab is dragged in a whole editor, its right and bottom edges take the
/// drop that splits it.
pub(super) fn group(app: &App, group: Group) -> El<'_> {
    let t = app.tokens;
    let body = match app.shown_in(group).and_then(|id| app.tab(id)) {
        Some(tab) => content(app, tab),
        None => empty_state(t, "No tab"),
    };
    let body = if app.dragging_tab() && app.editors.split.is_none() {
        super::split::drop_edges(app, body)
    } else {
        body
    };
    column![tab_strip(app, group), body]
        .width(Length::Fill)
        .into()
}

/// How long a load runs before the tab says so: quicker loads would only
/// flash the words.
const LOADING_DELAY: Duration = Duration::from_millis(300);

/// Whether a loading tab says so yet.
pub(super) fn loading_shows(app: &App) -> bool {
    let since = app.motions.busy_since.unwrap_or(app.now);
    !app.motion || app.now.saturating_duration_since(since) >= LOADING_DELAY
}

/// What tab `tab` shows. The find bar sits over the document with the
/// focus.
/// `s` with a capital first letter, as a message on its own reads.
pub(super) fn sentence(s: &str) -> String {
    let mut chars = s.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

fn content<'a>(app: &'a App, tab: &'a Tab) -> El<'a> {
    let t = app.tokens;
    match &tab.content {
        TabContent::Loading if loading_shows(app) => empty_state(t, "Loading…"),
        TabContent::Loading => Space::new().width(Length::Fill).height(Length::Fill).into(),
        TabContent::Failed(e) => empty_state(t, sentence(e)),
        TabContent::Done(msg) => empty_state(t, msg.as_str()),
        TabContent::Document(doc) => {
            let view =
                super::with_menu(document_view(app, tab.id, doc), MenuTarget::Editor(tab.id));
            match &app.find {
                Some(find) if app.active == Some(tab.id) => {
                    column![find_bar(app, find), hline(t), view].into()
                }
                _ => view,
            }
        }
        TabContent::Table(table) => column![
            filter_bar(t, tab.id, table),
            hline(t),
            grid(app, tab.id, table)
        ]
        .into(),
        TabContent::Console(c) => {
            super::with_menu(console_view(app, tab.id, c), MenuTarget::Editor(tab.id))
        }
    }
}

/// The font size after a zoom, with a way back, in the editor's top-right
/// corner for a moment.
fn zoom_hint(app: &App) -> El<'_> {
    let t = app.tokens;
    let size = app.zoom.size();
    let mut body = row![label(
        format!("Font size: {size:.0} pt"),
        TextSize::Body,
        t.text
    )]
    .spacing(12)
    .align_y(Alignment::Center);
    if (size - crate::app::ZOOM_DEFAULT).abs() > f32::EPSILON {
        body = body.push(
            button(label(
                format!("Reset to {:.0} pt", crate::app::ZOOM_DEFAULT),
                TextSize::Body,
                t.accent,
            ))
            .padding(0)
            .style(|_: &Theme, _| button::Style::default())
            .on_press(Message::Command(Command::ResetFontSize)),
        );
    }
    container(container(body).padding([6, 10]).style(style::card(t)))
        .align_right(Length::Fill)
        .padding([8.0, INSET])
        .into()
}

/// Space between tabs.
const TAB_GAP: f32 = 4.0;
/// Room the Show Hidden Tabs button takes.
const MORE_TABS: f32 = 32.0;

fn tab_strip(app: &App, group: Group) -> El<'_> {
    iced::widget::responsive(move |size| tab_row(app, group, size.width))
        .height(38)
        .into()
}

/// The tabs of `group` that fit in `width`, then, if some do not, the ▾
/// that lists them, as JetBrains IDEs show hidden tabs.
fn tab_row(app: &App, group: Group, width: f32) -> El<'_> {
    let shown = app.shown_in(group);
    let tabs: Vec<&Tab> = app.tabs.iter().filter(|t| t.group == group).collect();
    let widths: Vec<f32> = tabs.iter().map(|tab| tab_width(&tab.title)).collect();
    let active = tabs.iter().position(|tab| Some(tab.id) == shown);
    let fit = fitting(&widths, active, width - 2.0 * (INSET - TAB_PAD));
    let hidden: Vec<TabId> = tabs
        .iter()
        .enumerate()
        .filter(|(i, _)| !fit.contains(i))
        .map(|(_, tab)| tab.id)
        .collect();
    let mut strip = row(tabs[fit].iter().map(|tab| {
        let tab_el = editor_tab(app, tab, shown == Some(tab.id));
        super::preview::hover(
            app,
            tab_el,
            || super::preview::tab_card(app, tab),
            Position::Bottom,
        )
    }))
    .spacing(TAB_GAP)
    .height(34)
    .align_y(Alignment::Center);
    if !hidden.is_empty() {
        strip = strip
            .push(Space::new().width(Length::Fill))
            .push(super::menu_button(
                app,
                Icon::ChevronDown,
                26.0,
                MenuTarget::HiddenTabs(hidden),
                "Show Hidden Tabs",
            ));
    }
    container(strip)
        .width(Length::Fill)
        .padding([2.0, INSET - TAB_PAD])
        .into()
}

/// About how wide the tab titled `title` is: its icon, title and close
/// button, the title at about 7 px a character, as menus reckon.
#[allow(clippy::cast_precision_loss, reason = "a few dozen characters")]
fn tab_width(title: &str) -> f32 {
    title.chars().count() as f32 * 7.0 + 2.0 * TAB_PAD + 14.0 + 8.0 + 8.0 + 18.0
}

/// Which tabs of `widths` fit in `room`: all if they do; otherwise as many
/// as fit beside the Show Hidden Tabs button, from the first, or ending at
/// the `active` one when it would be left out. The active tab always shows.
#[allow(clippy::cast_precision_loss, reason = "a few dozen tabs")]
fn fitting(widths: &[f32], active: Option<usize>, room: f32) -> std::ops::Range<usize> {
    let fits = |range: std::ops::Range<usize>, room: f32| {
        let gaps = range.len().saturating_sub(1) as f32;
        widths[range].iter().sum::<f32>() + TAB_GAP * gaps <= room
    };
    if fits(0..widths.len(), room) {
        return 0..widths.len();
    }
    let room = room - MORE_TABS;
    let mut end = 0;
    while end < widths.len() && fits(0..end + 1, room) {
        end += 1;
    }
    match active {
        Some(a) if a >= end => {
            let mut start = a;
            while start > 0 && fits(start - 1..a + 1, room) {
                start -= 1;
            }
            start..a + 1
        }
        _ => 0..end.max(active.map_or(0, |a| a + 1)),
    }
}

/// An editor tab: pressed to select and drag, double-clicked to keep a
/// preview or maximize the editor. A pinned tab shows a pin, which unpins
/// it, where others show a close button; a preview tab's title is italic.
fn editor_tab<'a>(app: &'a App, tab: &'a Tab, active: bool) -> El<'a> {
    let t = app.tokens;
    let id = tab.id;
    let console = matches!(tab.content, TabContent::Console(_));
    let icon = super::file_glyph(t, &tab.path, console, 14.0);
    let (glyph, act) = if tab.pinned {
        (Icon::Pin, Message::Tab(TabEvent::Unpin(id)))
    } else {
        (Icon::Close, Message::CloseTab(id))
    };
    let corner = hover::ghost(button(glyph.view(12.0)).padding(3), t, false, Some(act));
    let title = label(&tab.title, TextSize::Body, t.text);
    let title = if tab.preview {
        title.font(fonts::UI_ITALIC)
    } else {
        title
    };
    let inner = row![icon, title, corner]
        .spacing(8)
        .align_y(Alignment::Center)
        .padding([0.0, TAB_PAD]);
    // No press of its own: the mouse area around it selects and drags.
    let face = button(container(inner).center_y(Length::Fill))
        .height(28)
        .padding(0)
        .style(style::quiet_tab(t, active));
    let lit = if active {
        Color::TRANSPARENT
    } else {
        t.bg_hover
    };
    iced::widget::mouse_area(hover::fade(face, lit, style::RADIUS_SM))
        .on_press(Message::Tab(TabEvent::Press(id)))
        .on_double_click(Message::Tab(TabEvent::DoubleClick(id)))
        .on_enter(Message::Tab(TabEvent::Enter(id)))
        .on_right_press(Message::Menu(MenuEvent::Open(MenuTarget::Tab(id))))
        .on_middle_press(Message::CloseTab(id))
        .into()
}

/// A closable tab, for the editor and the Results tool window.
pub(super) fn tab_button(
    t: Tokens,
    tab: &Tab,
    active: bool,
    select: Message,
    close: Message,
) -> El<'_> {
    let console = matches!(tab.content, TabContent::Console(_));
    let icon = super::file_glyph(t, &tab.path, console, 14.0);
    let close = hover::ghost(
        button(Icon::Close.view(12.0)).padding(3),
        t,
        false,
        Some(close),
    );
    let inner = row![icon, label(&tab.title, TextSize::Body, t.text), close,]
        .spacing(8)
        .align_y(Alignment::Center)
        .padding([0.0, TAB_PAD]);
    hover::tab(
        button(container(inner).center_y(Length::Fill))
            .height(28)
            .padding(0),
        t,
        active,
        select,
    )
}

/// The data grid for `table`, shown by tab `id`.
pub(super) fn grid<'a>(app: &'a App, id: TabId, table: &'a Table) -> El<'a> {
    let t = app.tokens;
    let grid = DataGrid::new(
        table.dataset.columns(),
        &table.widths,
        table.dataset.row_count(),
        &table.page,
        t,
    )
    .order(&table.order)
    .frozen(table.frozen)
    .on_move(move |c, to| Message::Columns(id, ColumnsEvent::Move(c, to)))
    .view(table.view)
    .selected(table.selected)
    .cell(table.cell)
    .reveal(table.reveal)
    .on_cell(move |r, c| Message::SelectCell(id, r, c))
    .sort(table.filter.sort)
    .on_scroll(move |v| Message::Scrolled(id, v))
    .on_wheel(move |v| Message::Wheel(id, v))
    .scroll_target(Some(table.scroll.target()))
    .on_select(move |c| Message::SelectColumn(id, c))
    .on_context(move |hit| {
        let target = match hit {
            Hit::Header(c) => MenuTarget::Header(id, c),
            Hit::Cell(r, c) => MenuTarget::Cell(id, r, c),
            Hit::Gutter(r) => MenuTarget::Cell(id, r, table.selected.unwrap_or(0)),
            _ => return Message::Menu(MenuEvent::Close),
        };
        Message::Menu(MenuEvent::Open(target))
    })
    .rounded_bottom(style::RADIUS_ISLAND, t.bg_canvas);
    let grid = if table.filter.is_available() {
        grid.on_sort(move |c| Message::Filter(FilterEvent::Sort(id, c)))
    } else {
        grid
    };
    if !app.shown_settings().previews {
        return grid.into_element();
    }
    let grid = grid
        .on_hover(move |h| Message::Preview(PreviewEvent::Grid(id, h)))
        .into_element();
    let key = {
        use std::hash::{Hash, Hasher};
        let mut h = std::hash::DefaultHasher::new();
        (id, table.hover).hash(&mut h);
        h.finish()
    };
    Rest::new(
        grid,
        super::preview::grid_card(app, table),
        key,
        crate::app::PREVIEW_DELAY,
    )
    .into()
}

/// Over a SQL editor: Execute, and whether DuckDB is up.
fn sql_bar(app: &App, id: TabId) -> El<'_> {
    let t = app.tokens;
    let run_key = if app.platform() == Platform::MacOs {
        "⌘↩"
    } else {
        "Ctrl+Enter"
    };
    let run = tip(
        t,
        button(Icon::Play.view(14.0).color(t.success))
            .padding(6)
            .style(style::ghost(t, false))
            .on_press(Message::Sql(SqlEvent::Run(id))),
        "Execute",
        Some(run_key.to_owned()),
        Position::Bottom,
    );
    let status = if app.sql.is_ready() {
        "DuckDB"
    } else if app.sql.failed {
        "DuckDB is not available"
    } else {
        "Starting DuckDB…"
    };
    row![
        run,
        Space::new().width(Length::Fill),
        label(status, TextSize::Small, t.text_faint),
    ]
    .align_y(Alignment::Center)
    .padding(Padding {
        left: INSET - 6.0,
        right: INSET,
        top: 0.0,
        bottom: 0.0,
    })
    .height(32)
    .into()
}

/// A SQL console: a run button over the editor.
fn console_view<'a>(app: &'a App, id: TabId, console: &'a Console) -> El<'a> {
    let t = app.tokens;
    let bar = sql_bar(app, id);
    let suggesting = console.completion.is_some();
    let keymap = &app.keymap;
    let editor = CodeEditor::new(&console.editor, move |a| {
        Message::Sql(SqlEvent::Edit(id, a))
    })
    .motion(app.motion)
    .metrics(app.zoom.metrics())
    .on_zoom(Message::Zoom)
    .id(console_editor_id(id))
    .palette(&palette(t, Language::Sql))
    .height(Length::Fill)
    .key_binding(move |press| {
        let complete = |c| Binding::Custom(Message::Sql(SqlEvent::Complete(id, c)));
        match press.key {
            Key::Named(Named::Enter) if press.modifiers.command() => {
                Binding::Custom(Message::Sql(SqlEvent::Run(id)))
            }
            Key::Named(Named::Space) if press.modifiers.control() => complete(Completing::Open),
            Key::Named(Named::ArrowUp) if suggesting => complete(Completing::Up),
            Key::Named(Named::ArrowDown) if suggesting => complete(Completing::Down),
            Key::Named(Named::Enter | Named::Tab) if suggesting => complete(Completing::Accept),
            Key::Named(Named::Escape) if suggesting => complete(Completing::Close),
            _ if is_global(keymap, press) => Binding::Ignore,
            _ => Binding::Default,
        }
    });
    let body: El<'a> = match &console.completion {
        Some(s) => iced::widget::stack![
            sql_code(app, id, editor),
            suggestions(
                t,
                sql_popup(s),
                &console.editor,
                app.zoom.metrics(),
                move |i| { Message::Sql(SqlEvent::Complete(id, Completing::Pick(i))) }
            )
        ]
        .into(),
        None => sql_code(app, id, editor),
    };
    column![bar, hline(t), body].into()
}

/// Rows of the completion popup shown at once.
const SUGGESTIONS_SHOWN: usize = 10;

/// One candidate in a completion popup.
#[derive(Clone, Copy)]
struct Candidate<'a> {
    icon: Icon,
    label: &'a str,
    detail: &'a str,
}

/// Where a completion popup goes and what it holds.
#[derive(Clone)]
struct Popup<'a> {
    rows: Vec<Candidate<'a>>,
    selected: usize,
    /// Shown alone when there are no candidates.
    hint: Option<&'a str>,
    /// The start of the word being completed.
    line: usize,
    column: usize,
}

/// The SQL console's popup.
fn sql_popup(s: &Suggestions) -> Popup<'_> {
    Popup {
        rows: s
            .items
            .iter()
            .map(|item| Candidate {
                icon: match item.kind {
                    ItemKind::Column(kind) => Icon::for_kind(kind),
                    ItemKind::Table => Icon::Table,
                    ItemKind::Keyword => Icon::Code,
                },
                label: &item.label,
                detail: &item.detail,
            })
            .collect(),
        selected: s.selected,
        hint: None,
        line: s.line,
        column: s.column,
    }
}

/// A Python or R file's popup, from its console.
fn runtime_popup(p: &CompletionPopup) -> Popup<'_> {
    Popup {
        rows: p
            .items
            .iter()
            .map(|item| Candidate {
                icon: match item.kind {
                    CompletionKind::Variable => Icon::Variable,
                    CompletionKind::Function | CompletionKind::Method => Icon::SquareCode,
                    CompletionKind::Module => Icon::Package,
                    CompletionKind::Class => Icon::Box,
                    CompletionKind::Column => Icon::Table,
                    CompletionKind::Keyword => Icon::Code,
                    CompletionKind::Parameter => Icon::Type,
                    CompletionKind::Other => Icon::File,
                },
                label: &item.label,
                detail: item
                    .detail
                    .as_deref()
                    .unwrap_or_else(|| completion_kind_name(item.kind)),
            })
            .collect(),
        selected: p.selected,
        hint: p.hint.as_deref(),
        line: p.line,
        column: p.column,
    }
}

/// The completion popup, under the word being completed, or above it when
/// the editor has more room there.
fn suggestions<'a>(
    t: Tokens,
    popup: Popup<'a>,
    editor: &Editor,
    metrics: Metrics,
    pick: impl Fn(usize) -> Message + Copy + 'a,
) -> El<'a> {
    let (line, column) = (popup.line, popup.column);
    let shown = popup.rows.len().clamp(1, SUGGESTIONS_SHOWN);
    #[allow(clippy::cast_precision_loss, reason = "at most ten rows")]
    let height = shown as f32 * SUGGESTION_ROW + 2.0 * CARD_PAD;
    // Shifted left so the candidates line up with the word.
    let shift = CARD_PAD + ROW_PAD + fonts::BODY + ICON_GAP;
    floating(editor, metrics, (line, column), shift, height, move || {
        suggestion_card(t, popup.clone(), pick)
    })
}

/// A card at `line` and `column` of the editor, moved `shift` left: under
/// the line, or above it when the editor has more room there for a card
/// `height` tall.
fn floating<'a>(
    editor: &Editor,
    metrics: Metrics,
    (line, column): (usize, usize),
    shift: f32,
    height: f32,
    card: impl Fn() -> El<'a> + 'a,
) -> El<'a> {
    let origin = cell_origin(editor, metrics, line, column);
    let x = (origin.x - shift).max(0.0);
    let below = origin.y + metrics.line_height + 2.0;
    let above = origin.y - 2.0;
    iced::widget::responsive(move |size| {
        let card = card();
        if below + height <= size.height || size.height - below >= above {
            container(card)
                .padding(Padding {
                    left: x,
                    top: below,
                    ..Padding::ZERO
                })
                .into()
        } else {
            container(card)
                .padding(Padding {
                    left: x,
                    ..Padding::ZERO
                })
                .height(above.max(0.0))
                .align_y(iced::alignment::Vertical::Bottom)
                .into()
        }
    })
    .into()
}

/// The height of a candidate row, for placing the popup.
const SUGGESTION_ROW: f32 = 24.0;

/// The popup's card of candidates, or its hint.
fn suggestion_card<'a>(
    t: Tokens,
    popup: Popup<'a>,
    pick: impl Fn(usize) -> Message + 'a,
) -> El<'a> {
    let first = popup
        .selected
        .saturating_sub(SUGGESTIONS_SHOWN - 1)
        .min(popup.rows.len().saturating_sub(SUGGESTIONS_SHOWN));
    let selected = popup.selected;
    let rows: Vec<El<'a>> = popup
        .rows
        .into_iter()
        .enumerate()
        .skip(first)
        .take(SUGGESTIONS_SHOWN)
        .map(|(i, c)| {
            button(
                row![
                    c.icon.view(fonts::BODY).color(t.text_faint),
                    label(c.label, TextSize::Body, t.text).font(fonts::MONO),
                    Space::new().width(Length::Fill),
                    label(c.detail, TextSize::Small, t.text_faint),
                ]
                .spacing(ICON_GAP)
                .align_y(Alignment::Center),
            )
            .padding([3.0, ROW_PAD])
            .width(Length::Fill)
            .style(style::ghost(t, i == selected))
            .on_press(pick(i))
            .into()
        })
        .collect();
    let body: El<'a> = match popup.hint {
        Some(hint) if rows.is_empty() => container(label(hint, TextSize::Small, t.text_dim))
            .padding([4.0, ROW_PAD])
            .into(),
        _ => column(rows).spacing(1).into(),
    };
    let card = container(body)
        .width(SUGGESTIONS_WIDTH)
        .padding(CARD_PAD)
        .style(move |_: &Theme| container::Style {
            background: Some(t.bg_raised.into()),
            border: iced::Border {
                color: t.border,
                width: 1.0,
                radius: style::RADIUS_MD.into(),
            },
            shadow: iced::Shadow {
                color: Color::from_rgba(0.0, 0.0, 0.0, 0.3),
                offset: iced::Vector::new(0.0, 4.0),
                blur_radius: 12.0,
            },
            ..container::Style::default()
        });
    iced::widget::opaque(card)
}

/// The bar above a table: DataGrip-style `WHERE` and `ORDER BY` fields that
/// re-query its file, and the row count.
pub(super) fn filter_bar<'a>(t: Tokens, id: TabId, table: &'a Table) -> El<'a> {
    let f = &table.filter;
    let (summary, took) = bar_summary(table);
    let count = move || {
        row![
            label(summary.clone(), TextSize::Small, t.text_dim).wrapping(text::Wrapping::None),
            label(took.clone(), TextSize::Small, t.text_faint).wrapping(text::Wrapping::None),
        ]
        .spacing(8)
    };
    if !f.is_available() {
        return container(count())
            .height(32)
            .center_y(32)
            .padding([0.0, INSET])
            .into();
    }
    let field = move |keyword: &'static str, value: &'a str, which: FilterField, share: u16| {
        row![
            label(keyword, TextSize::Small, t.syntax().keyword)
                .font(fonts::MONO)
                .wrapping(text::Wrapping::None),
            text_input("", value)
                .on_input(move |s| Message::Filter(FilterEvent::Edit(id, which, s)))
                .on_submit(Message::Filter(FilterEvent::Apply(id)))
                .font(fonts::MONO)
                .size(fonts::BODY)
                .padding([4.0, 0.0])
                .style(move |_: &Theme, _| text_input::Style {
                    background: Color::TRANSPARENT.into(),
                    border: iced::Border::default(),
                    icon: t.text_faint,
                    placeholder: t.text_faint,
                    value: t.text,
                    selection: t.accent_soft,
                }),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .width(Length::FillPortion(share))
    };
    // A narrow grid, in a split editor, leaves the count to the status bar
    // and the tab's card so both fields keep room to type in.
    let bar = iced::widget::responsive(move |size| {
        let divider = container(Space::new().width(1).height(18)).style(style::divider(t));
        let mut bar = row![
            field("WHERE", &f.condition, FilterField::Condition, 3),
            divider,
            field("ORDER BY", &f.order, FilterField::Order, 2),
        ]
        .spacing(12)
        .align_y(Alignment::Center)
        .padding([0.0, INSET])
        .height(32);
        if size.width >= NARROW_BAR {
            bar = bar.push(count());
        }
        bar.into()
    })
    .height(32);
    match f.error.as_deref().and_then(|e| e.lines().next()) {
        Some(e) => column![
            bar,
            container(label(e, TextSize::Small, t.danger).font(fonts::MONO)).padding(Padding {
                left: INSET,
                right: INSET,
                top: 0.0,
                bottom: 8.0,
            })
        ]
        .into(),
        None => bar.into(),
    }
}

/// The grid bar's count of rows (and columns), and how long they took to
/// get, as DataGrip shows under a result.
fn bar_summary(table: &Table) -> (String, String) {
    let f = &table.filter;
    let ds = &table.dataset;
    let summary = if f.running {
        "Filtering…".to_owned()
    } else if f.is_applied() {
        format!(
            "{} of {}",
            thousands(ds.row_count()),
            count(f.total, "row", "rows")
        )
    } else {
        format!(
            "{}, {}",
            count(ds.row_count(), "row", "rows"),
            count(ds.columns().len(), "column", "columns")
        )
    };
    let took = table
        .took
        .filter(|_| !f.running)
        .map_or_else(String::new, duration);
    (summary, took)
}

/// A short duration as JetBrains IDEs write one: `41 ms`, `1.2 s`, `2 min 5 s`.
pub(super) fn duration(d: Duration) -> String {
    let ms = d.as_millis();
    if ms < 1000 {
        format!("{ms} ms")
    } else if ms < 60_000 {
        format!("{:.1} s", d.as_secs_f64())
    } else {
        format!("{} min {} s", ms / 60_000, ms % 60_000 / 1000)
    }
}

/// Find in file: the query, the match count, previous, next and close.
fn find_bar<'a>(app: &'a App, find: &'a Find) -> El<'a> {
    let t = app.tokens;
    let count = match (find.matches.len(), find.current) {
        _ if find.query.is_empty() => String::new(),
        (0, _) => "0 results".to_owned(),
        (n, Some(i)) => format!("{}/{n}", i + 1),
        (n, None) => count(n, "result", "results"),
    };
    let missing = find.matches.is_empty() && !find.query.is_empty();
    let shortcut = |c| app.keymap.shortcut(c);
    let action = |icon: Icon, message: Message, title: &'static str, key: Option<String>| {
        tip(
            t,
            button(icon.view(13.0).color(t.text_dim))
                .padding(4)
                .style(style::ghost(t, false))
                .on_press(message),
            title,
            key,
            Position::Bottom,
        )
    };
    let search = row![
        Icon::Search.view(13.0).color(t.text_faint),
        text_input("Find", &find.query)
            .id(FIND_INPUT)
            .on_input(|s| Message::Find(FindEvent::Input(s)))
            .on_submit(Message::Find(FindEvent::Next))
            .font(fonts::MONO)
            .size(fonts::BODY)
            .padding([4.0, 0.0])
            .width(Length::FillPortion(3))
            .style(move |_: &Theme, _| text_input::Style {
                background: Color::TRANSPARENT.into(),
                border: iced::Border::default(),
                icon: t.text_faint,
                placeholder: t.text_faint,
                value: if missing { t.danger } else { t.text },
                selection: t.accent_soft,
            }),
        container(label(count, TextSize::Small, t.text_dim)).width(Length::FillPortion(1)),
        match_case_toggle(app, find),
        action(
            Icon::ArrowUp,
            Message::Find(FindEvent::Previous),
            "Previous Occurrence",
            shortcut(Command::FindPrevious),
        ),
        action(
            Icon::ArrowDown,
            Message::Find(FindEvent::Next),
            "Next Occurrence",
            shortcut(Command::FindNext),
        ),
        action(Icon::Close, Message::Find(FindEvent::Close), "Close", None),
    ]
    .spacing(GAP_FIND)
    .align_y(Alignment::Center)
    .padding([0.0, INSET - 4.0])
    .height(32);
    match &find.replace {
        Some(with) => column![search, replace_row(app, with)].into(),
        None => search.into(),
    }
}

/// The find bar's Match Case toggle.
fn match_case_toggle<'a>(app: &'a App, find: &Find) -> El<'a> {
    let t = app.tokens;
    tip(
        t,
        button(label(
            "Aa",
            TextSize::Small,
            if find.match_case {
                t.accent
            } else {
                t.text_dim
            },
        ))
        .padding([2, 5])
        .style(style::ghost(t, find.match_case))
        .on_press(Message::Find(FindEvent::ToggleCase)),
        "Match Case",
        Some(
            if app.platform() == Platform::MacOs {
                "⌥C"
            } else {
                "Alt+C"
            }
            .to_owned(),
        ),
        Position::Bottom,
    )
}

/// The replace row under the find bar.
fn replace_row<'a>(app: &'a App, with: &'a str) -> El<'a> {
    let t = app.tokens;
    let action = |name: &'static str, message: Message| {
        button(label(name, TextSize::Small, t.text))
            .padding([3.0, 10.0])
            .style(style::secondary(t))
            .on_press(message)
    };
    row![
        Icon::ArrowUpDown.view(13.0).color(t.text_faint),
        text_input("Replace", with)
            .id(REPLACE_INPUT)
            .on_input(|s| Message::Find(FindEvent::ReplaceInput(s)))
            .on_submit(Message::Find(FindEvent::Replace))
            .font(fonts::MONO)
            .size(fonts::BODY)
            .padding([4.0, 0.0])
            .width(Length::Fill)
            .style(move |_: &Theme, _| text_input::Style {
                background: Color::TRANSPARENT.into(),
                border: iced::Border::default(),
                icon: t.text_faint,
                placeholder: t.text_faint,
                value: t.text,
                selection: t.accent_soft,
            }),
        action("Replace", Message::Find(FindEvent::Replace)),
        action("Replace All", Message::Find(FindEvent::ReplaceAll)),
    ]
    .spacing(GAP_FIND)
    .align_y(Alignment::Center)
    .padding([0.0, INSET - 4.0])
    .height(32)
    .into()
}

/// Spacing in the find bar.
const GAP_FIND: f32 = 6.0;

/// The editor's colors; in SQL, names in type position are tables.
fn palette(t: Tokens, language: Language) -> Palette {
    let mut palette = Palette::new(t);
    if language == Language::Sql {
        palette.syntax.kind = palette.syntax.table;
    }
    palette
}

/// Whether `press` is one of the IDE's own shortcuts (⌘D, Ctrl+/, Ctrl+Z),
/// which the app handles rather than the editor.
fn is_global(keymap: &Keymap, press: Press<'_>) -> bool {
    Chord::from_iced(press.key, press.physical, press.modifiers)
        .is_some_and(|c| c.is_global() && keymap.command(c).is_some())
}

/// An open text file, highlighted by language.
fn document_view<'a>(app: &'a App, id: TabId, doc: &'a Document) -> El<'a> {
    let sql = doc.language == Language::Sql;
    // Shift+Enter runs a cell only in files that have cells.
    let cells = !doc.cells.is_empty();
    // Completion from the console, in files of a console's language.
    let completes = crate::app::Lang::of(doc.language).is_some();
    let popup = doc.completion.as_ref();
    let suggesting = popup.is_some_and(|p| !p.items.is_empty());
    let hinting = popup.is_some();
    let documenting = doc.quick_doc.is_some();
    let keymap = &app.keymap;
    let mut editor = CodeEditor::new(&doc.editor, move |a| Message::Edit(id, a))
        .motion(app.motion)
        .metrics(app.zoom.metrics())
        .on_zoom(Message::Zoom)
        .id(crate::app::editor_id(id))
        .palette(&palette(app.tokens, doc.language))
        .height(Length::Fill)
        .key_binding(move |press| match press.key {
            Key::Named(Named::Enter) if sql && press.modifiers.command() => {
                Binding::Custom(Message::Sql(SqlEvent::Run(id)))
            }
            Key::Named(Named::Space) if completes && press.modifiers.control() => {
                Binding::Custom(Message::CompleteDocument(id, Completing::Open))
            }
            Key::Named(Named::ArrowUp) if suggesting => {
                Binding::Custom(Message::CompleteDocument(id, Completing::Up))
            }
            Key::Named(Named::ArrowDown) if suggesting => {
                Binding::Custom(Message::CompleteDocument(id, Completing::Down))
            }
            Key::Named(Named::Enter | Named::Tab) if suggesting => {
                Binding::Custom(Message::CompleteDocument(id, Completing::Accept))
            }
            Key::Named(Named::Escape) if hinting => {
                Binding::Custom(Message::CompleteDocument(id, Completing::Close))
            }
            Key::Named(Named::Escape) if documenting => Binding::Custom(Message::CloseQuickDoc(id)),
            Key::Character(c) if completes && c.as_str() == "q" && press.modifiers.control() => {
                Binding::Custom(Message::QuickDoc(id))
            }
            Key::Named(Named::Enter)
                if cells && press.modifiers.shift() && !press.modifiers.command() =>
            {
                Binding::Custom(Message::Command(Command::RunCellAndAdvance))
            }
            _ if is_global(keymap, press) => Binding::Ignore,
            _ => Binding::Default,
        });
    if let Some(find) = app.find.as_ref().filter(|f| f.tab == Some(id)) {
        editor = editor.found(
            find.matches
                .iter()
                .map(|m| doc.char_at(m.line, m.start)..doc.char_at(m.line, m.end))
                .collect(),
        );
    }
    if let Some(lang) = crate::app::Lang::of(doc.language) {
        // What the console's parser found, underlined.
        let problems = app.problems_in(id).map(|p| p.range.clone()).collect();
        editor = editor
            .cells(doc.cells.clone(), move |line| {
                Message::Console(lang, ConsoleEvent::RunCell(id, line))
            })
            .problems(problems);
    }
    if sql {
        column![
            sql_bar(app, id),
            hline(app.tokens),
            sql_code(app, id, editor)
        ]
        .into()
    } else {
        with_popups(app, id, doc, editor)
    }
}

/// A Python or R file's editor under its completion popup or its Quick
/// Documentation card.
fn with_popups<'a>(
    app: &'a App,
    id: TabId,
    doc: &'a Document,
    editor: CodeEditor<'a, Message>,
) -> El<'a> {
    if let Some(p) = &doc.completion {
        iced::widget::stack![
            editor,
            suggestions(
                app.tokens,
                runtime_popup(p),
                &doc.editor,
                app.zoom.metrics(),
                move |i| Message::CompleteDocument(id, Completing::Pick(i)),
            )
        ]
        .into()
    } else if let Some(card) = &doc.quick_doc {
        let t = app.tokens;
        // The definition line lines up with the name.
        let at = (card.line, card.column);
        let height = super::preview::DOC_BODY_HEIGHT + 80.0;
        let shown = floating(
            &doc.editor,
            app.zoom.metrics(),
            at,
            DOC_PAD,
            height,
            move || iced::widget::opaque(super::preview::documentation(t, card)),
        );
        iced::widget::stack![editor, shown].into()
    } else {
        editor.into()
    }
}

/// The padding before a Quick Documentation card's definition line.
const DOC_PAD: f32 = 12.0;

/// A SQL editor with its problems underlined, and the inspection widget
/// of JetBrains IDEs in its top-right corner.
fn sql_code<'a>(app: &'a App, id: TabId, editor: CodeEditor<'a, Message>) -> El<'a> {
    let problems: Vec<_> = app.problems_in(id).map(|p| p.range.clone()).collect();
    let count = problems.len();
    let editor = super::preview::code(app, id, editor.problems(problems));
    iced::widget::stack![
        editor,
        container(inspection(app, count))
            .align_right(Length::Fill)
            .padding(Padding {
                top: 4.0,
                right: 18.0,
                bottom: 0.0,
                left: 0.0,
            }),
    ]
    .into()
}

/// A check when the linter found nothing; otherwise the count, which opens
/// Problems, and arrows to step through the findings.
fn inspection(app: &App, count: usize) -> El<'_> {
    let t = app.tokens;
    if count == 0 {
        return container(Icon::Check.view(14.0).color(t.success))
            .center_x(24)
            .center_y(24)
            .into();
    }
    let summary = button(
        row![
            Icon::AlertTriangle.view(13.0).color(t.warning),
            label(count.to_string(), TextSize::Small, t.text_dim),
        ]
        .spacing(4)
        .align_y(Alignment::Center),
    )
    .height(24)
    .padding([0, 5])
    .style(style::ghost(t, false))
    .on_press(Message::Command(Command::Tool(Tool::Problems)));
    let step = |icon: Icon, command: Command| {
        tip(
            t,
            super::icon_button(t, icon, 20.0, Some(Message::Command(command))),
            command.label(),
            app.keymap.shortcut(command),
            Position::Bottom,
        )
    };
    row![
        summary,
        step(Icon::ChevronUp, Command::PreviousProblem),
        step(Icon::ChevronDown, Command::NextProblem),
    ]
    .spacing(1)
    .align_y(Alignment::Center)
    .into()
}

/// The empty editor: JetBrains-style shortcut hints.
fn welcome(app: &App) -> El<'_> {
    let t = app.tokens;
    let hints = [
        Command::SearchEverywhere,
        Command::GoToFile,
        Command::GoToColumn,
        Command::FindAction,
        Command::Tool(Tool::Project),
        Command::HideAllTools,
        Command::Help,
    ]
    .into_iter()
    .map(|c| {
        row![
            container(label(
                c.label().trim_end_matches('…'),
                TextSize::Body,
                t.text_dim
            ))
            .width(200)
            .align_right(200),
            label(
                app.keymap.shortcut(c).unwrap_or_default(),
                TextSize::Body,
                t.accent
            ),
        ]
        .spacing(16)
        .into()
    });
    container(column(hints).spacing(14).align_x(Alignment::Center))
        .center(Length::Fill)
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tabs_that_do_not_fit_are_hidden_but_the_active_one() {
        let w = [100.0; 5];
        let all = 5.0 * 100.0 + 4.0 * TAB_GAP;
        assert_eq!(fitting(&w, Some(4), all), 0..5, "all fit");
        let room = 3.0 * 100.0 + 2.0 * TAB_GAP + MORE_TABS;
        assert_eq!(fitting(&w, Some(1), room), 0..3, "from the first");
        assert_eq!(fitting(&w, Some(4), room), 2..5, "ending at the active one");
        assert_eq!(fitting(&w, None, room), 0..3);
        assert_eq!(
            fitting(&w, Some(0), 10.0),
            0..1,
            "too narrow: still the active one"
        );
        assert_eq!(fitting(&w, Some(3), 10.0), 3..4);
        assert_eq!(fitting(&[], None, 10.0), 0..0);
        assert!(tab_width("fares.py") > tab_width("a.py"));
    }
    use crate::app::tests::app;
    use crate::args::Args;

    #[test]
    fn messages_start_with_a_capital() {
        assert_eq!(sentence("cannot read t.csv"), "Cannot read t.csv");
        assert_eq!(sentence("élan"), "Élan");
        assert_eq!(sentence(""), "");
    }

    #[test]
    fn quick_loads_do_not_flash_loading() {
        let mut a = app(Args::default());
        a.motion = true;
        a.motions.busy_since = Some(a.now);
        assert!(!loading_shows(&a), "not at once");
        a.now += LOADING_DELAY;
        assert!(loading_shows(&a), "once it takes a while");
        a.motion = false;
        a.now -= LOADING_DELAY;
        assert!(loading_shows(&a), "at once, with motion reduced");
    }

    #[test]
    fn durations_read_as_in_jetbrains_ides() {
        assert_eq!(duration(Duration::from_millis(41)), "41 ms");
        assert_eq!(duration(Duration::from_millis(1240)), "1.2 s");
        assert_eq!(duration(Duration::from_secs(125)), "2 min 5 s");
    }
}
