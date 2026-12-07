// SPDX-License-Identifier: Apache-2.0
//! Application state and update logic (the Elm architecture).

mod background;
mod balloon;
mod cells;
mod chart;
mod clean;
mod columns;
mod complete;
mod console;
mod document;
mod env;
mod export;
mod filter;
mod find;
pub(crate) mod focus;
mod goto;
mod help;
mod lines;
mod link;
mod lint;
mod menu;
mod navigate;
pub(crate) mod plot;
mod preview;
mod quick_doc;
mod run;
mod settings;
mod split;
mod sql;
mod switcher;
mod tabs;
mod toolmenu;
mod transitions;
mod treedrag;
mod watch;
mod welcome;
mod zoom;

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use dataworks_data::{ColumnProfile, Dataset, Format, Page};
use dataworks_platform::{Chrome, Platform};
use dataworks_ui::grid::{self, Layout, Metrics, View};
use dataworks_ui::motion::{self, Tween};
use dataworks_ui::titlebar;
use dataworks_ui::{Appearance, Tokens};
use iced::keyboard::key::Physical;
use iced::keyboard::{Key, Modifiers};
use iced::widget::Id;
use iced::{Size, Task, window};

use crate::args::{Args, StartDialog};
use crate::capture;
use crate::explorer::{Explorer, Stamp};
use crate::keymap::{Chord, Command, DoubleShift, KeyCode, Keymap};
use crate::project::{self, ProjectState};
use crate::recent::Recent;
use crate::search::{self, Corpus, Hit, IndexedColumn, IndexedFile, Scope, Target};
use crate::settings::{self as user_settings, Settings, Theme};
use crate::tools::{Side, Tool, ToolWindows};
use crate::view::thousands;
use crate::workspace::{self, PixiManifest};
use dataworks_sql::names::is_database;

pub(crate) use balloon::{BalloonEvent, TICK as BALLOON_TICK};
pub(crate) use chart::{Bars, bars};
pub(crate) use clean::{Action, CleanEvent, CleanForm};
pub(crate) use columns::ColumnsEvent;
pub(crate) use complete::{Popup as CompletionPopup, kind_name as completion_kind_name};
pub(crate) use console::{
    ConsoleEvent, Consoles, Entry as ConsoleEntry, Lang, Session, SessionStatus,
};
pub(crate) use document::{Document, Language, editor_id, selection_summary};
pub(crate) use env::{EnvEvent, EnvInfo, EnvJob};
pub(crate) use export::ExportEvent;
pub(crate) use filter::{Entry, FilterEvent, FilterField};
pub(crate) use find::{FIND_INPUT, Find, FindEvent, REPLACE_INPUT};
pub(crate) use focus::{KeyState, speed_match};
pub(crate) use goto::{GO_TO_INPUT, GoToEvent};
pub(crate) use help::{Help, HelpEvent, HelpPage, REPOSITORY};
use lines::LineEdit;
pub(crate) use lint::Lints;
pub(crate) use menu::{MenuEvent, PROMPT_INPUT, PromptEvent, TableRef, Target as MenuTarget};
pub(crate) use navigate::{
    LIST_HEIGHT as NAV_LIST_HEIGHT, LIST_PAD as NAV_LIST_PAD, NAV_INPUT, NAV_LIST, NavEvent,
    NavIcon, NavItem, Navigator, Preview, ROW as NAV_ROW,
};
pub(crate) use plot::{Plot, PlotEvent};
pub(crate) use preview::{DELAY as PREVIEW_DELAY, FilePreview, PreviewEvent, Previews};
#[cfg(test)]
pub(crate) use preview::{read as read_preview, summarize_now};
pub(crate) use quick_doc::Card as QuickDocCard;
pub(crate) use run::{Run, RunEvent, RunStatus, SourceLink, source_link};
pub(crate) use settings::{
    SETTINGS_SEARCH, SettingsDialog, SettingsEvent, SettingsPage, listed_commands,
};
pub(crate) use split::{Group, SplitAxis, SplitEvent};
pub(crate) use sql::{
    Completing, Console, SqlEvent, SqlState, Suggestions, console_editor_id, state_dir,
};
#[cfg(test)]
pub(crate) use sql::{execute, start};
pub(crate) use switcher::{
    Column as SwitcherColumn, Switcher, SwitcherEvent, TOOLS as SWITCHER_TOOLS,
};
pub(crate) use tabs::TabEvent;
pub(crate) use treedrag::TreeDragEvent;
pub(crate) use watch::{POLL, WatchEvent};
pub(crate) use welcome::{Form, FormField, WELCOME_INPUT, Welcome, WelcomeEvent, home};
pub(crate) use zoom::DEFAULT as ZOOM_DEFAULT;
#[cfg(test)]
pub(crate) use {
    env::read as read_env,
    run::{RunLine, RunTarget},
};

/// Rows fetched per page request.
const PAGE_ROWS: usize = 512;
/// Rows fetched above the viewport so scrolling up is instant.
const PAGE_LEAD: u64 = 128;
/// Largest non-columnar, non-CSV file whose schema is indexed for search.
const MAX_EAGER_INDEX_BYTES: u64 = 16 * 1024 * 1024;

/// The Search Everywhere text field.
pub(crate) const SEARCH_INPUT: Id = Id::new("search-everywhere");

/// Stable identity of an open tab.
pub(crate) type TabId = u64;

/// An opened table and its view state.
#[derive(Debug, Clone)]
pub(crate) struct Table {
    pub dataset: Arc<Dataset>,
    pub widths: Vec<f32>,
    /// The columns shown, left to right.
    pub order: Vec<usize>,
    /// How many of the first columns shown are frozen.
    pub frozen: usize,
    pub page: Page,
    pub view: View,
    pub selected: Option<usize>,
    /// The current cell `(row, column)`, which the keyboard moves.
    pub cell: Option<(u64, usize)>,
    /// Whether the grid should scroll the current cell into view.
    pub reveal: bool,
    pub profile: Option<ColumnProfile>,
    /// Smooth wheel scrolling: the vertical offset, eased.
    pub scroll: Tween,
    /// Profile charts growing in (`0..=1`).
    pub grow: Tween,
    /// The WHERE / ORDER BY bar.
    pub filter: filter::Filter,
    /// Shown as a bar chart instead of a grid (small results only).
    pub chart: bool,
    /// The header or cut-off cell the pointer rests on.
    pub hover: Option<grid::Hover>,
    /// Column summaries for header hover cards.
    pub summaries: preview::Summaries,
    /// How long the rows shown took to get: opening, querying or filtering.
    pub took: Option<Duration>,
    pending_page: Option<u64>,
    viewport: Size,
}

impl Table {
    /// A table showing `page` of `dataset`, scrolled to the top.
    fn new(dataset: Arc<Dataset>, page: Page, now: Instant) -> Self {
        let widths = grid::auto_widths(dataset.columns(), &page, Metrics::default());
        Self {
            order: (0..dataset.columns().len()).collect(),
            frozen: 0,
            filter: filter::Filter::over(&dataset),
            chart: false,
            dataset,
            widths,
            page,
            view: View::default(),
            selected: None,
            cell: None,
            reveal: false,
            profile: None,
            scroll: Tween::settled(0.0, now),
            grow: Tween::settled(1.0, now),
            hover: None,
            summaries: preview::Summaries::default(),
            took: None,
            pending_page: None,
            viewport: Size::new(1200.0, 800.0),
        }
    }
}

/// Content of a tab.
#[derive(Debug, Clone)]
pub(crate) enum TabContent {
    Loading,
    Table(Box<Table>),
    Document(Box<Document>),
    Console(Box<Console>),
    /// A statement finished without rows.
    Done(String),
    Failed(String),
}

/// One editor tab.
#[derive(Debug, Clone)]
pub(crate) struct Tab {
    pub id: TabId,
    pub path: PathBuf,
    pub title: String,
    pub content: TabContent,
    /// Kept at the front and left open by Close Other Tabs.
    pub pinned: bool,
    /// The preview tab: opened by a single click in the Project tree, its
    /// title in italics, and replaced by the next file opened that way
    /// until it is edited or double-clicked.
    pub preview: bool,
    /// Which side of a split editor it is on.
    pub group: Group,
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

/// Severity of a console line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Level {
    Info,
    Warning,
    Error,
}

/// One line in the console tool window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LogLine {
    /// Time since startup.
    pub at: Duration,
    pub level: Level,
    pub text: String,
}

/// A notification balloon in the Notifications tool window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Notification {
    pub level: Level,
    pub title: String,
    pub body: String,
    /// A button that runs a command: its label and the command.
    pub action: Option<(&'static str, Command)>,
}

/// State of the Search Everywhere popup.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct SearchPopup {
    pub query: String,
    pub scope: Scope,
    pub selected: usize,
}

impl SearchPopup {
    /// The popup `--search` asked for, showing `query`.
    fn asked(query: String) -> Self {
        Self {
            query,
            ..Self::default()
        }
    }
}

/// A raw key press, as delivered by the keyboard subscription.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct KeyPress {
    pub key: Key,
    pub physical: Physical,
    pub modifiers: Modifiers,
    pub repeat: bool,
    /// Whether a widget (e.g. a text field) already handled the key.
    pub captured: bool,
}

/// Every event the application reacts to.
#[derive(Debug, Clone)]
pub(crate) enum Message {
    TitleBar(titlebar::Action),
    ResizeFrom(window::Direction),
    ToggleFolder(PathBuf),
    ToggleTable(PathBuf),
    Open(PathBuf),
    Opened(TabId, Result<Opened, String>),
    CloseTab(TabId),
    Preview(PreviewEvent),
    /// Show a linter finding: tab, and the characters it is about.
    ShowProblem(TabId, std::ops::Range<usize>),
    /// Fold or unfold a file's findings in Problems.
    FoldProblems(TabId),
    /// The status bar error was clicked: show it whole in the Console.
    ShowNotice,
    Scrolled(TabId, View),
    /// A mouse-wheel notch: scroll smoothly to this view.
    Wheel(TabId, View),
    /// An animation frame.
    Frame(Instant),
    Resized(Size),
    PageLoaded(TabId, Result<Page, String>),
    SelectColumn(TabId, usize),
    /// A click on a grid cell: tab, row, column.
    SelectCell(TabId, u64, usize),
    SelectResult(TabId),
    CloseResult(TabId),
    Sql(SqlEvent),
    Filter(FilterEvent),
    /// Hiding, moving or freezing a grid's columns.
    Columns(TabId, ColumnsEvent),
    Clean(CleanEvent),
    Settings(SettingsEvent),
    Help(HelpEvent),
    Welcome(WelcomeEvent),
    Profiled(TabId, usize, Result<ColumnProfile, String>),
    Indexed(Result<Vec<IndexedColumn>, String>),
    Key(KeyPress),
    Command(Command),
    SearchInput(String),
    SearchScope(Scope),
    SearchPick(usize),
    SearchClose,
    DismissNotification(usize),
    CaptureNow,
    Captured(window::Screenshot),
    /// A splitter moved this far since the press.
    Split(Side, f32),
    /// A splitter was released.
    SplitDone,
    /// An edit in a document tab.
    Edit(TabId, dataworks_editor::Action),
    /// Acts on a document's completion popup.
    CompleteDocument(TabId, Completing),
    /// Ctrl+Q in a document: documentation for the name at the caret.
    QuickDoc(TabId),
    /// Hides a document's Quick Documentation card.
    CloseQuickDoc(TabId),
    /// Project state, consoles and documents were written; the stamps of
    /// the files written.
    Saved(Result<Vec<(PathBuf, Stamp)>, String>),
    /// The project folder was scanned for changes.
    Watch(WatchEvent),
    /// pixi environments.
    Env(EnvEvent),
    /// Running a Python file.
    Run(RunEvent),
    /// A language session: Python or R.
    Console(Lang, ConsoleEvent),
    GoTo(GoToEvent),
    Find(FindEvent),
    /// Switch a result between its grid and its chart.
    ToggleChart(TabId),
    Export(ExportEvent),
    Plot(PlotEvent),
    /// Right-click menus.
    Menu(MenuEvent),
    /// Recent Files, File Structure, Find in Files.
    Nav(NavEvent),
    /// The notification balloon.
    Balloon(BalloonEvent),
    /// The name prompt of a menu item.
    Prompt(PromptEvent),
    /// Ctrl+wheel over an editor: wheel notches, positive to enlarge.
    Zoom(f32),
    /// Dragging, pinning and previewing tabs.
    Tab(TabEvent),
    /// The Switcher (Ctrl+Tab).
    Switcher(SwitcherEvent),
    /// Dragging in the Project tree.
    TreeDrag(TreeDragEvent),
    /// The Project tree scrolled: its offset and height.
    TreeScrolled(f32, f32),
}

/// The Python Console's height when `--run-cells` shows what cells print
/// and draw.
const CELLS_CONSOLE: f32 = 420.0;

/// What to run once the first file opens.
enum FirstRun {
    /// The file, in the Run tool window (`--run`).
    File,
    /// Every cell, in the Python Console (`--run-cells`).
    Cells,
}

impl FirstRun {
    /// What the command line asked to run; cells win over the file.
    fn asked(run: bool, cells: bool) -> Option<Self> {
        if cells {
            Some(Self::Cells)
        } else {
            run.then_some(Self::File)
        }
    }
}

/// The whole application state.
pub(crate) struct App {
    pub tokens: Tokens,
    pub chrome: Chrome,
    pub keymap: Keymap,
    pub maximized: bool,
    pub explorer: Explorer,
    pub files: Vec<IndexedFile>,
    /// Watching the project folder for changes.
    watcher: watch::Watcher,
    pub columns: Vec<IndexedColumn>,
    pub pixi: Option<Result<PixiManifest, String>>,
    /// What `pixi.lock` pins and the environments hold, once read.
    pub env: Option<Result<EnvInfo, String>>,
    /// The running solve or install, one at a time.
    pub env_job: Option<EnvJob>,
    /// The latest run of a Python file.
    pub run: Option<Run>,
    /// The Python and R sessions, once code has been run in them.
    pub consoles: Consoles,
    /// The open right-click menu and its prompt.
    pub menus: menu::Menus,
    pub branch: Option<String>,
    pub tabs: Vec<Tab>,
    pub active: Option<TabId>,
    /// Query results, shown in the Results tool window.
    pub results: Vec<Tab>,
    pub active_result: Option<TabId>,
    /// The grid last interacted with; the inspector follows it.
    pub focus: Option<TabId>,
    pub sql: SqlState,
    /// What the linter finds in the open SQL editors.
    pub lints: Lints,
    /// What hover previews show of data files.
    pub previews: Previews,
    pub tools: ToolWindows,
    /// Island sizes, as saved.
    pub layout: project::Layout,
    /// The window's size, for fitting the islands into it.
    pub window: Size,
    /// The splitter being dragged, and its island's size at the press.
    drag: Option<(Side, f32)>,
    /// Project state as last saved, and where (`.dataworks/`).
    saved: ProjectState,
    state_dir: PathBuf,
    pub popup: Option<SearchPopup>,
    /// Recent Files, File Structure, Find in Files, Back and Forward.
    pub nav: navigate::Navigation,
    /// The editors' font size.
    pub zoom: zoom::Zoom,
    /// The editor's split, and tab drags in progress.
    pub editors: tabs::Editors,
    /// The Welcome screen, shown when no project is open.
    pub welcome: Option<Welcome>,
    /// Recently opened projects.
    pub recent: Recent,
    /// The Settings dialog, when open.
    pub dialog: Option<SettingsDialog>,
    /// The Help window, when open.
    pub help: Option<Help>,
    /// A Clean action waiting for its values.
    pub clean: Option<CleanForm>,
    /// The Go to Line box's input, while it is open.
    pub go_to: Option<String>,
    /// The find bar, while it is open.
    pub find: Option<Find>,
    /// The settings in effect (the dialog previews its own draft).
    pub settings: Settings,
    /// Built-in and user color themes.
    pub themes: Vec<Theme>,
    /// The user config folder, if there is one.
    pub config: Option<PathBuf>,
    /// The OS's reduce-motion preference, once known.
    system_motion: Option<bool>,
    pub log: Vec<LogLine>,
    pub notifications: Vec<Notification>,
    /// How many of the notifications have been seen in their tool window.
    pub read_notifications: usize,
    pub expanded_tables: HashSet<PathBuf>,
    pub notice: Option<String>,
    /// Whether transitions animate (off when capturing screenshots).
    pub motion: bool,
    /// The time views render at: the latest animation frame.
    pub now: Instant,
    /// Transitions in flight.
    pub motions: transitions::Motions,
    saved_tools: Option<ToolWindows>,
    /// Where the keyboard is: a tool window, the tree, the Switcher.
    pub keys: KeyState,
    double_shift: DoubleShift,
    started: Instant,
    indexing: bool,
    next_id: TabId,
    pending_select: Option<usize>,
    /// Columns to hide and the one to freeze up to, by name, for the first
    /// table opened.
    pending_columns: Option<(Vec<String>, Option<String>)>,
    /// `--run` or `--run-cells`: what to run once the first file opens.
    pending_run: Option<FirstRun>,
    /// `--type`: text to type at the end of the first file once its run
    /// is over, and the file's tab.
    pending_type: Option<crate::args::Typing>,
    /// A tab and the 1-based line to select once it opens.
    pending_line: Option<(TabId, usize)>,
    /// Documents closed with edits not yet written.
    closed_documents: Vec<(PathBuf, String)>,
    /// A `--where` clause for the first table, applied once DuckDB is ready.
    pending_filter: Option<String>,
    screenshot: Option<PathBuf>,
}

impl App {
    /// Builds initial state from the command line and starts opening files.
    pub(crate) fn boot(args: Args) -> (Self, Task<Message>) {
        let platform = args.chrome.unwrap_or_else(Platform::current);
        let chrome = Chrome::detect_for(platform);
        let (root, pending_columns) = (args.workspace_root(), args.column_layout());
        let explorer = root.as_deref().map_or_default(Explorer::scan);
        let now = Instant::now();
        let mut app = Self {
            tokens: Tokens::DARK,
            chrome,
            keymap: Keymap::jetbrains(platform),
            maximized: false,
            pixi: root.as_deref().and_then(PixiManifest::load),
            env: None,
            env_job: None,
            run: None,
            consoles: Consoles::default(),
            menus: menu::Menus::asked(args.menu),
            branch: root.as_deref().and_then(workspace::git_branch),
            watcher: watch::Watcher::new(explorer.stamps()),
            files: watch::indexed_files(&explorer),
            explorer,
            columns: Vec::new(),
            tabs: Vec::new(),
            active: None,
            results: Vec::new(),
            active_result: None,
            focus: None,
            sql: SqlState::default(),
            tools: ToolWindows::default(),
            layout: project::Layout::default(),
            window: initial_size(args.size),
            drag: None,
            saved: ProjectState::default(),
            state_dir: state_dir(root.as_deref()),
            nav: navigate::Navigation::default(),
            popup: args.search.map(SearchPopup::asked),
            zoom: zoom::Zoom::default(),
            editors: tabs::Editors::default(),
            welcome: root.is_none().then(Welcome::default),
            recent: Recent::default(),
            dialog: None,
            help: None,
            clean: None,
            go_to: None,
            find: None,
            settings: Settings::default(),
            themes: Vec::new(),
            config: args.config,
            system_motion: None,
            lints: Lints::default(),
            previews: Previews::default(),
            log: Vec::new(),
            notifications: Vec::new(),
            read_notifications: 0,
            // The workspace's own source starts open.
            expanded_tables: HashSet::from([state_dir(root.as_deref())]),
            notice: None,
            motion: false,
            now,
            motions: transitions::Motions::new(now, ToolWindows::default()),
            saved_tools: None,
            keys: KeyState::default(),
            double_shift: DoubleShift::default(),
            started: now,
            indexing: false,
            next_id: 0,
            pending_select: args.select_column,
            pending_columns,
            closed_documents: Vec::new(),
            pending_run: FirstRun::asked(args.run, args.run_cells),
            pending_type: args.typing,
            pending_line: None,
            pending_filter: args.filter,
            screenshot: args.screenshot,
        };
        app.welcome();
        let restored = app.restore();
        args.tool.into_iter().for_each(|tool| app.tools.show(tool));
        app.load_settings(args.theme);
        let task = app.start(args.open, root.as_deref(), args.dialog, args.sql.as_deref());
        let run = app.go_to(args.line, args.task);
        (app, Task::batch(restored.into_iter().chain([task, run])))
    }

    /// The command line's `--line` (in the first file) and `--task`.
    fn go_to(&mut self, line: Option<usize>, task: Option<String>) -> Task<Message> {
        if let (Some(line), Some(tab)) = (line, self.tabs.first()) {
            self.pending_line = Some((tab.id, line));
        }
        match task {
            Some(name) => self.run_event(RunEvent::Task(name)),
            None => Task::none(),
        }
    }

    /// Starts the work a fresh window does: opening `files`, remembering the
    /// project, indexing, DuckDB, and what the command line asked for.
    fn start(
        &mut self,
        files: Vec<PathBuf>,
        root: Option<&Path>,
        dialog: Option<StartDialog>,
        sql: Option<&str>,
    ) -> Task<Message> {
        let mut tasks: Vec<_> = files
            .into_iter()
            .filter(|p| !p.is_dir())
            .map(|p| self.open(p))
            .collect();
        tasks.push(self.remember_project(root));
        tasks.push(self.index_columns());
        tasks.push(self.start_sql(self.state_dir.clone()));
        tasks.push(self.load_env());
        tasks.push(self.query_system_motion());
        tasks.push(match dialog {
            Some(StartDialog::Settings) => self.settings_event(SettingsEvent::Open),
            Some(StartDialog::Help(page)) => self.help_event(HelpEvent::Open(page)),
            None => Task::none(),
        });
        if let Some(sql) = sql {
            tasks.push(self.console_with(sql));
        }
        if self.popup.is_some() {
            tasks.push(iced::widget::operation::focus(SEARCH_INPUT));
        }
        Task::batch(tasks)
    }

    fn welcome(&mut self) {
        self.announce_crash();
        let search = self
            .keymap
            .shortcut(Command::SearchEverywhere)
            .unwrap_or_default();
        let action = self
            .keymap
            .shortcut(Command::FindAction)
            .unwrap_or_default();
        self.notifications.push(Notification {
            level: Level::Info,
            title: "Welcome to DataWorks".to_owned(),
            body: format!(
                "{search} searches files, columns and actions. {action} finds any action."
            ),
            action: Some(("Getting started", Command::Help)),
        });
        let env = match &self.pixi {
            Some(Ok(m)) => format!(
                "pixi: {} for {}",
                crate::view::count(m.packages.len(), "package", "packages"),
                m.platforms.join(", ")
            ),
            Some(Err(e)) => {
                self.notifications.push(Notification {
                    level: Level::Warning,
                    title: "pixi.toml could not be read".to_owned(),
                    body: e.clone(),
                    action: None,
                });
                format!("pixi.toml is invalid: {e}")
            }
            None => "No pixi.toml found".to_owned(),
        };
        self.log(
            Level::Info,
            format!("Opened project {}", self.explorer.name()),
        );
        self.log(Level::Info, env);
    }

    /// Appends a console line; errors also show in the status bar.
    pub(crate) fn log(&mut self, level: Level, text: String) {
        if level == Level::Error {
            self.notice = Some(text.clone());
        }
        self.log.push(LogLine {
            at: self.started.elapsed(),
            level,
            text,
        });
    }

    fn dismiss_notification(&mut self, index: usize) -> Task<Message> {
        if index < self.notifications.len() {
            self.notifications.remove(index);
        }
        Task::none()
    }

    /// Dismisses the status bar error and shows the Console, which has it
    /// whole.
    fn show_notice(&mut self) -> Task<Message> {
        self.notice = None;
        self.tools.show(Tool::Console);
        Task::none()
    }

    /// Number of warnings and errors (the Problems badge).
    pub(crate) fn problem_count(&self) -> usize {
        self.log.iter().filter(|l| l.level != Level::Info).count() + self.lints.problems.len()
    }

    /// Reads every workspace dataset's schema in the background, so Search
    /// Everywhere can find columns across files.
    /// The data files in the project, in tree order.
    fn data_files(&self) -> Vec<PathBuf> {
        self.explorer
            .files()
            .filter(|n| n.format.is_some())
            .map(|n| n.path.clone())
            .collect()
    }

    /// The files SQL sees: data files and DuckDB databases.
    fn sql_files(&self) -> Vec<PathBuf> {
        self.explorer
            .files()
            .filter(|n| n.format.is_some() || is_database(&n.path))
            .map(|n| n.path.clone())
            .collect()
    }

    fn index_columns(&mut self) -> Task<Message> {
        let paths = self.data_files();
        if paths.is_empty() {
            return Task::none();
        }
        self.indexing = true;
        Task::perform(
            blocking(move || Ok(index_schemas(&paths))),
            Message::Indexed,
        )
    }

    /// Window title.
    pub(crate) fn title(&self) -> String {
        match self.active_tab() {
            Some(t) => format!("{} - DataWorks", t.title),
            None => "DataWorks".to_owned(),
        }
    }

    pub(crate) fn active_tab(&self) -> Option<&Tab> {
        self.tabs.iter().find(|t| Some(t.id) == self.active)
    }

    /// The active tab's table, if it shows one.
    #[cfg(test)]
    pub(crate) fn active_table(&self) -> Option<&Table> {
        self.table(self.active?)
    }

    /// The result shown in the Results tool window.
    pub(crate) fn active_result(&self) -> Option<&Tab> {
        self.results
            .iter()
            .find(|t| Some(t.id) == self.active_result)
    }

    /// The table the inspector shows: the grid last clicked, if it is still
    /// open, else the active tab's.
    pub(crate) fn inspected(&self) -> Option<(TabId, &Table)> {
        let visible = [
            self.focus.filter(|f| {
                Some(*f) == self.active
                    || (Some(*f) == self.active_result && self.tools.is_open(Tool::Results))
            }),
            self.active,
            // A console has no table of its own: show its result.
            self.active_result
                .filter(|_| self.tools.is_open(Tool::Results)),
        ];
        visible
            .into_iter()
            .flatten()
            .find_map(|id| self.table(id).map(|t| (id, t)))
    }

    /// An editor tab or result tab.
    pub(crate) fn tab(&self, id: TabId) -> Option<&Tab> {
        self.tabs.iter().chain(&self.results).find(|t| t.id == id)
    }

    fn tab_mut(&mut self, id: TabId) -> Option<&mut Tab> {
        self.tabs
            .iter_mut()
            .chain(&mut self.results)
            .find(|t| t.id == id)
    }

    /// The table shown by tab `id`.
    pub(crate) fn table(&self, id: TabId) -> Option<&Table> {
        match &self.tab(id)?.content {
            TabContent::Table(t) => Some(t),
            _ => None,
        }
    }

    fn table_mut(&mut self, id: TabId) -> Option<&mut Table> {
        match &mut self.tab_mut(id)?.content {
            TabContent::Table(t) => Some(t),
            _ => None,
        }
    }

    /// Every table, in editor tabs and results.
    fn tables_mut(&mut self) -> impl Iterator<Item = &mut Table> {
        self.tabs
            .iter_mut()
            .chain(&mut self.results)
            .filter_map(|t| match &mut t.content {
                TabContent::Table(t) => Some(&mut **t),
                _ => None,
            })
    }

    /// Fetches missing pages for every visible grid.
    fn ensure_visible_pages(&mut self) -> Task<Message> {
        let other = self.editors.split.and_then(|s| s.other);
        let ids = [self.active, other, self.active_result];
        Task::batch(ids.into_iter().flatten().map(|id| self.ensure_page(id)))
    }

    /// Opens `path` in a tab (or focuses it if already open).
    fn open(&mut self, path: PathBuf) -> Task<Message> {
        if is_database(&path) {
            return self.open_database(&path);
        }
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
            pinned: false,
            preview: false,
            group: self.focus_group(),
        });
        self.active = Some(id);
        Task::perform(blocking(move || load(&path)), move |r| {
            Message::Opened(id, r)
        })
    }

    /// Results for the open Search Everywhere popup.
    pub(crate) fn search_hits(&self) -> Vec<Hit> {
        let Some(popup) = &self.popup else {
            return Vec::new();
        };
        let corpus = Corpus {
            files: &self.files,
            columns: &self.columns,
            actions: &Command::ALL,
        };
        search::search(&popup.query, popup.scope, corpus)
    }

    /// Applies one message, then saves project state if it changed.
    pub(crate) fn update(&mut self, message: Message) -> Task<Message> {
        // Console text is written every poll rather than every keystroke.
        let flush = matches!(
            message,
            Message::Watch(WatchEvent::Poll) | Message::CloseTab(_) | Message::Command(_)
        );
        let notified = self.notifications.len();
        let before = self.active;
        self.focus_clicked(&message);
        self.follow_focus(&message);
        let task = self.handle(message);
        self.settle_split(before);
        self.animate_changes();
        self.announce(notified);
        self.mark_read();
        self.track_place();
        self.note_active();
        self.track_busy();
        self.relint();
        self.keep_edited_previews();
        for tab in &mut self.tabs {
            if let TabContent::Document(doc) = &mut tab.content {
                doc.refresh_cells();
            }
        }
        match self.save_project(flush) {
            Some(save) => Task::batch([task, save]),
            None => task,
        }
    }

    /// Reads settings and themes from the config folder (not when capturing
    /// screenshots, which always use the defaults), then shows them. `theme`
    /// overrides the saved theme for this run.
    fn load_settings(&mut self, theme: Option<String>) {
        let config = self.config.clone().filter(|_| self.screenshot.is_none());
        let config = config.as_deref();
        let (themes, problems) = user_settings::themes(config);
        self.themes = themes;
        for p in problems {
            self.log(Level::Warning, p);
        }
        if let Some(dir) = config {
            match Settings::load(dir) {
                Ok(s) => self.settings = s,
                Err(e) => self.log(Level::Warning, format!("Settings not loaded: {e}")),
            }
        }
        if let Some(theme) = theme {
            self.settings.theme = theme;
        }
        let settings = self.settings.clone();
        self.show(&settings);
    }

    /// Restores the layout saved for this project (not in screenshot mode,
    /// which must look the same every time).
    fn restore(&mut self) -> Vec<Task<Message>> {
        if self.welcome.is_some() {
            return Vec::new();
        }
        if self.screenshot.is_some() {
            // Cleaning steps are part of what a file shows, so screenshots
            // keep them.
            if let Ok(state) = ProjectState::load(&self.state_dir) {
                self.saved.cleaning = state.cleaning;
            }
            return Vec::new();
        }
        match ProjectState::load(&self.state_dir) {
            Ok(state) => {
                self.layout = state.layout;
                self.tools = state.tools;
                self.motions.open_already(self.tools);
                if let Some(root) = self.state_dir.parent() {
                    self.nav.recent = state
                        .recent
                        .iter()
                        .map(|p| root.join(p))
                        .filter(|p| p.is_file())
                        .collect();
                }
                let tasks = self.reopen(&state);
                self.saved = state;
                tasks
            }
            Err(e) => {
                self.log(Level::Warning, format!("Project state not restored: {e}"));
                Vec::new()
            }
        }
    }

    /// Reopens the tabs in `state`: files that still exist, and consoles
    /// from their files.
    fn reopen(&mut self, state: &ProjectState) -> Vec<Task<Message>> {
        let Some(root) = self.state_dir.parent().map(Path::to_path_buf) else {
            return Vec::new();
        };
        let consoles = self.state_dir.join(sql::CONSOLES);
        let mut tasks = Vec::new();
        let mut ids = Vec::new();
        for saved in &state.tabs {
            let path = root.join(saved);
            let id = if path.starts_with(&consoles) {
                std::fs::read_to_string(&path)
                    .ok()
                    .map(|text| self.push_console(path, Console::restored(&text)))
            } else if path.is_file() {
                tasks.push(self.open(path));
                self.active
            } else {
                None
            };
            ids.push(id);
        }
        if let Some(Some(id)) = state.active.and_then(|i| ids.get(i)) {
            self.active = Some(*id);
        }
        for i in &state.pinned {
            if let Some(Some(id)) = ids.get(*i)
                && let Some(tab) = self.tabs.iter_mut().find(|t| t.id == *id)
            {
                tab.pinned = true;
            }
        }
        if let Some(saved) = &state.split {
            self.restore_split(saved, &ids);
        }
        tasks
    }

    /// Open editor tabs, relative to the project folder where possible,
    /// which is active and which are pinned.
    fn tab_state(&self) -> (Vec<PathBuf>, Option<usize>, Vec<usize>) {
        let root = self.state_dir.parent();
        let tabs = self
            .tabs
            .iter()
            .map(|t| {
                root.and_then(|r| t.path.strip_prefix(r).ok())
                    .map_or_else(|| t.path.clone(), Path::to_path_buf)
            })
            .collect();
        let active = self.tabs.iter().position(|t| Some(t.id) == self.active);
        let pinned = (0..self.tabs.len())
            .filter(|i| self.tabs[*i].pinned)
            .collect();
        (tabs, active, pinned)
    }

    /// Consoles whose text changed since they were saved, marked saved.
    fn unsaved_consoles(&mut self) -> Vec<(PathBuf, String)> {
        let mut out = Vec::new();
        for tab in &mut self.tabs {
            if let TabContent::Console(c) = &mut tab.content
                && std::mem::take(&mut c.dirty)
            {
                let text = c.editor.text();
                if text != c.saved {
                    c.saved.clone_from(&text);
                    out.push((tab.path.clone(), text));
                }
            }
        }
        out
    }

    /// Saves layout, tool windows and open tabs once they differ from what
    /// was saved and no splitter is being dragged, and with `flush`, console
    /// text that changed.
    fn save_project(&mut self, flush: bool) -> Option<Task<Message>> {
        if self.screenshot.is_some() || self.drag.is_some() || self.welcome.is_some() {
            return None;
        }
        let (tabs, active, pinned) = self.tab_state();
        let root = self.state_dir.parent();
        let recent = self
            .nav
            .recent
            .iter()
            .map(|p| {
                root.and_then(|r| p.strip_prefix(r).ok())
                    .map_or_else(|| p.clone(), Path::to_path_buf)
            })
            .collect();
        let state = ProjectState {
            layout: self.layout,
            tools: self.tools,
            tabs,
            active,
            pinned,
            split: self.saved_split(),
            recent,
            cleaning: self.cleaning_state(),
        };
        let (consoles, documents) = if flush {
            (self.unsaved_consoles(), self.unsaved_documents())
        } else {
            (Vec::new(), Vec::new())
        };
        let changed = state != self.saved;
        if !changed && consoles.is_empty() && documents.is_empty() {
            return None;
        }
        if changed {
            self.saved = state.clone();
        }
        let dir = self.state_dir.clone();
        let state = changed.then_some(state);
        Some(Task::perform(
            blocking(move || write_project(&dir, state.as_ref(), &consoles, &documents)),
            Message::Saved,
        ))
    }

    fn layout_event(&mut self, message: Message) {
        match message {
            Message::Split(side, moved) => self.split(side, moved),
            Message::SplitDone => self.drag = None,
            Message::Saved(Ok(written)) => {
                // Our own writes are not changes on disk.
                for (path, stamp) in written {
                    self.watcher.wrote(&path, stamp);
                }
            }
            Message::Saved(Err(e)) => {
                self.log(Level::Warning, format!("Not saved: {e}"));
            }
            _ => {}
        }
    }

    /// The island sizes to draw: the saved ones, fitted to the window.
    pub(crate) fn fitted(&self) -> project::Layout {
        self.layout.fit(
            (self.window.width, self.window.height),
            (
                self.tools.left.is_some(),
                self.tools.right.is_some(),
                self.tools.bottom.is_some(),
            ),
        )
    }

    /// Resizes the island on `side` to its size at the press plus `moved`.
    fn split(&mut self, side: Side, moved: f32) {
        let base = match self.drag {
            Some((s, base)) if s == side => base,
            _ => {
                let base = self.fitted().size(side);
                self.drag = Some((side, base));
                base
            }
        };
        // Dragging toward the editor grows an island.
        let toward = if side == Side::Left { moved } else { -moved };
        self.layout.resize(side, base + toward);
    }

    fn handle(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::TitleBar(action) => self.window_action(action),
            Message::ResizeFrom(direction) => {
                window::latest().and_then(move |id| window::drag_resize(id, direction))
            }
            Message::ToggleTable(path) => self.table_click(path),
            Message::ToggleFolder(_) | Message::TreeScrolled(..) => self.tree_message(message),
            Message::Open(path) => self.open(path),
            Message::Opened(id, result) => {
                let task = self.opened(id, result);
                Task::batch([task, self.focus_loaded(id)])
            }
            Message::CloseTab(id) => {
                self.close_tab(id);
                Task::none()
            }
            Message::ShowProblem(id, range) => self.show_problem(id, range),
            Message::FoldProblems(id) => self.fold_problems(id),
            Message::ShowNotice => self.show_notice(),
            Message::Preview(event) => self.preview_event(event),
            Message::Scrolled(id, view) => self.scrolled(id, view),
            Message::Wheel(id, view) => self.wheel(id, view),
            Message::Frame(now) => self.frame(now),
            Message::Resized(size) => self.resized(size),
            Message::PageLoaded(id, result) => self.page_loaded(id, result),
            Message::SelectColumn(id, col) => self.select_column(id, col),
            Message::SelectCell(id, row, col) => self.select_cell(id, row, col),
            Message::SelectResult(id) => self.select_result(id),
            Message::CloseResult(id) => {
                self.close_result(id);
                Task::none()
            }
            Message::Sql(event) => self.sql_event(event),
            Message::Filter(event) => self.filter_event(event),
            Message::Columns(id, event) => self.columns_event(id, event),
            Message::Clean(event) => self.clean_event(event),
            Message::Settings(event) => self.settings_event(event),
            Message::Help(event) => self.help_event(event),
            Message::Welcome(event) => self.welcome_event(event),
            Message::Profiled(id, col, result) => self.profiled(id, col, result),
            Message::Indexed(result) => self.indexed(result),
            Message::Watch(event) => self.watch_event(event),
            Message::Env(event) => self.env_event(event),
            Message::Edit(id, action) => self.edit_document(id, action),
            Message::CompleteDocument(id, action) => self.complete_document(id, action),
            Message::QuickDoc(id) => self.quick_doc(id),
            Message::CloseQuickDoc(id) => self.hide_quick_doc(id),
            Message::Run(event) => self.run_event(event),
            Message::Console(lang, event) => self.console_event(lang, event),
            Message::GoTo(event) => self.go_to_event(event),
            Message::Find(event) => self.find_event(event),
            Message::ToggleChart(id) => self.toggle_chart(id),
            Message::Export(event) => self.export_event(event),
            Message::Plot(event) => self.plot_event(event),
            Message::Menu(event) => self.menu_event(event),
            Message::Balloon(event) => self.balloon_event(event),
            Message::Zoom(notches) => self.zoom_by(notches),
            Message::Tab(event) => self.tab_event(event),
            Message::Nav(event) => self.nav_event(event),
            Message::Prompt(event) => self.prompt_event(event),
            Message::Switcher(event) => self.switcher_event(event),
            Message::TreeDrag(event) => self.tree_drag(event),
            Message::Key(press) => self.key(&press),
            Message::Command(command) => self.command(command),
            Message::SearchInput(_)
            | Message::SearchScope(_)
            | Message::SearchPick(_)
            | Message::SearchClose => self.search_message(message),
            Message::DismissNotification(index) => self.dismiss_notification(index),
            Message::CaptureNow => window::latest()
                .and_then(window::screenshot)
                .map(Message::Captured),
            Message::Captured(shot) => self.save_screenshot(&shot),
            Message::Split(..) | Message::SplitDone | Message::Saved(_) => {
                self.layout_event(message);
                Task::none()
            }
        }
    }

    /// Opens or closes a folder in Project or a table in Database.
    fn tree_message(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::ToggleFolder(dir) => self.explorer.toggle(&dir),
            Message::TreeScrolled(offset, height) => self.tree_scrolled(offset, height),
            _ => {}
        }
        Task::none()
    }

    /// Search Everywhere: typing, scopes, picking and closing.
    fn search_message(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::SearchInput(query) => {
                if let Some(p) = &mut self.popup {
                    p.query = query;
                    p.selected = 0;
                }
                Task::none()
            }
            Message::SearchScope(scope) => {
                if let Some(p) = &mut self.popup {
                    p.scope = scope;
                    p.selected = 0;
                }
                iced::widget::operation::focus(SEARCH_INPUT)
            }
            Message::SearchPick(index) => self.activate(index),
            Message::SearchClose => {
                self.popup = None;
                Task::none()
            }
            _ => Task::none(),
        }
    }

    fn page_loaded(&mut self, id: TabId, result: Result<Page, String>) -> Task<Message> {
        let mut failed = None;
        if let Some(Tab {
            content: TabContent::Table(t),
            ..
        }) = self.tab_mut(id)
        {
            t.pending_page = None;
            match result {
                Ok(page) => t.page = page,
                Err(e) => failed = Some(e),
            }
        }
        if let Some(e) = failed {
            self.log(Level::Error, e);
        }
        self.ensure_page(id)
    }

    fn indexed(&mut self, result: Result<Vec<IndexedColumn>, String>) -> Task<Message> {
        self.indexing = false;
        match result {
            Ok(columns) => {
                let files = columns
                    .iter()
                    .map(|c| &c.path)
                    .collect::<HashSet<_>>()
                    .len();
                self.log(
                    Level::Info,
                    format!(
                        "Indexed {} in {}",
                        crate::view::count(columns.len(), "column", "columns"),
                        crate::view::count(files, "dataset", "datasets")
                    ),
                );
                self.columns = columns;
            }
            Err(e) => self.log(Level::Error, e),
        }
        self.maybe_capture()
    }

    fn key(&mut self, press: &KeyPress) -> Task<Message> {
        let chord = Chord::from_iced(&press.key, press.physical, press.modifiers);
        let is_shift = chord.is_some_and(|c| c.key == KeyCode::Shift);
        if press.repeat && is_shift {
            return Task::none();
        }
        if self.double_shift.press(is_shift, Instant::now()) {
            return self.command(Command::SearchEverywhere);
        }
        let Some(chord) = chord else {
            // Speed search takes letters no key binding knows.
            if !press.captured && self.tree_focused() {
                return self.focus_key(press, None).unwrap_or_else(Task::none);
            }
            return Task::none();
        };
        if self.keys.switcher.is_some() {
            return self.switcher_key(chord);
        }
        if chord.key == KeyCode::Escape && self.welcome.as_ref().is_some_and(|w| w.form.is_some()) {
            return self.welcome_event(WelcomeEvent::Dismiss);
        }
        if let Some(task) = menu::menu_key(self, chord.key) {
            return task;
        }
        if chord.key == KeyCode::Escape && self.menus.prompt.is_some() {
            return self.prompt_event(PromptEvent::Cancel);
        }
        if chord.key == KeyCode::Escape && self.go_to.is_some() {
            return self.go_to_event(GoToEvent::Close);
        }
        if self.find.is_some() {
            match chord.key {
                KeyCode::Escape => return self.find_event(FindEvent::Close),
                KeyCode::Enter if chord.shift => return self.find_event(FindEvent::Previous),
                KeyCode::Char('c') if chord.alt && !chord.ctrl && !chord.logo => {
                    return self.find_event(FindEvent::ToggleCase);
                }
                _ => {}
            }
        }
        if self.dialog.is_some() {
            return match chord.key {
                KeyCode::Escape => self.settings_event(SettingsEvent::Cancel),
                _ => Task::none(),
            };
        }
        if self.help.is_some() {
            return match chord.key {
                KeyCode::Escape => self.help_event(HelpEvent::Close),
                _ => Task::none(),
            };
        }
        if self.popup.is_some()
            && let Some(task) = self.popup_key(chord)
        {
            return task;
        }
        if self.nav.popup.is_some()
            && let Some(task) = self.nav_key(chord)
        {
            return task;
        }
        if chord.key == KeyCode::Tab && chord.ctrl && !chord.alt && !chord.logo {
            self.popup = None;
            self.nav.popup = None;
            return self.open_switcher(chord.shift);
        }
        if !press.captured
            && let Some(task) = self.focus_key(press, Some(chord))
        {
            return task;
        }
        if press.captured && !chord.is_global() {
            return Task::none();
        }
        // A tool window's shortcut focuses it before it hides it; its
        // stripe button just shows or hides it.
        match self.keymap.command(chord) {
            Some(Command::Tool(tool)) => self.tool_shortcut(tool),
            Some(c) => self.command(c),
            None => Task::none(),
        }
    }

    /// Navigation inside the Search Everywhere popup.
    fn popup_key(&mut self, chord: Chord) -> Option<Task<Message>> {
        if chord.is_global() {
            return None;
        }
        let count = self.search_hits().len();
        let popup = self.popup.as_mut()?;
        match chord.key {
            KeyCode::Escape => {
                self.popup = None;
                Some(Task::none())
            }
            KeyCode::Down => {
                popup.selected = if count == 0 {
                    0
                } else {
                    (popup.selected + 1) % count
                };
                Some(Task::none())
            }
            KeyCode::Up => {
                popup.selected = popup
                    .selected
                    .checked_sub(1)
                    .unwrap_or_else(|| count.saturating_sub(1));
                Some(Task::none())
            }
            KeyCode::Tab => {
                popup.scope = popup.scope.next();
                popup.selected = 0;
                Some(Task::none())
            }
            KeyCode::Enter => {
                let selected = popup.selected;
                Some(self.activate(selected))
            }
            _ => None,
        }
    }

    /// Runs a command from the keymap, Find Action or a button.
    fn command(&mut self, command: Command) -> Task<Message> {
        match command {
            Command::SearchEverywhere => self.open_popup(Scope::All),
            Command::GoToFile => self.open_popup(Scope::Files),
            Command::GoToColumn => self.open_popup(Scope::Columns),
            Command::FindAction => self.open_popup(Scope::Actions),
            Command::RecentFiles => self.nav_event(NavEvent::Open(Navigator::Recent)),
            Command::FileStructure => self.nav_event(NavEvent::Open(Navigator::Structure)),
            Command::FindInFiles => self.nav_event(NavEvent::Open(Navigator::FindInFiles)),
            Command::Back => self.travel(true),
            Command::Forward => self.travel(false),
            Command::NewConsole => self.new_console(),
            Command::Tool(tool) => {
                self.tools.toggle(tool);
                Task::none()
            }
            Command::HideAllTools => {
                self.tools.toggle_all(&mut self.saved_tools);
                Task::none()
            }
            Command::CloseTab => {
                if let Some(id) = self.active {
                    self.close_tab(id);
                }
                Task::none()
            }
            Command::NextTab => self.cycle_tab(true),
            Command::Switcher => self.open_switcher(false),
            Command::PreviousTab => self.cycle_tab(false),
            Command::ToggleTheme => self.toggle_theme(),
            Command::OpenSettings => {
                self.help = None;
                self.settings_event(SettingsEvent::Open)
            }
            Command::Help => self.help_event(HelpEvent::Open(HelpPage::GettingStarted)),
            Command::About => self.help_event(HelpEvent::Open(HelpPage::About)),
            Command::IncreaseFontSize => self.zoom_points(1.0),
            Command::SplitRight
            | Command::SplitDown
            | Command::MoveToOppositeGroup
            | Command::Unsplit => {
                self.split_command(command);
                Task::none()
            }
            Command::DecreaseFontSize => self.zoom_points(-1.0),
            Command::ResetFontSize => {
                self.zoom_to(zoom::DEFAULT);
                Task::none()
            }
            Command::ReportProblem => self.help_event(HelpEvent::Open(HelpPage::Report)),
            Command::CloseProject => self.close_project(),
            Command::UpdateLockFile => self.env_event(EnvEvent::Lock),
            Command::InstallEnvironment => self.env_event(EnvEvent::Install),
            // Every command writes pending text; Save All asks for just that.
            Command::SaveAll => Task::none(),
            Command::Run => self.run_event(RunEvent::Start),
            Command::Stop => self.run_event(RunEvent::Stop),
            Command::GoToLine => self.go_to_event(GoToEvent::Open),
            Command::Find => self.find_event(FindEvent::Open),
            Command::FindNext => self.find_event(FindEvent::Next),
            Command::FindPrevious => self.find_event(FindEvent::Previous),
            Command::Replace => self.find_event(FindEvent::OpenReplace),
            Command::CommentLine => self.edit_lines(LineEdit::Comment),
            Command::DuplicateLine => self.edit_lines(LineEdit::Duplicate),
            Command::MoveLineUp => self.edit_lines(LineEdit::MoveUp),
            Command::MoveLineDown => self.edit_lines(LineEdit::MoveDown),
            Command::ExtendSelection => self.edit_lines(LineEdit::Extend),
            Command::ShrinkSelection => self.edit_lines(LineEdit::Shrink),
            Command::ReformatCode => self.reformat(),
            Command::RunCell => self.run_cell(false),
            Command::RunCellAndAdvance => self.run_cell(true),
            Command::RunSelection => self.run_selection(),
            Command::NextProblem => self.next_problem(true),
            Command::PreviousProblem => self.next_problem(false),
            Command::Undo => self.edit_lines(LineEdit::Undo),
            Command::Redo => self.edit_lines(LineEdit::Redo),
        }
    }

    /// Switches between the light and dark theme, and keeps the choice.
    fn toggle_theme(&mut self) -> Task<Message> {
        let settings = Settings {
            theme: user_settings::toggled(&self.tokens).to_owned(),
            ..self.settings.clone()
        };
        self.keep(settings)
    }

    fn open_popup(&mut self, scope: Scope) -> Task<Message> {
        if self.popup.is_none() {
            let now = self.tick();
            self.motions.popup = Tween::settled(0.0, now);
            ease(
                &mut self.motions.popup,
                1.0,
                now,
                motion::STANDARD,
                self.motion,
            );
        }
        let popup = self.popup.get_or_insert_with(SearchPopup::default);
        popup.scope = scope;
        popup.selected = 0;
        iced::widget::operation::focus(SEARCH_INPUT)
    }

    /// Activates the `index`-th search result.
    fn activate(&mut self, index: usize) -> Task<Message> {
        let Some(hit) = self.search_hits().into_iter().nth(index) else {
            return Task::none();
        };
        self.popup = None;
        match hit.target {
            Target::File(path) => self.open(path),
            Target::Column { path, index } => {
                self.tools.show(Tool::Inspector);
                if let Some(id) = self.tabs.iter().find(|t| t.path == path).map(|t| t.id) {
                    self.active = Some(id);
                    self.select_column(id, index)
                } else {
                    self.pending_select = Some(index);
                    self.open(path)
                }
            }
            Target::Action(command) => self.command(command),
        }
    }

    /// Selects the next or previous tab of the group with the focus.
    fn cycle_tab(&mut self, forward: bool) -> Task<Message> {
        let group = self.focus_group();
        let ids: Vec<TabId> = self
            .tabs
            .iter()
            .filter(|t| t.group == group)
            .map(|t| t.id)
            .collect();
        let n = ids.len();
        let Some(i) = ids.iter().position(|id| Some(*id) == self.active) else {
            return Task::none();
        };
        let next = if forward {
            (i + 1) % n
        } else {
            (i + n - 1) % n
        };
        let id = ids[next];
        self.active = Some(id);
        self.ensure_page(id)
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
            titlebar::Action::Close => {
                // Unsaved text is small: write it before leaving.
                let consoles = self.unsaved_consoles();
                let documents = self.unsaved_documents();
                if let Err(e) = write_project(&self.state_dir, None, &consoles, &documents) {
                    tracing::error!("Not saved: {e}");
                }
                iced::exit()
            }
        }
    }

    fn opened(&mut self, id: TabId, result: Result<Opened, String>) -> Task<Message> {
        if let Ok(Opened::Text(text)) = &result
            && self.reload_document(id, text)
        {
            return Task::none();
        }
        // A pending column selection applies to the tab in focus.
        let select = if self.active == Some(id) {
            self.pending_select.take()
        } else {
            None
        };
        let columns = self
            .pending_columns
            .clone()
            .filter(|_| self.active == Some(id));
        let now = self.now;
        let steps = self
            .tabs
            .iter()
            .find(|t| t.id == id)
            .map_or_else(Vec::new, |t| self.saved_steps(&t.path));
        let Some(tab) = self.tab_mut(id) else {
            return Task::none();
        };
        let (content, line) = match result {
            Ok(Opened::Table {
                dataset,
                page,
                elapsed,
            }) => {
                let line = format!(
                    "Opened {} ({}, {}) in {} ms",
                    tab.title,
                    crate::view::count(dataset.row_count(), "row", "rows"),
                    crate::view::count(dataset.columns().len(), "column", "columns"),
                    elapsed.as_millis(),
                );
                let mut table = Table::new(dataset, page, now);
                table.took = Some(elapsed);
                table.filter.restore(steps);
                if let Some((hide, freeze)) = &columns {
                    table.apply_named(hide, freeze.as_deref());
                }
                (TabContent::Table(Box::new(table)), (Level::Info, line))
            }
            Ok(Opened::Text(text)) => {
                let line = format!(
                    "Opened {} ({})",
                    tab.title,
                    crate::view::count(text.lines().count(), "line", "lines")
                );
                let doc = Document::new(&tab.path, &text);
                (TabContent::Document(Box::new(doc)), (Level::Info, line))
            }
            Err(e) => (TabContent::Failed(e.clone()), (Level::Error, e)),
        };
        tab.content = content;
        let is_table = matches!(tab.content, TabContent::Table(_));
        if is_table && columns.is_some() {
            self.pending_columns = None;
        }
        self.log(line.0, line.1);
        match select {
            Some(col) if is_table => self.select_column(id, col),
            _ => {
                let filter = Task::batch([self.filter_when_ready(), self.clean_when_ready()]);
                let run = match self.pending_run.take() {
                    Some(FirstRun::File) => self.run_event(RunEvent::Start),
                    Some(FirstRun::Cells) => {
                        // Room for the output as well as the code.
                        self.layout.bottom = self.layout.bottom.max(CELLS_CONSOLE);
                        self.run_all_cells(id)
                    }
                    None => Task::none(),
                };
                let line = self.go_to_pending_line();
                let place = self.go_to_pending_place(id);
                let menu = self.open_asked_menu(id);
                Task::batch([filter, run, line, place, menu, self.maybe_capture()])
            }
        }
    }

    fn profiled(
        &mut self,
        id: TabId,
        col: usize,
        result: Result<ColumnProfile, String>,
    ) -> Task<Message> {
        let (now, motion) = (self.tick(), self.motion);
        let mut line = None;
        if let Some(Tab {
            title,
            content: TabContent::Table(t),
            ..
        }) = self.tab_mut(id)
            && t.selected == Some(col)
        {
            line = Some(match result {
                Ok(p) => {
                    let text = match p.distinct {
                        Some(d) => format!(
                            "Profiled {title}.{}: {} distinct, {} nulls",
                            p.name,
                            thousands(d),
                            thousands(p.nulls)
                        ),
                        None => {
                            format!("Profiled {title}.{}: {} nulls", p.name, thousands(p.nulls))
                        }
                    };
                    t.profile = Some(p);
                    t.grow = Tween::settled(0.0, now);
                    ease(&mut t.grow, 1.0, now, motion::EMPHASIZED, motion);
                    (Level::Info, text)
                }
                Err(e) => (Level::Error, e),
            });
        }
        if let Some((level, text)) = line {
            self.log(level, text);
        }
        self.maybe_capture()
    }

    fn close_tab(&mut self, id: TabId) {
        let Some(i) = self.tabs.iter().position(|t| t.id == id) else {
            return;
        };
        let tab = self.tabs.remove(i);
        if let TabContent::Document(doc) = &tab.content
            && doc.has_edits()
        {
            self.closed_documents.push((tab.path, doc.text()));
        }
        if self.active == Some(id) {
            // The next tab in its group, else the one before.
            let group = |t: &&Tab| t.group == tab.group;
            self.active = self.tabs[i..]
                .iter()
                .find(group)
                .or_else(|| self.tabs[..i].iter().rev().find(group))
                .map(|t| t.id);
        }
    }

    fn scrolled(&mut self, id: TabId, view: View) -> Task<Message> {
        if let Some(t) = self.table_mut(id) {
            t.view = view;
            t.scroll.jump(view.y);
            t.reveal = false;
        }
        self.ensure_page(id)
    }

    /// Eases towards a wheel notch's destination; horizontal moves are
    /// immediate.
    fn wheel(&mut self, id: TabId, view: View) -> Task<Message> {
        let (now, motion) = (self.tick(), self.motion);
        if let Some(t) = self.table_mut(id) {
            t.view.x = view.x;
            ease(&mut t.scroll, view.y, now, motion::FAST, motion);
            t.view.y = t.scroll.value(now);
        }
        self.ensure_page(id)
    }

    /// Fits the islands and grids to the window's new `size`.
    fn resized(&mut self, size: Size) -> Task<Message> {
        self.window = size;
        for t in self.tables_mut() {
            t.viewport = size;
        }
        self.ensure_visible_pages()
    }

    /// Advances every animation to `now`.
    fn frame(&mut self, now: Instant) -> Task<Message> {
        self.now = now;
        self.balloon_tick(now);
        self.zoom_tick(now);
        for t in self.tables_mut() {
            t.view.y = t.scroll.value(now);
        }
        self.ensure_visible_pages()
    }

    /// Whether any transition is still moving, so frames are needed.
    pub(crate) fn is_animating(&self) -> bool {
        self.motion
            && (self.motions.is_animating(self.now)
                || self.balloon_moving()
                || self.background().iter().any(|job| job.progress.is_none())
                || self
                    .tabs
                    .iter()
                    .chain(&self.results)
                    .any(|tab| match &tab.content {
                        TabContent::Table(t) => {
                            t.scroll.is_animating(self.now) || t.grow.is_animating(self.now)
                        }
                        _ => false,
                    }))
    }

    /// Brings `now` up to date before starting a transition.
    fn tick(&mut self) -> Instant {
        self.now = self.now.max(Instant::now());
        self.now
    }

    /// Fetches the page covering the viewport if it is not loaded yet.
    fn ensure_page(&mut self, id: TabId) -> Task<Message> {
        let Some(t) = self.table_mut(id) else {
            return Task::none();
        };
        let layout = Layout {
            metrics: Metrics::default(),
            widths: Vec::new(),
            frozen: 0,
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

    fn select_column(&mut self, id: TabId, col: usize) -> Task<Message> {
        if self
            .table(id)
            .is_none_or(|t| col >= t.dataset.columns().len())
        {
            return Task::none();
        }
        self.focus = Some(id);
        let engine_coming = !self.sql.failed;
        let Some(t) = self.table_mut(id) else {
            return Task::none();
        };
        t.selected = Some(col);
        t.profile = None;
        // Saved cleaning steps change the table once DuckDB applies them:
        // profile it then, rather than twice.
        if t.filter.restored && engine_coming {
            return Task::none();
        }
        let ds = Arc::clone(&t.dataset);
        Task::perform(
            blocking(move || ds.profile(col).map_err(|e| e.to_string())),
            move |r| Message::Profiled(id, col, r),
        )
    }

    /// In screenshot mode, waits for rendering to settle, then captures.
    fn maybe_capture(&self) -> Task<Message> {
        let busy = self.pending_select.is_some()
            || self.pending_filter.is_some()
            || !self.background().is_empty()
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

    /// The platform whose conventions (chrome, shortcuts) are in effect.
    pub(crate) const fn platform(&self) -> Platform {
        self.chrome.os
    }
}

/// The window's size at start: `--size` if given.
fn initial_size(size: Option<(f32, f32)>) -> Size {
    size.map_or(Size::new(1440.0, 900.0), |(w, h)| Size::new(w, h))
}

/// Runs blocking, CPU-bound work on the blocking thread pool.
async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| e.to_string())?
}

/// Reads the schema of every dataset in `paths`, skipping unreadable files and
/// large files that would have to be parsed in full.
fn index_schemas(paths: &[PathBuf]) -> Vec<IndexedColumn> {
    let mut out = Vec::new();
    for path in paths {
        let cheap = Format::from_path(path)
            .is_some_and(|f| f.is_random_access() || matches!(f, Format::Csv | Format::Tsv));
        let small = std::fs::metadata(path).is_ok_and(|m| m.len() <= MAX_EAGER_INDEX_BYTES);
        if !(cheap || small) {
            continue;
        }
        let Ok(columns) = Dataset::read_schema(path) else {
            continue;
        };
        let file = path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        out.extend(
            columns
                .into_iter()
                .enumerate()
                .map(|(index, c)| IndexedColumn {
                    path: path.clone(),
                    file: file.clone(),
                    index,
                    name: c.name,
                    kind: c.kind,
                    dtype: c.dtype,
                }),
        );
    }
    out
}

/// Largest text file previewed in a tab (bytes).
const MAX_TEXT_PREVIEW: u64 = 2 * 1024 * 1024;

pub(super) fn load(path: &Path) -> Result<Opened, String> {
    if Format::from_path(path).is_some() {
        let start = Instant::now();
        let dataset = Dataset::open(path).map_err(|e| e.to_string())?;
        let page = dataset.page(0, PAGE_ROWS).map_err(|e| e.to_string())?;
        return Ok(Opened::Table {
            dataset: Arc::new(dataset),
            page,
            elapsed: start.elapsed(),
        });
    }
    let cannot = |e: std::io::Error| {
        format!(
            "cannot open {}: {}",
            path.display(),
            dataworks_data::reason(&e)
        )
    };
    let len = std::fs::metadata(path).map_err(cannot)?.len();
    if len > MAX_TEXT_PREVIEW {
        return Err(format!(
            "{} is too large to preview ({len} bytes)",
            path.display()
        ));
    }
    let text = std::fs::read_to_string(path).map_err(cannot)?;
    Ok(Opened::Text(text.into()))
}

/// Writes project state (when given) and console texts into `dir`, and
/// document texts to their files. Returns the stamps of the files written.
fn write_project(
    dir: &Path,
    state: Option<&ProjectState>,
    consoles: &[(PathBuf, String)],
    documents: &[(PathBuf, String)],
) -> Result<Vec<(PathBuf, Stamp)>, String> {
    if let Some(state) = state {
        state.save(dir)?;
    }
    if !consoles.is_empty() {
        project::ensure_dir(dir)?;
        let folder = dir.join(sql::CONSOLES);
        std::fs::create_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    }
    let mut written = Vec::new();
    for (path, text) in consoles.iter().chain(documents) {
        std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))?;
        written.push((path.clone(), Stamp::of(path)));
    }
    Ok(written)
}

/// Moves `tween` to `to` over `duration`, or jumps there when motion is off.
fn ease(tween: &mut Tween, to: f64, now: Instant, duration: Duration, motion: bool) {
    if motion {
        tween.go(to, now, duration);
    } else {
        tween.jump(to);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::fs;

    pub(crate) use super::filter::tests::{finish, ready};
    pub(crate) use super::menu::Prompt;

    /// A `pixi.lock` with one package, for `PLATFORM`.
    pub(crate) const LOCK: &str = r"version: 6
environments:
  default:
    channels:
    - url: https://conda.anaconda.org/conda-forge/
    packages:
      PLATFORM:
      - conda: https://conda.anaconda.org/conda-forge/noarch/tzdata-2025a-h78e105d_0.conda
packages:
- conda: https://conda.anaconda.org/conda-forge/noarch/tzdata-2025a-h78e105d_0.conda
  noarch: generic
  size: 122921
";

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

    pub(crate) fn index(d: &tempfile::TempDir) -> Vec<IndexedColumn> {
        index_schemas(&[d.path().join("t.csv")])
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
        assert_eq!(a.title(), "t.csv - DataWorks", "title follows tab");
        assert_eq!(table(&a).dataset.row_count(), 2_000, "rows");
        assert_eq!(table(&a).widths.len(), 2, "widths per column");
        let _task = a.update(Message::Open(d.path().join("t.csv")));
        assert_eq!(a.tabs.len(), 1, "re-opening focuses the existing tab");
        open_now(&mut a, d.path().join("notes.md"));
        assert!(
            matches!(a.active_tab().unwrap().content, TabContent::Document(_)),
            "text editor"
        );
        let _task = a.update(Message::Tab(TabEvent::Press(id)));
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
            load(&d.path().join("nope.txt"))
                .unwrap_err()
                .ends_with("nope.txt: the file is not there"),
            "missing text file, in words"
        );
        fs::write(d.path().join("bin.txt"), [0xff, 0xfe, 0x00]).unwrap();
        assert!(
            load(&d.path().join("bin.txt"))
                .unwrap_err()
                .ends_with("it is not UTF-8 text"),
            "binary text file"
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
        let _task = a.update(Message::Scrolled(
            id,
            View {
                y: 26.0 * 1_500.0,
                x: 0.0,
            },
        ));
        let offset = table(&a).pending_page.expect("page requested");
        assert_eq!(offset, 1_500 - PAGE_LEAD, "lead rows above viewport");
        let page = table(&a).dataset.page(offset, PAGE_ROWS).unwrap();
        let _task = a.update(Message::PageLoaded(id, Ok(page)));
        assert!(table(&a).page.contains(1_500), "page swapped in");
        assert!(table(&a).pending_page.is_none(), "request cleared");
        let _task = a.update(Message::PageLoaded(id, Err("disk vanished".into())));
        assert_eq!(a.notice.as_deref(), Some("disk vanished"), "errors surface");
        assert_eq!(a.problem_count(), 1, "errors are problems");
        a.tools.show(Tool::Run);
        let _task = a.update(Message::ShowNotice);
        assert!(a.notice.is_none(), "a click dismisses it");
        assert!(a.tools.is_open(Tool::Console), "and shows the Console");
        let _task = a.update(Message::PageLoaded(999, Ok(Page::default())));
        assert_eq!(a.problem_count(), 1, "unknown tab ignored");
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
        let _task = a.update(Message::SelectColumn(id, 99));
        assert_eq!(table(&a).selected, Some(1), "out of range ignored");
        let _task = a.update(Message::SelectColumn(id, 0));
        assert!(table(&a).profile.is_none(), "profile reset while loading");
        let _task = a.update(Message::Profiled(id, 0, Err("boom".into())));
        assert_eq!(a.notice.as_deref(), Some("boom"), "profile errors surface");
    }

    #[test]
    fn wheel_scrolls_smoothly_then_settles() {
        let d = workspace();
        let mut a = app(Args::default());
        let id = open_now(&mut a, d.path().join("t.csv"));
        assert!(a.motion, "motion on outside screenshot mode");
        assert!(!a.is_animating(), "idle after opening");
        let _task = a.update(Message::Wheel(id, View { y: 260.0, x: 12.0 }));
        assert!(a.is_animating(), "wheel starts a transition");
        assert!(
            (table(&a).view.x - 12.0).abs() < 1e-6,
            "horizontal is immediate"
        );
        assert!(table(&a).view.y < 260.0, "vertical eases");
        assert!(
            (table(&a).scroll.target() - 260.0).abs() < 1e-9,
            "heading to the notch"
        );
        let start = a.now;
        let _task = a.update(Message::Frame(start + motion::FAST / 2));
        let mid = table(&a).view.y;
        assert!(mid > 0.0 && mid < 260.0, "part way: {mid}");
        let _task = a.update(Message::Frame(start + motion::FAST));
        assert!((table(&a).view.y - 260.0).abs() < 1e-9, "lands exactly");
        assert!(!a.is_animating(), "frames stop when settled");
        let _task = a.update(Message::Scrolled(id, View { y: 52.0, x: 0.0 }));
        assert!(
            (table(&a).scroll.target() - 52.0).abs() < 1e-9,
            "drags retarget instantly"
        );
        let _task = a.update(Message::Frame(a.now + motion::FAST));
        assert!((table(&a).view.y - 52.0).abs() < 1e-9, "frames keep drags");
        let profile = table(&a).dataset.profile(1).unwrap();
        let _task = a.update(Message::SelectColumn(id, 1));
        let _task = a.update(Message::Profiled(id, 1, Ok(profile)));
        assert!(a.is_animating(), "charts grow in");
        assert!(table(&a).grow.value(a.now) < 1.0, "starts small");
        let _task = a.update(Message::Frame(a.now + motion::EMPHASIZED));
        assert!(
            (table(&a).grow.value(a.now) - 1.0).abs() < 1e-9,
            "full size"
        );
        assert!(!a.is_animating(), "settled");
    }

    #[test]
    fn popup_fades_in_once() {
        let mut a = app(Args::default());
        let _task = a.update(Message::Command(Command::SearchEverywhere));
        assert!(a.motions.popup.value(a.now) < 1.0, "starts transparent");
        assert!(a.is_animating(), "fading");
        let _task = a.update(Message::Frame(a.now + motion::STANDARD));
        assert!(
            (a.motions.popup.value(a.now) - 1.0).abs() < 1e-9,
            "fully shown"
        );
        let _task = a.update(Message::Command(Command::GoToFile));
        assert!(!a.is_animating(), "switching scope does not re-fade");
    }

    #[test]
    fn consoles_and_tabs_come_back() {
        use dataworks_editor::Action;
        let d = workspace();
        let ws = || Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        };
        let mut a = app(ws());
        open_now(&mut a, d.path().join("t.csv"));
        let _task = a.update(Message::Command(Command::NewConsole));
        let console = a.active.unwrap();
        for ch in "select 42".chars() {
            let _task = a.update(Message::Sql(SqlEvent::Edit(
                console,
                Action::Insert(ch.to_string()),
            )));
        }
        let _task = a.update(Message::Command(Command::NewConsole));
        open_now(&mut a, d.path().join("notes.md"));
        let _task = a.update(Message::Tab(TabEvent::Press(console)));
        assert_eq!(a.saved.tabs.len(), 4, "tabs saved: {:?}", a.saved.tabs);
        assert_eq!(a.saved.active, Some(1), "active tab saved");
        assert!(a.unsaved_consoles().is_empty(), "consoles marked saved");

        // What the save task writes, written here.
        let texts: Vec<(PathBuf, String)> = a
            .tabs
            .iter()
            .filter_map(|t| match &t.content {
                TabContent::Console(c) => Some((t.path.clone(), c.editor.text())),
                _ => None,
            })
            .collect();
        let written = write_project(&a.state_dir, Some(&a.saved), &texts, &[]).unwrap();
        assert_eq!(written.len(), texts.len(), "stamps of what was written");
        assert!(a.state_dir.join(".gitignore").is_file(), "kept out of git");
        fs::remove_file(d.path().join("notes.md")).unwrap();

        let b = app(ws());
        let titles: Vec<&str> = b.tabs.iter().map(|t| t.title.as_str()).collect();
        assert_eq!(
            titles,
            ["t.csv", "console", "console 2"],
            "missing file dropped"
        );
        assert_eq!(b.active_tab().unwrap().title, "console", "active restored");
        match &b.active_tab().unwrap().content {
            TabContent::Console(c) => assert!(c.editor.text().starts_with("select 42"), "text"),
            other => panic!("expected console, got {other:?}"),
        }
        let mut c = app(ws());
        let _task = c.update(Message::Command(Command::NewConsole));
        assert_eq!(
            c.active_tab().unwrap().title,
            "console 3",
            "names stay unique"
        );

        let blocked = d.path().join("blocked");
        fs::write(&blocked, "").unwrap();
        assert!(
            write_project(&blocked, None, &texts, &[]).is_err(),
            "state folder is a file"
        );
        assert!(
            write_project(
                &a.state_dir,
                None,
                &[],
                &[(d.path().join("no/such"), String::new())]
            )
            .is_err(),
            "document folder missing"
        );
    }

    #[test]
    fn splitters_resize_and_remember_islands() {
        let d = workspace();
        let ws = || Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        };
        let mut a = app(ws());
        let start = a.layout;
        let _task = a.update(Message::Split(Side::Left, 40.0));
        let _task = a.update(Message::Split(Side::Left, 60.0));
        assert_eq!(a.layout.left, start.left + 60.0, "measured from the press");
        assert_ne!(a.saved.layout, a.layout, "not saved mid-drag");
        let _task = a.update(Message::SplitDone);
        assert_eq!(a.saved.layout, a.layout, "saved on release");
        let _task = a.update(Message::Split(Side::Right, 30.0));
        let _task = a.update(Message::Split(Side::Bottom, -50.0));
        let _task = a.update(Message::SplitDone);
        assert_eq!(a.layout.right, start.right - 30.0, "right grows leftward");
        assert_eq!(a.layout.bottom, start.bottom + 50.0, "bottom grows upward");
        let _task = a.update(Message::Command(Command::Tool(Tool::Project)));
        assert_eq!(a.saved.tools, a.tools, "tool windows saved too");
        let _task = a.update(Message::Saved(Err("disk full".into())));
        assert!(
            a.log.last().unwrap().text.contains("disk full"),
            "save failures logged"
        );

        // A new session restores what was saved.
        a.saved.save(&a.state_dir).unwrap();
        let b = app(ws());
        assert_eq!((b.layout, b.tools), (a.layout, a.tools), "restored");
        let shot = app(Args {
            screenshot: Some(d.path().join("s.png")),
            ..ws()
        });
        assert_eq!(
            shot.layout,
            project::Layout::default(),
            "screenshots ignore saved state"
        );
        fs::write(a.state_dir.join(project::FILE), "[[").unwrap();
        let broken = app(ws());
        assert!(
            broken.log.iter().any(|l| l.text.contains("not restored")),
            "broken state reported"
        );
    }

    #[test]
    fn screenshots_disable_motion() {
        let d = workspace();
        let mut a = app(Args {
            screenshot: Some(d.path().join("shot.png")),
            ..Args::default()
        });
        assert!(!a.motion, "no motion while capturing");
        let id = open_now(&mut a, d.path().join("t.csv"));
        let _task = a.update(Message::Wheel(id, View { y: 130.0, x: 0.0 }));
        assert!((table(&a).view.y - 130.0).abs() < 1e-9, "wheel jumps");
        let _task = a.update(Message::Command(Command::SearchEverywhere));
        assert!(
            (a.motions.popup.value(a.now) - 1.0).abs() < 1e-9,
            "popup appears"
        );
        let profile = table(&a).dataset.profile(0).unwrap();
        let _task = a.update(Message::SelectColumn(id, 0));
        let _task = a.update(Message::Profiled(id, 0, Ok(profile)));
        assert!(
            (table(&a).grow.value(a.now) - 1.0).abs() < 1e-9,
            "charts full"
        );
        assert!(!a.is_animating(), "never animating");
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
        assert_eq!(a.platform(), Platform::Windows, "platform follows chrome");
        let _task = a.update(Message::Command(Command::ToggleTheme));
        assert_eq!(a.appearance(), Appearance::Light, "toggled");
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
        let table = d.path().join("t.csv");
        let _task = a.update(Message::ToggleTable(table.clone()));
        assert!(a.expanded_tables.contains(&table), "table expanded");
        let _task = a.update(Message::ToggleTable(table.clone()));
        assert!(!a.expanded_tables.contains(&table), "table collapsed");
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

    pub(crate) fn press(key: Key, physical: Physical, modifiers: Modifiers) -> Message {
        Message::Key(KeyPress {
            key,
            physical,
            modifiers,
            repeat: false,
            captured: false,
        })
    }

    pub(crate) fn named(n: iced::keyboard::key::Named) -> Message {
        press(
            Key::Named(n),
            Physical::Unidentified(iced::keyboard::key::NativeCode::Unidentified),
            Modifiers::empty(),
        )
    }

    /// Typing `text` with no modifier.
    pub(crate) fn typed(text: &str) -> Message {
        press(
            Key::Character(text.into()),
            Physical::Unidentified(iced::keyboard::key::NativeCode::Unidentified),
            Modifiers::empty(),
        )
    }

    /// `n` with Shift held.
    pub(crate) fn shifted(n: iced::keyboard::key::Named) -> Message {
        press(
            Key::Named(n),
            Physical::Unidentified(iced::keyboard::key::NativeCode::Unidentified),
            Modifiers::SHIFT,
        )
    }

    /// A digit or letter with Alt (`alt`) or Ctrl held.
    pub(crate) fn chord_press(c: char, alt: bool) -> KeyPress {
        KeyPress {
            key: Key::Character(c.to_string().into()),
            physical: Physical::Unidentified(iced::keyboard::key::NativeCode::Unidentified),
            modifiers: if alt { Modifiers::ALT } else { Modifiers::CTRL },
            repeat: false,
            captured: false,
        }
    }

    fn ws_app(d: &tempfile::TempDir) -> App {
        app(Args {
            workspace: Some(d.path().into()),
            chrome: Some(Platform::Linux),
            ..Args::default()
        })
    }

    #[test]
    fn boot_reads_workspace() {
        let d = workspace();
        fs::write(d.path().join("pixi.toml"), "[workspace]\nname = \"w\"\nplatforms = [\"linux-64\"]\n[dependencies]\npython = \"3.13.*\"\n").unwrap();
        let a = ws_app(&d);
        assert!(
            matches!(&a.pixi, Some(Ok(m)) if m.packages.len() == 1),
            "manifest parsed"
        );
        assert!(
            a.log[1].text.contains("1 package for"),
            "env logged: {:?}",
            a.log
        );
        assert_eq!(a.notifications.len(), 1, "welcome notification");
        assert!(
            a.notifications[0].body.contains("Double Shift"),
            "shortcut hint"
        );
        assert_eq!(a.files.len(), 3, "files indexed");
        assert!(a.indexing, "schema indexing started");

        fs::write(d.path().join("pixi.toml"), "[[[").unwrap();
        let broken = ws_app(&d);
        assert_eq!(broken.notifications.len(), 2, "invalid manifest notified");
        assert_eq!(
            broken.notifications[1].level,
            Level::Warning,
            "as a warning"
        );
        assert!(broken.log[1].text.contains("invalid"), "and logged");

        let none = app(Args::default());
        assert!(none.log[1].text.contains("No pixi.toml"), "unmanaged");
        assert!(!none.indexing, "nothing to index");
    }

    #[test]
    fn indexes_schemas_for_search() {
        let d = workspace();
        let big = d.path().join("big.json");
        fs::write(
            &big,
            vec![b' '; usize::try_from(MAX_EAGER_INDEX_BYTES).unwrap() + 1],
        )
        .unwrap();
        fs::write(d.path().join("bad.csv"), [0xff, 0xfe, 0x00]).unwrap();
        let cols = index_schemas(&[
            d.path().join("t.csv"),
            big,
            d.path().join("bad.csv"),
            d.path().join("nope.parquet"),
        ]);
        let names: Vec<_> = cols
            .iter()
            .map(|c| (c.file.as_str(), c.name.as_str(), c.index))
            .collect();
        assert!(
            names.starts_with(&[("t.csv", "id", 0), ("t.csv", "g", 1)]),
            "t.csv columns: {names:?}"
        );
        assert!(
            names.iter().all(|(f, _, _)| *f != "big.json"),
            "large eager files skipped"
        );

        let mut a = ws_app(&d);
        let _task = a.update(Message::Indexed(Ok(cols)));
        assert!(!a.indexing, "done");
        assert!(a.columns.len() >= 2, "columns stored");
        assert!(a.log.last().unwrap().text.starts_with("Indexed"), "logged");
        let _task = a.update(Message::Indexed(Err("io".into())));
        assert_eq!(a.notice.as_deref(), Some("io"), "index errors surface");
    }

    #[test]
    fn search_everywhere_flow() {
        let d = workspace();
        let mut a = ws_app(&d);
        let _task = a.update(Message::Indexed(Ok(index_schemas(&[d
            .path()
            .join("t.csv")]))));
        assert!(a.search_hits().is_empty(), "no popup, no hits");

        // Double Shift opens the popup.
        let _task = a.update(named(iced::keyboard::key::Named::Shift));
        let _task = a.update(named(iced::keyboard::key::Named::Shift));
        assert_eq!(
            a.popup.as_ref().map(|p| p.scope),
            Some(Scope::All),
            "opened"
        );
        let _task = a.update(Message::SearchInput("t.c".into()));
        let hits = a.search_hits();
        assert_eq!(
            hits[0].target,
            Target::File(d.path().join("t.csv")),
            "file first"
        );
        let _task = a.update(named(iced::keyboard::key::Named::Enter));
        assert!(a.popup.is_none(), "closed after activation");
        assert_eq!(a.tabs.len(), 1, "file opened");
        let id = a.active.unwrap();
        let _task = a.update(Message::Opened(id, load(&d.path().join("t.csv"))));

        // Columns open their file and select the column.
        let _task = a.update(Message::Command(Command::GoToColumn));
        let _task = a.update(Message::SearchInput("g".into()));
        let pick = a.search_hits().iter().position(|h| h.title == "g").unwrap();
        let _task = a.update(Message::SearchPick(pick));
        assert_eq!(
            a.active_table().unwrap().selected,
            Some(1),
            "column selected"
        );

        // A column of a file that is not open yet opens it first.
        let _task = a.update(Message::CloseTab(id));
        let _task = a.update(Message::Command(Command::GoToColumn));
        let _task = a.update(Message::SearchInput("id".into()));
        let _task = a.update(Message::SearchPick(0));
        let id = a.active.unwrap();
        let _task = a.update(Message::Opened(id, load(&d.path().join("t.csv"))));
        assert_eq!(
            a.active_table().unwrap().selected,
            Some(0),
            "pending selection applied"
        );

        // Actions run commands; Tab cycles scopes; arrows wrap; Esc closes.
        let _task = a.update(Message::Command(Command::FindAction));
        let _task = a.update(Message::SearchInput("terminal".into()));
        let _task = a.update(named(iced::keyboard::key::Named::Enter));
        assert!(a.tools.is_open(Tool::Terminal), "action ran");
        let _task = a.update(Message::Command(Command::SearchEverywhere));
        let _task = a.update(Message::SearchInput(String::new()));
        let _task = a.update(named(iced::keyboard::key::Named::Tab));
        assert_eq!(a.popup.as_ref().unwrap().scope, Scope::Files, "tab cycles");
        let _task = a.update(Message::SearchScope(Scope::Actions));
        let n = a.search_hits().len();
        let _task = a.update(named(iced::keyboard::key::Named::ArrowUp));
        assert_eq!(
            a.popup.as_ref().unwrap().selected,
            n - 1,
            "up wraps to last"
        );
        let _task = a.update(named(iced::keyboard::key::Named::ArrowDown));
        assert_eq!(a.popup.as_ref().unwrap().selected, 0, "down wraps to first");
        let _task = a.update(named(iced::keyboard::key::Named::ArrowLeft));
        assert!(a.popup.is_some(), "other keys pass through");
        let _task = a.update(Message::SearchInput("zzzzqqq".into()));
        let _task = a.update(named(iced::keyboard::key::Named::ArrowDown));
        assert_eq!(a.popup.as_ref().unwrap().selected, 0, "no hits: stays");
        let _task = a.update(Message::SearchPick(5));
        assert!(a.popup.is_some(), "picking nothing keeps the popup");
        let _task = a.update(named(iced::keyboard::key::Named::Escape));
        assert!(a.popup.is_none(), "escape closes");
        let _task = a.update(Message::SearchInput("ignored".into()));
        let _task = a.update(Message::SearchScope(Scope::Files));
        assert!(a.popup.is_none(), "input without popup ignored");
        let _task = a.update(Message::Command(Command::SearchEverywhere));
        let _task = a.update(Message::SearchClose);
        assert!(a.popup.is_none(), "closed by click outside");
    }

    #[test]
    fn keymap_drives_commands() {
        use iced::keyboard::key::Code;
        let d = workspace();
        let mut a = ws_app(&d);
        let first = open_now(&mut a, d.path().join("t.csv"));
        let second = open_now(&mut a, d.path().join("notes.md"));
        let alt = |c, ch: &str| press(Key::Character(ch.into()), Physical::Code(c), Modifiers::ALT);
        let _task = a.update(alt(Code::Digit1, "1"));
        assert_eq!(a.keys.focus, Some(Tool::Project), "Alt+1 focuses project");
        let _task = a.update(alt(Code::Digit1, "1"));
        assert!(!a.tools.is_open(Tool::Project), "then hides it");
        let _task = a.update(alt(Code::Digit1, "1"));
        assert!(a.tools.is_open(Tool::Project), "Alt+1 shows project");
        // Typing into a text field never triggers plain-key bindings…
        let _task = a.update(Message::Key(KeyPress {
            key: Key::Character("1".into()),
            physical: Physical::Code(Code::Digit1),
            modifiers: Modifiers::empty(),
            repeat: false,
            captured: true,
        }));
        assert!(a.tools.is_open(Tool::Project), "captured plain key ignored");
        // …but modifier chords still work while it has focus.
        let _task = a.update(Message::Key(KeyPress {
            key: Key::Character("6".into()),
            physical: Physical::Code(Code::Digit6),
            modifiers: Modifiers::ALT,
            repeat: false,
            captured: true,
        }));
        assert!(a.tools.is_open(Tool::Problems), "Alt+6 while typing");
        let named_alt = |n| {
            press(
                Key::Named(n),
                Physical::Unidentified(iced::keyboard::key::NativeCode::Unidentified),
                Modifiers::ALT,
            )
        };
        assert_eq!(a.active, Some(second), "last opened is active");
        let _task = a.update(named_alt(iced::keyboard::key::Named::ArrowRight));
        assert_eq!(a.active, Some(first), "next tab wraps");
        let _task = a.update(named_alt(iced::keyboard::key::Named::ArrowLeft));
        assert_eq!(a.active, Some(second), "previous tab wraps");
        let _task = a.update(press(
            Key::Named(iced::keyboard::key::Named::F12),
            Physical::Unidentified(iced::keyboard::key::NativeCode::Unidentified),
            Modifiers::CTRL | Modifiers::SHIFT,
        ));
        assert_eq!(a.tools.left, None, "hide all tool windows");
        let _task = a.update(Message::Command(Command::HideAllTools));
        assert!(a.tools.left.is_some(), "restored");
        let _task = a.update(press(
            Key::Named(iced::keyboard::key::Named::F4),
            Physical::Unidentified(iced::keyboard::key::NativeCode::Unidentified),
            Modifiers::CTRL,
        ));
        assert_eq!(a.tabs.len(), 1, "Ctrl+F4 closes the tab");
        let _task = a.update(press(
            Key::Character("q".into()),
            Physical::Code(Code::KeyQ),
            Modifiers::empty(),
        ));
        let _task = a.update(press(
            Key::Unidentified,
            Physical::Unidentified(iced::keyboard::key::NativeCode::Unidentified),
            Modifiers::empty(),
        ));
        assert_eq!(a.tabs.len(), 1, "unbound keys do nothing");
        // Held Shift repeats never count as a double press.
        let shift_repeat = KeyPress {
            key: Key::Named(iced::keyboard::key::Named::Shift),
            physical: Physical::Unidentified(iced::keyboard::key::NativeCode::Unidentified),
            modifiers: Modifiers::SHIFT,
            repeat: true,
            captured: false,
        };
        let _task = a.update(named(iced::keyboard::key::Named::Shift));
        let _task = a.update(Message::Key(shift_repeat));
        assert!(a.popup.is_none(), "repeat ignored");
        let _task = a.update(Message::Command(Command::CloseTab));
        let _task = a.update(Message::Command(Command::CloseTab));
        let _task = a.update(Message::Command(Command::NextTab));
        assert!(a.tabs.is_empty(), "closing with no tabs is harmless");
    }

    #[test]
    fn notifications_dismiss() {
        let mut a = app(Args::default());
        let _task = a.update(Message::DismissNotification(7));
        assert_eq!(a.notifications.len(), 1, "out of range ignored");
        let _task = a.update(Message::DismissNotification(0));
        assert!(a.notifications.is_empty(), "dismissed");
    }

    #[test]
    fn search_arg_opens_popup() {
        let a = app(Args {
            search: Some("fare".into()),
            ..Args::default()
        });
        assert_eq!(
            a.popup.as_ref().map(|p| p.query.as_str()),
            Some("fare"),
            "popup open"
        );
    }

    #[test]
    fn tool_arg_opens_a_tool_window() {
        let a = app(Args {
            tool: Some(Tool::Packages),
            ..Args::default()
        });
        assert!(a.tools.is_open(Tool::Packages), "packages shown");
    }
}
