// SPDX-License-Identifier: Apache-2.0
//! Navigation, as in JetBrains IDEs: Recent Files (Ctrl+E), File Structure
//! (Ctrl+F12), Find in Files (Ctrl+Shift+F), and Back and Forward
//! (Ctrl+Alt+←/→) through the places you have been.
//!
//! A place is recorded when you leave it: for another file, or by a jump
//! of many lines at once (Go to Line, a click far away, a result picked in
//! one of these popups). Typing and arrowing through a file record nothing.

use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;

use iced::Task;
use iced::widget::Id;

use super::{App, Message, TabContent, TabId, blocking, document};
use crate::search::score;
use crate::structure::{self, Symbol, SymbolKind};
use crate::textsearch::{self, Found, Source};

/// The input of the navigation popups.
pub(crate) const NAV_INPUT: Id = Id::new("navigate");
/// How many places Back can go to.
const HISTORY: usize = 60;
/// How many lines the caret must move at once for the move to count as
/// leaving a place.
const JUMP: usize = 10;
/// The list of a navigation popup.
pub(crate) const NAV_LIST: Id = Id::new("navigate-list");
/// Height of a row, in logical pixels.
pub(crate) const ROW: f32 = 28.0;
/// Space above the first row and below the last.
pub(crate) const LIST_PAD: f32 = 6.0;
/// The tallest the list grows before it scrolls.
pub(crate) const LIST_HEIGHT: f32 = 12.0 * ROW + 2.0 * LIST_PAD;
/// How many files Recent Files lists.
pub(crate) const RECENT: usize = 30;

/// Which navigation popup is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Navigator {
    Recent,
    Structure,
    FindInFiles,
}

impl Navigator {
    pub(crate) const fn title(self) -> &'static str {
        match self {
            Self::Recent => "Recent Files",
            Self::Structure => "File Structure",
            Self::FindInFiles => "Find in Files",
        }
    }
}

/// A place in a file: a line and column (1-based, the column in
/// characters), or a selection of bytes on the line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Place {
    pub path: PathBuf,
    pub line: usize,
    pub column: usize,
    pub select: Option<(usize, usize)>,
}

impl Place {
    pub(crate) const fn at(path: PathBuf, line: usize, column: usize) -> Self {
        Self {
            path,
            line,
            column,
            select: None,
        }
    }
}

/// Where navigation stands.
#[derive(Debug, Clone, Default)]
pub(crate) struct Navigation {
    pub popup: Option<NavPopup>,
    /// Files you have been in, the latest first.
    pub recent: Vec<PathBuf>,
    back: Vec<Place>,
    forward: Vec<Place>,
    /// Where you were after the last update.
    here: Option<Place>,
    /// Going Back or Forward, which records nothing.
    traveling: bool,
    /// A place to go once its file has loaded.
    pending: Option<(TabId, Place)>,
}

impl Navigation {
    /// Whether Find in Files is still reading the project.
    pub(crate) fn is_reading(&self) -> bool {
        self.popup
            .as_ref()
            .is_some_and(|p| p.kind == Navigator::FindInFiles && p.sources.is_none())
    }

    #[cfg(test)]
    pub(crate) fn can_go_back(&self) -> bool {
        !self.back.is_empty()
    }

    #[cfg(test)]
    pub(crate) fn can_go_forward(&self) -> bool {
        !self.forward.is_empty()
    }

    fn leave(&mut self, place: Place) {
        if self.back.last() != Some(&place) {
            self.back.push(place);
        }
        if self.back.len() > HISTORY {
            self.back.remove(0);
        }
    }
}

/// An open navigation popup.
#[derive(Debug, Clone)]
pub(crate) struct NavPopup {
    pub kind: Navigator,
    pub query: String,
    pub selected: usize,
    /// Find in Files: whether case matters.
    pub match_case: bool,
    /// Find in Files: the text searched, once read.
    sources: Option<Arc<[Source]>>,
    pub found: Found,
    /// How far the list is scrolled.
    scroll: f32,
    /// File Structure: the file outlined, and its outline.
    path: PathBuf,
    outline: Vec<Symbol>,
}

/// Navigation events.
#[derive(Debug, Clone)]
pub(crate) enum NavEvent {
    Open(Navigator),
    Input(String),
    Pick(usize),
    MatchCase,
    Close,
    /// Find in Files: the project's text, read.
    Read(Arc<[Source]>),
    /// The list scrolled to this offset.
    Scrolled(f32),
}

/// What a row shows beside its title.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum NavIcon {
    File(PathBuf),
    Symbol(SymbolKind),
    /// A line of text found in a file.
    Text,
}

/// A row of a navigation popup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NavItem {
    pub icon: NavIcon,
    pub title: String,
    /// Shown faintly after the title.
    pub detail: String,
    /// Shown at the row's right end.
    pub trailing: String,
    /// Bytes of the title to mark, as found matches.
    pub marks: Vec<Range<usize>>,
    pub depth: usize,
    pub place: Place,
}

impl App {
    pub(super) fn nav_event(&mut self, event: NavEvent) -> Task<Message> {
        match event {
            NavEvent::Open(kind) => self.open_navigator(kind),
            NavEvent::Input(query) => {
                if let Some(p) = &mut self.nav.popup {
                    p.query = query;
                    p.selected = 0;
                }
                self.refind();
                Task::none()
            }
            NavEvent::Pick(index) => self.pick(index),
            NavEvent::MatchCase => {
                if let Some(p) = &mut self.nav.popup {
                    p.match_case = !p.match_case;
                }
                self.refind();
                Task::none()
            }
            NavEvent::Close => {
                self.nav.popup = None;
                self.focus_editor()
            }
            NavEvent::Scrolled(y) => {
                if let Some(p) = &mut self.nav.popup {
                    p.scroll = y;
                }
                Task::none()
            }
            NavEvent::Read(sources) => {
                if let Some(p) = &mut self.nav.popup {
                    p.sources = Some(sources);
                }
                self.refind();
                self.maybe_capture()
            }
        }
    }

    /// Opens the popup `--menu` asked for, for screenshots.
    pub(super) fn open_asked_navigator(&mut self, asked: &str) -> Option<Task<Message>> {
        let (kind, query) = match asked {
            "recent" => (Navigator::Recent, None),
            "structure" => (Navigator::Structure, None),
            _ => (Navigator::FindInFiles, Some(asked.strip_prefix("find=")?)),
        };
        let task = self.open_navigator(kind);
        if let (Some(p), Some(q)) = (&mut self.nav.popup, query) {
            q.clone_into(&mut p.query);
        }
        Some(task)
    }

    fn open_navigator(&mut self, kind: Navigator) -> Task<Message> {
        // Ctrl+E again moves down the list, as in JetBrains IDEs.
        if let Some(p) = &mut self.nav.popup
            && p.kind == kind
        {
            let count = self.nav_items().len();
            if let Some(p) = &mut self.nav.popup {
                p.selected = (p.selected + 1) % count.max(1);
            }
            return Task::none();
        }
        let (path, outline, selected) = match kind {
            Navigator::Structure => {
                let Some(tab) = self.active_tab() else {
                    return Task::none();
                };
                let TabContent::Document(doc) = &tab.content else {
                    return Task::none();
                };
                let ext = tab.path.extension().and_then(|e| e.to_str()).unwrap_or("");
                let outline = structure::outline(ext, &doc.text());
                let line = doc.position().0 - 1;
                let at = structure::enclosing(&outline, line).unwrap_or(0);
                (tab.path.clone(), outline, at)
            }
            // The file you came from: Ctrl+E, Enter goes back to it.
            Navigator::Recent => (PathBuf::new(), Vec::new(), 1),
            Navigator::FindInFiles => (PathBuf::new(), Vec::new(), 0),
        };
        let query = if kind == Navigator::FindInFiles {
            self.selected_word().unwrap_or_default()
        } else {
            String::new()
        };
        self.go_to = None;
        self.popup = None;
        self.nav.popup = Some(NavPopup {
            kind,
            query,
            selected,
            match_case: false,
            sources: None,
            found: Found::default(),
            scroll: 0.0,
            path,
            outline,
        });
        let count = self.nav_items().len();
        if let Some(p) = &mut self.nav.popup {
            p.selected = p.selected.min(count.saturating_sub(1));
        }
        let focus = Task::batch([
            iced::widget::operation::focus(NAV_INPUT),
            self.reveal_selected(),
        ]);
        if kind == Navigator::FindInFiles {
            Task::batch([focus, self.read_sources()])
        } else {
            focus
        }
    }

    /// The active editor's selection, if it is on one line.
    fn selected_word(&self) -> Option<String> {
        let TabContent::Document(doc) = &self.active_tab()?.content else {
            return None;
        };
        let text = doc.editor.selected_text();
        (!text.is_empty() && !text.contains('\n')).then_some(text)
    }

    /// Reads the project's text files in the background.
    fn read_sources(&self) -> Task<Message> {
        let files: Vec<_> = self
            .files
            .iter()
            .map(|f| (f.path.clone(), f.relative.clone()))
            .collect();
        let open: Vec<_> = self
            .tabs
            .iter()
            .filter_map(|t| match &t.content {
                TabContent::Document(d) => Some((t.path.clone(), d.text())),
                _ => None,
            })
            .collect();
        Task::perform(
            blocking(move || Ok(textsearch::sources(&files, &open))),
            |r: Result<Vec<Source>, String>| {
                Message::Nav(NavEvent::Read(Arc::from(r.unwrap_or_default())))
            },
        )
    }

    /// Searches again for Find in Files' query.
    fn refind(&mut self) {
        let Some(p) = &mut self.nav.popup else {
            return;
        };
        if p.kind == Navigator::FindInFiles
            && let Some(sources) = &p.sources
        {
            p.found = textsearch::find(sources, &p.query, p.match_case);
        }
    }

    /// The rows of the open navigation popup.
    pub(crate) fn nav_items(&self) -> Vec<NavItem> {
        let Some(p) = &self.nav.popup else {
            return Vec::new();
        };
        match p.kind {
            Navigator::Recent => self.recent_items(&p.query),
            Navigator::Structure => structure_items(p),
            Navigator::FindInFiles => found_items(p),
        }
    }

    fn recent_items(&self, query: &str) -> Vec<NavItem> {
        let root = self.state_dir.parent();
        // Files you have been in, then the other open tabs.
        let mut paths: Vec<&PathBuf> = self.nav.recent.iter().collect();
        for tab in self.tabs.iter().rev() {
            if tab.path.is_file() && !paths.contains(&&tab.path) {
                paths.push(&tab.path);
            }
        }
        let mut items: Vec<(u32, NavItem)> = paths
            .into_iter()
            .filter_map(|path| {
                let name = path.file_name()?.to_string_lossy().into_owned();
                let s = score(query.trim(), &name)?;
                let dir = path.parent().map_or_else(String::new, |d| {
                    let d = root.and_then(|r| d.strip_prefix(r).ok()).unwrap_or(d);
                    d.to_string_lossy().replace('\\', "/")
                });
                Some((
                    s,
                    NavItem {
                        icon: NavIcon::File(path.clone()),
                        title: name,
                        detail: String::new(),
                        trailing: dir,
                        marks: Vec::new(),
                        depth: 0,
                        place: self.last_place_in(path),
                    },
                ))
            })
            .collect();
        if !query.trim().is_empty() {
            items.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
        }
        items.into_iter().map(|(_, i)| i).collect()
    }

    /// Where the caret is in `path` if it is open, else its top.
    fn last_place_in(&self, path: &PathBuf) -> Place {
        let caret = self
            .tabs
            .iter()
            .find(|t| &t.path == path)
            .and_then(|t| match &t.content {
                TabContent::Document(d) => Some(d.position()),
                _ => None,
            });
        let (line, column) = caret.unwrap_or((1, 1));
        Place::at(path.clone(), line, column)
    }

    fn pick(&mut self, index: usize) -> Task<Message> {
        let Some(item) = self.nav_items().into_iter().nth(index) else {
            return Task::none();
        };
        self.nav.popup = None;
        self.go_to_place(item.place)
    }

    /// Goes to `place`, opening its file if need be.
    pub(super) fn go_to_place(&mut self, place: Place) -> Task<Message> {
        let open = self.open(place.path.clone());
        let Some(id) = self.active else {
            return open;
        };
        let Some(tab) = self.tab_mut(id) else {
            return open;
        };
        match &mut tab.content {
            TabContent::Loading => {
                self.nav.pending = Some((id, place));
                open
            }
            TabContent::Document(doc) => {
                place_caret(doc, &place);
                Task::batch([
                    open,
                    iced::widget::operation::focus(document::editor_id(id)),
                ])
            }
            _ => open,
        }
    }

    /// Goes to the place a file was opened for, now that it has loaded.
    pub(super) fn go_to_pending_place(&mut self, id: TabId) -> Task<Message> {
        let Some((pending, place)) = self.nav.pending.take() else {
            return Task::none();
        };
        if pending != id {
            self.nav.pending = Some((pending, place));
            return Task::none();
        }
        match self.tab_mut(id).map(|t| &mut t.content) {
            Some(TabContent::Document(doc)) => {
                place_caret(doc, &place);
                iced::widget::operation::focus(document::editor_id(id))
            }
            _ => Task::none(),
        }
    }

    fn focus_editor(&self) -> Task<Message> {
        match self.active_tab() {
            Some(t) if matches!(t.content, TabContent::Document(_)) => {
                iced::widget::operation::focus(document::editor_id(t.id))
            }
            _ => Task::none(),
        }
    }

    /// Where you are: the active file and its caret.
    fn place_here(&self) -> Option<Place> {
        let tab = self.active_tab()?;
        match &tab.content {
            TabContent::Document(d) => {
                let (line, column) = d.position();
                Some(Place::at(tab.path.clone(), line, column))
            }
            TabContent::Table(_) => Some(Place::at(tab.path.clone(), 1, 1)),
            _ => None,
        }
    }

    /// Notes where you are after an update: the file goes to the top of
    /// Recent Files, and the place you left, if you left one, onto Back.
    pub(super) fn track_place(&mut self) {
        let here = self.place_here();
        if let Some(p) = &here
            && self.nav.recent.first() != Some(&p.path)
        {
            self.nav.recent.retain(|r| r != &p.path);
            self.nav.recent.insert(0, p.path.clone());
            self.nav.recent.truncate(RECENT);
        }
        let left = match (&self.nav.here, &here) {
            (Some(a), Some(b)) => a.path != b.path || a.line.abs_diff(b.line) >= JUMP,
            (Some(_), None) => true,
            (None, _) => false,
        };
        if left
            && !self.nav.traveling
            && let Some(a) = self.nav.here.take()
        {
            self.nav.leave(a);
            self.nav.forward.clear();
        }
        if here.is_some() {
            self.nav.traveling = false;
        }
        self.nav.here = here;
    }

    /// Goes back to the place you were before, or forward again.
    pub(super) fn travel(&mut self, back: bool) -> Task<Message> {
        let next = if back {
            self.nav.back.pop()
        } else {
            self.nav.forward.pop()
        };
        let Some(to) = next else {
            return Task::none();
        };
        if let Some(here) = self.place_here() {
            if back {
                self.nav.forward.push(here);
            } else {
                self.nav.leave(here);
            }
        }
        self.nav.traveling = true;
        self.go_to_place(to)
    }

    /// Keys in a navigation popup: arrows choose, Enter goes, Esc closes,
    /// Alt+C toggles Match Case in Find in Files.
    pub(super) fn nav_key(&mut self, chord: crate::keymap::Chord) -> Option<Task<Message>> {
        use crate::keymap::KeyCode;
        let kind = self.nav.popup.as_ref()?.kind;
        if chord.alt && chord.key == KeyCode::Char('c') && kind == Navigator::FindInFiles {
            return Some(self.nav_event(NavEvent::MatchCase));
        }
        if chord.is_global() {
            return None;
        }
        let count = self.nav_items().len();
        let p = self.nav.popup.as_mut()?;
        match chord.key {
            KeyCode::Escape => Some(self.nav_event(NavEvent::Close)),
            KeyCode::Down => {
                p.selected = (p.selected + 1) % count.max(1);
                Some(self.reveal_selected())
            }
            KeyCode::Up => {
                p.selected = p
                    .selected
                    .checked_sub(1)
                    .unwrap_or_else(|| count.saturating_sub(1));
                Some(self.reveal_selected())
            }
            KeyCode::Enter => {
                let selected = p.selected;
                Some(self.pick(selected))
            }
            _ => None,
        }
    }

    /// Scrolls the list so the selected row shows.
    fn reveal_selected(&mut self) -> Task<Message> {
        let Some(p) = &mut self.nav.popup else {
            return Task::none();
        };
        let Some(y) = reveal(p.selected, p.scroll) else {
            return Task::none();
        };
        p.scroll = y;
        iced::widget::operation::scroll_to(
            NAV_LIST,
            iced::widget::scrollable::AbsoluteOffset {
                x: None,
                y: Some(y),
            },
        )
    }

    /// The text around Find in Files' selected match: up to `around` lines
    /// either side, each with its line number, and which line is the match.
    pub(crate) fn nav_preview(&self, around: usize) -> Option<Preview> {
        let p = self.nav.popup.as_ref()?;
        let m = p.found.matches.get(p.selected)?;
        let source = p.sources.as_ref()?.get(m.source)?;
        let first = m.line.saturating_sub(around);
        let language = dataworks_lang::Language::from_extension(
            source
                .path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or(""),
        );
        let mut state = dataworks_lang::LineState::Start;
        let lines = source
            .text
            .lines()
            .enumerate()
            .skip(first)
            .take(2 * around + 1)
            .map(|(n, l)| {
                let (spans, next) = dataworks_lang::highlight_line(language, l, state);
                state = next;
                (n + 1, l.to_owned(), spans)
            })
            .collect();
        let name = source
            .path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let file = if source.relative.is_empty() {
            name
        } else {
            format!("{}/{name}", source.relative)
        };
        Some(Preview {
            file,
            lines,
            line: m.line + 1,
            marks: m.marks.clone(),
        })
    }
}

/// Where to scroll a list scrolled to `scroll` so row `index` shows, if it
/// does not.
#[allow(clippy::cast_precision_loss, reason = "row counts are small")]
fn reveal(index: usize, scroll: f32) -> Option<f32> {
    let top = LIST_PAD + index as f32 * ROW;
    let view = LIST_HEIGHT - 2.0 * LIST_PAD;
    if top < scroll + LIST_PAD {
        Some((top - LIST_PAD).max(0.0))
    } else if top + ROW > scroll + LIST_PAD + view {
        Some(top + ROW - view - LIST_PAD)
    } else {
        None
    }
}

/// Lines of a file around a match.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Preview {
    pub file: String,
    /// Line numbers (1-based), their text and its colors.
    pub lines: Vec<(usize, String, Vec<dataworks_lang::Span>)>,
    /// The match's line, 1-based.
    pub line: usize,
    /// The matches' bytes on their line.
    pub marks: Vec<Range<usize>>,
}

fn place_caret(doc: &mut super::Document, place: &Place) {
    match place.select {
        Some((start, end)) => doc.select(place.line.saturating_sub(1), start, end),
        None => doc.go_to(place.line, Some(place.column)),
    }
}

fn structure_items(p: &NavPopup) -> Vec<NavItem> {
    let query = p.query.trim();
    let mut items: Vec<(u32, usize, NavItem)> = p
        .outline
        .iter()
        .enumerate()
        .filter_map(|(i, s)| {
            let score = score(query, &s.name)?;
            Some((
                score,
                i,
                NavItem {
                    icon: NavIcon::Symbol(s.kind),
                    title: s.name.clone(),
                    detail: s.detail.clone(),
                    trailing: String::new(),
                    marks: Vec::new(),
                    // A filtered list is flat.
                    depth: if query.is_empty() { s.depth } else { 0 },
                    place: Place::at(p.path.clone(), s.line + 1, s.column + 1),
                },
            ))
        })
        .collect();
    if !query.is_empty() {
        items.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    }
    items.into_iter().map(|(_, _, i)| i).collect()
}

fn found_items(p: &NavPopup) -> Vec<NavItem> {
    let Some(sources) = &p.sources else {
        return Vec::new();
    };
    p.found
        .matches
        .iter()
        .map(|m| {
            let source = &sources[m.source];
            // Leading space is dropped, and a long line is cut to the part
            // around the first match; the marks move with them.
            let (title, marks) = clip(&m.text, &m.marks);
            let first = m.marks.first().map_or((0, 0), |r| (r.start, r.end));
            let name = source
                .path
                .file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            NavItem {
                icon: NavIcon::Text,
                title,
                detail: String::new(),
                trailing: format!("{name} {}", m.line + 1),
                marks,
                depth: 0,
                place: Place {
                    path: source.path.clone(),
                    line: m.line + 1,
                    column: 1,
                    select: Some(first),
                },
            }
        })
        .collect()
}

/// Characters kept before a match when a long line is cut.
const BEFORE: usize = 40;
/// How far into a line a match may end before the line is cut in front of
/// it: about what a row shows.
const FITS: usize = 80;
/// The most characters of a line shown.
const SHOWN: usize = 120;

/// `line` without its leading space, cut to the part around the first of
/// `marks` if it is long, with `…` where it was cut; and where the marks
/// still shown are in it.
fn clip(line: &str, marks: &[Range<usize>]) -> (String, Vec<Range<usize>>) {
    let mark = marks.first().cloned().unwrap_or(0..0);
    let lead = line.len() - line.trim_start().len();
    let mut start = lead.min(mark.start);
    let chars_before = line[start..mark.start].chars().count();
    let mut prefix = "";
    if line[start..mark.end].chars().count() > FITS && chars_before > BEFORE {
        let skip = chars_before - BEFORE;
        start += line[start..].char_indices().nth(skip).map_or(0, |(i, _)| i);
        prefix = "…";
    }
    let mut end = line.len();
    let mut suffix = "";
    if line[start..].chars().count() > SHOWN {
        end = start
            + line[start..]
                .char_indices()
                .nth(SHOWN)
                .map_or(line.len() - start, |(i, _)| i);
        end = end.max(mark.end);
        suffix = "…";
    }
    let shift = |r: &Range<usize>| prefix.len() + r.start - start..prefix.len() + r.end - start;
    (
        format!("{prefix}{}{suffix}", &line[start..end]),
        marks
            .iter()
            .filter(|r| start <= r.start && r.end <= end)
            .map(shift)
            .collect(),
    )
}

#[cfg(test)]
#[allow(
    clippy::single_range_in_vec_init,
    reason = "a list of marks that holds one"
)]
mod tests {
    use super::*;

    #[test]
    fn long_lines_are_cut_around_the_match() {
        let (s, m) = clip("    fare = fare", &[4..8, 11..15]);
        assert_eq!((s.as_str(), m), ("fare = fare", vec![0..4, 7..11]));
        let fits = format!("{}fare", "a".repeat(60));
        let (s, m) = clip(&fits, &[60..64]);
        assert_eq!(
            (s.len(), m),
            (64, vec![60..64]),
            "a line that fits is whole"
        );
        let long = format!("{}fare{}fare", "a".repeat(100), "b".repeat(200));
        let (s, m) = clip(&long, &[100..104, 304..308]);
        assert!(s.starts_with('…') && s.ends_with('…'));
        assert_eq!(m.len(), 1, "a match cut off is not marked");
        assert_eq!(&s[m[0].clone()], "fare");
        assert_eq!(s[m[0].start..].chars().count(), 1 + SHOWN - BEFORE - 1 + 1);
        let wide = format!("{}é{}", "ü".repeat(50), "x");
        let at = wide.find('é').unwrap();
        let (s, m) = clip(&wide, &[at..at + 2]);
        assert_eq!(&s[m[0].clone()], "é", "multibyte characters stay whole");
    }
}

#[cfg(test)]
mod app_tests {
    use std::fmt::Write as _;
    use std::fs;
    use std::path::Path;

    use iced::keyboard::key::Named;

    use super::*;
    use crate::app::tests::{app, named, open_now};
    use crate::app::{GoToEvent, load};
    use crate::args::Args;
    use crate::keymap::Command;

    fn project() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let d = tempfile::tempdir().unwrap();
        let mut a = String::from("TRIPS = 1\n\n");
        for i in 0..20 {
            let _ok = writeln!(a, "def f{i}(x):\n    return x  # fare\n");
        }
        fs::write(d.path().join("a.py"), &a).unwrap();
        fs::write(d.path().join("b.sql"), "SELECT fare FROM trips;\n").unwrap();
        let (pa, pb) = (d.path().join("a.py"), d.path().join("b.sql"));
        (d, pa, pb)
    }

    fn line(a: &App) -> usize {
        match &a.active_tab().unwrap().content {
            TabContent::Document(d) => d.position().0,
            _ => 0,
        }
    }

    fn path(a: &App) -> &Path {
        &a.active_tab().unwrap().path
    }

    fn go_to_line(a: &mut App, n: usize) {
        let _task = a.update(Message::GoTo(GoToEvent::Open));
        let _task = a.update(Message::GoTo(GoToEvent::Input(n.to_string())));
        let _task = a.update(Message::GoTo(GoToEvent::Submit));
    }

    #[test]
    fn back_and_forward_retrace_jumps_and_files() {
        let (d, pa, pb) = project();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        open_now(&mut a, pa.clone());
        go_to_line(&mut a, 3);
        assert!(!a.nav.can_go_back(), "a short move is not a jump");
        go_to_line(&mut a, 40);
        assert!(a.nav.can_go_back(), "a long one is");
        open_now(&mut a, pb.clone());
        let _task = a.update(Message::Command(Command::Back));
        assert_eq!((path(&a), line(&a)), (pa.as_path(), 40), "back to the file");
        let _task = a.update(Message::Command(Command::Back));
        assert_eq!(line(&a), 3, "back past the jump");
        let _task = a.update(Message::Command(Command::Back));
        assert_eq!(line(&a), 3, "nothing further back");
        let _task = a.update(Message::Command(Command::Forward));
        assert_eq!(line(&a), 40);
        let _task = a.update(Message::Command(Command::Forward));
        assert_eq!(path(&a), pb.as_path(), "forward again");
        assert!(!a.nav.can_go_forward());
        // A new jump after going back drops what was ahead.
        let _task = a.update(Message::Command(Command::Back));
        go_to_line(&mut a, 20);
        assert!(!a.nav.can_go_forward(), "a new path forgets the old one");
    }

    #[test]
    fn going_back_to_a_closed_file_reopens_it_where_you_were() {
        let (d, pa, pb) = project();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        let id = open_now(&mut a, pa.clone());
        go_to_line(&mut a, 25);
        open_now(&mut a, pb);
        let _task = a.update(Message::CloseTab(id));
        let _task = a.update(Message::Command(Command::Back));
        let id = a.active.unwrap();
        assert!(matches!(
            a.active_tab().unwrap().content,
            TabContent::Loading
        ));
        let _task = a.update(Message::Opened(id, load(&pa)));
        assert_eq!((path(&a), line(&a)), (pa.as_path(), 25));
    }

    #[test]
    fn recent_files_go_back_to_the_last_file() {
        let (d, pa, pb) = project();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        open_now(&mut a, pa.clone());
        open_now(&mut a, pb.clone());
        assert_eq!(a.nav.recent, vec![pb, pa.clone()]);
        let _task = a.update(Message::Command(Command::RecentFiles));
        let items = a.nav_items();
        assert_eq!(items.len(), 2);
        assert_eq!(a.nav.popup.as_ref().unwrap().selected, 1, "the file before");
        let _task = a.update(Message::Command(Command::RecentFiles));
        assert_eq!(
            a.nav.popup.as_ref().unwrap().selected,
            0,
            "Ctrl+E again moves on"
        );
        let _task = a.update(Message::Nav(NavEvent::Input("sql".into())));
        assert_eq!(a.nav_items()[0].title, "b.sql", "typing filters");
        let _task = a.update(Message::Nav(NavEvent::Input(String::new())));
        let _task = a.update(named(Named::ArrowDown));
        let _task = a.update(named(Named::Enter));
        assert!(a.nav.popup.is_none());
        assert_eq!(path(&a), pa.as_path());
        assert_eq!(a.nav.recent[0], pa, "now the latest");
        let _task = a.update(Message::Command(Command::RecentFiles));
        let _task = a.update(named(Named::Escape));
        assert!(a.nav.popup.is_none(), "Esc closes");
    }

    #[test]
    fn file_structure_starts_where_the_caret_is() {
        let (d, pa, _) = project();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        open_now(&mut a, pa);
        go_to_line(&mut a, 13);
        let _task = a.update(Message::Command(Command::FileStructure));
        let items = a.nav_items();
        assert_eq!(items.len(), 21, "TRIPS and twenty functions");
        let p = a.nav.popup.as_ref().unwrap();
        assert_eq!(
            items[p.selected].title, "f3",
            "the function holding line 13"
        );
        let _task = a.update(Message::Nav(NavEvent::Input("f17".into())));
        let _task = a.update(named(Named::Enter));
        assert_eq!(line(&a), 54, "f17's line");
    }

    #[test]
    fn find_in_files_opens_the_match_selected() {
        let (d, _, pb) = project();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        let _task = a.update(Message::Command(Command::FindInFiles));
        assert!(a.nav.is_reading());
        let files: Vec<_> = a
            .files
            .iter()
            .map(|f| (f.path.clone(), f.relative.clone()))
            .collect();
        let sources = Arc::from(textsearch::sources(&files, &[]));
        let _task = a.update(Message::Nav(NavEvent::Read(sources)));
        let _task = a.update(Message::Nav(NavEvent::Input("FARE".into())));
        assert_eq!(a.nav_items().len(), 21, "twenty comments and the query");
        let _task = a.update(press_alt_c());
        assert!(a.nav_items().is_empty(), "Alt+C: match case");
        let _task = a.update(Message::Nav(NavEvent::MatchCase));
        let last = a.nav_items().len() - 1;
        let preview = {
            a.nav.popup.as_mut().unwrap().selected = last;
            a.nav_preview(2).unwrap()
        };
        assert_eq!(preview.line, 1);
        assert_eq!(preview.lines.len(), 1, "a one-line file");
        let _task = a.update(Message::Nav(NavEvent::Pick(last)));
        let id = a.active.unwrap();
        let _task = a.update(Message::Opened(id, load(&pb)));
        let TabContent::Document(doc) = &a.active_tab().unwrap().content else {
            panic!("a document");
        };
        assert_eq!(doc.editor.selected_text(), "fare", "the match, selected");
    }

    fn press_alt_c() -> Message {
        use iced::keyboard::key::{Code, Physical};
        use iced::keyboard::{Key, Modifiers};
        crate::app::tests::press(
            Key::Character("c".into()),
            Physical::Code(Code::KeyC),
            Modifiers::ALT,
        )
    }

    /// Events with no popup do nothing; File Structure needs a document;
    /// the arrows wrap; `--menu` opens each popup; going to a file that is
    /// loading waits for it.
    #[test]
    fn navigators_take_odd_cases_in_stride() {
        let (d, pa, pb) = project();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        for event in [
            NavEvent::Input("x".into()),
            NavEvent::MatchCase,
            NavEvent::Scrolled(3.0),
            NavEvent::Read(Arc::from(Vec::new())),
            NavEvent::Pick(0),
            NavEvent::Close,
        ] {
            let _task = a.update(Message::Nav(event));
        }
        assert!(a.nav.popup.is_none());
        assert_eq!(a.nav_items().len(), 0);
        let _task = a.update(Message::Command(Command::FileStructure));
        assert!(a.nav.popup.is_none(), "no file open");
        let _task = a.update(Message::Command(Command::NewConsole));
        let _task = a.update(Message::Command(Command::FileStructure));
        assert!(a.nav.popup.is_none(), "not a document");
        for asked in ["recent", "structure", "find=fare"] {
            assert!(a.open_asked_navigator(asked).is_some(), "{asked}");
        }
        assert_eq!(a.nav.popup.as_ref().unwrap().query, "fare");
        assert!(a.open_asked_navigator("nothing").is_none());
        let _task = a.update(Message::Nav(NavEvent::Scrolled(12.0)));
        assert!((a.nav.popup.as_ref().unwrap().scroll - 12.0).abs() < f32::EPSILON);
        let _task = a.update(Message::Nav(NavEvent::Close));
        open_now(&mut a, pa);
        open_now(&mut a, pb);
        let _task = a.update(Message::Command(Command::RecentFiles));
        let _task = a.update(named(Named::ArrowUp));
        let _task = a.update(named(Named::ArrowUp));
        assert_eq!(a.nav.popup.as_ref().unwrap().selected, 1, "up wraps");
        let _task = a.update(named(Named::Tab));
        let _task = a.update(Message::Nav(NavEvent::Close));
        // A place in a file not yet loaded waits for it.
        let pc = d.path().join("c.py");
        fs::write(&pc, "x = 1\ny = 2\n").unwrap();
        let _task = a.go_to_place(Place::at(pc.clone(), 2, 1));
        let id = a.active.unwrap();
        let _task = a.go_to_pending_place(u64::MAX);
        assert!(a.nav.pending.is_some(), "another tab loading");
        let _task = a.update(Message::Opened(id, load(&pc)));
        assert!(a.nav.pending.is_none());
        assert_eq!(line(&a), 2);
    }

    #[test]
    fn rows_stay_in_view() {
        assert_eq!(reveal(0, 0.0), None);
        let below = reveal(20, 0.0).unwrap();
        assert!(below > 0.0, "scrolls down to a row below");
        assert_eq!(reveal(20, below), None, "then it shows");
        assert_eq!(reveal(0, below), Some(0.0), "and back up");
    }
}
