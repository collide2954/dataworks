// SPDX-License-Identifier: Apache-2.0
//! The editor island: tabs and the active tab's content.

use std::sync::Arc;

use dataworks_platform::Platform;
use dataworks_sql::complete::ItemKind;
use dataworks_ui::grid::DataGrid;
use dataworks_ui::{Icon, Tokens, fonts, style};
use iced::keyboard::{Key, key::Named};
use iced::widget::text_editor::{self, Binding};
use iced::widget::{Space, button, column, container, row, text_input, tooltip::Position};
use iced::{Alignment, Color, Length, Padding, Theme};

use super::{El, INSET, TextSize, empty_state, hline, label, thousands, tip};
use crate::app::{
    App, Completing, Console, Document, FIND_INPUT, FilterEvent, FilterField, Find, FindEvent,
    Language, Message, REPLACE_INPUT, SqlEvent, Suggestions, Tab, TabContent, TabId, Table,
    console_editor_id,
};
use crate::keymap::{Chord, Command};
use crate::python_editor::Python as PythonHighlighter;
use crate::sql_editor;
use crate::tools::Tool;

/// Inner horizontal padding of a tab; the strip is inset so the first tab's
/// icon starts on the shared [`INSET`] line.
const TAB_PAD: f32 = 8.0;

/// Space above the first line of a console.
const EDITOR_PAD_TOP: f32 = 10.0;
/// Line height of a console, relative to its font size.
const LINE_HEIGHT: f32 = 1.4;
/// Width of the completion popup, its padding, and its rows' layout.
const SUGGESTIONS_WIDTH: f32 = 380.0;
const CARD_PAD: f32 = 4.0;
const ROW_PAD: f32 = 8.0;
const ICON_GAP: f32 = 8.0;

pub(super) fn editor(app: &App) -> El<'_> {
    let t = app.tokens;
    let Some(tab) = app.active_tab() else {
        return welcome(app);
    };
    let body: El<'_> = match &tab.content {
        TabContent::Loading => empty_state(t, "Loading…"),
        TabContent::Failed(e) => empty_state(t, format!("Cannot open file: {e}")),
        TabContent::Done(msg) => empty_state(t, msg.as_str()),
        TabContent::Document(doc) => match &app.find {
            Some(find) => column![
                find_bar(app, find),
                hline(t),
                document_view(app, tab.id, doc)
            ]
            .into(),
            None => document_view(app, tab.id, doc),
        },
        TabContent::Table(table) => column![
            filter_bar(t, tab.id, table),
            hline(t),
            grid(app, tab.id, table)
        ]
        .into(),
        TabContent::Console(c) => console_view(app, tab.id, c),
    };
    column![tab_strip(app), body].width(Length::Fill).into()
}

fn tab_strip(app: &App) -> El<'_> {
    let tabs = app.tabs.iter().map(|tab| {
        tab_button(
            app.tokens,
            tab,
            app.active == Some(tab.id),
            Message::SelectTab(tab.id),
            Message::CloseTab(tab.id),
        )
    });
    container(row(tabs).spacing(4).height(34).align_y(Alignment::Center))
        .width(Length::Fill)
        .padding([2.0, INSET - TAB_PAD])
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
    let format = dataworks_data::Format::from_path(&tab.path);
    let (icon, color) = match (&tab.content, format) {
        (TabContent::Console(_), _) => (Icon::Database, t.accent),
        (_, Some(f)) => (Icon::for_file(Some(f)), t.accent),
        (_, None) => (Icon::for_file(None), t.text_dim),
    };
    let close = button(Icon::Close.view(12.0))
        .padding(3)
        .style(style::ghost(t, false))
        .on_press(close);
    let inner = row![
        icon.view(14.0).color(color),
        label(&tab.title, TextSize::Body, t.text),
        close,
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .padding([0.0, TAB_PAD]);
    button(container(inner).center_y(Length::Fill))
        .height(28)
        .padding(0)
        .style(style::tab(t, active))
        .on_press(select)
        .into()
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
    .view(table.view)
    .selected(table.selected)
    .sort(table.filter.sort)
    .on_scroll(move |v| Message::Scrolled(id, v))
    .on_wheel(move |v| Message::Wheel(id, v))
    .scroll_target(Some(table.scroll.target()))
    .on_select(move |c| Message::SelectColumn(id, c))
    .rounded_bottom(style::RADIUS_ISLAND, t.bg_canvas);
    if table.filter.is_available() {
        grid.on_sort(move |c| Message::Filter(FilterEvent::Sort(id, c)))
            .into_element()
    } else {
        grid.into_element()
    }
}

/// A SQL console: a run button over the editor.
fn console_view<'a>(app: &'a App, id: TabId, console: &'a Console) -> El<'a> {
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
    let bar = row![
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
    .height(32);
    let settings = sql_editor::Settings {
        syntax: t.syntax(),
        tables: Arc::clone(&app.sql.tables),
    };
    let suggesting = console.completion.is_some();
    let editor = iced::widget::TextEditor::new(&console.editor)
        .id(console_editor_id(id))
        .on_action(move |a| Message::Sql(SqlEvent::Edit(id, a)))
        .font(fonts::MONO)
        .size(fonts::BODY)
        .padding([EDITOR_PAD_TOP, INSET])
        .line_height(LINE_HEIGHT)
        .height(Length::Fill)
        .key_binding(move |press| {
            let named = match &press.key {
                Key::Named(n) => Some(*n),
                _ => None,
            };
            let complete = |c| Some(Binding::Custom(Message::Sql(SqlEvent::Complete(id, c))));
            match named {
                Some(Named::Enter) if press.modifiers.command() => {
                    Some(Binding::Custom(Message::Sql(SqlEvent::Run(id))))
                }
                Some(Named::Space) if press.modifiers.control() => complete(Completing::Open),
                Some(Named::ArrowUp) if suggesting => complete(Completing::Up),
                Some(Named::ArrowDown) if suggesting => complete(Completing::Down),
                Some(Named::Enter | Named::Tab) if suggesting => complete(Completing::Accept),
                Some(Named::Escape) if suggesting => complete(Completing::Close),
                _ => Binding::from_key_press(press),
            }
        })
        .style(move |_: &Theme, _| text_editor::Style {
            background: Color::TRANSPARENT.into(),
            border: iced::Border::default(),
            placeholder: t.text_faint,
            value: t.text,
            selection: t.accent_soft,
        })
        .highlight_with::<sql_editor::Sql>(settings, sql_editor::format);
    let body: El<'a> = match &console.completion {
        Some(s) => iced::widget::stack![editor, suggestions(t, id, s)].into(),
        None => editor.into(),
    };
    column![bar, hline(t), body].into()
}

/// Rows of the completion popup shown at once.
const SUGGESTIONS_SHOWN: usize = 10;

/// The completion popup, placed under the word being completed.
fn suggestions(t: Tokens, id: TabId, s: &Suggestions) -> El<'_> {
    let first = s
        .selected
        .saturating_sub(SUGGESTIONS_SHOWN - 1)
        .min(s.items.len().saturating_sub(SUGGESTIONS_SHOWN));
    let rows = s
        .items
        .iter()
        .enumerate()
        .skip(first)
        .take(SUGGESTIONS_SHOWN)
        .map(|(i, item)| {
            let icon = match item.kind {
                ItemKind::Column(kind) => Icon::for_kind(kind),
                ItemKind::Table => Icon::Table,
                ItemKind::Keyword => Icon::Code,
            };
            button(
                row![
                    icon.view(fonts::BODY).color(t.text_faint),
                    label(item.label.as_str(), TextSize::Body, t.text).font(fonts::MONO),
                    Space::new().width(Length::Fill),
                    label(item.detail.as_str(), TextSize::Small, t.text_faint),
                ]
                .spacing(ICON_GAP)
                .align_y(Alignment::Center),
            )
            .padding([3.0, ROW_PAD])
            .width(Length::Fill)
            .style(style::ghost(t, i == s.selected))
            .on_press(Message::Sql(SqlEvent::Complete(id, Completing::Pick(i))))
            .into()
        });
    let card = container(column(rows).spacing(1))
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
    // The editor font is monospaced, so the word starts `column` advances in.
    // The popup is shifted left so the suggestion text lines up with it.
    #[expect(
        clippy::cast_precision_loss,
        reason = "line and column counts are small"
    )]
    let (column, line) = (s.column as f32, s.line as f32);
    let text_start = CARD_PAD + ROW_PAD + fonts::BODY + ICON_GAP;
    let x = INSET + column * fonts::MONO_ADVANCE * fonts::BODY - text_start;
    let y = EDITOR_PAD_TOP + (line + 1.0) * fonts::BODY * LINE_HEIGHT + 2.0;
    container(iced::widget::opaque(card))
        .padding(Padding {
            left: x.max(0.0),
            top: y,
            ..Padding::ZERO
        })
        .into()
}

/// The bar above a table: DataGrip-style `WHERE` and `ORDER BY` fields that
/// re-query its file, and the row count.
pub(super) fn filter_bar(t: Tokens, id: TabId, table: &Table) -> El<'_> {
    let f = &table.filter;
    let ds = &table.dataset;
    let summary = if f.running {
        "Filtering…".to_owned()
    } else if f.is_applied() {
        format!(
            "{} of {} rows",
            thousands(ds.row_count()),
            thousands(f.total)
        )
    } else {
        let columns = ds.columns().len();
        format!(
            "{} rows, {columns} {}",
            thousands(ds.row_count()),
            if columns == 1 { "column" } else { "columns" }
        )
    };
    let count = label(summary, TextSize::Small, t.text_dim);
    if !f.is_available() {
        return container(count)
            .height(32)
            .center_y(32)
            .padding([0.0, INSET])
            .into();
    }
    let field = |keyword: &'static str, value: &str, which: FilterField, share: u16| {
        row![
            label(keyword, TextSize::Small, t.syntax().keyword).font(fonts::MONO),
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
    let divider = container(Space::new().width(1).height(18)).style(style::divider(t));
    let bar = row![
        field("WHERE", &f.condition, FilterField::Condition, 3),
        divider,
        field("ORDER BY", &f.order, FilterField::Order, 2),
        count,
    ]
    .spacing(12)
    .align_y(Alignment::Center)
    .padding([0.0, INSET])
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

/// Find in file: the query, the match count, previous, next and close.
fn find_bar<'a>(app: &'a App, find: &'a Find) -> El<'a> {
    let t = app.tokens;
    let count = match (find.matches.len(), find.current) {
        _ if find.query.is_empty() => String::new(),
        (0, _) => "0 results".to_owned(),
        (n, Some(i)) => format!("{}/{n}", i + 1),
        (n, None) => format!("{n} results"),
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

/// An open text file, highlighted by language.
fn document_view<'a>(app: &'a App, id: TabId, doc: &'a Document) -> El<'a> {
    let t = app.tokens;
    let sql = doc.language == Language::Sql;
    let keymap = &app.keymap;
    let editor = iced::widget::TextEditor::new(&doc.editor)
        .id(crate::app::editor_id(id))
        .on_action(move |a| Message::Edit(id, a))
        .key_binding(move |press| match &press.key {
            Key::Named(Named::Enter) if sql && press.modifiers.command() => {
                Some(Binding::Custom(Message::Sql(SqlEvent::Run(id))))
            }
            // The IDE's own shortcuts (⌘D, Ctrl+/) never type into the file.
            _ if Chord::from_iced(&press.key, press.physical_key, press.modifiers)
                .is_some_and(|c| c.is_global() && keymap.command(c).is_some()) =>
            {
                None
            }
            _ => Binding::from_key_press(press),
        })
        .font(fonts::MONO)
        .size(fonts::BODY)
        .padding([EDITOR_PAD_TOP, INSET])
        .line_height(LINE_HEIGHT)
        .height(Length::Fill)
        .style(move |_: &Theme, _| text_editor::Style {
            background: Color::TRANSPARENT.into(),
            border: iced::Border::default(),
            placeholder: t.text_faint,
            value: t.text,
            selection: t.accent_soft,
        });
    match doc.language {
        Language::Python => editor
            .highlight_with::<PythonHighlighter>(t.syntax(), sql_editor::format)
            .into(),
        Language::Sql => editor
            .highlight_with::<sql_editor::Sql>(
                sql_editor::Settings {
                    syntax: t.syntax(),
                    tables: Arc::clone(&app.sql.tables),
                },
                sql_editor::format,
            )
            .into(),
        Language::Plain => editor.into(),
    }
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
