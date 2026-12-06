// SPDX-License-Identifier: Apache-2.0
//! The split editor's two groups and the divider between them, and the
//! edges a dragged tab can be dropped on to split the editor.

use dataworks_ui::splitter::{Axis, Splitter};
use dataworks_ui::theme::with_alpha;
use dataworks_ui::{Tokens, style};
use iced::widget::{Space, column, container, mouse_area, responsive, row, stack};
use iced::{Border, Length, Theme};

use super::El;
use crate::app::{App, Group, Message, SplitAxis, SplitEvent, TabEvent};

/// The divider's thickness: room to grab, around a one-pixel line.
const DIVIDER: f32 = 5.0;
/// How much of the editor, in tenths, the drop edges take.
const EDGE: u16 = 3;

/// Two tab groups side by side or one above the other.
pub(super) fn groups(app: &App, axis: SplitAxis, ratio: f32) -> El<'_> {
    let t = app.tokens;
    responsive(move |size| {
        let right = axis == SplitAxis::Right;
        let total = if right { size.width } else { size.height };
        let first = ((total - DIVIDER) * ratio).max(0.0);
        let a = super::editor::group(app, Group::First);
        let b = super::editor::group(app, Group::Second);
        let line = divider(t, right, total);
        if right {
            row![container(a).width(first), line, b].into()
        } else {
            column![container(a).height(first), line, b].into()
        }
    })
    .into()
}

/// The line between the groups; dragging it moves it.
fn divider<'a>(t: Tokens, right: bool, total: f32) -> El<'a> {
    let total = total.max(1.0);
    let moved = move |px: f32| Message::Tab(TabEvent::Split(SplitEvent::Divider(px / total)));
    let done = Message::Tab(TabEvent::Split(SplitEvent::DividerDone));
    let (axis, line, holder) = if right {
        let line = container(Space::new()).width(1).height(Length::Fill);
        (
            Axis::Horizontal,
            line,
            container(Space::new()).width(DIVIDER).height(Length::Fill),
        )
    } else {
        let line = container(Space::new()).width(Length::Fill).height(1);
        (
            Axis::Vertical,
            line,
            container(Space::new()).width(Length::Fill).height(DIVIDER),
        )
    };
    let line = line.style(style::divider(t));
    let centered: El<'a> = if right {
        container(line).center_x(DIVIDER).into()
    } else {
        container(line).center_y(DIVIDER).into()
    };
    stack![
        holder,
        centered,
        Splitter::new(axis, DIVIDER, t, moved, done).into_element()
    ]
    .into()
}

/// `body` with the right and bottom edges a dragged tab is dropped on,
/// lit while the pointer is over one.
pub(super) fn drop_edges<'a>(app: &'a App, body: El<'a>) -> El<'a> {
    let t = app.tokens;
    let edge = |axis: SplitAxis| -> El<'a> {
        mouse_area(Space::new().width(Length::Fill).height(Length::Fill))
            .on_enter(Message::Tab(TabEvent::Split(SplitEvent::Enter(axis))))
            .on_exit(Message::Tab(TabEvent::Split(SplitEvent::Leave(axis))))
            .into()
    };
    let rest = 10 - EDGE;
    // The edges do not overlap: the bottom one stops where the right begins.
    let edges = row![
        column![
            Space::new().height(Length::FillPortion(rest)),
            container(edge(SplitAxis::Down)).height(Length::FillPortion(EDGE)),
        ]
        .width(Length::FillPortion(rest)),
        container(edge(SplitAxis::Right)).width(Length::FillPortion(EDGE)),
    ];
    let shade = || -> El<'a> {
        container(Space::new().width(Length::Fill).height(Length::Fill))
            .style(move |_: &Theme| container::Style {
                background: Some(with_alpha(t.accent, 0.14).into()),
                border: Border {
                    color: t.accent,
                    width: 1.0,
                    radius: style::RADIUS_SM.into(),
                },
                ..container::Style::default()
            })
            .padding(2)
            .into()
    };
    // Where the tab would go: the half of the editor it would take.
    let lit: El<'a> = match app.editors.zone {
        Some(SplitAxis::Right) => row![Space::new().width(Length::Fill), shade()].into(),
        Some(SplitAxis::Down) => column![Space::new().height(Length::Fill), shade()].into(),
        None => Space::new().into(),
    };
    stack![body, container(lit).padding(4), edges].into()
}
