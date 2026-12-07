// SPDX-License-Identifier: Apache-2.0
//! Hover preview cards: what a data file in the Project tree holds, what
//! an editor tab shows, a column's summary, a cut-off cell's value, and the
//! tables and columns named in SQL.

use std::path::Path;

use dataworks_data::{ColumnKind, ColumnProfile, Format, Stats, format_float};
use dataworks_protocol::DocItem;
use dataworks_sql::complete::{TableInfo, Target};
use dataworks_ui::chart::Histogram;
use dataworks_ui::code::CodeEditor;
use dataworks_ui::grid::Hover;
use dataworks_ui::rest::Rest;
use dataworks_ui::{Icon, Tokens, fonts, style};
use iced::widget::{Column, column, container, row, text, tooltip};
use iced::{Alignment, Color, Length};

use super::{El, TextSize, hline, label, thousands};
use crate::app::{
    App, FilePreview, Language, Message, PreviewEvent, QuickDocCard, Tab, TabContent, TabId, Table,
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
/// The width of the labels of a card's details.
const LABEL_WIDTH: f32 = 76.0;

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

/// One run of a definition line: text in a color.
type Run = (String, Color);

/// A card laid out as JetBrains Quick Documentation: a definition line of
/// code in syntax colors, then details, then a footer saying where it is.
struct Doc<'a> {
    definition: Vec<Run>,
    body: Vec<El<'a>>,
    location: Option<(El<'a>, String)>,
    width: f32,
    /// The body scrolls past this height.
    body_height: Option<f32>,
}

impl<'a> Doc<'a> {
    fn new(definition: Vec<Run>) -> Self {
        Self {
            definition,
            body: Vec::new(),
            location: None,
            width: WIDTH,
            body_height: None,
        }
    }

    fn push(mut self, e: impl Into<El<'a>>) -> Self {
        self.body.push(e.into());
        self
    }

    fn extend(mut self, es: impl IntoIterator<Item = El<'a>>) -> Self {
        self.body.extend(es);
        self
    }

    fn at(mut self, icon: impl Into<El<'a>>, place: String) -> Self {
        self.location = Some((icon.into(), place));
        self
    }

    const fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    const fn scrolling(mut self, height: f32) -> Self {
        self.body_height = Some(height);
        self
    }

    fn view(self, t: Tokens) -> El<'a> {
        let runs = self.definition.into_iter().map(|(s, color)| {
            iced::widget::span(s)
                .color(color)
                .font(fonts::MONO)
                .size(fonts::BODY)
        });
        let definition: text::Rich<'a, (), Message> =
            iced::widget::rich_text(runs.collect::<Vec<_>>());
        let mut card = column![
            container(definition)
                .padding([10.0, PAD])
                .width(Length::Fill)
        ];
        if !self.body.is_empty() {
            let body = container(Column::with_children(self.body).spacing(8))
                .padding([10.0, PAD])
                .width(Length::Fill);
            card = card.push(hline(t));
            card = match self.body_height {
                Some(height) => card.push(
                    container(dataworks_ui::smooth::wheel(
                        iced::widget::scrollable(body).height(Length::Shrink),
                    ))
                    .max_height(height),
                ),
                None => card.push(body),
            };
        }
        if let Some((icon, place)) = self.location {
            card = card.push(
                container(
                    row![icon, label(place, TextSize::Small, t.text_dim)]
                        .spacing(6)
                        .align_y(Alignment::Center),
                )
                .padding([6.0, PAD])
                .width(Length::Fill)
                .style(style::card_footer(t)),
            );
        }
        container(card)
            .width(self.width)
            .style(style::card(t))
            .into()
    }
}

/// A run of plain code text.
fn plain(t: Tokens, s: impl Into<String>) -> Run {
    (s.into(), t.syntax().plain)
}

/// The definition of a column: `table.name type`.
fn column_definition(t: Tokens, table: Option<&str>, name: &str, dtype: &str) -> Vec<Run> {
    let syntax = t.syntax();
    let mut runs = Vec::new();
    if let Some(table) = table {
        runs.push((table.to_owned(), syntax.table));
        runs.push(plain(t, "."));
    }
    runs.push((name.to_owned(), syntax.constant));
    runs.push(plain(t, " "));
    runs.push((dtype.to_owned(), syntax.keyword));
    runs
}

/// Labeled details, as Quick Documentation lists them: the label dim, the
/// value beside it.
fn details<'a>(t: Tokens, pairs: Vec<(&'static str, String)>) -> El<'a> {
    let rows = pairs.into_iter().map(|(key, value)| {
        row![
            label(key, TextSize::Body, t.text_faint).width(LABEL_WIDTH),
            label(value, TextSize::Body, t.text).width(Length::Fill),
        ]
        .into()
    });
    Column::with_children(rows).spacing(4).into()
}

/// The Quick Documentation card's width, and the most its body shows
/// before it scrolls.
const DOC_WIDTH: f32 = 480.0;
pub(super) const DOC_BODY_HEIGHT: f32 = 300.0;
/// The width of the names of arguments and columns.
const ENTRY_WIDTH: f32 = 96.0;

/// A definition line in syntax colors: `name(args)`, `class C(...)`,
/// `module m`, `name: type`.
fn definition_runs(t: Tokens, definition: &str) -> Vec<Run> {
    let syntax = t.syntax();
    let mut runs = Vec::new();
    let mut rest = definition;
    for word in ["class ", "module "] {
        if let Some(after) = rest.strip_prefix(word) {
            runs.push((word.to_owned(), syntax.keyword));
            rest = after;
        }
    }
    if let Some(open) = rest.find('(').filter(|_| rest.ends_with(')')) {
        runs.push((rest[..open].to_owned(), syntax.function));
        runs.push(plain(t, &rest[open..]));
    } else if let Some((name, kind)) = rest.split_once(": ") {
        runs.push(plain(t, name));
        runs.push(plain(t, ": "));
        runs.push((kind.to_owned(), syntax.kind));
    } else {
        runs.push(plain(t, rest));
    }
    runs
}

/// Named entries, as Quick Documentation lists arguments: the name in code
/// font, what it is beside it.
fn entries(t: Tokens, items: &[DocItem]) -> El<'_> {
    let rows = items.iter().map(|item| {
        row![
            text(&item.name)
                .font(fonts::MONO)
                .size(TextSize::Body.px())
                .color(t.syntax().constant)
                .width(ENTRY_WIDTH),
            label(&item.text, TextSize::Body, t.text).width(Length::Fill),
        ]
        .spacing(8)
        .into()
    });
    Column::with_children(rows).spacing(6).into()
}

/// Quick Documentation for a name in code (Ctrl+Q), as the language's
/// console found it, or why there is none.
pub(super) fn documentation(t: Tokens, card: &QuickDocCard) -> El<'_> {
    let Some(doc) = &card.doc else {
        let hint = card.hint.as_deref().unwrap_or_default();
        return container(label(hint, TextSize::Small, t.text_dim))
            .padding([8.0, PAD])
            .style(style::card(t))
            .into();
    };
    let mut d = Doc::new(definition_runs(t, &doc.definition))
        .width(DOC_WIDTH)
        .scrolling(DOC_BODY_HEIGHT);
    if !doc.summary.is_empty() {
        d = d.push(label(&doc.summary, TextSize::Body, t.text));
    }
    for section in &doc.sections {
        if !section.title.is_empty() {
            d = d.push(label(&section.title, TextSize::Small, t.text_faint));
        }
        let paragraphs = section.text.split("\n\n").filter(|p| !p.is_empty());
        d = d.extend(paragraphs.map(|p| label(p, TextSize::Body, t.text_dim).into()));
        if !section.items.is_empty() {
            d = d.push(entries(t, &section.items));
        }
    }
    if let Some(source) = &doc.source {
        d = d.at(glyph(Icon::Package, t.text_faint), source.clone());
    }
    d.view(t)
}

/// Where `path` is, from the workspace's folder when inside it.
fn place(app: &App, path: &Path) -> String {
    app.explorer
        .root
        .as_deref()
        .and_then(|root| {
            let name = root.file_name()?.to_string_lossy();
            let rest = path.strip_prefix(root).ok()?;
            Some(format!(
                "{name}{}{}",
                std::path::MAIN_SEPARATOR,
                rest.display()
            ))
        })
        .unwrap_or_else(|| super::welcome::tilde(path))
}

/// The icon of the file at `path` in a card's footer.
fn file_icon<'a>(t: Tokens, path: &Path) -> El<'a> {
    super::file_glyph(t, path, false, 13.0)
}

/// An icon glyph in a card's footer.
fn glyph<'a>(icon: Icon, color: Color) -> El<'a> {
    icon.view(13.0).color(color).into()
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
            let dtype = c.dtype.to_uppercase();
            let mut doc = Doc::new(column_definition(t, Some(&table.name), &c.name, &dtype));
            if let Some(read) = path.and_then(|p| app.previews.column(p, &c.name)) {
                doc = match read {
                    Ok(p) => doc.extend(summary(t, p)),
                    Err(e) => doc.push(label(e.clone(), TextSize::Body, t.text_dim)),
                };
            }
            doc = match path {
                Some(p) => doc.at(file_icon(t, p), place(app, p)),
                None => doc.at(
                    glyph(Icon::Database, t.accent),
                    table.database.clone().unwrap_or_default(),
                ),
            };
            Some(doc.view(t))
        }
    }
}

/// The card of a table with no file behind it, in an attached database.
fn table_card(t: Tokens, table: &TableInfo) -> El<'_> {
    let syntax = t.syntax();
    let mut definition = vec![("TABLE".to_owned(), syntax.keyword), plain(t, " ")];
    if let Some(d) = &table.database {
        definition.push(plain(t, format!("{d}.")));
    }
    definition.push((table.name.clone(), syntax.table));
    let columns = table
        .columns
        .iter()
        .map(|c| (c.name.as_str(), c.dtype.as_str(), c.kind()))
        .collect();
    Doc::new(definition)
        .push(column_list(t, columns))
        .at(
            glyph(Icon::Database, t.accent),
            table.database.clone().unwrap_or_default(),
        )
        .view(t)
}

/// `columns` (name, type, kind), the first few: names, then types in the
/// colors of their kinds.
fn column_list<'a>(t: Tokens, columns: Vec<(&'a str, &'a str, ColumnKind)>) -> El<'a> {
    let mut list = Column::new().spacing(4);
    for &(name, dtype, kind) in columns.iter().take(COLUMNS) {
        list = list.push(
            row![
                label(name, TextSize::Body, t.text).width(Length::Fill),
                label(dtype, TextSize::Small, t.kind_color(kind)).font(fonts::MONO),
            ]
            .align_y(Alignment::Center),
        );
    }
    if columns.len() > COLUMNS {
        let more = columns.len() - COLUMNS;
        list = list.push(label(
            format!("{more} more column{}", if more == 1 { "" } else { "s" }),
            TextSize::Small,
            t.text_faint,
        ));
    }
    list.into()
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

/// The card of the data file at `path`: the view that queries it, what it
/// is, its columns and its first rows, once read.
pub(super) fn file_card<'a>(app: &'a App, path: &'a Path, name: &'a str) -> El<'a> {
    let t = app.tokens;
    let syntax = t.syntax();
    let definition = match app.sql.view_for(path) {
        Some(view) => vec![
            ("VIEW".to_owned(), syntax.keyword),
            plain(t, " "),
            (view.to_owned(), syntax.table),
        ],
        None => vec![plain(t, name)],
    };
    let format = Format::from_path(path).map_or_else(String::new, |f| f.to_string());
    let preview = app.previews.file(path);
    let mut doc = Doc::new(definition);
    doc = match preview {
        Some(Ok(p)) => doc.push(details(
            t,
            vec![
                ("Format", format),
                ("Size", size(p.bytes)),
                ("Rows", thousands(p.rows)),
                ("Columns", thousands(p.columns.len() as u64)),
            ],
        )),
        Some(Err(e)) => doc.push(label(e.clone(), TextSize::Body, t.text_dim)),
        None => doc.push(details(t, vec![("Format", format)])),
    };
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
        doc = doc.push(hline(t)).push(column_list(t, columns));
    }
    if let Some(Ok(p)) = preview
        && !p.head.is_empty()
    {
        doc = doc.push(hline(t)).push(head(t, p));
    }
    doc.at(file_icon(t, path), place(app, path)).view(t)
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

/// The card of an editor tab: what it shows and where it is.
pub(super) fn tab_card<'a>(app: &'a App, tab: &'a Tab) -> El<'a> {
    let t = app.tokens;
    let pairs: Vec<(&'static str, String)> = match &tab.content {
        TabContent::Document(doc) => vec![
            (
                "Language",
                match doc.language {
                    Language::Python => "Python",
                    Language::Sql => "SQL",
                    Language::R => "R",
                    Language::Plain => "Text",
                }
                .to_owned(),
            ),
            ("Lines", thousands(doc.editor.line_count() as u64)),
            (
                "State",
                if doc.dirty {
                    "Unsaved changes"
                } else {
                    "Saved"
                }
                .to_owned(),
            ),
        ],
        TabContent::Console(_) => vec![("Kind", "SQL console".to_owned())],
        TabContent::Table(table) => table_details(table),
        TabContent::Failed(e) => vec![("Error", e.clone())],
        _ => Vec::new(),
    };
    let mut doc = Doc::new(vec![plain(t, &tab.title)]);
    if !pairs.is_empty() {
        doc = doc.push(details(t, pairs));
    }
    let console = matches!(tab.content, TabContent::Console(_));
    let icon = super::file_glyph(t, &tab.path, console, 13.0);
    doc.at(icon, place(app, &tab.path)).view(t)
}

/// What a table tab's card lists: the file, then the cleaning and filter.
fn table_details(table: &Table) -> Vec<(&'static str, String)> {
    let f = &table.filter;
    let d = &table.dataset;
    let mut out = Vec::new();
    if let Some(format) = d.format() {
        out.push(("Format", format.to_string()));
    }
    out.push(("Size", size(d.byte_size())));
    out.push(("Rows", thousands(d.row_count())));
    out.push(("Columns", thousands(d.columns().len() as u64)));
    let steps = f.steps.iter().filter(|s| s.on).count();
    if steps > 0 {
        out.push((
            "Cleaning",
            format!("{steps} step{}", if steps == 1 { "" } else { "s" }),
        ));
    }
    if !f.condition.trim().is_empty() {
        out.push(("Where", f.condition.trim().to_owned()));
    }
    if !f.order.trim().is_empty() {
        out.push(("Order by", f.order.trim().to_owned()));
    }
    out
}

/// The card for what the pointer rests on in `table`'s grid, if any.
pub(super) fn grid_card<'a>(app: &App, table: &'a Table) -> Option<El<'a>> {
    let t = app.tokens;
    let file = table.filter.source();
    let footer = |doc: Doc<'a>, kind: Option<ColumnKind>, what: String| match (kind, file) {
        (Some(kind), _) => doc.at(glyph(Icon::for_kind(kind), t.kind_color(kind)), what),
        (None, Some(p)) => doc.at(file_icon(t, p), what),
        (None, None) => doc,
    };
    let name = file
        .and_then(Path::file_name)
        .map(|n| n.to_string_lossy().into_owned());
    match table.hover? {
        Hover::Header(c) => {
            let column = table.dataset.columns().get(c)?;
            let mut doc = Doc::new(column_definition(t, None, &column.name, &column.dtype));
            doc = match table.summaries.get(c) {
                Some(Ok(p)) => doc.extend(summary(t, p)),
                Some(Err(e)) => doc.push(label(e.clone(), TextSize::Body, t.text_dim)),
                None => doc,
            };
            Some(footer(doc, None, name.unwrap_or_default()).view(t))
        }
        Hover::Cell(row, c) => {
            let column = table.dataset.columns().get(c)?;
            let value = table.page.row(row)?.get(c)?.as_deref()?;
            let shown = shown_value(value);
            let doc = Doc::new(column_definition(t, None, &column.name, &column.dtype))
                .width(value_width(&shown))
                .push(label(shown, TextSize::Body, t.text).font(fonts::MONO));
            let at = format!("Row {}", thousands(row + 1));
            Some(footer(doc, Some(column.kind), at).view(t))
        }
    }
}

/// What a column card says about `p`: nulls and distinct values, then the
/// range and a histogram, or the most frequent values.
fn summary<'a>(t: Tokens, p: &ColumnProfile) -> Vec<El<'a>> {
    let mut pairs = vec![(
        "Nulls",
        if p.nulls == 0 {
            "None".to_owned()
        } else {
            format!("{} ({:.1}%)", thousands(p.nulls), p.null_fraction() * 100.0)
        },
    )];
    if let Some(d) = p.distinct {
        pairs.push(("Distinct", thousands(d)));
    }
    let mut out = Vec::new();
    match &p.stats {
        Stats::Numeric {
            min,
            max,
            mean,
            median,
            histogram,
            ..
        } => {
            pairs.push((
                "Range",
                format!("{} to {}", format_float(*min), format_float(*max)),
            ));
            pairs.push(("Mean", format_float(*mean)));
            pairs.push(("Median", format_float(*median)));
            out.push(details(t, pairs));
            out.push(
                Histogram::new(histogram.counts.clone(), t.accent, t.border).into_element(40.0),
            );
        }
        Stats::Categorical { top } if top.iter().any(|(_, n)| *n > 1) => {
            out.push(details(t, pairs));
            out.push(hline(t));
            let mut list = Column::new().spacing(4);
            for (value, n) in top.iter().take(TOP_VALUES) {
                list = list.push(
                    row![
                        label(cut(value, 40), TextSize::Body, t.text).width(Length::Fill),
                        label(thousands(*n), TextSize::Small, t.text_dim).font(fonts::MONO),
                    ]
                    .align_y(Alignment::Center),
                );
            }
            out.push(list.into());
        }
        Stats::Categorical { .. } => {
            pairs.push(("Values", "Every value is unique".to_owned()));
            out.push(details(t, pairs));
        }
        Stats::None => out.push(details(t, pairs)),
    }
    out
}

/// The width of a cell card showing `shown`: room for its longest line,
/// between a file card's width and [`VALUE_WIDTH`].
fn value_width(shown: &str) -> f32 {
    let longest = shown.lines().map(|l| l.chars().count()).max().unwrap_or(0);
    #[allow(clippy::cast_precision_loss, reason = "a few hundred characters")]
    let text = longest as f32 * fonts::BODY * fonts::MONO_ADVANCE;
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
