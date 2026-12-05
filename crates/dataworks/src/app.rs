// SPDX-License-Identifier: Apache-2.0
//! Application state and update logic (the Elm architecture).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use dataworks_data::{ColumnProfile, Dataset, Page};
use dataworks_platform::{Chrome, Platform};
use dataworks_ui::grid::{self, Layout, Metrics, View};
use dataworks_ui::titlebar;
use dataworks_ui::{Appearance, Tokens};
use iced::{Size, Task, window};

use crate::args::Args;
use crate::capture;
use crate::explorer::Explorer;

/// Rows fetched per page request.
const PAGE_ROWS: usize = 512;
/// Rows fetched above the viewport so scrolling up is instant.
const PAGE_LEAD: u64 = 128;

/// Stable identity of an open tab.
pub(crate) type TabId = u64;

/// An opened table and its view state.
#[derive(Debug, Clone)]
pub(crate) struct Table {
    pub dataset: Arc<Dataset>,
    pub widths: Vec<f32>,
    pub page: Page,
    pub view: View,
    pub selected: Option<usize>,
    pub profile: Option<ColumnProfile>,
    pub open_time: Duration,
    pending_page: Option<u64>,
    viewport: Size,
}

/// Content of a tab.
#[derive(Debug, Clone)]
pub(crate) enum TabContent {
    Loading,
    Table(Box<Table>),
    Text(Arc<str>),
    Failed(String),
}

/// One editor tab.
#[derive(Debug, Clone)]
pub(crate) struct Tab {
    pub id: TabId,
    pub path: PathBuf,
    pub title: String,
    pub content: TabContent,
}

/// Result of opening a file off the UI thread.
#[derive(Debug, Clone)]
pub(crate) enum Opened {
    Table {
        dataset: Arc<Dataset>,
        page: Page,
        elapsed: Duration,
    },
    Text(Arc<str>),
}

/// Every event the application reacts to.
#[derive(Debug, Clone)]
pub(crate) enum Message {
    TitleBar(titlebar::Action),
    ResizeFrom(window::Direction),
    ToggleFolder(PathBuf),
    Open(PathBuf),
    Opened(TabId, Result<Opened, String>),
    SelectTab(TabId),
    CloseTab(TabId),
    Scrolled(View),
    Resized(Size),
    PageLoaded(TabId, Result<Page, String>),
    SelectColumn(usize),
    Profiled(TabId, usize, Result<ColumnProfile, String>),
    ToggleAppearance,
    ToggleSidebar,
    Search(String),
    CaptureNow,
    Captured(window::Screenshot),
}

/// The whole application state.
pub(crate) struct App {
    pub tokens: Tokens,
    pub chrome: Chrome,
    pub maximized: bool,
    pub explorer: Explorer,
    pub tabs: Vec<Tab>,
    pub active: Option<TabId>,
    pub sidebar: bool,
    pub search: String,
    pub notice: Option<String>,
    next_id: TabId,
    pending_select: Option<usize>,
    screenshot: Option<PathBuf>,
}

impl App {
    /// Builds initial state from the command line and starts opening files.
    pub(crate) fn boot(args: Args) -> (Self, Task<Message>) {
        let chrome = Chrome::detect_for(args.chrome.unwrap_or_else(Platform::current));
        let explorer = args
            .workspace_root()
            .map(|r| Explorer::scan(&r))
            .unwrap_or_default();
        let mut app = Self {
            tokens: Tokens::for_appearance(args.appearance),
            chrome,
            maximized: false,
            explorer,
            tabs: Vec::new(),
            active: None,
            sidebar: true,
            search: String::new(),
            notice: None,
            next_id: 0,
            pending_select: args.select_column,
            screenshot: args.screenshot,
        };
        let tasks: Vec<_> = args.open.into_iter().map(|p| app.open(p)).collect();
        (app, Task::batch(tasks))
    }

    /// Window title.
    pub(crate) fn title(&self) -> String {
        match self.active_tab() {
            Some(t) => format!("{} — DataWorks", t.title),
            None => "DataWorks".to_owned(),
        }
    }

    pub(crate) fn active_tab(&self) -> Option<&Tab> {
        self.tabs.iter().find(|t| Some(t.id) == self.active)
    }

    fn tab_mut(&mut self, id: TabId) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|t| t.id == id)
    }

    fn active_table_mut(&mut self) -> Option<(TabId, &mut Table)> {
        let id = self.active?;
        match &mut self.tab_mut(id)?.content {
            TabContent::Table(t) => Some((id, t)),
            _ => None,
        }
    }

    /// Opens `path` in a tab (or focuses it if already open).
    fn open(&mut self, path: PathBuf) -> Task<Message> {
        if let Some(t) = self.tabs.iter().find(|t| t.path == path) {
            self.active = Some(t.id);
            return Task::none();
        }
        let id = self.next_id;
        self.next_id += 1;
        let title = path.file_name().map_or_else(
            || path.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        self.tabs.push(Tab {
            id,
            path: path.clone(),
            title,
            content: TabContent::Loading,
        });
        self.active = Some(id);
        Task::perform(blocking(move || load(&path)), move |r| {
            Message::Opened(id, r)
        })
    }

    /// Applies one message.
    pub(crate) fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::TitleBar(action) => self.window_action(action),
            Message::ResizeFrom(direction) => {
                window::latest().and_then(move |id| window::drag_resize(id, direction))
            }
            Message::ToggleFolder(dir) => {
                self.explorer.toggle(&dir);
                Task::none()
            }
            Message::Open(path) => self.open(path),
            Message::Opened(id, result) => self.opened(id, result),
            Message::SelectTab(id) => {
                self.active = Some(id);
                Task::none()
            }
            Message::CloseTab(id) => {
                self.close_tab(id);
                Task::none()
            }
            Message::Scrolled(view) => self.scrolled(view),
            Message::Resized(size) => {
                let Some((_, table)) = self.active_table_mut() else {
                    return Task::none();
                };
                table.viewport = size;
                self.ensure_page()
            }
            Message::PageLoaded(id, result) => {
                if let Some(Tab {
                    content: TabContent::Table(t),
                    ..
                }) = self.tab_mut(id)
                {
                    t.pending_page = None;
                    match result {
                        Ok(page) => t.page = page,
                        Err(e) => self.notice = Some(e),
                    }
                }
                self.ensure_page()
            }
            Message::SelectColumn(col) => self.select_column(col),
            Message::Profiled(id, col, result) => {
                if let Some(Tab {
                    content: TabContent::Table(t),
                    ..
                }) = self.tab_mut(id)
                    && t.selected == Some(col)
                {
                    match result {
                        Ok(p) => t.profile = Some(p),
                        Err(e) => self.notice = Some(e),
                    }
                }
                self.maybe_capture()
            }
            Message::ToggleAppearance => {
                self.tokens = Tokens::for_appearance(self.tokens.appearance.toggled());
                Task::none()
            }
            Message::ToggleSidebar => {
                self.sidebar = !self.sidebar;
                Task::none()
            }
            Message::Search(q) => {
                self.search = q;
                Task::none()
            }
            Message::CaptureNow => window::latest()
                .and_then(window::screenshot)
                .map(Message::Captured),
            Message::Captured(shot) => self.save_screenshot(&shot),
        }
    }

    fn window_action(&mut self, action: titlebar::Action) -> Task<Message> {
        match action {
            titlebar::Action::Drag => window::latest().and_then(window::drag),
            titlebar::Action::ToggleMaximize => {
                self.maximized = !self.maximized;
                window::latest().and_then(window::toggle_maximize)
            }
            titlebar::Action::Minimize => {
                window::latest().and_then(|id| window::minimize(id, true))
            }
            titlebar::Action::Close => iced::exit(),
        }
    }

    fn opened(&mut self, id: TabId, result: Result<Opened, String>) -> Task<Message> {
        // A startup column selection applies to the tab in focus.
        let select = if self.active == Some(id) {
            self.pending_select.take()
        } else {
            None
        };
        let Some(tab) = self.tab_mut(id) else {
            return Task::none();
        };
        tab.content = match result {
            Ok(Opened::Table {
                dataset,
                page,
                elapsed,
            }) => {
                let widths = grid::auto_widths(dataset.columns(), &page, Metrics::default());
                TabContent::Table(Box::new(Table {
                    dataset,
                    widths,
                    page,
                    view: View::default(),
                    selected: None,
                    profile: None,
                    open_time: elapsed,
                    pending_page: None,
                    viewport: Size::new(1200.0, 800.0),
                }))
            }
            Ok(Opened::Text(text)) => TabContent::Text(text),
            Err(e) => TabContent::Failed(e),
        };
        let is_table = matches!(tab.content, TabContent::Table(_));
        match select {
            Some(col) if is_table => self.select_column(col),
            _ => self.maybe_capture(),
        }
    }

    fn close_tab(&mut self, id: TabId) {
        let Some(i) = self.tabs.iter().position(|t| t.id == id) else {
            return;
        };
        self.tabs.remove(i);
        if self.active == Some(id) {
            self.active = self
                .tabs
                .get(i.min(self.tabs.len().saturating_sub(1)))
                .map(|t| t.id);
        }
    }

    fn scrolled(&mut self, view: View) -> Task<Message> {
        if let Some((_, t)) = self.active_table_mut() {
            t.view = view;
        }
        self.ensure_page()
    }

    /// Fetches the page covering the viewport if it is not loaded yet.
    fn ensure_page(&mut self) -> Task<Message> {
        let Some((id, t)) = self.active_table_mut() else {
            return Task::none();
        };
        let layout = Layout {
            metrics: Metrics::default(),
            widths: Vec::new(),
            rows: t.dataset.row_count(),
            width: t.viewport.width,
            height: t.viewport.height,
        };
        let visible = layout.visible_rows(t.view);
        let loaded = visible.is_empty()
            || (t.page.contains(visible.start) && t.page.contains(visible.end.saturating_sub(1)));
        if loaded || t.pending_page.is_some() {
            return Task::none();
        }
        let offset = visible.start.saturating_sub(PAGE_LEAD);
        t.pending_page = Some(offset);
        let ds = Arc::clone(&t.dataset);
        Task::perform(
            blocking(move || ds.page(offset, PAGE_ROWS).map_err(|e| e.to_string())),
            move |r| Message::PageLoaded(id, r),
        )
    }

    fn select_column(&mut self, col: usize) -> Task<Message> {
        let Some((id, t)) = self.active_table_mut() else {
            return Task::none();
        };
        if col >= t.dataset.columns().len() {
            return Task::none();
        }
        t.selected = Some(col);
        t.profile = None;
        let ds = Arc::clone(&t.dataset);
        Task::perform(
            blocking(move || ds.profile(col).map_err(|e| e.to_string())),
            move |r| Message::Profiled(id, col, r),
        )
    }

    /// In screenshot mode, waits for rendering to settle, then captures.
    fn maybe_capture(&self) -> Task<Message> {
        let busy = self.pending_select.is_some()
            || self
                .tabs
                .iter()
                .any(|t| matches!(t.content, TabContent::Loading))
            || matches!(self.active_tab().map(|t| &t.content), Some(TabContent::Table(t)) if t.selected.is_some() && t.profile.is_none());
        if self.screenshot.is_none() || busy {
            return Task::none();
        }
        Task::perform(
            async { tokio::time::sleep(Duration::from_millis(600)).await },
            |()| Message::CaptureNow,
        )
    }

    fn save_screenshot(&mut self, shot: &window::Screenshot) -> Task<Message> {
        let Some(path) = self.screenshot.take() else {
            return Task::none();
        };
        match capture::save_png(&path, shot.size.width, shot.size.height, &shot.rgba) {
            Ok(()) => tracing::info!(path = %path.display(), "saved screenshot"),
            Err(e) => tracing::error!(error = %e, "screenshot failed"),
        }
        iced::exit()
    }

    /// Current appearance.
    pub(crate) const fn appearance(&self) -> Appearance {
        self.tokens.appearance
    }
}

/// Runs blocking, CPU-bound work on the blocking thread pool.
async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| e.to_string())?
}

/// Largest text file previewed in a tab (bytes).
const MAX_TEXT_PREVIEW: u64 = 2 * 1024 * 1024;

fn load(path: &Path) -> Result<Opened, String> {
    if dataworks_data::Format::from_path(path).is_some() {
        let start = Instant::now();
        let dataset = Dataset::open(path).map_err(|e| e.to_string())?;
        let page = dataset.page(0, PAGE_ROWS).map_err(|e| e.to_string())?;
        return Ok(Opened::Table {
            dataset: Arc::new(dataset),
            page,
            elapsed: start.elapsed(),
        });
    }
    let len = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    if len > MAX_TEXT_PREVIEW {
        return Err(format!(
            "{} is too large to preview ({len} bytes)",
            path.display()
        ));
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(Opened::Text(text.into()))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::fs;

    pub(crate) fn workspace() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        let rows = (0..2_000).fold(String::new(), |mut acc, i| {
            use std::fmt::Write as _;
            let _ok = writeln!(acc, "{i},{}", i % 7);
            acc
        });
        fs::write(d.path().join("t.csv"), format!("id,g\n{rows}")).unwrap();
        fs::write(d.path().join("notes.md"), "# hi").unwrap();
        d
    }

    pub(crate) fn app(args: Args) -> App {
        App::boot(args).0
    }

    pub(crate) fn open_now(app: &mut App, path: PathBuf) -> TabId {
        let _task = app.update(Message::Open(path.clone()));
        let id = app.active.unwrap();
        let _task = app.update(Message::Opened(id, load(&path)));
        id
    }

    fn table(app: &App) -> &Table {
        match &app.active_tab().unwrap().content {
            TabContent::Table(t) => t,
            other => panic!("expected table, got {other:?}"),
        }
    }

    #[test]
    fn opens_tables_and_text() {
        let d = workspace();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        assert_eq!(a.title(), "DataWorks", "no tab");
        let id = open_now(&mut a, d.path().join("t.csv"));
        assert_eq!(a.title(), "t.csv — DataWorks", "title follows tab");
        assert_eq!(table(&a).dataset.row_count(), 2_000, "rows");
        assert_eq!(table(&a).widths.len(), 2, "widths per column");
        let _task = a.update(Message::Open(d.path().join("t.csv")));
        assert_eq!(a.tabs.len(), 1, "re-opening focuses the existing tab");
        open_now(&mut a, d.path().join("notes.md"));
        assert!(
            matches!(a.active_tab().unwrap().content, TabContent::Text(_)),
            "text preview"
        );
        let _task = a.update(Message::SelectTab(id));
        assert_eq!(a.active, Some(id), "tab selected");
        let _task = a.update(Message::Opened(999, Err("ignored".into())));
        assert_eq!(a.tabs.len(), 2, "unknown tab ignored");
    }

    #[test]
    fn failures_surface_in_tab() {
        let d = workspace();
        let mut a = app(Args::default());
        open_now(&mut a, d.path().join("missing.csv"));
        assert!(
            matches!(a.active_tab().unwrap().content, TabContent::Failed(_)),
            "failed tab"
        );
        let big = d.path().join("big.txt");
        fs::write(
            &big,
            vec![b'x'; usize::try_from(MAX_TEXT_PREVIEW).unwrap() + 1],
        )
        .unwrap();
        assert!(load(&big).unwrap_err().contains("too large"), "size guard");
        assert!(
            load(&d.path().join("nope.txt")).is_err(),
            "missing text file"
        );
    }

    #[test]
    fn closing_tabs_moves_focus() {
        let d = workspace();
        let mut a = app(Args::default());
        let first = open_now(&mut a, d.path().join("t.csv"));
        let second = open_now(&mut a, d.path().join("notes.md"));
        let _task = a.update(Message::CloseTab(second));
        assert_eq!(a.active, Some(first), "focus moves to neighbour");
        let _task = a.update(Message::CloseTab(42));
        let _task = a.update(Message::CloseTab(first));
        assert_eq!(a.active, None, "no tabs left");
        assert!(a.tabs.is_empty(), "all closed");
    }

    #[test]
    fn scrolling_requests_pages() {
        let d = workspace();
        let mut a = app(Args::default());
        let id = open_now(&mut a, d.path().join("t.csv"));
        let _task = a.update(Message::Resized(Size::new(800.0, 600.0)));
        assert!(
            table(&a).pending_page.is_none(),
            "first page already loaded"
        );
        let _task = a.update(Message::Scrolled(View {
            y: 26.0 * 1_500.0,
            x: 0.0,
        }));
        let offset = table(&a).pending_page.expect("page requested");
        assert_eq!(offset, 1_500 - PAGE_LEAD, "lead rows above viewport");
        let page = table(&a).dataset.page(offset, PAGE_ROWS).unwrap();
        let _task = a.update(Message::PageLoaded(id, Ok(page)));
        assert!(table(&a).page.contains(1_500), "page swapped in");
        assert!(table(&a).pending_page.is_none(), "request cleared");
        let _task = a.update(Message::PageLoaded(id, Err("disk vanished".into())));
        assert_eq!(a.notice.as_deref(), Some("disk vanished"), "errors surface");
    }

    #[test]
    fn selecting_columns_profiles_them() {
        let d = workspace();
        let mut a = app(Args {
            select_column: Some(1),
            ..Args::default()
        });
        let id = open_now(&mut a, d.path().join("t.csv"));
        assert_eq!(table(&a).selected, Some(1), "startup selection applied");
        let profile = table(&a).dataset.profile(1).unwrap();
        let _task = a.update(Message::Profiled(id, 1, Ok(profile)));
        assert!(table(&a).profile.is_some(), "profile stored");
        let _task = a.update(Message::Profiled(id, 0, Err("stale".into())));
        assert!(a.notice.is_none(), "stale profiles ignored");
        let _task = a.update(Message::SelectColumn(99));
        assert_eq!(table(&a).selected, Some(1), "out of range ignored");
        let _task = a.update(Message::SelectColumn(0));
        assert!(table(&a).profile.is_none(), "profile reset while loading");
        let _task = a.update(Message::Profiled(id, 0, Err("boom".into())));
        assert_eq!(a.notice.as_deref(), Some("boom"), "profile errors surface");
    }

    #[test]
    fn chrome_toggles() {
        let d = workspace();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            chrome: Some(Platform::Windows),
            ..Args::default()
        });
        assert_eq!(a.chrome.os, Platform::Windows, "chrome override");
        assert_eq!(a.appearance(), Appearance::Dark, "dark first");
        let _task = a.update(Message::ToggleAppearance);
        assert_eq!(a.appearance(), Appearance::Light, "toggled");
        let _task = a.update(Message::ToggleSidebar);
        assert!(!a.sidebar, "sidebar hidden");
        let _task = a.update(Message::Search("csv".into()));
        assert_eq!(a.search, "csv", "search stored");
        let _task = a.update(Message::TitleBar(titlebar::Action::ToggleMaximize));
        assert!(a.maximized, "maximize tracked");
        for action in [
            titlebar::Action::Drag,
            titlebar::Action::Minimize,
            titlebar::Action::Close,
        ] {
            let _task = a.update(Message::TitleBar(action));
        }
        let _task = a.update(Message::ResizeFrom(window::Direction::East));
        let folder = d.path().join("sub");
        let _task = a.update(Message::ToggleFolder(folder.clone()));
        assert!(a.explorer.is_expanded(&folder), "folder toggled");
        let _task = a.update(Message::CaptureNow);
    }

    #[test]
    fn screenshot_mode_saves_and_exits() {
        let d = workspace();
        let out = d.path().join("shot.png");
        let mut a = app(Args {
            screenshot: Some(out.clone()),
            ..Args::default()
        });
        let _task = a.maybe_capture();
        let shot = window::Screenshot::new(vec![0_u8; 16], Size::new(2, 2), 1.0);
        let _task = a.update(Message::Captured(shot.clone()));
        assert!(out.is_file(), "png written");
        let _task = a.update(Message::Captured(shot));
    }
}
