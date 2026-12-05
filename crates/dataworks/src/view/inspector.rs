// SPDX-License-Identifier: Apache-2.0
//! The Column Inspector tool window: a profile of the selected column.

use dataworks_data::{ColumnKind, ColumnProfile, Stats, format_float};
use dataworks_ui::chart::Histogram;
use dataworks_ui::{Icon, Tokens, fonts, style};
use iced::widget::{Space, column, container, row, scrollable, text};
use iced::{Alignment, Length, Padding};

use super::{El, INSET, empty_state, label, thousands};
use crate::app::{App, Table};

pub(super) fn inspector(app: &App) -> El<'_> {
    let t = app.tokens;
    match app.active_table() {
        Some(table) => {
            #[allow(clippy::cast_possible_truncation, reason = "0..=1")]
            let growth = table.grow.value(app.now) as f32;
            table_inspector(t, table, growth)
        }
        None => empty_state(
            t,
            Icon::ChartColumn,
            "Nothing to inspect",
            "Open a dataset and click a column header to profile it.".to_owned(),
        ),
    }
}

/// `growth` (`0..=1`) scales every bar, so a fresh profile's charts grow in.
fn table_inspector<'a>(t: Tokens, table: &'a Table, growth: f32) -> El<'a> {
    let body: El<'a> = match (
        table.selected.and_then(|i| table.dataset.columns().get(i)),
        &table.profile,
    ) {
        (None, _) => column![
            Icon::ChartColumn.view(22.0).color(t.text_faint),
            label("Select a column", 13.0, t.text_dim).font(fonts::UI_MEDIUM),
            label(
                "Click any header to profile its values.",
                12.0,
                t.text_faint
            ),
        ]
        .spacing(8)
        .align_x(Alignment::Center)
        .padding([40, 20])
        .width(Length::Fill)
        .into(),
        (Some(c), None) => column![
            section_title(t, c.kind, &c.name, &c.dtype),
            label("Profiling…", 12.0, t.text_faint)
        ]
        .spacing(14)
        .into(),
        (Some(c), Some(p)) => profile_view(t, p, &c.dtype, growth),
    };
    container(scrollable(container(body).padding(Padding {
        left: INSET,
        right: INSET,
        top: 2.0,
        bottom: 14.0,
    })))
    .height(Length::Fill)
    .into()
}

fn section_title<'a>(t: Tokens, kind: ColumnKind, name: &'a str, dtype: &'a str) -> El<'a> {
    column![
        label("COLUMN", 10.5, t.text_faint).font(fonts::UI_SEMIBOLD),
        row![
            Icon::for_kind(kind).view(15.0).color(t.kind_color(kind)),
            text(name).font(fonts::UI_SEMIBOLD).size(16.0).color(t.text),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
        container(text(dtype).font(fonts::MONO).size(11.0))
            .padding([2, 7])
            .style(style::badge(t.kind_color(kind))),
    ]
    .spacing(6)
    .into()
}

fn profile_view<'a>(t: Tokens, p: &'a ColumnProfile, dtype: &'a str, growth: f32) -> El<'a> {
    let completeness = 1.0 - p.null_fraction();
    let mut col = column![
        section_title(t, p.kind, &p.name, dtype),
        stat_cards(t, p),
        meter(t, "Completeness", completeness, growth, t.success),
    ]
    .spacing(18);
    match &p.stats {
        Stats::Numeric {
            min,
            max,
            mean,
            std,
            median,
            histogram,
        } => {
            col = col.push(
                column![
                    label("DISTRIBUTION", 10.5, t.text_faint).font(fonts::UI_SEMIBOLD),
                    Histogram::new(histogram.counts.clone(), t.kind_color(p.kind), t.border)
                        .growth(growth)
                        .into_element(84.0),
                    row![
                        label(format_float(*min), 11.0, t.text_faint).font(fonts::MONO),
                        Space::new().width(Length::Fill),
                        label(format_float(*max), 11.0, t.text_faint).font(fonts::MONO),
                    ],
                ]
                .spacing(8),
            );
            col = col.push(kv_list(
                t,
                vec![
                    ("Mean", format_float(*mean)),
                    ("Median", format_float(*median)),
                    ("Std dev", format_float(*std)),
                    ("Min", format_float(*min)),
                    ("Max", format_float(*max)),
                ],
            ));
        }
        Stats::Categorical { top } => {
            let total = p.count.max(1);
            let bars = top.iter().map(|(v, n)| {
                #[allow(clippy::cast_precision_loss, reason = "a ratio for display")]
                let frac = *n as f32 / total as f32;
                top_value(t, v, *n, frac * growth, t.kind_color(p.kind))
            });
            col = col.push(
                column![label("MOST FREQUENT", 10.5, t.text_faint).font(fonts::UI_SEMIBOLD)]
                    .extend(bars)
                    .spacing(10),
            );
        }
        Stats::None => {}
    }
    col.into()
}

fn stat_cards<'a>(t: Tokens, p: &ColumnProfile) -> El<'a> {
    let card = |name: &'static str, value: String| -> El<'a> {
        container(
            column![
                label(name, 10.5, t.text_faint).font(fonts::UI_MEDIUM),
                text(value).font(fonts::MONO).size(12.5).color(t.text)
            ]
            .spacing(4),
        )
        .padding([8, 10])
        .width(Length::Fill)
        .style(style::card(t))
        .into()
    };
    row![
        card("Rows", thousands(p.count)),
        card("Nulls", thousands(p.nulls)),
        card(
            "Distinct",
            p.distinct.map_or_else(|| "—".to_owned(), thousands)
        ),
    ]
    .spacing(8)
    .into()
}

fn meter<'a>(
    t: Tokens,
    name: &'static str,
    fraction: f64,
    growth: f32,
    color: iced::Color,
) -> El<'a> {
    #[allow(clippy::cast_possible_truncation, reason = "a ratio for display")]
    let f = fraction.clamp(0.0, 1.0) as f32;
    column![
        row![
            label(name, 12.0, t.text_dim),
            Space::new().width(Length::Fill),
            label(format!("{:.1}%", f * 100.0), 12.0, t.text).font(fonts::MONO),
        ],
        bar(t, f * growth, color),
    ]
    .spacing(6)
    .into()
}

fn bar<'a>(t: Tokens, f: f32, color: iced::Color) -> El<'a> {
    let filled = (f * 1000.0).round();
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "0..=1000"
    )]
    let (a, b) = (filled as u16, (1000.0 - filled) as u16);
    container(row![
        container(Space::new())
            .width(Length::FillPortion(a.max(1)))
            .height(6)
            .style(move |_: &iced::Theme| {
                container::Style {
                    background: Some(color.into()),
                    border: iced::Border {
                        radius: 3.0.into(),
                        ..iced::Border::default()
                    },
                    ..container::Style::default()
                }
            }),
        Space::new().width(Length::FillPortion(b)),
    ])
    .style(move |_: &iced::Theme| container::Style {
        background: Some(t.bg_hover.into()),
        border: iced::Border {
            radius: 3.0.into(),
            ..iced::Border::default()
        },
        ..container::Style::default()
    })
    .into()
}

fn top_value(t: Tokens, v: &str, n: u64, frac: f32, color: iced::Color) -> El<'_> {
    column![
        row![
            label(v, 12.0, t.text).font(fonts::MONO),
            Space::new().width(Length::Fill),
            label(thousands(n), 11.5, t.text_dim).font(fonts::MONO),
        ],
        bar(t, frac, color),
    ]
    .spacing(5)
    .into()
}

fn kv_list<'a>(t: Tokens, items: Vec<(&'static str, String)>) -> El<'a> {
    column(items.into_iter().map(|(k, v)| {
        row![
            label(k, 12.0, t.text_dim),
            Space::new().width(Length::Fill),
            label(v, 12.0, t.text).font(fonts::MONO)
        ]
        .into()
    }))
    .spacing(8)
    .into()
}
