// SPDX-License-Identifier: Apache-2.0
//! The Python Console and R Console tool windows: what the session ran and
//! printed on the left, its variables on the right, as in JetBrains IDEs.

use dataworks_ui::{Icon, Tokens, fonts, style};
use iced::widget::image::FilterMethod;
use iced::widget::text::{Rich, Span};
use iced::widget::tooltip::Position;
use iced::widget::{
    Space, button, column, container, image, rich_text, row, scrollable, span, text,
};
use iced::{Alignment, Background, ContentFit, Length, Padding};

use super::{El, INSET, TextSize, empty_state, fitted, label, tip, with_menu};
use crate::app::{
    App, ConsoleEntry, ConsoleEvent, Lang, MenuTarget, Message, Plot, RunEvent, Session,
    SessionStatus,
};
use crate::keymap::Command;

/// Width of the variables pane.
const VARIABLES_WIDTH: f32 = 300.0;
/// Lines of run code shown in the transcript; the rest is summed up.
const CODE_LINES: usize = 8;

pub(super) fn console(app: &App, lang: Lang) -> El<'_> {
    let t = app.tokens;
    let Some(s) = app.consoles.get(lang) else {
        let file = match lang {
            Lang::Python => "a Python file",
            Lang::R => "an R file",
        };
        let hint = match app.keymap.shortcut(Command::RunCell) {
            Some(key) => format!("Run a # %% cell of {file} with {key}"),
            None => format!("Run a # %% cell of {file}"),
        };
        return empty_state(t, hint);
    };
    // The transcript's width, in characters, goes to the agent.
    let width =
        move |size: iced::Size| Message::Console(lang, ConsoleEvent::Width(columns(size.width)));
    let transcript = iced::widget::sensor(transcript(app, s))
        .on_show(width)
        .on_resize(width);
    column![
        bar(app, s),
        row![transcript, divider(t), variables(app, s),].height(Length::Fill),
    ]
    .spacing(4)
    .into()
}

/// Restart, interrupt and clear, then the version and what it is doing.
fn bar<'a>(app: &'a App, s: &'a Session) -> El<'a> {
    let t = app.tokens;
    let action = |icon: Icon, color, message: Option<Message>, name: &'static str| {
        tip(
            t,
            button(icon.view(13.0).color(color))
                .padding(4)
                .style(style::ghost(t, false))
                .on_press_maybe(message),
            name,
            None,
            Position::Bottom,
        )
    };
    let busy = s.is_busy();
    let (status, color) = match s.status {
        SessionStatus::Starting => ("Starting…", t.text_dim),
        SessionStatus::Ready if busy => ("Running…", t.accent),
        SessionStatus::Ready => ("Ready", t.text_faint),
        SessionStatus::Exited => ("Not running", t.text_faint),
    };
    let lang = s.lang;
    let name = s.version.as_deref().map_or_else(
        || lang.name().to_owned(),
        |v| format!("{} {v}", lang.name()),
    );
    row![
        action(
            Icon::RotateCcw,
            t.success,
            Some(Message::Console(lang, ConsoleEvent::Restart)),
            "Restart"
        ),
        action(
            Icon::CircleX,
            if busy { t.danger } else { t.text_faint },
            busy.then_some(Message::Console(lang, ConsoleEvent::Interrupt)),
            "Interrupt"
        ),
        action(
            Icon::Trash,
            t.text_dim,
            Some(Message::Console(lang, ConsoleEvent::Clear)),
            "Clear"
        ),
        label(name, TextSize::Body, t.text),
        label(status, TextSize::Small, color),
    ]
    .spacing(6)
    .align_y(Alignment::Center)
    .padding([0.0, INSET - 4.0])
    .into()
}

fn divider<'a>(t: Tokens) -> El<'a> {
    container(Space::new())
        .width(1)
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(t.border)),
            ..container::Style::default()
        })
        .into()
}

/// A line of code-font text.
/// The room the transcript's scrollbar takes.
const SCROLLBAR: f32 = 12.0;

/// How many characters of console text fit a transcript `width` wide; no
/// fewer than R's least `width`.
fn columns(width: f32) -> u32 {
    let room = width - 2.0 * INSET - SCROLLBAR;
    // A hair over, so a width that holds exactly n characters is not taken
    // for n - 1 by rounding.
    let n = (room / (TextSize::Small.px() * fonts::MONO_ADVANCE) + 1e-3).floor();
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to a small positive count"
    )]
    let n = n.clamp(10.0, 10_000.0) as u32;
    n
}

fn mono<'a>(s: impl text::IntoFragment<'a>, color: iced::Color) -> El<'a> {
    label(s, TextSize::Small, color).font(fonts::MONO).into()
}

fn transcript<'a>(app: &'a App, s: &'a Session) -> El<'a> {
    let t = app.tokens;
    let root = app.explorer.root.clone().unwrap_or_default();
    let mut lines: Vec<El<'a>> = Vec::new();
    for entry in &s.entries {
        match entry {
            ConsoleEntry::Input { title, code } => {
                lines.push(
                    container(
                        row![
                            Icon::Play.view(11.0).color(t.success),
                            label(title.as_str(), TextSize::Small, t.text_faint),
                        ]
                        .spacing(5)
                        .align_y(Alignment::Center),
                    )
                    .padding(Padding {
                        top: if lines.is_empty() { 0.0 } else { 8.0 },
                        ..Padding::ZERO
                    })
                    .into(),
                );
                let code_lines: Vec<&str> = code.trim_end().lines().collect();
                for l in code_lines.iter().take(CODE_LINES) {
                    lines.push(mono(*l, t.text_dim));
                }
                if code_lines.len() > CODE_LINES {
                    let more = code_lines.len() - CODE_LINES;
                    let text = if more == 1 {
                        "1 more line".to_owned()
                    } else {
                        format!("{more} more lines")
                    };
                    lines.push(label(text, TextSize::Small, t.text_faint).into());
                }
            }
            ConsoleEntry::Output { text, error } => {
                let color = if *error { t.danger } else { t.text };
                lines.extend(text.trim_end_matches('\n').lines().map(|l| mono(l, color)));
            }
            ConsoleEntry::Result(value) => {
                lines.extend(value.lines().map(|l| mono(l, t.text)));
            }
            ConsoleEntry::Plot(p) => lines.push(plot(p)),
            ConsoleEntry::Error(traceback) => {
                for l in traceback {
                    lines.push(traceback_line(t, l, &root));
                }
            }
            ConsoleEntry::Note(note) => {
                lines.push(label(note.as_str(), TextSize::Small, t.text_faint).into());
            }
        }
    }
    dataworks_ui::smooth::wheel(
        scrollable(column(lines).spacing(2).padding(Padding {
            left: INSET,
            right: INSET,
            top: 4.0,
            bottom: 10.0,
        }))
        .anchor_bottom()
        .height(Length::Fill)
        .width(Length::Fill),
    )
}

/// A plot at its size, narrower when the console is; right-click saves it.
fn plot(p: &Plot) -> El<'_> {
    let picture = image(p.handle.clone())
        .width(Length::Fill)
        .content_fit(ContentFit::Contain)
        .filter_method(FilterMethod::Linear);
    let framed = container(picture)
        .max_width(p.shown_width())
        .padding([4.0, 0.0]);
    with_menu(framed, MenuTarget::Plot(p.handle.id()))
}

/// A traceback line in red; a frame's file and line link to the code.
fn traceback_line<'a>(t: Tokens, l: &'a str, root: &std::path::Path) -> El<'a> {
    let Some((range, link)) = crate::app::source_link(l, root) else {
        return mono(l, t.danger);
    };
    let part = |r: std::ops::Range<usize>| -> Span<'a, crate::app::SourceLink> {
        span(&l[r]).color(t.danger)
    };
    let rich: Rich<'a, crate::app::SourceLink, Message> = rich_text([
        part(0..range.start),
        span(&l[range.clone()])
            .color(t.accent)
            .underline(true)
            .link(link),
        part(range.end..l.len()),
    ]);
    dataworks_ui::cursor::link(
        rich.size(TextSize::Small.px())
            .font(fonts::MONO)
            .on_link_click(|link| Message::Run(RunEvent::Open(link))),
    )
}

/// The session's variables: name, type and value; data frames open as
/// tables.
fn variables<'a>(app: &'a App, s: &'a Session) -> El<'a> {
    let t = app.tokens;
    let header = container(label("Variables", TextSize::Small, t.text_dim)).padding([0.0, 12.0]);
    if s.variables.is_empty() {
        return column![
            header,
            container(label("No variables", TextSize::Small, t.text_faint)).padding([6.0, 12.0])
        ]
        .width(VARIABLES_WIDTH)
        .into();
    }
    let rows = s.variables.iter().map(|v| {
        let icon = if v.is_frame {
            Icon::Table
        } else {
            Icon::Variable
        };
        let name = row![
            icon.view(13.0)
                .color(if v.is_frame { t.accent } else { t.text_faint }),
            label(v.name.as_str(), TextSize::Small, t.text).font(fonts::MONO),
            label(v.type_name.as_str(), TextSize::Small, t.text_faint),
        ]
        .spacing(6)
        .align_y(Alignment::Center);
        let content =
            column![name, fitted(v.summary.clone(), TextSize::Small, t.text_dim)].spacing(1);
        let row = button(content)
            .width(Length::Fill)
            .padding([4.0, 12.0])
            .style(style::ghost(t, false))
            .on_press_maybe(
                v.is_frame
                    .then(|| Message::Console(s.lang, ConsoleEvent::ViewFrame(v.name.clone()))),
            );
        if v.is_frame {
            tip(t, row, s.lang.view_frame(), None, Position::Left)
        } else {
            row.into()
        }
    });
    column![
        header,
        dataworks_ui::smooth::wheel(scrollable(column(rows).spacing(1)).height(Length::Fill))
    ]
    .spacing(4)
    .width(VARIABLES_WIDTH)
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_the_characters_a_line_holds() {
        // 7.2 px a character at 12 px; 40 px of insets and scrollbar.
        assert_eq!(columns(40.0 + 72.0 * 10.0), 100);
        assert_eq!(
            columns(40.0 + 72.0 * 10.0 - 1.0),
            99,
            "a part does not count"
        );
        assert_eq!(columns(0.0), 10, "never fewer than R's least");
    }
}
