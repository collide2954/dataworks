// SPDX-License-Identifier: Apache-2.0
//! Hover preview cards: what a data file in the Project tree holds, what
//! an editor tab shows, a column's summary, a cut-off cell's value, and the
//! tables and columns named in SQL.

use std::path::Path;

use dataworks_data::{ColumnKind, ColumnProfile, Format, Stats, format_float};
use dataworks_sql::complete::{TableInfo, Target};
use dataworks_ui::chart::Histogram;
use dataworks_ui::code::CodeEditor;
use dataworks_ui::grid::Hover;
use dataworks_ui::rest::Rest;
use dataworks_ui::{Tokens, fonts, style};
use iced::widget::{Column, column, container, row, tooltip};
use iced::{Alignment, Length};

use super::{El, TextSize, hline, label, thousands};
use crate::app::{
    App, FilePreview, Language, Message, PreviewEvent, Tab, TabContent, TabId, Table,
};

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
/// A cell card's width.
const VALUE_WIDTH: f32 = 480.0;
/// Characters of a value a cell card shows.
const VALUE_CHARS: usize = 2000;
/// Lines of a value a cell card shows.
const VALUE_LINES: usize = 24;
/// Most frequent values a column card lists.
const TOP_VALUES: usize = 3;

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

/// `editor`, the SQL editor of tab `id`, with cards for the tables and
/// columns it names, unless hover previews are off.
pub(super) fn code<'a>(app: &'a App, id: TabId, editor: CodeEditor<'a, Message>) -> El<'a> {
    if !app.shown_settings().previews {
        return editor.into();
    }
    let editor = editor.on_hover(move |w| Message::Preview(PreviewEvent::Code(id, w)));
    let word = app.previews.code.as_ref().filter(|(tab, _)| *tab == id);
    let card = word.and_then(|_| sql_card(app));
    let key = {
        use std::hash::{Hash, Hasher};
        let mut h = std::hash::DefaultHasher::new();
        word.hash(&mut h);
        card.is_some().hash(&mut h);
        h.finish()
    };
    Rest::new(editor, card, key, crate::app::PREVIEW_DELAY).into()
}

/// The card of the table or column the pointer rests on in a SQL editor.
fn sql_card(app: &App) -> Option<El<'_>> {
    let t = app.tokens;
    let (target, path) = app.code_target()?;
    match target {
        Target::Table(table) => {
            Some(path.map_or_else(|| table_card(t, table), |p| file_card(app, p, &table.name)))
        }
        Target::Column(table, c) => {
            let mut body = column![
                title(t, &c.name),
                label(&c.dtype, TextSize::Small, t.kind_color(c.kind())),
                fact(t, format!("In {}", table.name)),
            ];
            if let Some(summary_of) = path.and_then(|p| app.previews.column(p, &c.name)) {
                match summary_of {
                    Ok(p) => body = summary(t, body, p),
                    Err(e) => body = body.push(fact(t, e.clone())),
                }
            }
            Some(card(t, body))
        }
    }
}

/// The card of a table with no file behind it, in an attached database.
fn table_card(t: Tokens, table: &TableInfo) -> El<'_> {
    let name = table
        .database
        .as_ref()
        .map_or_else(|| table.name.clone(), |d| format!("{d}.{}", table.name));
    let count = table.columns.len();
    let body = column![
        label(name, TextSize::Body, t.text).font(fonts::UI_SEMIBOLD),
        fact(
            t,
            format!("{count} column{}", if count == 1 { "" } else { "s" })
        ),
    ];
    let columns = table
        .columns
        .iter()
        .map(|c| (c.name.as_str(), c.dtype.as_str(), c.kind()));
    card(t, column_list(t, body, columns.collect()))
}

/// `body` with a line, then `columns` (name, type, kind), the first few.
fn column_list<'a>(
    t: Tokens,
    mut body: Column<'a, Message>,
    columns: Vec<(&'a str, &'a str, ColumnKind)>,
) -> Column<'a, Message> {
    if columns.is_empty() {
        return body;
    }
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
    body
}

/// A card: `body` in the tooltip's box.
fn card(t: Tokens, body: Column<'_, Message>) -> El<'_> {
    card_of(t, body, WIDTH)
}

/// A card `width` wide.
fn card_of(t: Tokens, body: Column<'_, Message>, width: f32) -> El<'_> {
    container(body.spacing(6))
        .padding(PAD)
        .width(width)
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
    body = column_list(t, body, columns);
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

/// The card for what the pointer rests on in `table`'s grid, if any.
pub(super) fn grid_card<'a>(app: &App, table: &'a Table) -> Option<El<'a>> {
    let t = app.tokens;
    match table.hover? {
        Hover::Header(c) => {
            let column = table.dataset.columns().get(c)?;
            let mut body = column![
                title(t, &column.name),
                label(&column.dtype, TextSize::Small, t.kind_color(column.kind)),
            ];
            match table.summaries.get(c) {
                Some(Ok(p)) => body = summary(t, body, p),
                Some(Err(e)) => body = body.push(fact(t, e.clone())),
                None => {}
            }
            Some(card(t, body))
        }
        Hover::Cell(row, c) => {
            let column = table.dataset.columns().get(c)?;
            let value = table.page.row(row)?.get(c)?.as_deref()?;
            let shown = shown_value(value);
            let width = value_width(&shown);
            let body = column![
                title(t, &column.name),
                fact(t, format!("Row {}, {}", thousands(row + 1), column.dtype)),
                hline(t),
                label(shown, TextSize::Small, t.text).font(fonts::MONO),
            ];
            Some(card_of(t, body, width))
        }
    }
}

/// What a column card says about `p`: nulls, distinct values, and the range
/// or the most frequent values.
fn summary<'a>(
    t: Tokens,
    mut body: Column<'a, Message>,
    p: &'a ColumnProfile,
) -> Column<'a, Message> {
    let mut facts = vec![if p.nulls == 0 {
        "No nulls".to_owned()
    } else {
        format!(
            "{} null{} ({:.1}%)",
            thousands(p.nulls),
            if p.nulls == 1 { "" } else { "s" },
            p.null_fraction() * 100.0
        )
    }];
    if let Some(d) = p.distinct {
        facts.push(format!("{} distinct values", thousands(d)));
    }
    match &p.stats {
        Stats::Numeric {
            min,
            max,
            mean,
            median,
            histogram,
            ..
        } => {
            facts.push(format!(
                "From {} to {}",
                format_float(*min),
                format_float(*max)
            ));
            facts.push(format!(
                "Mean {}, median {}",
                format_float(*mean),
                format_float(*median)
            ));
            for f in facts.drain(..) {
                body = body.push(fact(t, f));
            }
            body = body.push(
                Histogram::new(histogram.counts.clone(), t.accent, t.border).into_element(48.0),
            );
        }
        Stats::Categorical { top } if top.iter().any(|(_, n)| *n > 1) => {
            for f in facts.drain(..) {
                body = body.push(fact(t, f));
            }
            body = body.push(hline(t));
            for (value, n) in top.iter().take(TOP_VALUES) {
                body = body.push(
                    row![
                        label(cut(value, 40), TextSize::Small, t.text).width(Length::Fill),
                        label(thousands(*n), TextSize::Small, t.text_dim),
                    ]
                    .align_y(Alignment::Center),
                );
            }
        }
        Stats::Categorical { .. } => facts.push("Every value is unique".to_owned()),
        Stats::None => {}
    }
    for f in facts {
        body = body.push(fact(t, f));
    }
    body
}

/// The width of a cell card showing `shown`: room for its longest line,
/// between a file card's width and [`VALUE_WIDTH`].
fn value_width(shown: &str) -> f32 {
    let longest = shown.lines().map(|l| l.chars().count()).max().unwrap_or(0);
    #[allow(clippy::cast_precision_loss, reason = "a few hundred characters")]
    let text = longest as f32 * fonts::SMALL * fonts::MONO_ADVANCE;
    (text + 2.0 * PAD + 2.0).clamp(WIDTH, VALUE_WIDTH)
}

/// A value as a cell card shows it: JSON laid out on lines, and long text
/// cut to a few lines.
fn shown_value(value: &str) -> String {
    let trimmed = value.trim_start();
    let pretty = if trimmed.starts_with(['{', '[']) {
        serde_json::from_str::<serde_json::Value>(value)
            .ok()
            .and_then(|v| serde_json::to_string_pretty(&v).ok())
    } else {
        None
    };
    let text = pretty.as_deref().unwrap_or(value);
    let mut out: String = text
        .lines()
        .take(VALUE_LINES)
        .collect::<Vec<_>>()
        .join("\n");
    let cut_lines = text.lines().count() > VALUE_LINES;
    if out.chars().count() > VALUE_CHARS {
        out = cut(&out, VALUE_CHARS);
    } else if cut_lines {
        out.push_str("\n…");
    }
    out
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
    fn shows_values_whole() {
        assert_eq!(shown_value("plain"), "plain");
        assert_eq!(
            shown_value(r#"{"a":[1,2]}"#),
            "{\n  \"a\": [\n    1,\n    2\n  ]\n}"
        );
        assert_eq!(shown_value("[not json"), "[not json");
        let long = "x".repeat(VALUE_CHARS + 10);
        assert_eq!(shown_value(&long).chars().count(), VALUE_CHARS, "cut");
        let tall = "line\n".repeat(VALUE_LINES + 5);
        let shown = shown_value(&tall);
        assert_eq!(shown.lines().count(), VALUE_LINES + 1, "a few lines");
        assert!(shown.ends_with('…'), "marked");
    }

    #[test]
    fn sizes_cell_cards_to_their_value() {
        assert!(
            (value_width("short") - WIDTH).abs() < f32::EPSILON,
            "at least a card"
        );
        assert!(
            (value_width(&"x".repeat(500)) - VALUE_WIDTH).abs() < f32::EPSILON,
            "at most"
        );
        let between = value_width(&"x".repeat(55));
        assert!(between > WIDTH && between < VALUE_WIDTH, "{between}");
    }

    #[test]
    fn cuts_values() {
        assert_eq!(cut("short", 14), "short");
        assert_eq!(cut("a much longer value", 8), "a much …");
    }
}
