// SPDX-License-Identifier: Apache-2.0
//! The editor island: tabs and the active tab's content.

use dataworks_data::Dataset;
use dataworks_ui::grid::DataGrid;
use dataworks_ui::{Icon, Tokens, fonts, style};
use iced::widget::{Space, button, column, container, row, scrollable, text};
use iced::{Alignment, Length, Padding};

use super::{El, INSET, hline, label, thousands};

/// Inner horizontal padding of a tab; the strip is inset so the first tab's
/// icon starts on the shared [`INSET`] line.
const TAB_PAD: f32 = 8.0;
use crate::app::{App, Message, Tab, TabContent, Table};
use crate::keymap::Command;
use crate::tools::Tool;

pub(super) fn editor(app: &App) -> El<'_> {
    let t = app.tokens;
    let Some(tab) = app.active_tab() else {
        return welcome(app);
    };
    let body: El<'_> = match &tab.content {
        TabContent::Loading => centered(
            t,
            Icon::Sparkles,
            "Loading…",
            tab.path.display().to_string(),
        ),
        TabContent::Failed(e) => centered(t, Icon::CircleAlert, "Could not open file", e.clone()),
        TabContent::Text(s) => text_preview(t, s),
        TabContent::Table(table) => table_view(app, table),
    };
    column![tab_strip(app), body].width(Length::Fill).into()
}

fn tab_strip(app: &App) -> El<'_> {
    let tabs = app.tabs.iter().map(|tab| tab_button(app, tab));
    container(row(tabs).spacing(4).height(34).align_y(Alignment::Center))
        .width(Length::Fill)
        .padding([2.0, INSET - TAB_PAD])
        .into()
}

fn tab_button<'a>(app: &'a App, tab: &'a Tab) -> El<'a> {
    let t = app.tokens;
    let active = app.active == Some(tab.id);
    let format = dataworks_data::Format::from_path(&tab.path);
    let close = button(Icon::Close.view(11.0))
        .padding(3)
        .style(style::ghost(t, false))
        .on_press(Message::CloseTab(tab.id));
    let inner = row![
        Icon::for_file(format)
            .view(13.0)
            .color(if active { t.accent } else { t.text_faint }),
        label(&tab.title, 12.5, if active { t.text } else { t.text_dim }).font(fonts::UI_MEDIUM),
        close,
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .padding([0.0, TAB_PAD]);
    button(container(inner).center_y(Length::Fill))
        .height(28)
        .padding(0)
        .style(style::tab(t, active))
        .on_press(Message::SelectTab(tab.id))
        .into()
}

fn table_view<'a>(app: &'a App, table: &'a Table) -> El<'a> {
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
    .on_scroll(Message::Scrolled)
    .on_wheel(Message::Wheel)
    .scroll_target(Some(table.scroll.target()))
    .on_select(Message::SelectColumn)
    .rounded_bottom(style::RADIUS_ISLAND, t.bg_canvas)
    .into_element();
    let main = column![toolbar(t, &table.dataset), hline(t), grid];
    main.width(Length::Fill).into()
}

fn toolbar(t: Tokens, ds: &Dataset) -> El<'_> {
    let format = ds
        .format()
        .map_or_else(|| "frame".to_owned(), |f| f.to_string());
    let mode = if ds.is_lazy() {
        "streamed from disk"
    } else {
        "in memory"
    };
    row![
        text(ds.name())
            .font(fonts::UI_SEMIBOLD)
            .size(14.0)
            .color(t.text),
        pill(t, format, t.accent),
        label(
            format!(
                "{} rows × {} columns",
                thousands(ds.row_count()),
                ds.columns().len()
            ),
            12.5,
            t.text_dim
        ),
        Space::new().width(Length::Fill),
        row![
            Icon::Cpu.view(12.0).color(t.text_faint),
            label(format!("Polars · {mode}"), 12.0, t.text_faint)
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    ]
    .spacing(12)
    .align_y(Alignment::Center)
    .padding([10.0, INSET])
    .into()
}

fn pill<'a>(t: Tokens, s: String, color: iced::Color) -> El<'a> {
    let _ = t;
    container(text(s).size(11.0).font(fonts::UI_SEMIBOLD))
        .padding([2, 8])
        .style(style::badge(color))
        .into()
}

fn text_preview(t: Tokens, s: &str) -> El<'_> {
    let lines = s.lines().enumerate().map(|(i, l)| {
        row![
            container(label((i + 1).to_string(), 12.0, t.text_faint).font(fonts::MONO))
                .width(44)
                .align_right(44),
            label(l, 12.5, t.text).font(fonts::MONO),
        ]
        .spacing(16)
        .into()
    });
    let banner = row![
        Icon::Code.view(12.0).color(t.text_faint),
        label(
            "Read-only preview · the DataWorks editor lands in milestone 2",
            11.5,
            t.text_faint
        ),
    ]
    .spacing(6)
    .align_y(Alignment::Center)
    .padding([8.0, INSET]);
    column![
        banner,
        hline(t),
        scrollable(column(lines).spacing(3).padding(Padding::from([12, 8]))).height(Length::Fill)
    ]
    .into()
}

fn centered<'a>(t: Tokens, icon: Icon, title: &'static str, detail: String) -> El<'a> {
    container(
        column![
            icon.view(28.0).color(t.text_faint),
            text(title)
                .font(fonts::UI_SEMIBOLD)
                .size(15.0)
                .color(t.text),
            label(detail, 12.5, t.text_dim),
        ]
        .spacing(10)
        .align_x(Alignment::Center),
    )
    .center(Length::Fill)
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
    ]
    .into_iter()
    .map(|c| {
        row![
            container(label(c.label().trim_end_matches('…'), 13.0, t.text_dim))
                .width(200)
                .align_right(200),
            label(app.keymap.shortcut(c).unwrap_or_default(), 13.0, t.accent),
        ]
        .spacing(16)
        .into()
    });
    container(column(hints).spacing(14).align_x(Alignment::Center))
        .center(Length::Fill)
        .into()
}
