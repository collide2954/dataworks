// SPDX-License-Identifier: Apache-2.0
//! Context-aware completion: tables after `FROM`, columns of the tables a
//! statement reads, `alias.` columns, and keywords.

use std::ops::Range;

use dataworks_data::ColumnKind;

use crate::lex::{self, State, Token, TokenKind};
use crate::names::quote_identifier;

/// Keywords after which only a table makes sense.
const TABLE_CONTEXT: [&str; 7] = [
    "DESCRIBE",
    "FROM",
    "INTO",
    "JOIN",
    "SUMMARIZE",
    "TABLE",
    "UPDATE",
];

/// A table or view the engine knows, with its columns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableInfo {
    /// The attached database holding it; `None` for the session's own
    /// tables and views.
    pub database: Option<String>,
    /// The table's SQL name.
    pub name: String,
    /// Its columns, in order.
    pub columns: Vec<ColumnInfo>,
}

/// A column of a [`TableInfo`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColumnInfo {
    /// The column name.
    pub name: String,
    /// Its type, for display.
    pub dtype: String,
}

impl ColumnInfo {
    /// The kind of values a column of this DuckDB type holds.
    #[must_use]
    pub fn kind(&self) -> ColumnKind {
        let t = self.dtype.to_ascii_lowercase();
        let base = t.split(['(', ' ']).next().unwrap_or_default();
        match base {
            "tinyint" | "smallint" | "integer" | "bigint" | "hugeint" | "utinyint"
            | "usmallint" | "uinteger" | "ubigint" | "uhugeint" => ColumnKind::Integer,
            "float" | "real" | "double" | "decimal" => ColumnKind::Float,
            "varchar" | "uuid" => ColumnKind::Text,
            "boolean" => ColumnKind::Boolean,
            "date" | "time" | "interval" => ColumnKind::Temporal,
            _ if base.starts_with("timestamp") => ColumnKind::Temporal,
            _ => ColumnKind::Other,
        }
    }
}

/// What a completion item is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemKind {
    /// A column of a table the statement reads, with its kind of values.
    Column(ColumnKind),
    /// A table or view.
    Table,
    /// A SQL keyword.
    Keyword,
}

/// One suggestion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// What the list shows.
    pub label: String,
    /// What replaces the word being typed (quoted when needed).
    pub insert: String,
    /// What kind of name this is.
    pub kind: ItemKind,
    /// Extra information: a column's type and table.
    pub detail: String,
}

/// Suggestions for the word at a cursor.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Completion {
    /// The byte range of the word being typed; an accepted item replaces it.
    pub range: Range<usize>,
    /// Suggestions, best first.
    pub items: Vec<Item>,
}

/// Suggestions for the word ending at byte `offset` of `text`.
#[must_use]
pub fn complete(text: &str, offset: usize, tables: &[TableInfo]) -> Completion {
    let mut offset = offset.min(text.len());
    while !text.is_char_boundary(offset) {
        offset -= 1;
    }
    let start = text[..offset]
        .char_indices()
        .rev()
        .take_while(|(_, c)| c.is_alphanumeric() || *c == '_')
        .last()
        .map_or(offset, |(i, _)| i);
    let range = start..offset;
    let (tokens, end_state) = lex::scan(text, State::Normal);
    if inside_literal(text, &tokens, end_state != State::Normal, offset) {
        return Completion {
            range,
            items: Vec::new(),
        };
    }
    let prefix = &text[range.clone()];
    let statement = statement_tokens(&tokens, start);
    let sources = sources(text, &statement, tables);
    let before: Vec<&Token> = statement.iter().filter(|t| t.range.end <= start).collect();
    let items = if before.last().is_some_and(|t| &text[t.range.clone()] == ".") {
        let qualifier = before
            .len()
            .checked_sub(2)
            .map(|i| unquote(&text[before[i].range.clone()]));
        qualifier.map_or_else(Vec::new, |q| {
            let in_database: Vec<&TableInfo> = tables
                .iter()
                .filter(|t| {
                    t.database
                        .as_deref()
                        .is_some_and(|d| d.eq_ignore_ascii_case(&q))
                })
                .collect();
            if !in_database.is_empty() {
                return in_database
                    .into_iter()
                    .map(|t| table_item(t, false))
                    .collect();
            }
            sources
                .iter()
                .find(|(alias, _)| alias.eq_ignore_ascii_case(&q))
                .map(|(_, t)| *t)
                .or_else(|| find_table(tables, None, &q))
                .map_or_else(Vec::new, |t| columns(&[t], false))
        })
    } else if before
        .last()
        .is_some_and(|t| t.kind == TokenKind::Keyword && is_table_context(&text[t.range.clone()]))
    {
        table_items(tables)
    } else {
        let read: Vec<&TableInfo> = sources.iter().map(|(_, t)| *t).collect();
        let mut items = if read.is_empty() {
            Vec::new()
        } else {
            columns(&read, read.len() > 1)
        };
        items.extend(table_items(tables));
        items.extend(keyword_items(prefix));
        items
    };
    let wanted = prefix.to_lowercase();
    Completion {
        range,
        items: items
            .into_iter()
            .filter(|i| i.label.to_lowercase().starts_with(&wanted))
            .collect(),
    }
}

/// What a name in a statement refers to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target<'t> {
    /// A table or view.
    Table(&'t TableInfo),
    /// A column of a table the statement reads.
    Column(&'t TableInfo, &'t ColumnInfo),
}

/// What the name at byte `offset` of `text` refers to: a table after
/// `FROM`, a qualifier or a table name, or a column of a table the
/// statement reads (through its alias when qualified).
#[must_use]
pub fn target<'t>(text: &str, offset: usize, tables: &'t [TableInfo]) -> Option<Target<'t>> {
    let (tokens, _) = lex::scan(text, State::Normal);
    let statement = statement_tokens(&tokens, offset);
    let i = statement
        .iter()
        .position(|t| t.range.contains(&offset))
        .filter(|&i| is_name(&statement[i]))?;
    let word = |t: &Token| unquote(&text[t.range.clone()]);
    let name = word(&statement[i]);
    let before = |n: usize| i.checked_sub(n).and_then(|j| statement.get(j));
    let sources = sources(text, &statement, tables);
    let by_alias = |a: &str| {
        sources
            .iter()
            .find(|(alias, _)| alias.eq_ignore_ascii_case(a))
            .map(|(_, t)| *t)
    };
    let column_of = |t: &'t TableInfo| {
        t.columns
            .iter()
            .find(|c| c.name.eq_ignore_ascii_case(&name))
            .map(|c| Target::Column(t, c))
    };
    // `q.name`: a table of database `q`, or a column of table or alias `q`.
    if word_is(before(1), text, ".")
        && let Some(q) = before(2).filter(|t| is_name(t)).map(word)
    {
        return find_table(tables, Some(&q), &name)
            .map(Target::Table)
            .or_else(|| {
                by_alias(&q)
                    .or_else(|| find_table(tables, None, &q))
                    .and_then(column_of)
            });
    }
    // `name.x`: a table, alias or database.
    if word_is(statement.get(i + 1), text, ".") {
        return by_alias(&name)
            .or_else(|| find_table(tables, None, &name))
            .map(Target::Table);
    }
    let after_from = before(1)
        .is_some_and(|t| t.kind == TokenKind::Keyword && is_table_context(&text[t.range.clone()]));
    if after_from {
        return find_table(tables, None, &name).map(Target::Table);
    }
    sources
        .iter()
        .find_map(|(_, t)| column_of(t))
        .or_else(|| by_alias(&name).map(Target::Table))
        .or_else(|| find_table(tables, None, &name).map(Target::Table))
}

fn is_table_context(word: &str) -> bool {
    TABLE_CONTEXT
        .binary_search(&word.to_ascii_uppercase().as_str())
        .is_ok()
}

/// Whether `offset` falls inside a string, quoted name or comment. A cursor
/// right after a literal is inside it when the literal is still open: a line
/// comment, or the text's last token when the lexer ended inside it.
fn inside_literal(text: &str, tokens: &[Token], open_end: bool, offset: usize) -> bool {
    tokens.iter().enumerate().any(|(i, t)| {
        let literal = matches!(
            t.kind,
            TokenKind::String | TokenKind::Comment | TokenKind::QuotedIdentifier
        );
        let open = text[t.range.clone()].starts_with("--") || (open_end && i + 1 == tokens.len());
        literal
            && t.range.start < offset
            && (offset < t.range.end || (offset == t.range.end && open))
    })
}

/// The significant tokens of the statement around byte `at`.
fn statement_tokens(tokens: &[Token], at: usize) -> Vec<Token> {
    let significant = |t: &&Token| !matches!(t.kind, TokenKind::Whitespace | TokenKind::Comment);
    let begin = tokens
        .iter()
        .rposition(|t| t.kind == TokenKind::Semicolon && t.range.end <= at)
        .map_or(0, |i| i + 1);
    let end = tokens[begin..]
        .iter()
        .position(|t| t.kind == TokenKind::Semicolon)
        .map_or(tokens.len(), |i| begin + i);
    tokens[begin..end]
        .iter()
        .filter(significant)
        .cloned()
        .collect()
}

/// The tables a statement reads, keyed by alias (or name): every name after
/// `FROM` or `JOIN`, with an optional `AS alias`, and comma-separated lists.
fn sources<'t>(
    text: &str,
    statement: &[Token],
    tables: &'t [TableInfo],
) -> Vec<(String, &'t TableInfo)> {
    let word = |t: &Token| &text[t.range.clone()];
    let is = |t: Option<&Token>, w: &str| t.is_some_and(|t| word(t).eq_ignore_ascii_case(w));
    let mut out = Vec::new();
    let mut i = 0;
    while i < statement.len() {
        if !(is(statement.get(i), "FROM") || is(statement.get(i), "JOIN")) {
            i += 1;
            continue;
        }
        i += 1;
        // `FROM a x, b AS y JOIN db.c`
        while let Some(first) = statement.get(i).filter(|t| is_name(t)) {
            i += 1;
            let mut database = None;
            let mut name = unquote(word(first));
            if word_is(statement.get(i), text, ".")
                && let Some(table) = statement.get(i + 1).filter(|t| is_name(t))
            {
                database = Some(name);
                name = unquote(word(table));
                i += 2;
            }
            let mut alias = name.clone();
            if is(statement.get(i), "AS") {
                i += 1;
            }
            if let Some(a) = statement.get(i).filter(|t| is_name(t)) {
                alias = unquote(word(a));
                i += 1;
            }
            if let Some(t) = find_table(tables, database.as_deref(), &name) {
                out.push((alias, t));
            }
            if word_is(statement.get(i), text, ",") {
                i += 1;
            } else {
                break;
            }
        }
    }
    out
}

fn word_is(t: Option<&Token>, text: &str, w: &str) -> bool {
    t.is_some_and(|t| &text[t.range.clone()] == w)
}

const fn is_name(t: &Token) -> bool {
    matches!(t.kind, TokenKind::Identifier | TokenKind::QuotedIdentifier)
}

fn unquote(name: &str) -> String {
    name.strip_prefix('"')
        .and_then(|n| n.strip_suffix('"'))
        .map_or_else(|| name.to_owned(), |n| n.replace("\"\"", "\""))
}

/// The table `name` in `database`; without one, the session's own table
/// first, as DuckDB resolves it.
fn find_table<'t>(
    tables: &'t [TableInfo],
    database: Option<&str>,
    name: &str,
) -> Option<&'t TableInfo> {
    let named = tables.iter().filter(|t| t.name.eq_ignore_ascii_case(name));
    match database {
        Some(d) => named.into_iter().find(|t| {
            t.database
                .as_deref()
                .is_some_and(|td| td.eq_ignore_ascii_case(d))
        }),
        None => named.min_by_key(|t| t.database.is_some()),
    }
}

/// `name` as typed in SQL: bare when it is a plain identifier, quoted
/// otherwise.
fn sql_name(name: &str) -> String {
    let plain = name
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !lex::is_keyword(name);
    if plain {
        name.to_owned()
    } else {
        quote_identifier(name)
    }
}

/// Columns of `tables`, each name once; `with_table` adds the table to the
/// detail when several are read.
fn columns(tables: &[&TableInfo], with_table: bool) -> Vec<Item> {
    let mut out: Vec<Item> = Vec::new();
    for t in tables {
        for c in &t.columns {
            if out.iter().any(|i| i.label == c.name) {
                continue;
            }
            out.push(Item {
                label: c.name.clone(),
                insert: sql_name(&c.name),
                kind: ItemKind::Column(c.kind()),
                detail: if with_table {
                    format!("{}  {}", c.dtype, t.name)
                } else {
                    c.dtype.clone()
                },
            });
        }
    }
    out
}

fn table_items(tables: &[TableInfo]) -> Vec<Item> {
    tables.iter().map(|t| table_item(t, true)).collect()
}

/// A table as a suggestion; `qualified` names its database, if any.
fn table_item(t: &TableInfo, qualified: bool) -> Item {
    let (label, insert) = match &t.database {
        Some(d) if qualified => (
            format!("{d}.{}", t.name),
            format!("{}.{}", sql_name(d), sql_name(&t.name)),
        ),
        _ => (t.name.clone(), sql_name(&t.name)),
    };
    Item {
        label,
        insert,
        kind: ItemKind::Table,
        detail: format!("{} columns", t.columns.len()),
    }
}

/// Keywords in the case the user is typing in.
fn keyword_items(prefix: &str) -> Vec<Item> {
    let lower = !prefix.is_empty() && !prefix.chars().any(char::is_uppercase);
    lex::keywords()
        .iter()
        .map(|k| {
            let label = if lower {
                k.to_lowercase()
            } else {
                (*k).to_owned()
            };
            Item {
                insert: label.clone(),
                label,
                kind: ItemKind::Keyword,
                detail: String::new(),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalog() -> Vec<TableInfo> {
        let table = |name: &str, cols: &[(&str, &str)]| TableInfo {
            database: None,
            name: name.to_owned(),
            columns: cols
                .iter()
                .map(|(n, d)| ColumnInfo {
                    name: (*n).to_owned(),
                    dtype: (*d).to_owned(),
                })
                .collect(),
        };
        vec![
            table(
                "trips",
                &[
                    ("fare", "double"),
                    ("zone_id", "bigint"),
                    ("pickup time", "timestamp"),
                ],
            ),
            table("zones", &[("zone_id", "bigint"), ("name", "varchar")]),
            TableInfo {
                database: Some("shop".to_owned()),
                ..table("orders", &[("total", "decimal(9,2)")])
            },
            TableInfo {
                database: Some("shop".to_owned()),
                ..table("zones", &[("region", "varchar")])
            },
        ]
    }

    /// What the name at the `|` in `text` refers to, as `table` or
    /// `table.column`.
    fn target_at(text: &str) -> Option<String> {
        let offset = text.find('|').unwrap();
        let text = text.replace('|', "");
        let tables = catalog();
        target(&text, offset, &tables).map(|t| match t {
            Target::Table(t) => t.name.clone(),
            Target::Column(t, c) => format!("{}.{}", t.name, c.name),
        })
    }

    #[test]
    fn finds_what_names_refer_to() {
        let cases = [
            ("SELECT fare FROM |trips", Some("trips")),
            ("SELECT fa|re FROM trips", Some("trips.fare")),
            (
                "SELECT t.zo|ne_id FROM trips t JOIN zones z USING (zone_id)",
                Some("trips.zone_id"),
            ),
            (
                "SELECT z.zo|ne_id FROM trips t JOIN zones z USING (zone_id)",
                Some("zones.zone_id"),
            ),
            ("SELECT |t.fare FROM trips AS t", Some("trips")),
            (
                "SELECT \"pickup |time\" FROM trips",
                Some("trips.pickup time"),
            ),
            ("SELECT * FROM shop.|orders", Some("orders")),
            (
                "SELECT * FROM shop.orders o WHERE o.to|tal > 1",
                Some("orders.total"),
            ),
            ("SELECT na|me FROM trips; SELECT name FROM zones", None),
            (
                "SELECT name FROM trips; SELECT na|me FROM zones",
                Some("zones.name"),
            ),
            ("SELECT |zones FROM trips", Some("zones")),
            ("SELECT nothing|_here FROM trips", None),
            ("SELECT 'fa|re' FROM trips", None),
            ("SELECT fare FROM trips WH|ERE", None),
            ("SELECT q.x|y FROM trips", None),
        ];
        for (text, want) in cases {
            assert_eq!(target_at(text).as_deref(), want, "{text}");
        }
    }

    /// Completes at the `|` in `text`.
    fn at(text: &str) -> Completion {
        let offset = text.find('|').unwrap();
        let text = text.replace('|', "");
        complete(&text, offset, &catalog())
    }

    fn labels(c: &Completion) -> Vec<&str> {
        c.items.iter().map(|i| i.label.as_str()).collect()
    }

    #[test]
    fn tables_after_from_and_join() {
        let c = at("SELECT * FROM t|");
        assert_eq!(labels(&c), ["trips"], "tables matching the prefix");
        assert_eq!(c.range, 14..15, "replaces the typed word");
        assert_eq!(c.items[0].kind, ItemKind::Table, "kind");
        assert_eq!(c.items[0].detail, "3 columns", "detail");
        assert_eq!(
            labels(&at("SELECT * FROM trips JOIN |")),
            ["trips", "zones", "shop.orders", "shop.zones"],
            "join"
        );
        assert_eq!(
            labels(&at("describe |")),
            ["trips", "zones", "shop.orders", "shop.zones"],
            "lower-case keyword"
        );
    }

    #[test]
    fn columns_of_the_tables_read() {
        let c = at("SELECT f| FROM trips");
        let l = labels(&c);
        assert_eq!(l[0], "fare", "the column first");
        assert!(l.contains(&"from"), "then keywords, in the user's case");
        assert!(!l.contains(&"zone_id"), "filtered by prefix");
    }

    #[test]
    fn columns_then_tables_then_keywords() {
        let c = at("SELECT | FROM trips");
        let l = labels(&c);
        assert_eq!(&l[..3], ["fare", "zone_id", "pickup time"], "columns first");
        assert_eq!(
            &l[3..7],
            ["trips", "zones", "shop.orders", "shop.zones"],
            "then tables"
        );
        assert_eq!(l[7], "ADD", "then keywords");
        let quoted = c.items.iter().find(|i| i.label == "pickup time").unwrap();
        assert_eq!(
            quoted.insert, "\"pickup time\"",
            "names with spaces are quoted"
        );
        assert_eq!(quoted.detail, "timestamp", "type as detail");
        let s = at("sel|");
        assert_eq!(labels(&s), ["select"], "keywords follow the user's case");
        assert_eq!(labels(&at("SEL|")), ["SELECT"], "upper case");
        assert!(
            at("|")
                .items
                .iter()
                .all(|i| !matches!(i.kind, ItemKind::Column(_))),
            "no tables read, no columns"
        );
        assert_eq!(
            c.items[0].kind,
            ItemKind::Column(ColumnKind::Float),
            "column kinds"
        );
    }

    #[test]
    fn joins_name_their_tables() {
        let c = at("SELECT zone| FROM trips t JOIN zones AS z ON t.zone_id = z.zone_id");
        assert_eq!(labels(&c)[0], "zone_id", "shared column once");
        assert_eq!(
            c.items[0].detail, "bigint  trips",
            "table shown when several are read"
        );
        assert_eq!(
            labels(&at("SELECT z.| FROM trips t JOIN zones AS z")),
            ["zone_id", "name"],
            "alias"
        );
        assert_eq!(
            labels(&at("SELECT t.f| FROM trips t, zones z")),
            ["fare"],
            "comma list"
        );
        assert_eq!(
            labels(&at("SELECT zones.n| FROM trips")),
            ["name"],
            "table name qualifier"
        );
        assert_eq!(
            labels(&at("SELECT \"Z\".n| FROM zones \"Z\"")),
            ["name"],
            "quoted alias"
        );
        assert!(
            at("SELECT q.| FROM trips").items.is_empty(),
            "unknown qualifier"
        );
        assert!(at(".|").items.is_empty(), "dot alone");
    }

    #[test]
    fn attached_databases() {
        let c = at("SELECT * FROM sh|");
        assert_eq!(labels(&c), ["shop.orders", "shop.zones"], "qualified");
        assert_eq!(c.items[0].insert, "shop.orders", "inserted qualified");
        assert_eq!(
            labels(&at("SELECT * FROM shop.|")),
            ["orders", "zones"],
            "tables of a database"
        );
        assert_eq!(
            labels(&at("SELECT r| FROM shop.zones"))[0],
            "region",
            "columns of the attached table"
        );
        assert_eq!(
            labels(&at("SELECT n| FROM zones"))[0],
            "name",
            "unqualified names are the session's own"
        );
        assert_eq!(
            labels(&at("SELECT o.| FROM shop.orders o")),
            ["total"],
            "alias of an attached table"
        );
    }

    #[test]
    fn statements_are_separate() {
        let c = at("SELECT * FROM zones; SELECT | FROM trips");
        assert_eq!(labels(&c)[0], "fare", "current statement only");
        let d = at("SELECT n| FROM zones; SELECT * FROM trips");
        assert_eq!(labels(&d)[0], "name", "statement before a later one");
        let unknown = at("SELECT | FROM nowhere");
        assert_eq!(
            unknown.items[0].kind,
            ItemKind::Table,
            "unknown tables add no columns"
        );
    }

    #[test]
    fn nothing_inside_literals() {
        assert!(at("SELECT 'fa|' FROM trips").items.is_empty(), "string");
        assert!(at("SELECT 'fa|").items.is_empty(), "open string");
        assert!(at("-- fa|").items.is_empty(), "comment");
        assert!(at("SELECT \"fa|").items.is_empty(), "open quoted name");
        assert!(
            !at("SELECT 'x' f|").items.is_empty(),
            "after a closed string"
        );
    }

    #[test]
    fn duckdb_types_have_kinds() {
        let kind = |dtype: &str| {
            ColumnInfo {
                name: String::new(),
                dtype: dtype.to_owned(),
            }
            .kind()
        };
        for (dtype, want) in [
            ("bigint", ColumnKind::Integer),
            ("UTINYINT", ColumnKind::Integer),
            ("decimal(18,3)", ColumnKind::Float),
            ("double", ColumnKind::Float),
            ("varchar", ColumnKind::Text),
            ("boolean", ColumnKind::Boolean),
            ("date", ColumnKind::Temporal),
            ("timestamp with time zone", ColumnKind::Temporal),
            ("timestamp_ns", ColumnKind::Temporal),
            ("integer[]", ColumnKind::Other),
            ("struct(a integer)", ColumnKind::Other),
        ] {
            assert_eq!(kind(dtype), want, "{dtype}");
        }
    }

    #[test]
    fn offsets_are_clamped() {
        let c = complete("SELECT é", 8, &catalog());
        assert_eq!(c.range, 7..7, "inside a character: back to its start");
        let far = complete("sel", 99, &catalog());
        assert_eq!(far.range, 0..3, "past the end");
        assert_eq!(sql_name("select"), "\"select\"", "keywords are quoted");
        assert_eq!(sql_name("_x1"), "_x1", "plain");
        assert_eq!(sql_name("1x"), "\"1x\"", "leading digit");
        assert_eq!(unquote("\"a\"\"b\""), "a\"b", "unquote");
    }
}
