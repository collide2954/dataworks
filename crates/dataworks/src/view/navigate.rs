// SPDX-License-Identifier: Apache-2.0
//! The navigation popups: Recent Files, File Structure and Find in Files.
//! They share Search Everywhere's card: a title, a field that filters or
//! finds, and a list chosen with the arrow keys. Find in Files adds the
//! lines around the chosen match beneath.

use dataworks_ui::appear::{Anchor, appear};
use dataworks_ui::code::Palette;
use dataworks_ui::theme::with_alpha;
use dataworks_ui::{Icon, Tokens, fonts, style};
use iced::widget::{
    Space, button, column, container, mouse_area, opaque, rich_text, row, scrollable, span, text,
    text_input,
};
use iced::{Alignment, Border, Color, Font, Length, Padding, Shadow, Theme, Vector};

use super::{El, INSET, TextSize, hline, label, tip};
use crate::app::{
    App, Message, NAV_INPUT, NAV_LIST, NAV_LIST_HEIGHT, NAV_LIST_PAD, NAV_ROW, NavEvent, NavIcon,
    NavItem, Navigator, Preview,
};
use crate::structure::SymbolKind;

/// Distance from the window top, as Search Everywhere.
const TOP: f32 = 84.0;
/// Gap between the card edge and a row's highlight.
const ROW_MARGIN: f32 = 6.0;
/// Indent per nesting level in File Structure.
const INDENT: f32 = 16.0;
/// Lines shown either side of a match in Find in Files.
const AROUND: usize = 4;
/// Height of a preview line.
const PREVIEW_LINE: f32 = 19.0;

const fn width(kind: Navigator) -> f32 {
    match kind {
        Navigator::Recent => 560.0,
        Navigator::Structure => 600.0,
        Navigator::FindInFiles => 800.0,
    }
}

pub(super) fn popup(app: &App) -> El<'_> {
    let Some(p) = &app.nav.popup else {
        return Space::new().into();
    };
    let shown = app.overlay_shown();
    let t = app.tokens.faded(shown);
    let items = app.nav_items();
    let mut card = column![
        header(app, t),
        hline(t),
        input(t, p.kind, &p.query),
        hline(t),
        list(app, t, &items, p.selected),
    ];
    if p.kind == Navigator::FindInFiles
        && let Some(preview) = app.nav_preview(AROUND)
    {
        card = card.push(hline(t)).push(preview_view(t, preview));
    }
    let card = container(card)
        .width(width(p.kind))
        .style(move |_: &Theme| container::Style {
            background: Some(t.bg_raised.into()),
            border: Border {
                color: t.border,
                width: 1.0,
                radius: style::RADIUS_ISLAND.into(),
            },
            shadow: Shadow {
                color: Color::from_rgba(0.0, 0.0, 0.0, 0.3 * shown),
                offset: Vector::new(0.0, 6.0),
                blur_radius: 20.0,
            },
            ..container::Style::default()
        });
    let scrim = mouse_area(Space::new().width(Length::Fill).height(Length::Fill))
        .on_press(Message::Nav(NavEvent::Close));
    iced::widget::stack![
        scrim,
        container(opaque(appear(card, shown, Anchor::Top, None)))
            .center_x(Length::Fill)
            .padding(Padding {
                top: TOP,
                ..Padding::ZERO
            }),
    ]
    .into()
}

fn header(app: &App, t: Tokens) -> El<'_> {
    let Some(p) = &app.nav.popup else {
        return Space::new().into();
    };
    let title = label(p.kind.title(), TextSize::Body, t.text).font(fonts::UI_SEMIBOLD);
    let mut bar = row![title, Space::new().width(Length::Fill)]
        .spacing(10)
        .align_y(Alignment::Center)
        .height(36)
        .padding([0.0, INSET]);
    match p.kind {
        Navigator::Recent => {}
        Navigator::Structure => {
            let name = app
                .active_tab()
                .map_or_else(String::new, |tab| tab.title.clone());
            bar = bar.push(label(name, TextSize::Body, t.text_faint));
        }
        Navigator::FindInFiles => {
            let f = &p.found;
            let count = match (f.count, f.more) {
                (0, _) => String::new(),
                (n, true) => format!("{n}+ matches in {}+ files", f.files),
                (n, false) => format!(
                    "{} in {}",
                    super::count(n, "match", "matches"),
                    super::count(f.files, "file", "files")
                ),
            };
            let case = button(
                container(Icon::CaseSensitive.view(16.0).color(if p.match_case {
                    t.accent
                } else {
                    t.text_dim
                }))
                .center(22),
            )
            .padding(1)
            .style(style::ghost(t, p.match_case))
            .on_press(Message::Nav(NavEvent::MatchCase));
            bar = bar
                .push(label(count, TextSize::Body, t.text_faint))
                .push(tip(
                    t,
                    case,
                    "Match Case",
                    Some("Alt+C".to_owned()),
                    iced::widget::tooltip::Position::Bottom,
                ));
        }
    }
    bar.into()
}

fn input(t: Tokens, kind: Navigator, query: &str) -> El<'_> {
    let placeholder = match kind {
        Navigator::FindInFiles => "Text to find",
        Navigator::Recent | Navigator::Structure => "Type to filter",
    };
    text_input(placeholder, query)
        .id(NAV_INPUT)
        .on_input(|s| Message::Nav(NavEvent::Input(s)))
        .font(fonts::UI)
        .size(fonts::BODY)
        .padding([10.0, INSET])
        .icon(text_input::Icon {
            font: fonts::ICONS,
            code_point: Icon::Search.codepoint(),
            size: Some(fonts::BODY.into()),
            spacing: 10.0,
            side: text_input::Side::Left,
        })
        .style(move |_: &Theme, _| text_input::Style {
            background: Color::TRANSPARENT.into(),
            border: Border::default(),
            icon: t.text_faint,
            placeholder: t.text_faint,
            value: t.text,
            selection: t.accent_soft,
        })
        .into()
}

fn list<'a>(app: &'a App, t: Tokens, items: &[NavItem], selected: usize) -> El<'a> {
    let Some(p) = &app.nav.popup else {
        return Space::new().into();
    };
    if items.is_empty() {
        let message = match p.kind {
            Navigator::Recent => "No recent files",
            Navigator::Structure => "Nothing to show",
            Navigator::FindInFiles if p.query.is_empty() => "Type to find text in the project",
            Navigator::FindInFiles => "Nothing found",
        };
        return container(label(message, TextSize::Body, t.text_faint))
            .center_x(Length::Fill)
            .padding(28)
            .into();
    }
    let mono = p.kind == Navigator::FindInFiles;
    let rows = items
        .iter()
        .enumerate()
        .map(|(i, item)| item_row(t, item, i, i == selected, mono));
    container(dataworks_ui::smooth::wheel(
        scrollable(column(rows).spacing(0).padding([NAV_LIST_PAD, ROW_MARGIN]))
            .id(NAV_LIST)
            .on_scroll(|v| Message::Nav(NavEvent::Scrolled(v.absolute_offset().y)))
            .height(Length::Shrink),
    ))
    .max_height(NAV_LIST_HEIGHT)
    .into()
}

fn item_row<'a>(t: Tokens, item: &NavItem, index: usize, selected: bool, mono: bool) -> El<'a> {
    let font = if mono { fonts::MONO } else { fonts::UI };
    let title: El<'a> =
        if item.marks.iter().all(|m| m.end <= item.title.len()) && !item.marks.is_empty() {
            let parts: Vec<_> = segments(item.title.len(), &[], &item.marks)
                .into_iter()
                .map(|(range, _, marked)| {
                    let part = span::<(), Font>(item.title[range].to_owned()).color(t.text);
                    if marked {
                        part.background(with_alpha(t.warning, 0.32)).border(Border {
                            radius: 2.0.into(),
                            ..Border::default()
                        })
                    } else {
                        part
                    }
                })
                .collect();
            rich_text(parts)
                .font(font)
                .size(fonts::BODY)
                .wrapping(text::Wrapping::None)
                .into()
        } else {
            text(item.title.clone())
                .font(font)
                .size(fonts::BODY)
                .color(t.text)
                .wrapping(text::Wrapping::None)
                .into()
        };
    #[allow(clippy::cast_precision_loss, reason = "a few levels")]
    let indent = Space::new().width(item.depth as f32 * INDENT);
    let mut content = row![indent].spacing(8).align_y(Alignment::Center);
    if let Some(icon) = icon(t, &item.icon) {
        content = content.push(icon);
    }
    let content = content
        .push(container(title).clip(true))
        .push(
            label(item.detail.clone(), TextSize::Body, t.text_faint).wrapping(text::Wrapping::None),
        )
        .push(Space::new().width(Length::Fill))
        .push(
            label(item.trailing.clone(), TextSize::Body, t.text_faint)
                .wrapping(text::Wrapping::None),
        );
    button(container(content).center_y(Length::Fill).clip(true))
        .width(Length::Fill)
        .height(NAV_ROW)
        .padding([0.0, INSET - ROW_MARGIN])
        .style(move |_: &Theme, status| {
            let bg = if selected {
                Some(t.accent_soft)
            } else if matches!(status, button::Status::Hovered) {
                Some(t.bg_hover)
            } else {
                None
            };
            button::Style {
                background: bg.map(Into::into),
                text_color: t.text,
                border: Border {
                    radius: 6.0.into(),
                    ..Border::default()
                },
                ..button::Style::default()
            }
        })
        .on_press(Message::Nav(NavEvent::Pick(index)))
        .into()
}

/// A row's icon: a file's type, or a symbol's badge.
fn icon<'a>(t: Tokens, icon: &NavIcon) -> Option<El<'a>> {
    let s = t.syntax();
    let glyph = |i: Icon, color: Color| -> El<'a> {
        container(i.view(14.0).color(color)).center(16).into()
    };
    Some(match icon {
        NavIcon::File(path) => super::file_glyph(t, path, false, 14.0),
        NavIcon::Text => return None,
        NavIcon::Symbol(kind) => match kind {
            SymbolKind::Class => badge('c', s.kind),
            SymbolKind::Function => badge('f', s.function),
            SymbolKind::Method => badge('m', s.function),
            SymbolKind::Variable => badge('v', s.constant),
            SymbolKind::Cell => glyph(Icon::SquareCode, t.text_dim),
            SymbolKind::Statement => glyph(Icon::Code, s.keyword),
            SymbolKind::Table => glyph(Icon::Table, s.table),
            SymbolKind::View => glyph(Icon::Eye, s.table),
            SymbolKind::Cte => glyph(Icon::Layers, s.table),
            SymbolKind::Heading => glyph(Icon::Heading, t.text_dim),
        },
    })
}

/// The letter size in a symbol badge, smaller than any running text.
const BADGE_TEXT: f32 = 10.0;

/// A JetBrains-style symbol badge: a letter in a tinted circle.
fn badge<'a>(letter: char, color: Color) -> El<'a> {
    container(
        text(letter.to_string())
            .size(BADGE_TEXT)
            .font(fonts::UI_SEMIBOLD)
            .color(color)
            .line_height(1.0),
    )
    .center(16)
    .style(move |_: &Theme| container::Style {
        background: Some(with_alpha(color, 0.18).into()),
        border: Border {
            radius: 8.0.into(),
            ..Border::default()
        },
        ..container::Style::default()
    })
    .into()
}

/// The lines around the chosen match, numbered and colored as in the
/// editor, the match's line lit and the match marked.
fn preview_view<'a>(t: Tokens, preview: Preview) -> El<'a> {
    let palette = Palette::new(t);
    let digits = preview
        .lines
        .last()
        .map_or(1, |(n, _, _)| n.to_string().len());
    let rows = preview.lines.into_iter().map(|(n, line, spans)| {
        let current = n == preview.line;
        let number = text(format!("{n:>digits$}"))
            .font(fonts::MONO)
            .size(fonts::BODY)
            .color(t.text_faint);
        let marks = if current {
            preview.marks.as_slice()
        } else {
            &[]
        };
        let parts: Vec<_> = segments(line.len(), &spans, marks)
            .into_iter()
            .map(|(range, tag, marked)| {
                let color = tag.map_or(palette.text, |tag| palette.color(tag));
                let part = span::<(), Font>(line[range].to_owned()).color(color);
                if marked {
                    part.background(with_alpha(t.warning, 0.32))
                } else {
                    part
                }
            })
            .collect();
        let code = rich_text(parts)
            .font(fonts::MONO)
            .size(fonts::BODY)
            .wrapping(text::Wrapping::None);
        container(row![number, code].spacing(14).align_y(Alignment::Center))
            .height(PREVIEW_LINE)
            .width(Length::Fill)
            .padding([0.0, INSET])
            .clip(true)
            .style(move |_: &Theme| container::Style {
                background: current.then(|| t.bg_hover.into()),
                ..container::Style::default()
            })
            .into()
    });
    column![
        container(label(preview.file, TextSize::Small, t.text_faint)).padding(Padding {
            top: 6.0,
            bottom: 4.0,
            left: INSET,
            right: INSET,
        }),
        column(rows),
        Space::new().height(8),
    ]
    .into()
}

/// A line of `len` bytes cut where its colors or `marks` change: each
/// piece, its color tag if it has one, and whether it is marked.
fn segments(
    len: usize,
    spans: &[dataworks_lang::Span],
    marks: &[std::ops::Range<usize>],
) -> Vec<(std::ops::Range<usize>, Option<dataworks_lang::Tag>, bool)> {
    let mut cuts = vec![0, len];
    for s in spans {
        cuts.extend([s.range.start.min(len), s.range.end.min(len)]);
    }
    for m in marks {
        cuts.extend([m.start.min(len), m.end.min(len)]);
    }
    cuts.sort_unstable();
    cuts.dedup();
    cuts.windows(2)
        .map(|w| {
            let tag = spans
                .iter()
                .find(|s| s.range.start <= w[0] && w[1] <= s.range.end)
                .map(|s| s.tag);
            let marked = marks.iter().any(|m| m.start <= w[0] && w[1] <= m.end);
            (w[0]..w[1], tag, marked)
        })
        .collect()
}

#[cfg(test)]
#[allow(
    clippy::single_range_in_vec_init,
    reason = "a list of marks that holds one"
)]
mod tests {
    use super::*;
    use dataworks_lang::{Span, Tag};

    #[test]
    fn lines_are_cut_where_colors_and_the_mark_change() {
        let spans = [
            Span {
                range: 0..6,
                tag: Tag::Keyword,
            },
            Span {
                range: 9..14,
                tag: Tag::Type,
            },
        ];
        let got = segments(14, &spans, &[10..12]);
        assert_eq!(
            got,
            vec![
                (0..6, Some(Tag::Keyword), false),
                (6..9, None, false),
                (9..10, Some(Tag::Type), false),
                (10..12, Some(Tag::Type), true),
                (12..14, Some(Tag::Type), false),
            ]
        );
        assert_eq!(segments(0, &[], &[]), Vec::new());
        let two: Vec<_> = segments(9, &[], &[0..2, 5..7])
            .into_iter()
            .map(|(r, _, m)| (r, m))
            .collect();
        assert_eq!(
            two,
            vec![(0..2, true), (2..5, false), (5..7, true), (7..9, false)]
        );
    }
}
