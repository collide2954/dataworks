// SPDX-License-Identifier: Apache-2.0
//! Syntax highlighting with tree-sitter. The tree is kept up to date edit
//! by edit and reparsed incrementally; only the lines on screen are
//! queried for highlights.
//!
//! Parsing a big file (or reparsing it: tree-sitter's incremental reparse
//! still grows with the file) can take longer than a frame, so it runs in
//! slices: a parse that runs out of time stops, and the next slice picks
//! up where it stopped. Until it finishes, highlights come from the last
//! tree, moved along with the edits since.

use std::ops::{ControlFlow, Range};
use std::time::{Duration, Instant};

use ropey::Rope;
use streaming_iterator::StreamingIterator;
use tree_sitter::{InputEdit, ParseOptions, Parser, Point, Query, QueryCursor, Tree};

use crate::history::Change;
use crate::text::content;

/// The languages the editor knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Language {
    /// No highlighting.
    #[default]
    Plain,
    /// Python.
    Python,
    /// SQL.
    Sql,
}

impl Language {
    /// The language of a file with extension `ext`.
    #[must_use]
    pub fn from_extension(ext: &str) -> Self {
        match ext.to_ascii_lowercase().as_str() {
            "py" | "pyi" | "pyw" => Self::Python,
            "sql" => Self::Sql,
            _ => Self::Plain,
        }
    }

    /// The marker that starts a line comment.
    #[must_use]
    pub const fn line_comment(self) -> Option<&'static str> {
        match self {
            Self::Python => Some("#"),
            Self::Sql => Some("--"),
            Self::Plain => None,
        }
    }

    fn grammar(self) -> Option<(tree_sitter::Language, &'static str)> {
        match self {
            Self::Python => Some((
                tree_sitter_python::LANGUAGE.into(),
                tree_sitter_python::HIGHLIGHTS_QUERY,
            )),
            Self::Sql => Some((
                tree_sitter_sequel::LANGUAGE.into(),
                tree_sitter_sequel::HIGHLIGHTS_QUERY,
            )),
            Self::Plain => None,
        }
    }
}

/// What a piece of code is, for its color.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tag {
    /// `def`, `SELECT`.
    Keyword,
    /// `+`, `and`.
    Operator,
    /// String literals.
    String,
    /// Escapes inside strings.
    Escape,
    /// Numbers.
    Number,
    /// `True`, `None`, `NULL`, `ALL_CAPS` names.
    Constant,
    /// Comments.
    Comment,
    /// Function names, called or defined.
    Function,
    /// Built-in functions such as `print` and `len`.
    Builtin,
    /// Types and classes.
    Type,
    /// Attributes, fields and columns.
    Property,
    /// Parameters.
    Parameter,
    /// Brackets, commas and the like.
    Punctuation,
}

impl Tag {
    /// The tag for a capture name of a highlights query.
    #[must_use]
    pub fn from_capture(name: &str) -> Option<Self> {
        let tag = match name {
            "function.builtin" | "type.builtin" => Self::Builtin,
            // `and`, `not in`, `ORDER BY`, `ON` are words, colored as keywords.
            "keyword.operator" | "punctuation.special" => Self::Keyword,
            _ => match name.split('.').next().unwrap_or(name) {
                "keyword" | "conditional" | "storageclass" | "repeat" | "include" => Self::Keyword,
                "operator" => Self::Operator,
                "string" => Self::String,
                "escape" => Self::Escape,
                "number" | "float" => Self::Number,
                "constant" | "boolean" => Self::Constant,
                "comment" => Self::Comment,
                "function" | "method" => Self::Function,
                "type" | "constructor" => Self::Type,
                "property" | "field" | "attribute" => Self::Property,
                "parameter" => Self::Parameter,
                "punctuation" => Self::Punctuation,
                _ => return None,
            },
        };
        Some(tag)
    }
}

/// A highlighted piece of one line: characters `range` of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    /// Characters of the line.
    pub range: Range<usize>,
    /// What it is.
    pub tag: Tag,
}

/// What a capture of a highlights query paints.
#[derive(Debug, Clone, Copy)]
enum Paint {
    /// Code: tagged, or plain (`None`) over what an outer node painted.
    Code(Option<Tag>),
    /// Nothing: the capture marks text for other tools, such as `@spell`.
    Nothing,
}

/// Text above this size is not highlighted: parsing it would stall.
pub const MAX_BYTES: usize = 8 << 20;

/// Text up to this size is parsed at once, which takes well under a frame.
const SMALL_BYTES: usize = 256 << 10;

/// The time a slice of parsing may take.
pub(crate) const PARSE_SLICE: Duration = Duration::from_millis(6);

/// A parsed document.
pub(crate) struct Syntax {
    parser: Parser,
    query: Query,
    /// What each capture paints.
    paints: Vec<Paint>,
    tree: Option<Tree>,
    /// Whether edits arrived since the last parse.
    stale: bool,
    /// Whether the parser holds a parse that ran out of time, of the text
    /// as it is now.
    halted: bool,
}

impl std::fmt::Debug for Syntax {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Syntax")
            .field("stale", &self.stale)
            .finish_non_exhaustive()
    }
}

impl Syntax {
    /// A parser for `language`, with `rope` parsed (or, when it is big,
    /// the first slice of it), unless the language is plain.
    pub(crate) fn new(language: Language, rope: &Rope) -> Option<Self> {
        let (grammar, highlights) = language.grammar()?;
        let mut parser = Parser::new();
        parser.set_language(&grammar).ok()?;
        let query = Query::new(&grammar, highlights).ok()?;
        let paints = query
            .capture_names()
            .iter()
            .map(|n| {
                if ["spell", "nospell"].contains(n) {
                    Paint::Nothing
                } else {
                    Paint::Code(Tag::from_capture(n))
                }
            })
            .collect();
        let mut syntax = Self {
            parser,
            query,
            paints,
            tree: None,
            stale: true,
            halted: false,
        };
        syntax.parse(rope);
        Some(syntax)
    }

    /// Tells the tree about `change`, made to `rope` (as it was before).
    pub(crate) fn edit(&mut self, rope: &Rope, change: &Change) {
        self.stale = true;
        if self.halted {
            // The halted parse read the text as it was: start over.
            self.parser.reset();
            self.halted = false;
        }
        let Some(tree) = &mut self.tree else {
            return;
        };
        let start_byte = rope.char_to_byte(change.at);
        let old_end_byte = start_byte + change.removed.len();
        let start_position = point(rope, start_byte);
        let old_end_position = point(rope, old_end_byte);
        let new_end_position = match change.inserted.rfind('\n') {
            Some(i) => Point {
                row: start_position.row + change.inserted.matches('\n').count(),
                column: change.inserted.len() - i - 1,
            },
            None => Point {
                row: start_position.row,
                column: start_position.column + change.inserted.len(),
            },
        };
        tree.edit(&InputEdit {
            start_byte,
            old_end_byte,
            new_end_byte: start_byte + change.inserted.len(),
            start_position,
            old_end_position,
            new_end_position,
        });
    }

    /// Reparses `rope` if it changed, reusing what it can: all of it when
    /// it is small, else for a slice of time. Returns whether the tree is
    /// up to date.
    pub(crate) fn parse(&mut self, rope: &Rope) -> bool {
        let budget = (rope.len_bytes() > SMALL_BYTES).then_some(PARSE_SLICE);
        self.parse_for(rope, budget)
    }

    /// Reparses `rope` if it changed, for at most `budget` if given.
    /// Returns whether the tree is up to date.
    pub(crate) fn parse_for(&mut self, rope: &Rope, budget: Option<Duration>) -> bool {
        if !self.stale {
            return true;
        }
        if rope.len_bytes() > MAX_BYTES {
            self.parser.reset();
            self.tree = None;
            self.stale = false;
            self.halted = false;
            return true;
        }
        let mut read = |byte: usize, _: Point| -> &[u8] {
            if byte >= rope.len_bytes() {
                return &[];
            }
            let (chunk, start, _, _) = rope.chunk_at_byte(byte);
            &chunk.as_bytes()[byte - start..]
        };
        let deadline = budget.map(|b| Instant::now() + b);
        let mut progress = |_: &tree_sitter::ParseState| match deadline {
            Some(d) if Instant::now() >= d => ControlFlow::Break(()),
            _ => ControlFlow::Continue(()),
        };
        let options = ParseOptions::new().progress_callback(&mut progress);
        let tree = self
            .parser
            .parse_with_options(&mut read, self.tree.as_ref(), Some(options));
        // `None`: out of time, and the parser holds the parse to resume.
        self.halted = tree.is_none();
        if tree.is_some() {
            self.tree = tree;
            self.stale = false;
        }
        !self.halted
    }

    /// Whether a parse is under way.
    pub(crate) const fn is_parsing(&self) -> bool {
        self.stale
    }

    /// The highlighted spans of lines `lines` of `rope`, one list per line,
    /// each sorted and not overlapping.
    pub(crate) fn highlight(&self, rope: &Rope, lines: Range<usize>) -> Vec<Vec<Span>> {
        let lines = lines.start.min(rope.len_lines())..lines.end.min(rope.len_lines());
        let Some(tree) = &self.tree else {
            return vec![Vec::new(); lines.len()];
        };
        let start = rope.line_to_byte(lines.start);
        let end = rope.line_to_byte(lines.end);
        // One tag per byte of the lines: outer nodes first, inner ones and
        // later patterns paint over them.
        let mut paint: Vec<Option<Tag>> = vec![None; end - start];
        let mut found: Vec<(usize, usize, usize, Option<Tag>)> = Vec::new();
        let mut cursor = QueryCursor::new();
        cursor.set_byte_range(start..end);
        let text = |node: tree_sitter::Node<'_>| {
            rope.byte_slice(node.start_byte()..node.end_byte())
                .chunks()
                .map(str::as_bytes)
        };
        let mut captures = cursor.captures(&self.query, tree.root_node(), text);
        while let Some((m, i)) = captures.next() {
            let c = m.captures()[*i];
            if let Paint::Code(tag) = self.paints[c.index as usize] {
                let range = c.node.byte_range();
                found.push((range.start, range.end, m.pattern_index, tag));
            }
        }
        found.sort_by_key(|&(s, e, pattern, _)| (std::cmp::Reverse(e - s), pattern));
        for (s, e, _, tag) in found {
            let (s, e) = (s.clamp(start, end) - start, e.clamp(start, end) - start);
            paint[s..e].fill(tag);
        }
        lines
            .map(|line| spans(rope, line, &paint[rope.line_to_byte(line) - start..]))
            .collect()
    }
}

/// The spans of `line` (without its break), whose bytes' tags start
/// `paint`.
fn spans(rope: &Rope, line: usize, paint: &[Option<Tag>]) -> Vec<Span> {
    let mut out: Vec<Span> = Vec::new();
    let mut byte = 0;
    for (column, c) in content(rope.line(line)).chars().enumerate() {
        if let Some(tag) = paint[byte] {
            match out.last_mut() {
                Some(last) if last.tag == tag && last.range.end == column => {
                    last.range.end = column + 1;
                }
                _ => out.push(Span {
                    range: column..column + 1,
                    tag,
                }),
            }
        }
        byte += c.len_utf8();
    }
    out
}

/// The tree-sitter point of `byte` in `rope`.
fn point(rope: &Rope, byte: usize) -> Point {
    let row = rope.byte_to_line(byte);
    Point {
        row,
        column: byte - rope.line_to_byte(row),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tags(spans: &[Span], line: &str) -> Vec<(String, Tag)> {
        spans
            .iter()
            .map(|s| {
                let text: String = line
                    .chars()
                    .skip(s.range.start)
                    .take(s.range.len())
                    .collect();
                (text, s.tag)
            })
            .collect()
    }

    #[test]
    fn knows_languages() {
        assert_eq!(Language::from_extension("PY"), Language::Python, "case");
        assert_eq!(Language::from_extension("sql"), Language::Sql, "sql");
        assert_eq!(Language::from_extension("csv"), Language::Plain, "other");
        assert_eq!(Language::Sql.line_comment(), Some("--"), "sql");
        assert_eq!(Language::Python.line_comment(), Some("#"), "python");
        assert_eq!(Language::Plain.line_comment(), None, "plain");
        assert!(
            Syntax::new(Language::Plain, &Rope::new()).is_none(),
            "nothing to parse"
        );
        assert_eq!(
            Tag::from_capture("type.builtin"),
            Some(Tag::Builtin),
            "builtin"
        );
        assert_eq!(Tag::from_capture("variable"), None, "plain names");
    }

    #[test]
    fn every_capture_has_a_meaning() {
        for language in [Language::Python, Language::Sql] {
            let syntax = Syntax::new(language, &Rope::new()).unwrap();
            for name in syntax.query.capture_names() {
                let known = Tag::from_capture(name).is_some()
                    || ["variable", "embedded", "spell", ""].contains(name);
                assert!(known, "{language:?}: {name}");
            }
        }
    }

    #[test]
    fn highlights_python() {
        let src = "def f(x):\n    return len(x) + 1  # done\nNAME = \"a\\n\"\n";
        let rope = Rope::from_str(src);
        let syntax = Syntax::new(Language::Python, &rope).unwrap();
        let lines: Vec<&str> = src.lines().collect();
        let all = syntax.highlight(&rope, 0..3);
        assert_eq!(
            tags(&all[0], lines[0]),
            [("def".into(), Tag::Keyword), ("f".into(), Tag::Function)],
            "a definition"
        );
        assert_eq!(
            tags(&all[1], lines[1]),
            [
                ("return".into(), Tag::Keyword),
                ("len".into(), Tag::Builtin),
                ("+".into(), Tag::Operator),
                ("1".into(), Tag::Number),
                ("# done".into(), Tag::Comment)
            ],
            "later patterns win"
        );
        assert_eq!(
            tags(&all[2], lines[2]),
            [
                ("NAME".into(), Tag::Constant),
                ("=".into(), Tag::Operator),
                ("\"a".into(), Tag::String),
                ("\\n".into(), Tag::Escape),
                ("\"".into(), Tag::String)
            ],
            "inner nodes win"
        );
        assert_eq!(
            syntax.highlight(&rope, 2..9).len(),
            2,
            "clipped to the text"
        );
    }

    #[test]
    fn highlights_sql() {
        let src = "SELECT count(*) FROM trips -- all\nWHERE x = 'a' ORDER BY x;\n";
        let rope = Rope::from_str(src);
        let syntax = Syntax::new(Language::Sql, &rope).unwrap();
        let all = syntax.highlight(&rope, 0..2);
        let first = tags(&all[0], src.lines().next().unwrap());
        assert_eq!(first[0], ("SELECT".into(), Tag::Keyword), "keyword");
        assert!(
            first.contains(&("-- all".into(), Tag::Comment)),
            "{first:?}"
        );
        let second = tags(&all[1], src.lines().nth(1).unwrap());
        assert!(second.contains(&("'a'".into(), Tag::String)), "{second:?}");
        assert!(second.contains(&("BY".into(), Tag::Keyword)), "{second:?}");
    }

    #[test]
    fn reparses_edits() {
        let mut rope = Rope::from_str("x = 1\n");
        let mut syntax = Syntax::new(Language::Python, &rope).unwrap();
        let edits = [
            Change {
                at: 4,
                removed: "1".into(),
                inserted: "'''é\nz'''".into(),
            },
            Change {
                at: 0,
                removed: String::new(),
                inserted: "y".into(),
            },
        ];
        for change in &edits {
            syntax.edit(&rope, change);
            rope.remove(change.at..change.at + change.removed.chars().count());
            rope.insert(change.at, &change.inserted);
        }
        syntax.parse(&rope);
        syntax.parse(&rope);
        assert_eq!(rope.to_string(), "yx = '''é\nz'''\n", "edited");
        let fresh = Syntax::new(Language::Python, &rope).unwrap();
        assert_eq!(
            syntax.highlight(&rope, 0..2),
            fresh.highlight(&rope, 0..2),
            "the same as parsing from scratch"
        );
        assert_eq!(
            syntax.highlight(&rope, 1..2)[0][0].tag,
            Tag::String,
            "string"
        );
    }

    #[test]
    fn leaves_huge_text_plain() {
        let rope = Rope::from_str(&"x = 1\n".repeat(MAX_BYTES / 6 + 1));
        let syntax = Syntax::new(Language::Python, &rope).unwrap();
        assert!(syntax.tree.is_none(), "not parsed");
        assert!(
            syntax.highlight(&rope, 0..3).iter().all(Vec::is_empty),
            "plain"
        );
        assert!(format!("{syntax:?}").contains("stale"), "debug");
    }

    #[test]
    fn parses_big_text_in_slices() {
        let line = "def f(x):\n    return [x, 'y', 2.5]  # a comment to make the line long\n";
        let mut rope = Rope::from_str(&line.repeat(SMALL_BYTES / line.len() * 4));
        let mut syntax = Syntax::new(Language::Python, &rope).unwrap();
        // A slice too short to finish: the parse halts, then resumes.
        syntax.stale = true;
        syntax.tree = None;
        syntax.parser.reset();
        assert!(!syntax.parse_for(&rope, Some(Duration::ZERO)), "halted");
        assert!(syntax.is_parsing() && syntax.halted, "under way");
        // An edit while halted starts over from the text as it is now.
        let change = Change {
            at: 0,
            removed: String::new(),
            inserted: "z = 1\n".into(),
        };
        syntax.edit(&rope, &change);
        rope.insert(0, &change.inserted);
        assert!(!syntax.halted, "restarted");
        while !syntax.parse(&rope) {}
        assert!(!syntax.is_parsing(), "done");
        let fresh = Syntax::new(Language::Python, &rope).unwrap();
        let mut fresh = fresh;
        while !fresh.parse(&rope) {}
        assert_eq!(
            syntax.highlight(&rope, 0..4),
            fresh.highlight(&rope, 0..4),
            "as if parsed at once"
        );
        // Grown past the limit while halted: plain.
        syntax.stale = true;
        syntax.tree = None;
        syntax.parser.reset();
        assert!(
            !syntax.parse_for(&rope, Some(Duration::ZERO)),
            "halted again"
        );
        let huge = Rope::from_str(&"x\n".repeat(MAX_BYTES / 2 + 1));
        assert!(syntax.parse_for(&huge, None), "given up");
        assert!(syntax.tree.is_none() && !syntax.halted, "plain");
    }
}
