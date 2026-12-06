// SPDX-License-Identifier: Apache-2.0
//! The Clean tool window: actions on the selected column and the table,
//! the table's steps, and the SQL they make.

use dataworks_data::ColumnKind;
use dataworks_platform::Platform;
use dataworks_sql::recipe::Type;
use dataworks_ui::{Icon, Tokens, fonts, style};
use iced::widget::{Space, button, column, container, row, scrollable, text_input};
use iced::{Alignment, Color, Length, Padding};

use super::{El, INSET, TextSize, count, dialog_buttons, empty_state, fitted, icon_button, label};
use crate::app::{Action, App, CleanEvent, CleanForm, Entry, Message, TabId, Table};

/// Height of an action or step row.
const ROW: f32 = 28.0;
/// Side padding of a type button in the Convert form.
const TYPE_PAD: f32 = 8.0;

pub(super) fn clean(app: &App) -> El<'_> {
    let t = app.tokens;
    let Some((id, table)) = app.inspected() else {
        return empty_state(t, "Open a table to clean it");
    };
    if !table.filter.is_available() {
        return empty_state(t, "Query results can't be cleaned. Open a file instead.");
    }
    let column = table.selected.and_then(|i| table.dataset.columns().get(i));
    let form = app.clean.as_ref().filter(|f| f.table == id);
    let mut body = column![].spacing(18);
    body = body.push(match column {
        Some(c) => column![
            heading(t, &c.name, &c.dtype),
            section(
                t,
                "Column",
                actions(app, &Action::COLUMN, Some(c.kind), form)
            ),
        ]
        .spacing(16)
        .into(),
        None => El::from(label(
            "Click a column header to clean that column.",
            TextSize::Body,
            t.text_faint,
        )),
    });
    body = body.push(section(
        t,
        "Table",
        actions(app, &[Action::RemoveDuplicates], None, form),
    ));
    body = body.push(steps(t, id, table));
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
        iced::widget::text(name)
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
        .spacing(6)
        .into()
}

const fn action_icon(a: Action) -> Icon {
    match a {
        Action::Rename => Icon::Pencil,
        Action::Convert => Icon::Type,
        Action::Fill => Icon::PaintBucket,
        Action::Trim => Icon::Scissors,
        Action::Replace => Icon::Replace,
        Action::Split => Icon::Split,
        Action::RemoveEmpty => Icon::FilterX,
        Action::Remove => Icon::Trash,
        Action::RemoveDuplicates => Icon::CopyX,
    }
}

/// A list of action rows; the open form sits under its action. Text-only
/// actions are off for other kinds of columns.
fn actions<'a>(
    app: &App,
    list: &[Action],
    kind: Option<ColumnKind>,
    form: Option<&'a CleanForm>,
) -> El<'a> {
    let t = app.tokens;
    let mut col = column![].spacing(2);
    for &a in list {
        let enabled = !a.text_only() || kind == Some(ColumnKind::Text);
        let open = form.is_some_and(|f| f.action == a);
        col = col.push(action_row(t, a, enabled, open));
        if let Some(f) = form.filter(|_| open) {
            col = col.push(form_view(t, app.chrome.os, f));
        }
    }
    col.into()
}

fn action_row<'a>(t: Tokens, a: Action, enabled: bool, open: bool) -> El<'a> {
    let color = if enabled { t.text } else { t.text_faint };
    let content = row![
        action_icon(a)
            .view(14.0)
            .color(if enabled { t.text_dim } else { t.text_faint }),
        label(a.label(), TextSize::Body, color),
    ]
    .spacing(10)
    .align_y(Alignment::Center);
    let b = button(container(content).center_y(Length::Fill))
        .width(Length::Fill)
        .height(ROW)
        .padding([0.0, 8.0])
        .style(style::ghost(t, open));
    if enabled {
        b.on_press(Message::Clean(CleanEvent::Start(a))).into()
    } else {
        b.into()
    }
}

/// The values an action needs, with Add and Cancel.
fn form_view(t: Tokens, os: Platform, f: &CleanForm) -> El<'_> {
    let mut col = column![].spacing(10);
    if f.action == Action::Convert {
        let types = Type::ALL.iter().map(|&ty| {
            button(label(ty.label(), TextSize::Body, t.text))
                .width(Length::Fill)
                .padding([5.0, TYPE_PAD])
                .style(style::ghost(t, false))
                .on_press(Message::Clean(CleanEvent::Convert(ty)))
                .into()
        });
        col = col.push(column(types).spacing(2));
        col = col.push(
            container(label(
                "Values that don't convert become empty.",
                TextSize::Small,
                t.text_faint,
            ))
            .padding(Padding {
                left: TYPE_PAD,
                ..Padding::ZERO
            }),
        );
        col = col.push(row![
            Space::new().width(Length::Fill),
            form_button(t, "Cancel", CleanEvent::Cancel, false)
        ]);
    } else {
        for (i, (name, value)) in f.fields.iter().enumerate() {
            col = col.push(
                column![
                    label(*name, TextSize::Small, t.text_dim),
                    text_input("", value)
                        .on_input(move |s| Message::Clean(CleanEvent::Input(i, s)))
                        .on_submit(Message::Clean(CleanEvent::Submit))
                        .font(fonts::UI)
                        .size(fonts::BODY)
                        .padding([5.0, 8.0])
                        .style(style::search_field(t)),
                ]
                .spacing(4),
            );
        }
        if let Some(e) = &f.error {
            col = col.push(label(e.as_str(), TextSize::Small, t.danger));
        }
        col = col.push(dialog_buttons(
            os,
            form_button(t, "Add", CleanEvent::Submit, true),
            vec![form_button(t, "Cancel", CleanEvent::Cancel, false)],
        ));
    }
    // Values line up with the action's name: past the row's padding, its
    // icon and the gap after it. Type buttons have their own padding.
    let indent = 8.0 + 14.0 + 10.0;
    container(col)
        .padding(Padding {
            left: if f.action == Action::Convert {
                indent - TYPE_PAD
            } else {
                indent
            },
            right: 0.0,
            top: 6.0,
            bottom: 10.0,
        })
        .into()
}

fn form_button<'a>(t: Tokens, name: &'static str, event: CleanEvent, primary: bool) -> El<'a> {
    let b = button(label(
        name,
        TextSize::Small,
        if primary { Color::WHITE } else { t.text },
    ))
    .padding([3.0, 10.0])
    .on_press(Message::Clean(event));
    if primary {
        b.style(style::primary(t)).into()
    } else {
        b.style(style::secondary(t)).into()
    }
}

/// Step `n`: its number, what it does, a switch and a delete button.
fn step_row(t: Tokens, id: TabId, n: usize, e: &Entry) -> El<'_> {
    let color = if e.on { t.text } else { t.text_faint };
    row![
        container(label((n + 1).to_string(), TextSize::Small, t.text_faint).font(fonts::MONO))
            .width(18),
        container(fitted(e.step.describe(), TextSize::Body, color)).width(Length::Fill),
        icon_button(
            t,
            if e.on { Icon::Eye } else { Icon::EyeOff },
            24.0,
            Some(Message::Clean(CleanEvent::Toggle(id, n))),
        ),
        icon_button(
            t,
            Icon::Close,
            24.0,
            Some(Message::Clean(CleanEvent::Delete(id, n))),
        ),
    ]
    .spacing(4)
    .height(ROW)
    .align_y(Alignment::Center)
    .into()
}

/// The table's steps, each with a switch and a delete button, then the
/// SQL buttons.
fn steps(t: Tokens, id: TabId, table: &Table) -> El<'_> {
    let entries = &table.filter.steps;
    let title = row![
        label("Steps", TextSize::Small, t.text_dim),
        Space::new().width(Length::Fill),
        label(
            if entries.is_empty() {
                String::new()
            } else {
                count(entries.len(), "step", "steps")
            },
            TextSize::Small,
            t.text_faint
        ),
    ];
    if entries.is_empty() {
        return column![
            title,
            label(
                "Each action adds a step. The steps run in order and make one SQL query.",
                TextSize::Body,
                t.text_faint
            )
        ]
        .spacing(6)
        .into();
    }
    let rows = entries
        .iter()
        .enumerate()
        .map(|(n, e)| step_row(t, id, n, e));
    let sql = |name: &'static str, icon: Icon, event: CleanEvent| {
        button(
            row![
                icon.view(13.0).color(t.text_dim),
                label(name, TextSize::Small, t.text)
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([4.0, 10.0])
        .style(style::secondary(t))
        .on_press(Message::Clean(event))
    };
    let error = table
        .filter
        .error
        .as_deref()
        .and_then(|e| e.lines().next())
        .map(|e| label(e, TextSize::Small, t.danger).font(fonts::MONO));
    let mut col = column![title, column(rows).spacing(0)].spacing(6);
    if let Some(e) = error {
        col = col.push(e);
    }
    col.push(
        container(
            row![
                sql("Open as SQL", Icon::FileCode, CleanEvent::OpenSql(id)),
                sql("Copy SQL", Icon::Copy, CleanEvent::CopySql(id)),
            ]
            .spacing(8),
        )
        .padding(Padding {
            top: 6.0,
            ..Padding::ZERO
        }),
    )
    .into()
}
