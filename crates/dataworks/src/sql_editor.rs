// SPDX-License-Identifier: Apache-2.0
//! SQL highlighting for the console editor, driven by the shared lexer.

use std::ops::Range;
use std::sync::Arc;

use dataworks_sql::lex::{self, State, TokenKind};
use dataworks_ui::Syntax;
use iced::advanced::text::highlighter::{self, Highlighter};
use iced::{Color, Font, Theme};

/// What the highlighter needs: colors and the names the engine knows.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Settings {
    pub syntax: Syntax,
    /// Registered view and table names, lower case.
    pub tables: Arc<[String]>,
}

/// Highlights SQL one line at a time, carrying open strings and comments
/// across lines.
#[derive(Debug)]
pub(crate) struct Sql {
    settings: Settings,
    /// The lexer state at the start of each line seen so far.
    starts: Vec<State>,
    current: usize,
}

impl Sql {
    fn color(&self, kind: TokenKind, text: &str) -> Color {
        let s = self.settings.syntax;
        match kind {
            TokenKind::Keyword => s.keyword,
            TokenKind::String => s.string,
            TokenKind::Number => s.number,
            TokenKind::Comment => s.comment,
            TokenKind::Identifier | TokenKind::QuotedIdentifier => {
                let name = text.trim_matches('"').to_lowercase();
                if self.settings.tables.contains(&name) {
                    s.table
                } else {
                    s.plain
                }
            }
            TokenKind::Semicolon | TokenKind::Symbol | TokenKind::Whitespace => s.plain,
        }
    }
}

impl Highlighter for Sql {
    type Settings = Settings;
    type Highlight = Color;
    type Iterator<'a> = std::vec::IntoIter<(Range<usize>, Color)>;

    fn new(settings: &Self::Settings) -> Self {
        Self {
            settings: settings.clone(),
            starts: vec![State::Normal],
            current: 0,
        }
    }

    fn update(&mut self, new_settings: &Self::Settings) {
        self.settings = new_settings.clone();
        self.change_line(0);
    }

    fn change_line(&mut self, line: usize) {
        self.starts.truncate(line + 1);
        self.current = line.min(self.starts.len() - 1);
    }

    fn highlight_line(&mut self, line: &str) -> Self::Iterator<'_> {
        let start = self.starts.get(self.current).copied().unwrap_or_default();
        let (tokens, end) = lex::scan(line, start);
        self.current += 1;
        self.starts.truncate(self.current);
        self.starts.push(end);
        // A name right after `AS` is an alias, never a table.
        let mut after_as = false;
        let mut spans = Vec::with_capacity(tokens.len());
        for t in tokens {
            if t.kind == TokenKind::Whitespace {
                continue;
            }
            let text = &line[t.range.clone()];
            let alias =
                after_as && matches!(t.kind, TokenKind::Identifier | TokenKind::QuotedIdentifier);
            if t.kind != TokenKind::Comment {
                after_as = t.kind == TokenKind::Keyword && text.eq_ignore_ascii_case("AS");
            }
            let color = if alias {
                self.settings.syntax.plain
            } else {
                self.color(t.kind, text)
            };
            spans.push((t.range, color));
        }
        spans.into_iter()
    }

    fn current_line(&self) -> usize {
        self.current
    }
}

/// Turns a highlight into a text format for the editor.
pub(crate) fn format(color: &Color, _theme: &Theme) -> highlighter::Format<Font> {
    highlighter::Format {
        color: Some(*color),
        font: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dataworks_ui::Tokens;

    fn settings() -> Settings {
        Settings {
            syntax: Tokens::DARK.syntax(),
            tables: Arc::from(vec!["trips".to_owned()]),
        }
    }

    #[test]
    fn colors_tokens_and_known_tables() {
        let s = settings();
        let syntax = s.syntax;
        let mut h = Sql::new(&s);
        let line = "SELECT fare FROM \"Trips\" WHERE x > 2 -- c";
        let spans: Vec<(&str, Color)> =
            h.highlight_line(line).map(|(r, c)| (&line[r], c)).collect();
        assert_eq!(spans[0], ("SELECT", syntax.keyword), "keyword");
        assert_eq!(spans[1], ("fare", syntax.plain), "unknown name");
        assert_eq!(
            spans[3],
            ("\"Trips\"", syntax.table),
            "known table, any case"
        );
        assert!(spans.contains(&("2", syntax.number)), "number");
        assert_eq!(spans.last(), Some(&("-- c", syntax.comment)), "comment");
        assert!(spans.contains(&(">", syntax.plain)), "symbol");
        assert_eq!(h.current_line(), 1, "advanced one line");
        let line = "SELECT count(*) AS trips FROM trips";
        let spans: Vec<(&str, Color)> =
            h.highlight_line(line).map(|(r, c)| (&line[r], c)).collect();
        assert!(
            spans.contains(&("trips", syntax.plain)),
            "alias after AS is plain"
        );
        assert_eq!(
            spans.last(),
            Some(&("trips", syntax.table)),
            "table after FROM"
        );
        assert_eq!(
            format(&syntax.keyword, &Theme::Dark).color,
            Some(syntax.keyword),
            "format"
        );
    }

    #[test]
    fn carries_state_across_lines_and_edits() {
        let s = settings();
        let syntax = s.syntax;
        let mut h = Sql::new(&s);
        let first: Vec<_> = h.highlight_line("SELECT 'multi").collect();
        assert_eq!(
            first.last().map(|(_, c)| *c),
            Some(syntax.string),
            "open string"
        );
        let second: Vec<_> = h.highlight_line("line' AS s").collect();
        assert_eq!(second[0], (0..5, syntax.string), "string continues");
        assert_eq!(second[1].1, syntax.keyword, "then code");
        // Editing the first line restarts from there.
        h.change_line(0);
        assert_eq!(h.current_line(), 0, "restart at the edit");
        let _ = h.highlight_line("SELECT 1").count();
        let after: Vec<_> = h.highlight_line("line' AS s").collect();
        assert_eq!(after[0].1, syntax.plain, "no longer inside a string");
        // A change beyond what was highlighted resumes from the last known line.
        h.change_line(10);
        assert_eq!(h.current_line(), 2, "clamped to known lines");
        let light = Settings {
            syntax: Tokens::LIGHT.syntax(),
            ..settings()
        };
        h.update(&light);
        assert_eq!(h.current_line(), 0, "new settings re-highlight everything");
        let spans: Vec<_> = h.highlight_line("select").collect();
        assert_eq!(spans[0].1, light.syntax.keyword, "new colors");
    }
}
