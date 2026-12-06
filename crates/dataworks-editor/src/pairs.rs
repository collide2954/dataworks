// SPDX-License-Identifier: Apache-2.0
//! Brackets and quotes as JetBrains IDEs type them: an opening one brings
//! its closing one, typing the closing one steps over it, Backspace takes
//! an empty pair away, typing one around a selection wraps it, and Enter
//! between a pair opens an indented line. Also the bracket matching the
//! one at the caret, and selections grown to the next enclosing unit
//! (Extend Selection) and back.

use std::ops::Range;

use crate::editor::{Editor, Mapper};
use crate::history::Run;
use crate::selection::{Selection, Selections};
use crate::syntax::{Language, Tag};
use crate::text::{self, Class};

/// How far bracket matching looks, in characters, so a caret in a huge
/// file stays cheap.
const MATCH_REACH: usize = 50_000;

/// The closing bracket of an opening one.
const fn closer(c: char) -> Option<char> {
    match c {
        '(' => Some(')'),
        '[' => Some(']'),
        '{' => Some('}'),
        _ => None,
    }
}

/// The opening bracket of a closing one.
const fn opener(c: char) -> Option<char> {
    match c {
        ')' => Some('('),
        ']' => Some('['),
        '}' => Some('{'),
        _ => None,
    }
}

const fn is_quote(c: char) -> bool {
    matches!(c, '"' | '\'')
}

/// Whether a pair may open before `next`: at the end of a line, before
/// space, or before a closing bracket or separator.
fn opens_before(next: Option<char>) -> bool {
    next.is_none_or(|c| {
        matches!(Class::of(c), Class::Space | Class::Break)
            || matches!(c, ')' | ']' | '}' | ',' | ';' | ':')
    })
}

/// Whether `word` is a Python string prefix such as `f` or `rb`.
fn string_prefix(word: &str) -> bool {
    matches!(
        word.to_ascii_lowercase().as_str(),
        "f" | "r" | "b" | "u" | "rb" | "br" | "fr" | "rf"
    )
}

/// An edit and the selection it leaves: `anchor` and `head` count
/// characters from the start of the new text.
struct Placed {
    range: Range<usize>,
    text: String,
    anchor: usize,
    head: usize,
}

impl Placed {
    fn caret(range: Range<usize>, text: String, at: usize) -> Self {
        Self {
            range,
            text,
            anchor: at,
            head: at,
        }
    }
}

impl Editor {
    /// Whether this language pairs brackets and quotes.
    fn pairs(&self) -> bool {
        self.language() != Language::Plain
    }

    /// The character at `pos`, unless it is past the end of its line.
    fn char_at(&self, pos: usize) -> Option<char> {
        (pos < self.rope.len_chars())
            .then(|| self.rope.char(pos))
            .filter(|c| !matches!(Class::of(*c), Class::Break))
    }

    /// The character before `pos` on its line.
    fn char_before(&self, pos: usize) -> Option<char> {
        let (_, column) = self.line_column(pos);
        (column > 0).then(|| self.rope.char(pos - 1))
    }

    /// The highlight tag of the character at `pos`, if any.
    pub(crate) fn tag_at(&self, pos: usize) -> Option<Tag> {
        let (line, column) = self.line_column(pos);
        self.highlight(line..line + 1)
            .first()?
            .iter()
            .find(|s| s.range.contains(&column))
            .map(|s| s.tag)
    }

    /// Whether a caret at `pos` is inside a string or a comment, where
    /// brackets and quotes are text.
    fn in_text(&self, pos: usize) -> bool {
        let Some(before) = self.char_before(pos) else {
            return false;
        };
        match self.tag_at(pos - 1) {
            Some(Tag::Comment) => true,
            // Inside unless the quote before the caret closed the string.
            Some(Tag::String) => {
                self.tag_at(pos) == Some(Tag::String)
                    || !(is_quote(before) && self.string_closes_at(pos - 1))
            }
            _ => false,
        }
    }

    /// Whether the quote at `pos` ends a string (rather than opening one).
    fn string_closes_at(&self, pos: usize) -> bool {
        pos > 0 && self.char_before(pos).is_some() && self.tag_at(pos - 1) == Some(Tag::String)
    }

    /// What typing `c` does at `s`, when it is more than inserting it.
    fn typed(&self, s: Selection, c: char) -> Option<Placed> {
        if !self.pairs() {
            return None;
        }
        let range = s.range();
        if !s.is_empty() {
            // Wrap the selection, keeping it selected.
            let close = closer(c).or_else(|| is_quote(c).then_some(c))?;
            let inner: String = self.rope.slice(range.clone()).to_string();
            let len = inner.chars().count();
            let (anchor, head) = if s.head >= s.anchor {
                (1, 1 + len)
            } else {
                (1 + len, 1)
            };
            return Some(Placed {
                range,
                text: format!("{c}{inner}{close}"),
                anchor,
                head,
            });
        }
        let pos = s.head;
        let next = self.char_at(pos);
        // Step over the closing bracket or quote.
        if next == Some(c) && (opener(c).is_some() || (is_quote(c) && self.in_text(pos))) {
            return Some(Placed::caret(pos..pos + 1, c.to_string(), 1));
        }
        if self.in_text(pos) {
            return None;
        }
        if let Some(close) = closer(c) {
            return opens_before(next).then(|| Placed::caret(pos..pos, format!("{c}{close}"), 1));
        }
        if !is_quote(c) {
            return None;
        }
        if self.language() == Language::Python && self.opens_triple(pos, c) {
            return Some(Placed::caret(pos..pos, c.to_string().repeat(4), 1));
        }
        (opens_before(next) && self.quote_may_open(pos))
            .then(|| Placed::caret(pos..pos, format!("{c}{c}"), 1))
    }

    /// Whether a quote typed at `pos` may open a string: not straight
    /// after a word (`don't`), unless the word is a string prefix.
    fn quote_may_open(&self, pos: usize) -> bool {
        let (line, column) = self.line_column(pos);
        let before: Vec<char> = self.rope.line(line).chars().take(column).collect();
        let word = before
            .iter()
            .rev()
            .take_while(|c| Class::of(**c) == Class::Word)
            .count();
        if word == 0 {
            return !before.last().is_some_and(|c| is_quote(*c));
        }
        let prefix: String = before[before.len() - word..].iter().collect();
        self.language() == Language::Python && string_prefix(&prefix)
    }

    /// Whether the third quote of a docstring is being typed: `""|`.
    fn opens_triple(&self, pos: usize, c: char) -> bool {
        let (line, column) = self.line_column(pos);
        if column < 2 || self.char_at(pos) == Some(c) {
            return false;
        }
        let before: Vec<char> = self.rope.line(line).chars().take(column).collect();
        let n = before.len();
        before[n - 1] == c && before[n - 2] == c && (n < 3 || before[n - 3] != c)
    }

    /// Applies `edits` with the selections they place, in selection order.
    fn transact_placed(&mut self, edits: Vec<Placed>, run: Option<Run>) -> bool {
        let starts: Vec<(usize, usize, usize)> = edits
            .iter()
            .map(|p| (p.range.start, p.anchor, p.head))
            .collect();
        let list = edits.into_iter().map(|p| (p.range, p.text)).collect();
        self.transact(list, run, move |m: &Mapper, before: &Selections| {
            let placed = starts
                .iter()
                .map(|&(start, anchor, head)| {
                    let at = m.map(start, false);
                    Selection::new(at + anchor, at + head)
                })
                .collect();
            Selections::new(placed, before.primary_index())
        })
    }

    /// Types `c` at every selection, pairing brackets and quotes where
    /// that applies. Returns `false` when plain typing should do.
    pub(crate) fn type_char(&mut self, c: char) -> bool {
        let all = self.selections.all().to_vec();
        let typed: Vec<Option<Placed>> = all.iter().map(|s| self.typed(*s, c)).collect();
        if typed.iter().all(Option::is_none) {
            return false;
        }
        let edits = all
            .iter()
            .zip(typed)
            .map(|(s, t)| t.unwrap_or_else(|| Placed::caret(s.range(), c.to_string(), 1)))
            .collect();
        self.transact_placed(edits, None);
        true
    }

    /// For Backspace at `pos`: the empty pair around it, to take away.
    pub(crate) fn empty_pair(&self, pos: usize) -> Option<Range<usize>> {
        if !self.pairs() {
            return None;
        }
        let before = self.char_before(pos)?;
        let after = self.char_at(pos)?;
        let pair = closer(before) == Some(after) || (is_quote(before) && before == after);
        (pair && !self.in_text(pos - 1)).then(|| pos - 1..pos + 1)
    }

    /// Enter at every caret: indented like the line, more after a `:` or
    /// an opening bracket, and between a pair the closing one goes on a
    /// line of its own.
    pub(crate) fn enter_placed(&mut self) {
        let edits = self
            .selections
            .all()
            .iter()
            .map(|s| {
                let range = s.range();
                let (line, column) = self.line_column(range.start);
                let current = self.rope.line(line);
                let indent_len = text::indent_len(current).min(column);
                let indent: String = current.chars().take(indent_len).collect();
                let before: String = current.chars().take(column).collect();
                let before = before.trim_end();
                let opens = before.chars().last().and_then(closer);
                let deeper = opens.is_some()
                    || (self.language() == Language::Python && before.ends_with(':'));
                let inner = if deeper {
                    format!("{indent}{}", " ".repeat(text::TAB_WIDTH))
                } else {
                    indent.clone()
                };
                let nl = self.line_ending;
                let mut text = format!("{nl}{inner}");
                let caret = text.chars().count();
                if opens.is_some() && opens == self.char_at(range.end) && self.pairs() {
                    text.push_str(nl);
                    text.push_str(&indent);
                }
                Placed::caret(range, text, caret)
            })
            .collect();
        self.transact_placed(edits, None);
    }

    /// The bracket at or before the primary caret and the one matching
    /// it, as character positions.
    #[must_use]
    pub fn matching_brackets(&self) -> Option<(usize, usize)> {
        let pos = self.selections.primary().head;
        if !self.selections.primary().is_empty() || !self.pairs() {
            return None;
        }
        let at = [Some(pos), pos.checked_sub(1)]
            .into_iter()
            .flatten()
            .filter(|&p| p < self.rope.len_chars())
            .find(|&p| {
                let c = self.rope.char(p);
                closer(c).is_some() || opener(c).is_some()
            })?;
        let text = self
            .tag_at(at)
            .is_some_and(|t| matches!(t, Tag::String | Tag::Comment));
        if text {
            return None;
        }
        self.match_of(at)
            .map(|other| (at.min(other), at.max(other)))
    }

    /// The position of the bracket matching the one at `at`, skipping
    /// brackets in strings and comments.
    fn match_of(&self, at: usize) -> Option<usize> {
        let c = self.rope.char(at);
        let (want, forward) = match (closer(c), opener(c)) {
            (Some(close), _) => (close, true),
            (_, Some(open)) => (open, false),
            _ => return None,
        };
        let mut depth = 0usize;
        let mut line_tags: Option<(usize, Vec<crate::syntax::Span>)> = None;
        let mut skipped = |p: usize| {
            let (line, column) = self.line_column(p);
            if line_tags.as_ref().is_none_or(|(l, _)| *l != line) {
                let spans = self.highlight(line..line + 1).pop().unwrap_or_default();
                line_tags = Some((line, spans));
            }
            line_tags.as_ref().is_some_and(|(_, spans)| {
                spans.iter().any(|s| {
                    s.range.contains(&column) && matches!(s.tag, Tag::String | Tag::Comment)
                })
            })
        };
        let mut chars = self.rope.chars_at(if forward { at + 1 } else { at });
        for step in 1..=MATCH_REACH {
            let d = if forward { chars.next() } else { chars.prev() };
            let Some(d) = d else {
                break;
            };
            if d != c && d != want {
                continue;
            }
            let p = if forward { at + step } else { at - step };
            if skipped(p) {
                continue;
            }
            if d == c {
                depth += 1;
            } else if depth == 0 {
                return Some(p);
            } else {
                depth -= 1;
            }
        }
        None
    }

    /// The units around `range`, smallest first: its word, string, the
    /// inside of its brackets and the brackets, its lines, its block and
    /// the whole text.
    fn units_around(&self, range: &Range<usize>) -> Vec<Range<usize>> {
        let mut out = Vec::new();
        let len = self.rope.len_chars();
        // The word, or the words the range's ends touch (so a call's
        // arguments grow to the call).
        let word = |p: usize| p < len && Class::of(self.rope.char(p)) == Class::Word;
        let mut start = range.start;
        while start > 0 && word(start - 1) {
            start -= 1;
        }
        let mut end = range.end;
        while word(end) {
            end += 1;
        }
        out.push(start..end);
        // The string, without and with its quotes.
        if let Some(s) = self.string_around(range) {
            out.extend(s);
        }
        // Brackets, from the innermost out.
        let mut from = range.clone();
        for _ in 0..64 {
            let Some(open) = self.enclosing_open(from.start, from.end) else {
                break;
            };
            let Some(close) = self.match_of(open) else {
                break;
            };
            let inner = open + 1..close;
            out.push(self.trimmed(&inner));
            out.push(inner);
            out.push(open..close + 1);
            from = open..close + 1;
        }
        // The lines, without their indent and with it.
        let first = self.rope.char_to_line(range.start);
        let last = self.rope.char_to_line(range.end.max(range.start));
        let lines = self.rope.line_to_char(first)..self.line_end(last);
        out.push(self.trimmed(&lines));
        out.push(lines);
        // The block: the lines indented at least as deep, then its header.
        out.extend(self.block_around(first, last));
        out.push(0..len);
        out
    }

    /// The end of line `line`, before its line break.
    fn line_end(&self, line: usize) -> usize {
        self.rope.line_to_char(line) + text::content(self.rope.line(line)).len_chars()
    }

    /// `range` without the space and line breaks at its ends.
    fn trimmed(&self, range: &Range<usize>) -> Range<usize> {
        let blank = |p: usize| matches!(Class::of(self.rope.char(p)), Class::Space | Class::Break);
        let (mut s, mut e) = (range.start, range.end);
        while s < e && blank(s) {
            s += 1;
        }
        while e > s && blank(e - 1) {
            e -= 1;
        }
        s..e
    }

    /// The string `range` is in: its text, then with its quotes.
    fn string_around(&self, range: &Range<usize>) -> Option<[Range<usize>; 2]> {
        let (line, column) = self.line_column(range.start);
        let spans = self.highlight(line..line + 1).pop()?;
        let start = self.rope.line_to_char(line);
        let span = spans.iter().find(|s| {
            s.tag == Tag::String && s.range.start <= column && start + s.range.end >= range.end
        })?;
        let outer = start + span.range.start..start + span.range.end;
        let chars: Vec<char> = self.rope.slice(outer.clone()).chars().collect();
        let open = chars.iter().position(|c| is_quote(*c))?;
        let quote = chars[open];
        let run = chars[open..]
            .iter()
            .take_while(|c| **c == quote)
            .count()
            .min(3);
        let run = if run == 2 && chars.len() == open + 2 {
            1
        } else {
            run
        };
        let tail = chars
            .iter()
            .rev()
            .take_while(|c| **c == quote)
            .count()
            .min(run);
        let inner = outer.start + open + run..outer.end - tail;
        (inner.start <= inner.end).then_some([inner, outer])
    }

    /// The opening bracket before `start` that is not closed before it.
    fn enclosing_open(&self, start: usize, end: usize) -> Option<usize> {
        let mut depth = [0usize; 3];
        let slot = |c: char| match c {
            '(' | ')' => 0,
            '[' | ']' => 1,
            _ => 2,
        };
        let mut p = start;
        let floor = start.saturating_sub(MATCH_REACH);
        while p > floor {
            p -= 1;
            let c = self.rope.char(p);
            if opener(c).is_some() {
                if !self.is_text_at(p) {
                    depth[slot(c)] += 1;
                }
            } else if closer(c).is_some() && !self.is_text_at(p) {
                let d = &mut depth[slot(c)];
                if *d == 0 {
                    // It must close after the range to enclose it.
                    if self.match_of(p).is_some_and(|close| close >= end) {
                        return Some(p);
                    }
                } else {
                    *d -= 1;
                }
            }
        }
        None
    }

    /// Whether the character at `p` is in a string or a comment.
    fn is_text_at(&self, p: usize) -> bool {
        matches!(self.tag_at(p), Some(Tag::String | Tag::Comment))
    }

    /// The block lines `first..=last` sit in: the lines around indented at
    /// least as deep, then those with the line that heads them.
    fn block_around(&self, first: usize, last: usize) -> Vec<Range<usize>> {
        let indent = |l: usize| {
            let line = self.rope.line(l);
            (text::content(line).len_chars() > text::indent_len(line))
                .then(|| text::indent_len(line))
        };
        let Some(depth) = (first..=last).filter_map(indent).min() else {
            return Vec::new();
        };
        if depth == 0 {
            return Vec::new();
        }
        let lines = self.rope.len_lines();
        let inside = |l: usize| indent(l).is_none_or(|d| d >= depth);
        let mut top = first;
        while top > 0 && inside(top - 1) {
            top -= 1;
        }
        let mut bottom = last;
        while bottom + 1 < lines && inside(bottom + 1) {
            bottom += 1;
        }
        // Blank lines after the block are not part of it.
        while bottom > last && indent(bottom).is_none() {
            bottom -= 1;
        }
        let body = self.rope.line_to_char(top)..self.line_end(bottom);
        let mut out = vec![self.trimmed(&body), body.clone()];
        if top > 0 {
            let head = self.rope.line_to_char(top - 1);
            out.push(self.trimmed(&(head..body.end)));
        }
        out
    }

    /// Grows every selection to the next unit around it.
    pub(crate) fn extend_selection(&mut self) {
        let before = self.selections.clone();
        let grown: Vec<Selection> = before
            .all()
            .iter()
            .map(|s| {
                let r = s.range();
                self.units_around(&r)
                    .into_iter()
                    .filter(|u| u.start <= r.start && u.end >= r.end && u.len() > r.len())
                    .min_by_key(Range::len)
                    .map_or(*s, |u| Selection::new(u.start, u.end))
            })
            .collect();
        let after = Selections::new(grown, before.primary_index());
        if after != before {
            self.grown.push(before);
            self.set_selections(after.clone());
            self.grown_to = Some(after);
            self.history_close();
        }
    }

    /// Takes back the last Extend Selection, if nothing moved since.
    pub(crate) fn shrink_selection(&mut self) {
        if self.grown_to.as_ref() != Some(&self.selections) {
            self.grown.clear();
            return;
        }
        if let Some(back) = self.grown.pop() {
            self.set_selections(back.clone());
            self.grown_to = (!self.grown.is_empty()).then_some(back);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{Action, Editor, Language, Motion, Selection, Selections};

    /// Applies `actions` to Python text marked with `|` for a caret and
    /// `«` `»` for a selection's anchor and head (brackets are text here),
    /// and shows the result marked the same way.
    fn py(marked: &str, actions: &[Action]) -> String {
        let mut text = String::new();
        let mut list = Vec::new();
        let mut anchor = None;
        for c in marked.chars() {
            let at = text.chars().count();
            match c {
                '|' => list.push(Selection::caret(at)),
                '«' => anchor = Some(at),
                '»' => list.push(Selection::new(anchor.take().unwrap(), at)),
                _ => text.push(c),
            }
        }
        let mut e = Editor::new(&text, Language::Python);
        let primary = list.len() - 1;
        e.selections = Selections::new(list, primary);
        for a in actions {
            let _changed = e.apply(a.clone());
        }
        let mut marks: Vec<(usize, char)> = Vec::new();
        for s in e.selections().all() {
            if s.is_empty() {
                marks.push((s.head, '|'));
            } else {
                marks.extend([(s.anchor, '«'), (s.head, '»')]);
            }
        }
        marks.sort_unstable();
        let mut out = String::new();
        let chars: Vec<char> = e.text().chars().collect();
        for i in 0..=chars.len() {
            for (_, m) in marks.iter().filter(|(at, _)| *at == i) {
                out.push(*m);
            }
            if let Some(c) = chars.get(i) {
                out.push(*c);
            }
        }
        out
    }

    fn typing(text: &str) -> Vec<Action> {
        text.chars()
            .map(|c| Action::Insert(c.to_string()))
            .collect()
    }

    #[test]
    fn pairs_brackets_and_steps_over_the_closer() {
        assert_eq!(py("x = |", &typing("(")), "x = (|)");
        assert_eq!(py("x = |", &typing("(1)")), "x = (1)|", "typed over");
        assert_eq!(py("f(|)", &typing("[")), "f([|])", "before a closer");
        assert_eq!(py("|abc", &typing("(")), "(|abc", "not before a word");
        assert_eq!(py("x = |", &typing("{")), "x = {|}");
    }

    #[test]
    fn pairs_quotes_where_a_string_can_start() {
        assert_eq!(py("x = |", &typing("\"")), "x = \"|\"");
        assert_eq!(py("x = |", &typing("\"a\"")), "x = \"a\"|", "typed over");
        assert_eq!(py("# don|", &typing("'")), "# don'|", "in a comment");
        assert_eq!(py("don|", &typing("'")), "don'|", "after a word");
        assert_eq!(py("x = f|", &typing("'")), "x = f'|'", "after a prefix");
        assert_eq!(py("x = \"a|\"", &typing("(")), "x = \"a(|\"", "in a string");
        assert_eq!(py("|", &typing("\"\"\"")), "\"\"\"|\"\"\"", "docstring");
    }

    #[test]
    fn wraps_a_selection() {
        assert_eq!(py("x = «ab»", &typing("(")), "x = («ab»)");
        assert_eq!(py("x = «ab»", &typing("\"")), "x = \"«ab»\"");
        assert_eq!(py("x = «ab»", &typing("[")), "x = [«ab»]");
    }

    #[test]
    fn backspace_takes_an_empty_pair() {
        assert_eq!(py("f(|)", &[Action::Backspace]), "f|");
        assert_eq!(py("x = \"|\"", &[Action::Backspace]), "x = |");
        assert_eq!(py("f(a|)", &[Action::Backspace]), "f(|)");
    }

    #[test]
    fn enter_between_a_pair_opens_a_line() {
        assert_eq!(py("x = [|]", &[Action::Enter]), "x = [\n    |\n]");
        assert_eq!(py("    f(|", &[Action::Enter]), "    f(\n        |");
        assert_eq!(py("if x:|", &[Action::Enter]), "if x:\n    |");
    }

    #[test]
    fn plain_text_pairs_nothing() {
        let mut e = Editor::new("", Language::Plain);
        let _changed = e.apply(Action::Insert("(".into()));
        assert_eq!(e.text(), "(");
    }

    #[test]
    fn matches_the_bracket_at_the_caret() {
        let mut e = Editor::new("f(a, [b], \")\")\n", Language::Python);
        let _ = e.apply(Action::Move(Motion::Right, false));
        assert_eq!(e.matching_brackets(), Some((1, 13)), "skips the string");
        let _ = e.apply(Action::Move(Motion::End, false));
        assert_eq!(e.matching_brackets(), Some((1, 13)), "after the closer");
        let _ = e.apply(Action::Move(Motion::DocumentStart, false));
        assert_eq!(e.matching_brackets(), None);
    }

    #[test]
    fn extends_and_shrinks_the_selection() {
        let text = "def f():\n    return g(alpha, \"be ta\")\n";
        let mut e = Editor::new(text, Language::Python);
        let at = text.find("pha").unwrap();
        e.select(at..at);
        let mut grown = Vec::new();
        for _ in 0..8 {
            let _ = e.apply(Action::ExtendSelection);
            grown.push(e.selected_text());
        }
        assert_eq!(
            grown,
            [
                "alpha",
                "alpha, \"be ta\"",
                "(alpha, \"be ta\")",
                "g(alpha, \"be ta\")",
                "return g(alpha, \"be ta\")",
                "    return g(alpha, \"be ta\")",
                "def f():\n    return g(alpha, \"be ta\")",
                text,
            ]
        );
        let _ = e.apply(Action::ShrinkSelection);
        let _ = e.apply(Action::ShrinkSelection);
        assert_eq!(e.selected_text(), "    return g(alpha, \"be ta\")");
        let at = text.find("ta\"").unwrap();
        e.select(at..at);
        let _ = e.apply(Action::ExtendSelection);
        let _ = e.apply(Action::ExtendSelection);
        assert_eq!(e.selected_text(), "be ta", "the string's text");
    }
}
