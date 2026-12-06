// SPDX-License-Identifier: Apache-2.0
//! SQL consoles: the DuckDB engine, workspace views, and query results.

use std::collections::HashSet;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use dataworks_editor::{Action, Editor};
use dataworks_sql::complete::{Item, TableInfo, complete};
use dataworks_sql::names::{identifier, is_database, quote_string, view_names};
use dataworks_sql::{Engine, Outcome, lex};
use iced::Task;

use super::{App, Language, Level, Message, Opened, Tab, TabContent, TabId, blocking, load};
use crate::tools::Tool;

/// A shared handle to the engine; queries run on blocking threads.
pub(crate) type SharedEngine = Arc<Mutex<Engine>>;

/// A workspace file in SQL: a data file as a view, or a DuckDB database
/// file attached under its name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SqlView {
    pub name: String,
    pub path: PathBuf,
    pub database: bool,
}

/// The engine once started, with the outcome of registering each file.
#[derive(Debug, Clone)]
pub(crate) struct Started {
    engine: SharedEngine,
    views: Vec<SqlView>,
    failures: Vec<String>,
    catalog: Vec<TableInfo>,
}

/// Views after the workspace changed on disk.
#[derive(Debug, Clone)]
pub(crate) struct Resynced {
    views: Vec<SqlView>,
    failures: Vec<String>,
    catalog: Vec<TableInfo>,
}

/// What a query produced.
#[derive(Debug, Clone)]
pub(crate) enum QueryOutput {
    Rows(Opened),
    Changed(usize),
}

/// A finished query.
#[derive(Debug, Clone)]
pub(crate) struct Query {
    pub output: QueryOutput,
    pub statements: usize,
    pub elapsed: Duration,
    /// The catalog after the query, which may have created tables.
    pub catalog: Vec<TableInfo>,
}

/// SQL events.
#[derive(Debug, Clone)]
pub(crate) enum SqlEvent {
    /// The engine started (or failed to).
    Started(Result<Started, String>),
    /// An edit in a console's editor.
    Edit(TabId, Action),
    /// Run a console's selection, or all of it.
    Run(TabId),
    /// A query finished; the id is its result tab.
    Done(TabId, Result<Query, String>),
    /// Work the completion popup of a console.
    Complete(TabId, Completing),
    /// Views were brought in step with files changed on disk.
    Resynced(Result<Resynced, String>),
    /// Open a console named `.0` on the table SQL knows as `.1`.
    Console(String, String),
}

/// What to do with a console's completion popup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Completing {
    /// Show suggestions for the word at the cursor (Ctrl+Space).
    Open,
    /// Select the previous suggestion.
    Up,
    /// Select the next suggestion.
    Down,
    /// Insert the selected suggestion.
    Accept,
    /// Insert suggestion `n`.
    Pick(usize),
    /// Hide the popup.
    Close,
}

/// Suggestions shown under the cursor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Suggestions {
    pub items: Vec<Item>,
    pub selected: usize,
    /// The bytes of the word being replaced.
    range: Range<usize>,
    /// Where the word starts: line, and characters into the line.
    pub line: usize,
    pub column: usize,
}

/// A console tab's state.
#[derive(Debug, Clone, Default)]
pub(crate) struct Console {
    pub editor: Editor,
    pub completion: Option<Suggestions>,
    /// The text as last written to the console's file.
    pub saved: String,
    /// Whether the text may differ from `saved`.
    pub dirty: bool,
}

/// The folder inside `.dataworks/` that holds console files.
pub(crate) const CONSOLES: &str = "consoles";

impl Console {
    /// A console holding `text`, not yet saved.
    fn new(text: &str) -> Self {
        Self {
            editor: Editor::new(text, Language::Sql),
            completion: None,
            saved: String::new(),
            dirty: !text.is_empty(),
        }
    }

    /// A console read back from its file.
    pub(super) fn restored(text: &str) -> Self {
        Self {
            saved: Self::new(text).editor.text(),
            dirty: false,
            ..Self::new(text)
        }
    }

    /// Applies an editor action, noting edits and hiding the
    /// suggestions. Returns whether the text changed.
    pub(super) fn perform(&mut self, action: Action) -> bool {
        let changed = self.editor.apply(action);
        self.dirty |= changed;
        self.completion = None;
        changed
    }

    /// Applies an editor action, then updates the suggestions: typing a name
    /// or a dot shows them, deleting refines them, anything else hides them.
    fn edit(&mut self, action: Action, catalog: &[TableInfo]) {
        if action == Action::Parse {
            // A slice of background parsing: the popup stays.
            self.editor.apply(action);
            return;
        }
        let refine = match &action {
            Action::Insert(s) => {
                let mut chars = s.chars();
                chars
                    .next()
                    .is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '.')
                    && chars.next().is_none()
            }
            Action::Backspace | Action::Delete => self.completion.is_some(),
            _ => false,
        };
        self.perform(action);
        if refine && self.editor.selections().len() == 1 {
            self.suggest(catalog, false);
        }
    }

    /// Suggestions for the word at the cursor. Unless asked for, they are
    /// not shown for an empty word (except after a dot) or when the only
    /// one is already typed.
    fn suggest(&mut self, catalog: &[TableInfo], asked: bool) {
        let text = self.editor.text();
        let c = complete(&text, self.editor.caret_byte(), catalog);
        let typed = &text[c.range.clone()];
        let after_dot = text[..c.range.start].ends_with('.');
        let pointless = c.items.is_empty()
            || (!asked && typed.is_empty() && !after_dot)
            || (!asked && c.items.len() == 1 && c.items[0].label.eq_ignore_ascii_case(typed));
        self.completion = (!pointless).then(|| {
            let line_start = text[..c.range.start].rfind('\n').map_or(0, |i| i + 1);
            Suggestions {
                items: c.items,
                selected: 0,
                line: text[..c.range.start].matches('\n').count(),
                column: text[line_start..c.range.start].chars().count(),
                range: c.range,
            }
        });
    }

    fn completing(&mut self, action: Completing, catalog: &[TableInfo]) {
        let Some(s) = self.completion.as_mut() else {
            if action == Completing::Open {
                self.suggest(catalog, true);
            }
            return;
        };
        let n = s.items.len();
        match action {
            Completing::Open => self.suggest(catalog, true),
            Completing::Up => s.selected = (s.selected + n - 1) % n,
            Completing::Down => s.selected = (s.selected + 1) % n,
            Completing::Accept => {
                let i = s.selected;
                self.accept(i);
            }
            Completing::Pick(i) => self.accept(i),
            Completing::Close => self.completion = None,
        }
    }

    /// Replaces the word being typed with suggestion `index`.
    fn accept(&mut self, index: usize) {
        let Some(s) = self.completion.take() else {
            return;
        };
        let Some(item) = s.items.get(index) else {
            return;
        };
        let rope = self.editor.rope();
        let range = rope.byte_to_char(s.range.start)..rope.byte_to_char(s.range.end);
        self.editor.replace(range, &item.insert);
        self.dirty = true;
    }
}

/// What running `editor` runs: the selection, else the statement at the
/// caret, or with `whole` every statement.
fn query_text(editor: &Editor, whole: bool) -> String {
    let selected = editor.selected_text();
    if !selected.trim().is_empty() {
        return selected;
    }
    let text = editor.text();
    match lex::statement_at(&text, editor.caret_byte()) {
        Some(r) if !whole => text[r].to_owned(),
        _ => text,
    }
}

/// SQL state held by the app.
#[derive(Debug, Default)]
pub(crate) struct SqlState {
    engine: Option<SharedEngine>,
    /// Registered views, in workspace order.
    pub views: Vec<SqlView>,
    /// Lower-case table and view names, for highlighting.
    pub tables: Arc<[String]>,
    /// Tables and views with their columns, for completion and the
    /// Database tool window.
    pub catalog: Arc<[TableInfo]>,
    /// Whether the engine failed to start.
    pub failed: bool,
    queries: usize,
    /// A console or SQL file to run as soon as the engine is ready
    /// (`--sql`), and whether all of it.
    run_when_ready: Option<(TabId, bool)>,
}

impl SqlState {
    /// The view registered for `path`.
    pub(crate) fn view_for(&self, path: &Path) -> Option<&str> {
        self.views
            .iter()
            .find(|v| v.path == path)
            .map(|v| v.name.as_str())
    }

    /// Tables and views with their columns.
    pub(crate) fn catalog(&self) -> &[TableInfo] {
        &self.catalog
    }

    /// The file behind `table`, a view of a workspace file.
    pub(crate) fn path_of(&self, table: &TableInfo) -> Option<&Path> {
        if table.database.is_some() {
            return None;
        }
        self.views
            .iter()
            .find(|v| !v.database && v.name.eq_ignore_ascii_case(&table.name))
            .map(|v| v.path.as_path())
    }

    /// Whether queries can run.
    pub(crate) const fn is_ready(&self) -> bool {
        self.engine.is_some()
    }

    /// The engine, once started.
    pub(super) fn engine(&self) -> Option<SharedEngine> {
        self.engine.clone()
    }

    /// Why queries cannot run yet.
    pub(super) const fn unavailable(&self) -> &'static str {
        if self.failed {
            "DuckDB is not available"
        } else {
            "DuckDB is still starting. Try again in a moment."
        }
    }

    /// Whether a console is waiting for the engine to start.
    pub(crate) const fn is_waiting(&self) -> bool {
        self.run_when_ready.is_some()
    }

    fn set_catalog(&mut self, catalog: Vec<TableInfo>) {
        self.tables = catalog.iter().map(|t| t.name.to_lowercase()).collect();
        self.catalog = catalog.into();
    }
}

#[cfg(test)]
impl App {
    /// The engine, for tests that run queries synchronously.
    pub(crate) fn sql_engine_for_tests(&self) -> Option<SharedEngine> {
        self.sql.engine.clone()
    }
}

/// Opens the engine under `state`, registers every data file in `files` as
/// a view and attaches every database file.
pub(crate) fn start(state: &Path, files: &[PathBuf]) -> Result<Started, String> {
    crate::project::ensure_dir(state)?;
    let engine = Arc::new(Mutex::new(Engine::open(state).map_err(|e| e.to_string())?));
    let r = resync(&engine, &[], files, &HashSet::new())?;
    Ok(Started {
        engine,
        views: r.views,
        failures: r.failures,
        catalog: r.catalog,
    })
}

/// Brings the views in step with the data and database `files` now in the
/// workspace: drops views whose file is gone or got another name, and
/// registers (or attaches) new files and the `changed` ones.
pub(crate) fn resync(
    engine: &SharedEngine,
    old: &[SqlView],
    files: &[PathBuf],
    changed: &HashSet<PathBuf>,
) -> Result<Resynced, String> {
    let (databases, data): (Vec<&Path>, Vec<&Path>) = files
        .iter()
        .map(PathBuf::as_path)
        .partition(|p| is_database(p));
    let views = view_names(&data)
        .into_iter()
        .zip(data)
        .map(|(name, path)| SqlView {
            name,
            path: path.to_path_buf(),
            database: false,
        });
    let attached = view_names(&databases)
        .into_iter()
        .zip(databases)
        .map(|(name, path)| SqlView {
            name,
            path: path.to_path_buf(),
            database: true,
        });
    let wanted: Vec<SqlView> = views.chain(attached).collect();
    let engine = engine
        .lock()
        .map_err(|_| "the SQL engine stopped after an earlier failure".to_owned())?;
    let mut failures = Vec::new();
    for v in old.iter().filter(|v| !wanted.contains(v)) {
        let dropped = if v.database {
            engine.detach(&v.name)
        } else {
            engine.unregister(&v.name)
        };
        if let Err(e) = dropped {
            failures.push(format!("{}: {e}", v.name));
        }
    }
    let mut views = Vec::new();
    for v in wanted {
        if old.contains(&v) && !changed.contains(&v.path) {
            views.push(v);
            continue;
        }
        let added = if v.database {
            engine.attach(&v.name, &v.path)
        } else {
            engine.register(&v.name, &v.path)
        };
        match added {
            Ok(()) => views.push(v),
            Err(e) => failures.push(format!("{}: {e}", v.path.display())),
        }
    }
    let catalog = engine.catalog().map_err(|e| e.to_string());
    drop(engine);
    let catalog = catalog?;
    Ok(Resynced {
        views,
        failures,
        catalog,
    })
}

/// Runs `sql` and opens rows as a dataset.
pub(crate) fn execute(engine: &SharedEngine, sql: &str) -> Result<Query, String> {
    let (run, catalog) = {
        let mut engine = engine
            .lock()
            .map_err(|_| "the SQL engine stopped after an earlier failure".to_owned())?;
        let run = engine.run(sql).map_err(|e| e.to_string())?;
        (run, engine.catalog().map_err(|e| e.to_string())?)
    };
    let output = match run.outcome {
        Outcome::Rows { path, .. } => QueryOutput::Rows(load(&path)?),
        Outcome::Changed(n) => QueryOutput::Changed(n),
    };
    Ok(Query {
        output,
        statements: run.statements,
        elapsed: run.elapsed,
        catalog,
    })
}

/// Where project state lives: `.dataworks/` in the workspace, or a
/// per-process temporary folder without one.
pub(crate) fn state_dir(root: Option<&Path>) -> PathBuf {
    root.map_or_else(
        || std::env::temp_dir().join(format!("dataworks-{}", std::process::id())),
        |r| r.join(".dataworks"),
    )
}

impl App {
    /// The key that folds or unfolds the workspace's own data source in
    /// the Database tool window, in `expanded_tables` with the tables.
    pub(crate) fn workspace_source(&self) -> &Path {
        &self.state_dir
    }

    /// Starts the engine in the background.
    pub(super) fn start_sql(&self, state: PathBuf) -> Task<Message> {
        let files = self.sql_files();
        Task::perform(blocking(move || start(&state, &files)), |r| {
            Message::Sql(SqlEvent::Started(r))
        })
    }

    pub(super) fn sql_event(&mut self, event: SqlEvent) -> Task<Message> {
        match event {
            SqlEvent::Started(result) => {
                self.sql_started(result);
                match self.sql.run_when_ready.take() {
                    Some((id, whole)) if self.sql.is_ready() => self.run_console(id, whole),
                    _ => {
                        let filter =
                            Task::batch([self.filter_when_ready(), self.clean_when_ready()]);
                        Task::batch([filter, self.maybe_capture()])
                    }
                }
            }
            SqlEvent::Edit(id, action) => {
                let catalog = Arc::clone(&self.sql.catalog);
                if let Some(c) = self.console_mut(id) {
                    c.edit(action, &catalog);
                }
                Task::none()
            }
            SqlEvent::Complete(id, action) => {
                let catalog = Arc::clone(&self.sql.catalog);
                if let Some(c) = self.console_mut(id) {
                    c.completing(action, &catalog);
                }
                Task::none()
            }
            SqlEvent::Run(id) => self.run_console(id, false),
            SqlEvent::Console(title, table) => {
                self.named_console(&title, &format!("SELECT *\nFROM {table}\nLIMIT 100;\n"))
            }
            SqlEvent::Done(id, result) => {
                self.query_done(id, result);
                Task::batch([self.ensure_page(id), self.maybe_capture()])
            }
            SqlEvent::Resynced(result) => {
                match result {
                    Ok(r) => {
                        for f in r.failures {
                            self.log(Level::Warning, format!("Not available in SQL: {f}"));
                        }
                        self.sql.set_catalog(r.catalog);
                        self.sql.views = r.views;
                    }
                    Err(e) => self.log(Level::Error, format!("Views not refreshed: {e}")),
                }
                Task::none()
            }
        }
    }

    /// Refreshes the views for data files changed on disk, once the engine
    /// runs (it reads the files as they are when it starts).
    pub(super) fn resync_sql(&self, changed: HashSet<PathBuf>) -> Task<Message> {
        let Some(engine) = self.sql.engine() else {
            return Task::none();
        };
        let old = self.sql.views.clone();
        let files = self.sql_files();
        Task::perform(
            blocking(move || resync(&engine, &old, &files, &changed)),
            |r| Message::Sql(SqlEvent::Resynced(r)),
        )
    }

    fn sql_started(&mut self, result: Result<Started, String>) {
        match result {
            Ok(s) => {
                for f in s.failures {
                    self.log(Level::Warning, format!("Not available in SQL: {f}"));
                }
                self.log(
                    Level::Info,
                    format!(
                        "DuckDB: {} registered",
                        crate::view::count(s.views.len(), "view", "views")
                    ),
                );
                self.sql.set_catalog(s.catalog);
                self.sql.views = s.views;
                self.sql.engine = Some(s.engine);
            }
            Err(e) => {
                self.sql.failed = true;
                self.log(Level::Error, format!("DuckDB could not start: {e}"));
            }
        }
    }

    /// Opens a new SQL console tab.
    pub(super) fn new_console(&mut self) -> Task<Message> {
        let starter = self.sql.views.first().map_or_else(String::new, |v| {
            format!("SELECT *\nFROM {}\nLIMIT 100;\n", v.name)
        });
        self.named_console("console", &starter)
    }

    /// Opens a new SQL console tab named after `base` and holding `text`.
    pub(super) fn named_console(&mut self, base: &str, text: &str) -> Task<Message> {
        // Consoles are files in .dataworks/consoles/: take the first free name.
        let dir = self.state_dir.join(CONSOLES);
        let free = (1..=1_000)
            .map(|n| {
                if n == 1 {
                    base.to_owned()
                } else {
                    format!("{base} {n}")
                }
            })
            .map(|title| (dir.join(format!("{title}.sql")), title))
            .find(|(path, _)| !path.exists() && !self.tabs.iter().any(|t| &t.path == path));
        let Some((path, _)) = free else {
            self.log(
                Level::Error,
                format!("No free console name in {}", dir.display()),
            );
            return Task::none();
        };
        let id = self.push_console(path, Console::new(text));
        iced::widget::operation::focus(console_editor_id(id))
    }

    /// Adds a console tab for the file at `path` and makes it active.
    pub(super) fn push_console(&mut self, path: PathBuf, console: Console) -> TabId {
        let id = self.next_id;
        self.next_id += 1;
        let title = path.file_stem().map_or_else(
            || "console".to_owned(),
            |s| s.to_string_lossy().into_owned(),
        );
        self.tabs.push(Tab {
            id,
            path,
            title,
            content: TabContent::Console(Box::new(console)),
            pinned: false,
            preview: false,
            group: self.focus_group(),
        });
        self.active = Some(id);
        id
    }

    /// Opens a console holding `sql`, run as soon as the engine is ready.
    pub(super) fn console_with(&mut self, sql: &str) -> Task<Message> {
        self.run_in_console("console", sql)
    }

    /// Opens a console named after `base` holding `sql`, run as soon as
    /// the engine is ready.
    pub(super) fn run_in_console(&mut self, base: &str, sql: &str) -> Task<Message> {
        let before = self.active;
        let focus = self.named_console(base, sql);
        let Some(id) = self.active.filter(|id| Some(*id) != before) else {
            return focus;
        };
        if self.sql.is_ready() {
            return Task::batch([focus, self.run_console(id, true)]);
        }
        self.sql.run_when_ready = Some((id, true));
        focus
    }

    /// Opens a console listing the tables of the database file at `path`.
    pub(super) fn open_database(&mut self, path: &Path) -> Task<Message> {
        let name = self.sql.views.iter().find(|v| v.path == path).map_or_else(
            || identifier(&path.file_stem().unwrap_or_default().to_string_lossy()),
            |v| v.name.clone(),
        );
        self.console_with(&format!(
            "-- Tables in {}; query them as {name}.<table>\n\
             SELECT table_name, estimated_size AS rows, column_count AS columns\n\
             FROM duckdb_tables()\n\
             WHERE database_name = {};\n",
            path.file_name().unwrap_or_default().to_string_lossy(),
            quote_string(&name),
        ))
    }

    /// Runs the selection, or all of it, of console or SQL file `id`.
    /// Runs the selection, else the statement at the cursor (or, with
    /// `whole`, every statement) of console or SQL file `id`.
    pub(super) fn run_console(&mut self, id: TabId, whole: bool) -> Task<Message> {
        let editor = match self.tab(id).map(|t| &t.content) {
            Some(TabContent::Console(c)) => &c.editor,
            Some(TabContent::Document(d)) if d.language == Language::Sql => &d.editor,
            _ => return Task::none(),
        };
        let sql = query_text(editor, whole);
        if !self.sql.is_ready() && !self.sql.failed {
            // Runs as soon as DuckDB is up.
            self.sql.run_when_ready = Some((id, whole));
            return Task::none();
        }
        self.sql.queries += 1;
        let result = self.next_id;
        self.next_id += 1;
        self.results.push(Tab {
            id: result,
            path: PathBuf::new(),
            title: format!("Result {}", self.sql.queries),
            content: TabContent::Loading,
            pinned: false,
            preview: false,
            group: super::Group::First,
        });
        self.active_result = Some(result);
        self.tools.show(Tool::Results);
        let Some(engine) = self.sql.engine.clone() else {
            self.query_done(result, Err(self.sql.unavailable().to_owned()));
            return Task::none();
        };
        Task::perform(blocking(move || execute(&engine, &sql)), move |r| {
            Message::Sql(SqlEvent::Done(result, r))
        })
    }

    fn console_mut(&mut self, id: TabId) -> Option<&mut Console> {
        match self.tab_mut(id) {
            Some(Tab {
                content: TabContent::Console(c),
                ..
            }) => Some(c),
            _ => None,
        }
    }

    fn query_done(&mut self, id: TabId, result: Result<Query, String>) {
        let now = self.now;
        let (content, line) = match result {
            Ok(q) => {
                self.sql.set_catalog(q.catalog);
                let ms = q.elapsed.as_millis();
                match q.output {
                    QueryOutput::Rows(Opened::Table { dataset, page, .. }) => {
                        let line = format!(
                            "Query returned {} in {ms} ms",
                            crate::view::count(dataset.row_count(), "row", "rows")
                        );
                        if let Some(tab) = self.tab_mut(id)
                            && let Some(p) = dataset.path()
                        {
                            tab.path = p.to_path_buf();
                        }
                        (
                            TabContent::Table(Box::new(super::Table {
                                took: Some(q.elapsed),
                                ..super::Table::new(dataset, page, now)
                            })),
                            (Level::Info, line),
                        )
                    }
                    QueryOutput::Rows(Opened::Text(_)) => (
                        TabContent::Failed("unexpected result".to_owned()),
                        (Level::Error, "unexpected result".to_owned()),
                    ),
                    QueryOutput::Changed(n) => {
                        let msg = match (n, q.statements) {
                            (0, 1) => "Statement executed".to_owned(),
                            (0, s) => format!("{s} statements executed"),
                            (1, _) => "1 row changed".to_owned(),
                            (n, _) => format!("{} changed", crate::view::count(n, "row", "rows")),
                        };
                        (
                            TabContent::Done(msg.clone()),
                            (Level::Info, format!("{msg} in {ms} ms")),
                        )
                    }
                }
            }
            Err(e) => (TabContent::Failed(e.clone()), (Level::Error, e)),
        };
        if let Some(tab) = self.tab_mut(id) {
            tab.content = content;
        }
        self.log(line.0, line.1);
    }

    /// Shows result `id` in the Results tool window.
    pub(super) fn select_result(&mut self, id: TabId) -> Task<Message> {
        if self.results.iter().any(|r| r.id == id) {
            self.active_result = Some(id);
        }
        self.ensure_page(id)
    }

    /// Closes result `id`, focusing a neighbour.
    pub(super) fn close_result(&mut self, id: TabId) {
        let Some(i) = self.results.iter().position(|r| r.id == id) else {
            return;
        };
        self.results.remove(i);
        if self.active_result == Some(id) {
            self.active_result = self
                .results
                .get(i.min(self.results.len().saturating_sub(1)))
                .map(|r| r.id);
        }
    }
}

/// The widget id of console `id`'s editor, for focusing it.
pub(crate) fn console_editor_id(id: TabId) -> iced::widget::Id {
    iced::widget::Id::from(format!("console-{id}"))
}

#[cfg(test)]
mod tests {
    use dataworks_editor::Motion;

    use super::*;
    use crate::app::tests::{app, workspace};
    use crate::args::Args;
    use crate::keymap::Command;

    /// An app over the test workspace with the engine started synchronously.
    fn ready(d: &tempfile::TempDir) -> App {
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        let files: Vec<PathBuf> = vec![d.path().join("t.csv")];
        let started = start(&state_dir(Some(d.path())), &files);
        let _task = a.update(Message::Sql(SqlEvent::Started(started)));
        a
    }

    fn console(a: &mut App) -> TabId {
        let _task = a.update(Message::Command(Command::NewConsole));
        a.active.unwrap()
    }

    #[test]
    fn runs_the_statement_at_the_cursor() {
        let mut editor = Editor::new("SELECT 1;\nSELECT 2;\n", Language::Sql);
        assert_eq!(query_text(&editor, false), "SELECT 1", "the first");
        editor.select(13..13);
        assert_eq!(
            query_text(&editor, false),
            "SELECT 2",
            "the one under the cursor"
        );
        assert_eq!(
            query_text(&editor, true),
            "SELECT 1;\nSELECT 2;\n",
            "everything"
        );
        editor.select(0..8);
        assert_eq!(query_text(&editor, true), "SELECT 1", "the selection");
        let empty = Editor::new("-- nothing", Language::Sql);
        assert_eq!(query_text(&empty, false), "-- nothing", "no statement");
    }

    /// Runs `sql` in console `id` the way the app would, synchronously.
    fn run(a: &mut App, id: TabId, sql: &str) -> TabId {
        if let Some(Tab {
            content: TabContent::Console(c),
            ..
        }) = a.tab_mut(id)
        {
            c.editor = Editor::new(sql, Language::Sql);
        }
        let _task = a.update(Message::Sql(SqlEvent::Run(id)));
        let result = a.active_result.unwrap();
        let engine = a.sql.engine.clone().unwrap();
        let done = execute(&engine, sql);
        let _task = a.update(Message::Sql(SqlEvent::Done(result, done)));
        result
    }

    /// The whole window, to look for the Database tool window's rows.
    fn tree(a: &App) -> iced_test::simulator::Simulator<'_, Message> {
        iced_test::simulator::Simulator::with_size(
            iced::Settings::default(),
            iced::Size::new(1280.0, 800.0),
            crate::view::view(a),
        )
    }

    /// A workspace holding `shop.duckdb`, with an `orders` table, and an
    /// app on it with DuckDB started.
    fn attached() -> (tempfile::TempDir, App, PathBuf) {
        let d = workspace();
        let db = d.path().join("shop.duckdb");
        let mut maker = Engine::open(&d.path().join("maker")).unwrap();
        maker
            .run(&format!(
                "ATTACH {} AS s; CREATE TABLE s.orders AS SELECT 7 AS id; DETACH s;",
                quote_string(&db.to_string_lossy())
            ))
            .unwrap();
        drop(maker);
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        assert!(a.sql_files().contains(&db), "SQL sees the database");
        let started = start(&state_dir(Some(d.path())), &a.sql_files());
        let _task = a.update(Message::Sql(SqlEvent::Started(started)));
        (d, a, db)
    }

    #[test]
    fn double_clicks_open_tables() {
        let (d, mut a, db) = attached();
        // An attached table opens in a console, a workspace file in a tab.
        let double = |a: &mut App, path: PathBuf| {
            let folded = a.expanded_tables.contains(&path);
            for _ in 0..2 {
                let _task = a.update(Message::ToggleTable(path.clone()));
            }
            assert_eq!(a.expanded_tables.contains(&path), folded, "as it was");
        };
        double(&mut a, db.join("orders"));
        let tab = a.active_tab().unwrap();
        assert_eq!(tab.title, "orders", "a console on it");
        let csv = d.path().join("t.csv");
        double(&mut a, csv.clone());
        assert_eq!(a.active_tab().unwrap().path, csv, "the file");
        double(&mut a, db);
        assert_eq!(a.active_tab().unwrap().path, csv, "a database only folds");
    }

    #[test]
    fn database_files_are_attached() {
        let (d, mut a, db) = attached();
        let shop = a.sql.views.iter().find(|v| v.database).unwrap();
        assert_eq!(shop.name, "shop", "attached under its stem");
        assert!(
            a.sql
                .catalog
                .iter()
                .any(|t| t.database.as_deref() == Some("shop") && t.name == "orders"),
            "its tables in the catalog"
        );
        if !a.tools.is_open(Tool::Database) {
            a.tools.toggle(Tool::Database);
        }
        let mut ui = tree(&a);
        assert!(ui.find("DuckDB").is_ok(), "the database is a source");
        assert!(ui.find("orders").is_err(), "folded");
        drop(ui);
        a.expanded_tables.extend([db.clone(), db.join("orders")]);
        let mut ui = tree(&a);
        assert!(ui.find("orders").is_ok(), "its tables");
        assert!(ui.find("integer").is_ok(), "and their columns");
        drop(ui);
        let source = a.workspace_source().to_path_buf();
        assert!(
            a.expanded_tables.contains(&source),
            "the workspace starts open"
        );
        let _task = a.update(Message::ToggleTable(source.clone()));
        assert!(!a.expanded_tables.contains(&source), "folds");
        assert!(a.tools.is_open(Tool::Database), "and the window stays");
        drop(tree(&a));

        let results = a.results.len();
        let _task = a.update(Message::Open(db));
        let console = a.active_tab().unwrap();
        assert!(
            matches!(console.content, TabContent::Console(_)),
            "a console"
        );
        let id = console.id;
        assert!(
            text(&mut a, id).contains("database_name = 'shop'"),
            "lists tables"
        );
        assert_eq!(a.results.len(), results + 1, "and runs at once");

        // Removing the file detaches it.
        let engine = a.sql_engine_for_tests().unwrap();
        let old = a.sql.views.clone();
        let files = vec![d.path().join("t.csv")];
        let r = resync(&engine, &old, &files, &HashSet::new()).unwrap();
        assert!(r.views.iter().all(|v| !v.database), "detached");
        assert!(
            r.catalog.iter().all(|t| t.database.is_none()),
            "its tables gone"
        );
    }

    #[test]
    fn starts_and_registers_views() {
        let d = workspace();
        let broken = d.path().join("broken.arrow");
        std::fs::write(&broken, b"not arrow").unwrap();
        let started = start(
            &d.path().join(".dataworks"),
            &[d.path().join("t.csv"), broken],
        )
        .unwrap();
        assert_eq!(started.views.len(), 1, "one view");
        assert_eq!(started.views[0].name, "t", "named after the file");
        assert_eq!(started.failures.len(), 1, "broken file reported");
        let ignore = std::fs::read_to_string(d.path().join(".dataworks/.gitignore")).unwrap();
        assert_eq!(ignore, "*\n", "project state ignored by git");
        assert!(
            state_dir(None).ends_with(format!("dataworks-{}", std::process::id())),
            "temp"
        );
        let blocked = d.path().join("notes.md");
        assert!(start(&blocked, &[]).is_err(), "state path is a file");

        let a = ready(&d);
        assert!(a.sql.is_ready(), "engine ready");
        assert_eq!(
            &*a.sql.tables,
            ["t".to_owned()],
            "highlighter knows the view"
        );
        assert_eq!(
            a.sql.view_for(&d.path().join("t.csv")),
            Some("t"),
            "view lookup"
        );
        assert_eq!(a.sql.view_for(Path::new("nope.csv")), None, "unknown file");
        assert!(
            a.log.iter().any(|l| l.text == "DuckDB: 1 view registered"),
            "logged"
        );

        let mut failed = app(Args::default());
        let _task = failed.update(Message::Sql(SqlEvent::Started(Err("boom".into()))));
        assert!(
            failed.sql.failed && !failed.sql.is_ready(),
            "failure recorded"
        );
        let warned = start(&d.path().join(".dw2"), &[d.path().join("broken.arrow")]);
        let mut w = app(Args::default());
        let _task = w.update(Message::Sql(SqlEvent::Started(warned)));
        assert!(
            w.log.iter().any(|l| l.level == Level::Warning),
            "failures warned"
        );
    }

    #[test]
    fn consoles_run_queries_into_results() {
        let d = workspace();
        let mut a = ready(&d);
        let id = console(&mut a);
        let Some(TabContent::Console(c)) = a.tab(id).map(|t| &t.content) else {
            panic!("console tab");
        };
        assert!(
            c.editor.text().contains("FROM t"),
            "starter query: {}",
            c.editor.text()
        );
        assert_eq!(a.tab(id).unwrap().title, "console", "first console");
        let second = console(&mut a);
        assert_eq!(a.tab(second).unwrap().title, "console 2", "numbered");
        let _task = a.update(Message::Sql(SqlEvent::Edit(second, Action::SelectAll)));

        let result = run(
            &mut a,
            id,
            "SELECT g, count(*) AS n FROM t GROUP BY g ORDER BY g",
        );
        assert!(a.tools.is_open(Tool::Results), "results shown");
        let table = a.table(result).expect("rows open as a table");
        assert_eq!(table.dataset.row_count(), 7, "grouped rows");
        assert_eq!(a.tab(result).unwrap().title, "Result 1", "numbered result");
        assert!(
            a.log
                .last()
                .unwrap()
                .text
                .starts_with("Query returned 7 rows"),
            "logged"
        );
        assert_eq!(
            a.inspected().map(|(i, _)| i),
            Some(result),
            "a console's result is inspected"
        );
        // Clicking a result column moves the inspector to it.
        let _task = a.update(Message::SelectColumn(result, 1));
        assert_eq!(
            a.inspected().map(|(i, _)| i),
            Some(result),
            "inspector follows"
        );
        let _task = a.update(Message::Command(Command::Tool(Tool::Results)));
        assert_ne!(
            a.inspected().map(|(i, _)| i),
            Some(result),
            "hidden results not inspected"
        );

        let ddl = run(&mut a, id, "CREATE TABLE x (v INTEGER)");
        assert!(
            matches!(&a.tab(ddl).unwrap().content, TabContent::Done(m) if m == "Statement executed"),
            "ddl"
        );
        let ins = run(&mut a, id, "INSERT INTO x VALUES (2), (3)");
        assert!(
            matches!(&a.tab(ins).unwrap().content, TabContent::Done(m) if m == "2 rows changed"),
            "dml"
        );
        let many = run(&mut a, id, "CREATE TABLE y (v INT); DROP TABLE y");
        assert!(
            matches!(&a.tab(many).unwrap().content, TabContent::Done(m) if m == "2 statements executed"),
            "script"
        );
        let bad = run(&mut a, id, "SELECT (1");
        assert!(
            matches!(a.tab(bad).unwrap().content, TabContent::Failed(_)),
            "error shown"
        );
        assert!(a.notice.is_some(), "error in the status bar");

        let _task = a.update(Message::SelectResult(result));
        assert_eq!(a.active_result, Some(result), "selected");
        let _task = a.update(Message::SelectResult(999));
        assert_eq!(a.active_result, Some(result), "unknown result ignored");
        let _task = a.update(Message::CloseResult(result));
        assert_ne!(a.active_result, Some(result), "closed");
        let _task = a.update(Message::CloseResult(999));
        let _task = a.update(Message::Sql(SqlEvent::Run(999)));
        assert_eq!(a.results.len(), 4, "running a missing console does nothing");
    }

    /// Replaces console `id`'s text, with the cursor at the end.
    fn set_text(a: &mut App, id: TabId, text: &str) {
        let c = a.console_mut(id).unwrap();
        c.editor = Editor::new(text, Language::Sql);
        c.editor.apply(Action::Move(Motion::DocumentEnd, false));
        c.completion = None;
    }

    fn type_text(a: &mut App, id: TabId, text: &str) {
        for ch in text.chars() {
            let _task = a.update(Message::Sql(SqlEvent::Edit(
                id,
                Action::Insert(ch.to_string()),
            )));
        }
    }

    fn complete_with(a: &mut App, id: TabId, action: Completing) {
        let _task = a.update(Message::Sql(SqlEvent::Complete(id, action)));
    }

    fn shown(a: &mut App, id: TabId) -> Vec<String> {
        a.console_mut(id)
            .unwrap()
            .completion
            .as_ref()
            .map_or_default(|s| s.items.iter().map(|i| i.label.clone()).collect())
    }

    fn text(a: &mut App, id: TabId) -> String {
        a.console_mut(id).unwrap().editor.text()
    }

    #[test]
    fn consoles_complete_names() {
        let d = workspace();
        let mut a = ready(&d);
        let id = console(&mut a);
        let _created = run(
            &mut a,
            id,
            "CREATE TABLE trips AS SELECT 1.5 AS fare, 2 AS zone",
        );
        assert_eq!(
            &*a.sql.tables,
            ["t".to_owned(), "trips".to_owned()],
            "new tables are known"
        );

        set_text(&mut a, id, "");
        type_text(&mut a, id, "SELECT * FROM ");
        assert!(shown(&mut a, id).is_empty(), "nothing after a space");
        type_text(&mut a, id, "t");
        assert_eq!(shown(&mut a, id), ["t", "trips"], "tables after FROM");
        let _task = a.update(Message::Sql(SqlEvent::Edit(id, Action::Parse)));
        assert_eq!(shown(&mut a, id).len(), 2, "parsing keeps the popup");
        let s = a.console_mut(id).unwrap().completion.clone().unwrap();
        assert_eq!((s.line, s.column), (0, 14), "anchored at the word");
        complete_with(&mut a, id, Completing::Down);
        complete_with(&mut a, id, Completing::Up);
        complete_with(&mut a, id, Completing::Up);
        assert_eq!(
            a.console_mut(id)
                .unwrap()
                .completion
                .as_ref()
                .unwrap()
                .selected,
            1,
            "wraps"
        );
        complete_with(&mut a, id, Completing::Accept);
        assert_eq!(text(&mut a, id), "SELECT * FROM trips", "accepted");
        assert!(shown(&mut a, id).is_empty(), "closed after accepting");

        type_text(&mut a, id, " WHERE f");
        assert_eq!(shown(&mut a, id)[0], "fare", "columns of the table read");
        complete_with(&mut a, id, Completing::Pick(0));
        assert_eq!(text(&mut a, id), "SELECT * FROM trips WHERE fare", "picked");

        type_text(&mut a, id, " AND z");
        assert_eq!(shown(&mut a, id)[0], "zone", "shown");
        let _task = a.update(Message::Sql(SqlEvent::Edit(id, Action::Backspace)));
        assert!(shown(&mut a, id).is_empty(), "nothing left to complete");
        type_text(&mut a, id, "z");
        complete_with(&mut a, id, Completing::Close);
        assert!(shown(&mut a, id).is_empty(), "escape closes");
        type_text(&mut a, id, "o");
        complete_with(&mut a, id, Completing::Pick(99));
        assert!(
            text(&mut a, id).ends_with("AND zo"),
            "unknown pick changes nothing"
        );
        complete_with(&mut a, id, Completing::Up);
        assert!(
            shown(&mut a, id).is_empty(),
            "keys without a popup do nothing"
        );
        type_text(&mut a, id, "n");
        let _task = a.update(Message::Sql(SqlEvent::Edit(
            id,
            Action::Move(Motion::Left, false),
        )));
        assert!(shown(&mut a, id).is_empty(), "moving closes");
        let _task = a.update(Message::Sql(SqlEvent::Edit(
            id,
            Action::Move(Motion::Right, false),
        )));
        type_text(&mut a, id, "e");
        assert!(
            shown(&mut a, id).is_empty(),
            "a full match is not suggested"
        );
    }

    #[test]
    fn completion_on_request_and_after_dots() {
        let d = workspace();
        let mut a = ready(&d);
        let id = console(&mut a);
        let _created = run(
            &mut a,
            id,
            "CREATE TABLE trips AS SELECT 1.5 AS fare, 2 AS zone",
        );
        set_text(&mut a, id, "SELECT *\nFROM trips\nWHERE ");
        complete_with(&mut a, id, Completing::Open);
        let s = a.console_mut(id).unwrap().completion.clone().unwrap();
        assert_eq!((s.line, s.column), (2, 6), "asked for on an empty word");
        assert_eq!(s.items[0].label, "fare", "columns first");
        complete_with(&mut a, id, Completing::Open);
        assert!(!shown(&mut a, id).is_empty(), "asking again refreshes");
        set_text(&mut a, id, "SELECT trips.");
        complete_with(&mut a, id, Completing::Open);
        assert_eq!(shown(&mut a, id), ["fare", "zone"], "after a dot");
        complete_with(&mut a, id, Completing::Accept);
        assert_eq!(
            text(&mut a, id),
            "SELECT trips.fare",
            "inserted at the cursor"
        );
        complete_with(&mut a, 999, Completing::Open);
        let _task = a.update(Message::Sql(SqlEvent::Edit(999, Action::SelectAll)));
    }

    #[test]
    fn consoles_can_run_at_startup() {
        let d = workspace();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            sql: Some("SELECT count(*) AS n FROM t".into()),
            ..Args::default()
        });
        let id = a.active.unwrap();
        assert_eq!(
            text(&mut a, id),
            "SELECT count(*) AS n FROM t",
            "console holds the query"
        );
        assert!(a.sql.is_waiting(), "waits for the engine");
        let started = start(&state_dir(Some(d.path())), &[d.path().join("t.csv")]);
        let _task = a.update(Message::Sql(SqlEvent::Started(started)));
        assert!(!a.sql.is_waiting(), "ran once ready");
        assert_eq!(a.results.len(), 1, "a result tab opened");

        let mut failed = app(Args {
            sql: Some("SELECT 1".into()),
            ..Args::default()
        });
        let _task = failed.update(Message::Sql(SqlEvent::Started(Err("boom".into()))));
        assert!(
            !failed.sql.is_waiting() && failed.results.is_empty(),
            "nothing to run on"
        );
    }

    #[test]
    fn running_before_the_engine_is_ready() {
        let mut a = app(Args::default());
        let id = console(&mut a);
        let _task = a.update(Message::Sql(SqlEvent::Run(id)));
        assert!(a.sql.is_waiting(), "queued until DuckDB is up");
        assert!(a.results.is_empty(), "no result yet");
        a.sql.failed = true;
        let _task = a.update(Message::Sql(SqlEvent::Run(id)));
        let result = a.active_result.unwrap();
        assert!(
            matches!(&a.tab(result).unwrap().content, TabContent::Failed(m) if m.contains("not available")),
            "explains the failure"
        );
        let Some(TabContent::Console(c)) = a.tab(id).map(|t| &t.content) else {
            panic!("console tab");
        };
        assert!(
            c.editor.text().trim().is_empty(),
            "no views, no starter query"
        );
    }
}
