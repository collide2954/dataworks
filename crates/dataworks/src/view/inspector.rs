// SPDX-License-Identifier: Apache-2.0
//! The Column Inspector tool window: a profile of the selected column.

use dataworks_data::{ColumnProfile, Stats, format_float};
use dataworks_ui::chart::Histogram;
use dataworks_ui::{Tokens, fonts};
use iced::widget::{Space, column, container, row, scrollable, text};
use iced::{Length, Padding};

use super::{El, INSET, TextSize, empty_state, label, thousands};
use crate::app::{App, Table};

pub(super) fn inspector(app: &App) -> El<'_> {
    let t = app.tokens;
    match app.inspected().map(|(_, table)| table) {
        Some(table) => {
            #[allow(clippy::cast_possible_truncation, reason = "0..=1")]
            let growth = table.grow.value(app.now) as f32;
            table_inspector(t, table, growth)
        }
        None => empty_state(t, "Open a table to inspect its columns"),
    }
}

/// `growth` (`0..=1`) scales every bar, so a fresh profile's charts grow in.
fn table_inspector<'a>(t: Tokens, table: &'a Table, growth: f32) -> El<'a> {
    let body: El<'a> = match (
        table.selected.and_then(|i| table.dataset.columns().get(i)),
        &table.profile,
    ) {
        (None, _) => return empty_state(t, "Click a column header to see its profile"),
        (Some(c), None) => column![
            heading(t, &c.name, &c.dtype),
            label("Profiling…", TextSize::Body, t.text_faint)
        ]
        .spacing(14)
        .into(),
        (Some(c), Some(p)) => profile_view(t, p, &c.dtype, growth),
    };
    container(dataworks_ui::smooth::wheel(scrollable(
        container(body).padding(Padding {
            left: INSET,
            right: INSET,
            top: 4.0,
            bottom: 14.0,
        }),
    )))
    .height(Length::Fill)
    .into()
}

fn heading<'a>(t: Tokens, name: &'a str, dtype: &'a str) -> El<'a> {
    column![
        text(name)
            .font(fonts::UI_SEMIBOLD)
            .size(fonts::BODY)
            .color(t.text),
        label(dtype, TextSize::Small, t.text_faint),
    ]
    .spacing(3)
    .into()
}

fn section<'a>(t: Tokens, title: &'static str, content: El<'a>) -> El<'a> {
    column![label(title, TextSize::Small, t.text_dim), content]
        .spacing(8)
        .into()
}

fn profile_view<'a>(t: Tokens, p: &'a ColumnProfile, dtype: &'a str, growth: f32) -> El<'a> {
    let nulls = format!("{} ({:.1}%)", thousands(p.nulls), p.null_fraction() * 100.0);
    let mut col = column![
        heading(t, &p.name, dtype),
        properties(
            t,
            vec![
                ("Rows", thousands(p.count)),
                ("Nulls", nulls),
                (
                    "Distinct",
                    p.distinct
                        .map_or_else(|| "Not counted".to_owned(), thousands)
                ),
            ],
        ),
    ]
    .spacing(16);
    match &p.stats {
        Stats::Numeric {
            min,
            max,
            mean,
            std,
            median,
            histogram,
        } => {
            col = col.push(section(
                t,
                "Distribution",
                Histogram::new(histogram.counts.clone(), t.accent, t.border)
                    .growth(growth)
                    .into_element(84.0),
            ));
            col = col.push(properties(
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
        Stats::Categorical { top } if all_unique(top) => {
            col = col.push(label("Every value is unique", TextSize::Body, t.text_dim));
        }
        Stats::Categorical { top } => {
            let total = p.count.max(1);
            let rows = top.iter().map(|(v, n)| {
                #[allow(clippy::cast_precision_loss, reason = "a ratio for display")]
                let frac = *n as f32 / total as f32;
                top_value(t, v, *n, frac * growth)
            });
            col = col.push(section(t, "Most frequent", column(rows).spacing(10).into()));
        }
        Stats::None => {}
    }
    col.into()
}

/// Whether the most frequent values each occur once, so listing them says
/// nothing.
fn all_unique(top: &[(String, u64)]) -> bool {
    top.iter().all(|(_, n)| *n <= 1)
}

fn bar<'a>(t: Tokens, f: f32) -> El<'a> {
    let filled = (f.clamp(0.0, 1.0) * 1000.0).round();
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "0..=1000"
    )]
    let (a, b) = (filled as u16, (1000.0 - filled) as u16);
    let fill = move |_: &iced::Theme| container::Style {
        background: Some(t.accent.into()),
        border: iced::Border {
            radius: 2.0.into(),
            ..iced::Border::default()
        },
        ..container::Style::default()
    };
    row![
        container(Space::new())
            .width(Length::FillPortion(a.max(1)))
            .height(4)
            .style(fill),
        Space::new().width(Length::FillPortion(b)),
    ]
    .into()
}

fn top_value(t: Tokens, v: &str, n: u64, frac: f32) -> El<'_> {
    column![
        row![
            label(v, TextSize::Body, t.text),
            Space::new().width(Length::Fill),
            label(thousands(n), TextSize::Body, t.text_dim),
        ],
        bar(t, frac),
    ]
    .spacing(5)
    .into()
}

/// Name/value rows, names dim on the left, values right-aligned.
fn properties<'a>(t: Tokens, items: Vec<(&'static str, String)>) -> El<'a> {
    column(items.into_iter().map(|(k, v)| {
        row![
            label(k, TextSize::Body, t.text_dim),
            Space::new().width(Length::Fill),
            label(v, TextSize::Body, t.text)
        ]
        .into()
    }))
    .spacing(8)
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unique_values_are_not_listed() {
        let top = |counts: &[u64]| -> Vec<(String, u64)> {
            counts.iter().map(|n| (n.to_string(), *n)).collect()
        };
        assert!(all_unique(&top(&[1, 1, 1])), "every value once");
        assert!(!all_unique(&top(&[2, 1])), "a repeated value");
        assert!(all_unique(&[]), "no values");
    }
}
