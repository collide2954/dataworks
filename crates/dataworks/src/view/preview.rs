// SPDX-License-Identifier: Apache-2.0
//! Hover preview cards: what a data file in the Project tree holds, and
//! what an editor tab shows.

use std::path::Path;

use dataworks_data::{ColumnKind, Format};
use dataworks_ui::{Tokens, fonts, style};
use iced::widget::{Column, column, container, row, tooltip};
use iced::{Alignment, Length};

use super::{El, TextSize, hline, label, thousands};
use crate::app::{App, FilePreview, Language, Tab, TabContent};

/// A card's width.
const WIDTH: f32 = 360.0;
/// Space inside a card.
const PAD: f32 = 12.0;
/// Columns a file's card lists.
const COLUMNS: usize = 8;
/// Columns of the first rows a file's card shows.
const HEAD_COLUMNS: usize = 4;
/// Characters of a value in the first rows.
const CELL_CHARS: usize = 10;

/// `content`, with `card` showing when the pointer rests on it, unless
/// hover previews are off.
pub(super) fn hover<'a>(
    app: &App,
    content: impl Into<El<'a>>,
    card: impl FnOnce() -> El<'a>,
    position: tooltip::Position,
) -> El<'a> {
    if !app.shown_settings().previews {
        return content.into();
    }
    tooltip(content, card(), position)
        .gap(6)
        .delay(crate::app::PREVIEW_DELAY)
        .snap_within_viewport(true)
        .into()
}

/// A card: `body` in the tooltip's box.
fn card(t: Tokens, body: Column<'_, crate::app::Message>) -> El<'_> {
    container(body.spacing(6))
        .padding(PAD)
        .width(WIDTH)
        .style(style::card(t))
        .into()
}

fn title(t: Tokens, s: &str) -> El<'_> {
    label(s, TextSize::Body, t.text)
        .font(fonts::UI_SEMIBOLD)
        .into()
}

fn fact<'a>(t: Tokens, s: String) -> El<'a> {
    label(s, TextSize::Small, t.text_dim).into()
}

/// A file size, the way file managers write it.
pub(crate) fn size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    #[allow(clippy::cast_precision_loss, reason = "a size for display")]
    let mut value = bytes as f64 / 1024.0;
    let mut unit = 0;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    let digits = usize::from(value < 10.0);
    format!("{value:.digits$} {}", UNITS[unit])
}

/// `s` cut to `n` characters, ending in `…` where it was cut.
fn cut(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        return s.to_owned();
    }
    let mut out: String = s.chars().take(n - 1).collect();
    out.push('…');
    out
}

/// The card of the data file at `path`: what it is, its columns and its
/// first rows, once read.
pub(super) fn file_card<'a>(app: &'a App, path: &'a Path, name: &'a str) -> El<'a> {
    let t = app.tokens;
    let format = Format::from_path(path).map_or_else(String::new, |f| f.to_string());
    let preview = app.previews.file(path);
    let facts = match preview {
        Some(Ok(p)) => format!(
            "{format}, {}, {} rows, {} columns",
            size(p.bytes),
            thousands(p.rows),
            p.columns.len()
        ),
        Some(Err(e)) => e.clone(),
        None => format,
    };
    let mut body = column![title(t, name), fact(t, facts)];
    // The columns: read with the preview, or from the index until then.
    let columns: Vec<(&str, &str, ColumnKind)> = match preview {
        Some(Ok(p)) => p
            .columns
            .iter()
            .map(|c| (c.name.as_str(), c.dtype.as_str(), c.kind))
            .collect(),
        _ => app
            .columns
            .iter()
            .filter(|c| c.path == path)
            .map(|c| (c.name.as_str(), c.dtype.as_str(), c.kind))
            .collect(),
    };
    if !columns.is_empty() {
        body = body.push(hline(t));
        for &(name, dtype, kind) in columns.iter().take(COLUMNS) {
            body = body.push(
                row![
                    label(name, TextSize::Small, t.text).width(Length::Fill),
                    label(dtype, TextSize::Small, t.kind_color(kind)),
                ]
                .align_y(Alignment::Center),
            );
        }
        if columns.len() > COLUMNS {
            let more = columns.len() - COLUMNS;
            body = body.push(label(
                format!("{more} more column{}", if more == 1 { "" } else { "s" }),
                TextSize::Small,
                t.text_faint,
            ));
        }
    }
    if let Some(Ok(p)) = preview
        && !p.head.is_empty()
    {
        body = body.push(hline(t)).push(head(t, p));
    }
    card(t, body)
}

/// The first rows of `p`, in a few columns of monospace text.
fn head<'a>(t: Tokens, p: &FilePreview) -> El<'a> {
    let shown = p.columns.len().min(HEAD_COLUMNS);
    let cell = |s: &str, color| {
        label(cut(s, CELL_CHARS), TextSize::Small, color)
            .font(fonts::MONO)
            .width(Length::FillPortion(1))
    };
    let names = p
        .columns
        .iter()
        .take(shown)
        .map(|c| cell(&c.name, t.text_faint).into());
    let mut rows = column![row(names).spacing(8)].spacing(2);
    for values in &p.head {
        let values = values
            .iter()
            .take(shown)
            .map(|v| cell(v, t.text_dim).into());
        rows = rows.push(row(values).spacing(8));
    }
    rows.into()
}

/// The card of an editor tab: where it is and what it shows.
pub(super) fn tab_card<'a>(app: &'a App, tab: &'a Tab) -> El<'a> {
    let t = app.tokens;
    let place = super::welcome::tilde(&tab.path);
    let mut body = column![title(t, &tab.title), fact(t, place)];
    let facts: Vec<String> = match &tab.content {
        TabContent::Document(doc) => {
            let language = match doc.language {
                Language::Python => "Python",
                Language::Sql => "SQL",
                Language::Plain => "Text",
            };
            let lines = doc.editor.line_count();
            vec![format!(
                "{language}, {} line{}, {}",
                thousands(lines as u64),
                if lines == 1 { "" } else { "s" },
                if doc.dirty {
                    "unsaved changes"
                } else {
                    "saved"
                }
            )]
        }
        TabContent::Console(_) => vec!["SQL console".to_owned()],
        TabContent::Table(table) => {
            let f = &table.filter;
            let d = &table.dataset;
            let format = d.format().map_or_else(String::new, |f| format!("{f}, "));
            let mut out = vec![format!(
                "{format}{}, {} rows, {} columns",
                size(d.byte_size()),
                thousands(d.row_count()),
                d.columns().len()
            )];
            let steps = f.steps.iter().filter(|s| s.on).count();
            if steps > 0 {
                out.push(format!(
                    "{steps} cleaning step{}",
                    if steps == 1 { "" } else { "s" }
                ));
            }
            if !f.condition.trim().is_empty() {
                out.push(format!("WHERE {}", f.condition.trim()));
            }
            if !f.order.trim().is_empty() {
                out.push(format!("ORDER BY {}", f.order.trim()));
            }
            out
        }
        TabContent::Failed(e) => vec![e.clone()],
        _ => Vec::new(),
    };
    for f in facts {
        body = body.push(fact(t, f));
    }
    card(t, body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_sizes() {
        assert_eq!(size(0), "0 B");
        assert_eq!(size(1023), "1023 B");
        assert_eq!(size(1536), "1.5 KB");
        assert_eq!(size(20 * 1024 * 1024), "20 MB");
        assert_eq!(size(u64::MAX), "16777216 TB");
    }

    #[test]
    fn cuts_values() {
        assert_eq!(cut("short", 14), "short");
        assert_eq!(cut("a much longer value", 8), "a much …");
    }
}
