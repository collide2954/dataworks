// SPDX-License-Identifier: Apache-2.0
//! The Python session: one agent process in the project's environment that
//! runs cells and selections in a namespace kept between runs, as the Python
//! Console of JetBrains IDEs does, lists its variables and opens its
//! `DataFrame`s as tables.
//!
//! The agent (`agent/dataworks_agent.py`) is written into the project's
//! state folder when the session starts and speaks the DataWorks Engine
//! Protocol on its standard input and output.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::process::Stdio;

use dataworks_protocol::{
    ClientInfo, ExecStatus, Frame, FrameDecoder, Message as Dwp, PROTOCOL_VERSION, RequestId,
    StreamName, Variable, encode_message,
};
use iced::Task;
use iced::futures::channel::mpsc;
use iced::futures::{SinkExt, StreamExt};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

use super::run::{RunSpec, command, next_line};
use super::{App, Language, Message, Tab, TabContent, TabId, blocking, load};
use crate::tools::Tool;

/// The agent's source.
pub(crate) const AGENT: &str = include_str!("../../agent/dataworks_agent.py");
/// Where the agent is written, inside the state folder.
const AGENT_FILE: &str = "agent/dataworks_agent.py";
/// Where `DataFrame`s are written to open as tables, inside the state folder.
const FRAMES: &str = "frames";
/// The most transcript entries kept; older ones are dropped.
const MAX_ENTRIES: usize = 5000;

/// The way to send requests to a running agent.
#[derive(Debug, Clone)]
pub(crate) struct Requests(mpsc::UnboundedSender<Dwp>);

/// What happens to the Python session.
#[derive(Debug, Clone)]
pub(crate) enum PythonEvent {
    /// The agent started; requests go through this.
    Started(Requests),
    /// A message from the agent.
    Received(Dwp),
    /// A line the agent wrote to its standard error.
    Stderr(String),
    /// The agent ended: its exit code, or why it could not start.
    Exited(Result<Option<i32>, String>),
    /// Interrupt what is running.
    Interrupt,
    /// End the session and start a new one.
    Restart,
    /// Empty the transcript.
    Clear,
    /// Open `DataFrame` variable `name` as a table.
    ViewFrame(String),
    /// Run the cell of a tab starting on a line (its gutter marker).
    RunCell(TabId, usize),
}

/// A part of the console's transcript.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Entry {
    /// Code sent to run, and where it came from.
    Input { title: String, code: String },
    /// Printed text; `error` for standard error.
    Output { text: String, error: bool },
    /// The value of the code's last expression.
    Result(String),
    /// A figure the code drew.
    Plot(super::Plot),
    /// An exception's traceback, ending with `Name: message`.
    Error(Vec<String>),
    /// A note from DataWorks: started, restarted, exited.
    Note(String),
}

/// Whether the agent is up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SessionStatus {
    /// Started, not yet answering.
    Starting,
    /// Answering requests.
    Ready,
    /// Gone, or never started.
    Exited,
}

/// The Python session and what it has shown.
#[derive(Debug)]
pub(crate) struct Session {
    pub status: SessionStatus,
    requests: Option<Requests>,
    /// Requests made before the agent was ready, sent once it is.
    queued: Vec<Dwp>,
    pub entries: Vec<Entry>,
    pub variables: Vec<Variable>,
    /// Runs sent and not yet done.
    pub running: usize,
    /// The code of runs waiting behind the one running, shown as each
    /// starts so output follows its code.
    waiting: VecDeque<Entry>,
    /// The Python version, once the agent says.
    pub version: Option<String>,
    next_id: u64,
    /// Frame exports in flight, and the variable each is for.
    exports: HashMap<RequestId, String>,
    handle: Option<iced::task::Handle>,
}

impl Session {
    pub(crate) fn new() -> Self {
        Self {
            status: SessionStatus::Starting,
            requests: None,
            queued: Vec::new(),
            entries: Vec::new(),
            variables: Vec::new(),
            running: 0,
            waiting: VecDeque::new(),
            version: None,
            next_id: 1,
            exports: HashMap::new(),
            handle: None,
        }
    }

    fn id(&mut self) -> RequestId {
        let id = RequestId(self.next_id);
        self.next_id += 1;
        id
    }

    /// Sends `m`, or keeps it until the agent is ready.
    fn send(&mut self, m: Dwp) {
        match (&self.requests, self.status) {
            (Some(r), SessionStatus::Ready) => {
                // A closed channel means the agent is going; Exited follows.
                let _closed = r.0.unbounded_send(m);
            }
            (_, SessionStatus::Starting) => self.queued.push(m),
            _ => {}
        }
    }

    /// Adds `entry`, joining printed text to the text before it.
    pub(crate) fn push(&mut self, entry: Entry) {
        if let (
            Some(Entry::Output { text, error }),
            Entry::Output {
                text: more,
                error: e,
            },
        ) = (self.entries.last_mut(), &entry)
            && error == e
        {
            text.push_str(more);
            return;
        }
        self.entries.push(entry);
        if self.entries.len() > MAX_ENTRIES {
            let extra = self.entries.len() - MAX_ENTRIES;
            self.entries.drain(..extra);
        }
    }

    /// Whether code is running.
    pub(crate) const fn is_busy(&self) -> bool {
        self.running > 0
    }
}

/// `code` with the indent all its lines share taken off, so lines from
/// inside a block run on their own.
fn dedent(code: &str) -> String {
    let indent = code
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.len() - l.trim_start().len())
        .min()
        .unwrap_or(0);
    code.lines()
        .map(|l| l.get(indent..).unwrap_or_else(|| l.trim_start()))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The handshake the IDE opens with.
fn hello() -> Dwp {
    Dwp::Hello {
        protocol_version: PROTOCOL_VERSION,
        client: ClientInfo {
            name: "dataworks".to_owned(),
            version: env!("CARGO_PKG_VERSION").to_owned(),
        },
        capabilities: Vec::new(),
    }
}

/// Writes `m` to the agent.
async fn write(stdin: &mut tokio::process::ChildStdin, m: &Dwp) -> Result<(), String> {
    let frame = encode_message(m).map_err(|e| e.to_string())?;
    stdin.write_all(&frame).await.map_err(|e| e.to_string())?;
    stdin.flush().await.map_err(|e| e.to_string())
}

/// Runs the agent of `spec`, passing requests in and messages out until it
/// ends; then says how it ended.
async fn serve(spec: RunSpec, mut out: mpsc::Sender<PythonEvent>) {
    let result = talk(&spec, &mut out).await;
    let _closed = out.send(PythonEvent::Exited(result)).await;
}

async fn talk(spec: &RunSpec, out: &mut mpsc::Sender<PythonEvent>) -> Result<Option<i32>, String> {
    let mut child = command(spec)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("{}: {e}", spec.program.display()))?;
    let (Some(mut stdin), Some(mut stdout)) = (child.stdin.take(), child.stdout.take()) else {
        return Err("the agent's pipes are not open".to_owned());
    };
    let mut stderr = child.stderr.take().map(|s| BufReader::new(s).lines());
    let (tx, mut rx) = mpsc::unbounded();
    let _closed = out.send(PythonEvent::Started(Requests(tx))).await;
    write(&mut stdin, &hello()).await?;
    let mut decoder = FrameDecoder::new();
    let mut buf = vec![0_u8; 64 * 1024];
    let mut asking = true;
    loop {
        tokio::select! {
            request = rx.next(), if asking => {
                let m = request.unwrap_or_else(|| {
                    // The app let the session go: end it.
                    asking = false;
                    Dwp::Shutdown
                });
                if write(&mut stdin, &m).await.is_err() {
                    break;
                }
            }
            read = stdout.read(&mut buf) => {
                let n = read.map_err(|e| e.to_string())?;
                if n == 0 {
                    break;
                }
                decoder.extend(&buf[..n]);
                while let Some(frame) = decoder.next_frame().map_err(|e| e.to_string())? {
                    if let Frame::Message(m) = frame {
                        let _closed = out.send(PythonEvent::Received(m)).await;
                    }
                }
            }
            line = next_line(&mut stderr) => match line {
                Some(text) => {
                    let _closed = out.send(PythonEvent::Stderr(text)).await;
                }
                None => stderr = None,
            },
        }
    }
    let status = child.wait().await.map_err(|e| e.to_string())?;
    Ok(status.code())
}

/// Writes the agent under `state` if it is missing or out of date, and
/// returns its path.
fn install_agent(state: &Path) -> Result<PathBuf, String> {
    let path = state.join(AGENT_FILE);
    if std::fs::read_to_string(&path).ok().as_deref() != Some(AGENT) {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        std::fs::write(&path, AGENT).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(path)
}

impl App {
    /// How to start the agent: the default environment's Python, in the
    /// project folder.
    fn python_spec(&self) -> Result<RunSpec, String> {
        let root = self.explorer.root.as_deref().ok_or("No project open")?;
        let agent = install_agent(&self.state_dir)?;
        let prefix = dataworks_env::prefix(root, dataworks_env::DEFAULT_ENVIRONMENT);
        let spec = RunSpec::python(&prefix, &agent, root);
        if spec.program.is_file() {
            Ok(spec)
        } else {
            Err(
                "No Python in the default environment: install it from the Packages tool window"
                    .to_owned(),
            )
        }
    }

    /// Starts the session unless one is running.
    fn ensure_python(&mut self) -> Task<Message> {
        if self
            .python
            .as_ref()
            .is_some_and(|s| s.status != SessionStatus::Exited)
        {
            return Task::none();
        }
        let mut session = Session::new();
        session.entries = self.python.take().map_or_else(Vec::new, |s| s.entries);
        let spec = match self.python_spec() {
            Ok(spec) => spec,
            Err(why) => {
                session.status = SessionStatus::Exited;
                session.push(Entry::Note(why));
                self.python = Some(session);
                return Task::none();
            }
        };
        let stream = iced::stream::channel(256, async move |out| serve(spec, out).await);
        let (task, handle) = Task::run(stream, Message::Python).abortable();
        session.handle = Some(handle.abort_on_drop());
        self.python = Some(session);
        task
    }

    /// Runs `code` from `file`, starting on its 0-based `line`, in the
    /// session; `title` says where it came from in the transcript.
    pub(super) fn run_python(
        &mut self,
        code: String,
        file: Option<&Path>,
        line: usize,
        title: String,
    ) -> Task<Message> {
        self.tools.show(Tool::Python);
        let task = self.ensure_python();
        let Some(s) = self.python.as_mut() else {
            return task;
        };
        if s.status == SessionStatus::Exited {
            return task;
        }
        let id = s.id();
        let input = Entry::Input {
            title,
            code: code.clone(),
        };
        if s.running == 0 {
            s.push(input);
        } else {
            s.waiting.push_back(input);
        }
        s.running += 1;
        s.send(Dwp::Execute {
            id,
            code,
            silent: false,
            file: file.map(|f| f.display().to_string()),
            line: u32::try_from(line).unwrap_or(u32::MAX),
        });
        task
    }

    /// The active tab, if it is a Python file: its id and caret line.
    fn active_python(&self) -> Option<(TabId, usize)> {
        let tab = self.active_tab()?;
        match &tab.content {
            TabContent::Document(doc) if doc.language == Language::Python => {
                let head = doc.editor.selections().primary().head;
                Some((tab.id, doc.editor.rope().char_to_line(head)))
            }
            _ => None,
        }
    }

    /// Runs the cell holding the caret of the active Python file, or the
    /// whole file when it has no cells (Run Cell); with `advance`, the
    /// caret then moves into the next cell.
    pub(super) fn run_cell(&mut self, advance: bool) -> Task<Message> {
        match self.active_python() {
            Some((id, line)) => self.run_cell_at(id, line, advance),
            None => Task::none(),
        }
    }

    /// Runs the cell of tab `id` holding `line`.
    pub(super) fn run_cell_at(&mut self, id: TabId, line: usize, advance: bool) -> Task<Message> {
        let Some(tab) = self.tab_mut(id) else {
            return Task::none();
        };
        let path = tab.path.clone();
        let file = tab.title.clone();
        let TabContent::Document(doc) = &mut tab.content else {
            return Task::none();
        };
        if doc.language != Language::Python {
            return Task::none();
        }
        doc.refresh_cells();
        let count = doc.editor.line_count();
        let cell = dataworks_editor::cell_at(&doc.cells, count, line.min(count - 1));
        let rope = doc.editor.rope();
        let code = rope
            .slice(rope.line_to_char(cell.start)..rope.line_to_char(cell.end.min(count)))
            .to_string();
        let marker = doc.cells.binary_search(&cell.start).is_ok();
        let title = match dataworks_editor::cell_title(&doc.editor.line(cell.start)) {
            Some(t) if marker && !t.is_empty() => format!("{file}: {t}"),
            _ if doc.cells.is_empty() => file,
            _ => {
                let before = usize::from(doc.cells.first().is_some_and(|m| *m > 0));
                let n = doc.cells.partition_point(|m| *m <= cell.start) + before;
                format!("{file}, cell {n}")
            }
        };
        if advance && cell.end < count {
            // Into the next cell, past its marker when it has code.
            let target = (cell.end + 1).min(count - 1);
            let at = doc.editor.position(target, 0);
            doc.editor.select(at..at);
        }
        self.run_python(code, Some(&path), cell.start, title)
    }

    /// Runs every cell of tab `id`, top to bottom.
    pub(super) fn run_all_cells(&mut self, id: TabId) -> Task<Message> {
        let starts = match self.tab_mut(id).map(|t| &mut t.content) {
            Some(TabContent::Document(doc)) if doc.language == Language::Python => {
                doc.refresh_cells();
                let first = (doc.cells.first() != Some(&0)).then_some(0);
                first.into_iter().chain(doc.cells.iter().copied()).collect()
            }
            _ => Vec::new(),
        };
        Task::batch(
            starts
                .into_iter()
                .map(|line| self.run_cell_at(id, line, false)),
        )
    }

    /// Runs the selection of the active Python file, or the caret's line
    /// (Execute Selection in Python Console).
    pub(super) fn run_selection(&mut self) -> Task<Message> {
        let Some(tab) = self.active_tab() else {
            return Task::none();
        };
        let TabContent::Document(doc) = &tab.content else {
            return Task::none();
        };
        if doc.language != Language::Python {
            return Task::none();
        }
        let rope = doc.editor.rope();
        let range = doc.editor.selections().primary().range();
        let first = rope.char_to_line(range.start);
        let (code, last) = if range.is_empty() {
            (doc.editor.line(first).into_owned(), first)
        } else {
            let end = range.end.saturating_sub(1).max(range.start);
            (rope.slice(range).to_string(), rope.char_to_line(end))
        };
        let title = if first == last {
            format!("{}: line {}", tab.title, first + 1)
        } else {
            format!("{}: lines {} to {}", tab.title, first + 1, last + 1)
        };
        let path = tab.path.clone();
        self.run_python(dedent(&code), Some(&path), first, title)
    }

    pub(super) fn python_event(&mut self, event: PythonEvent) -> Task<Message> {
        match event {
            PythonEvent::Restart => {
                let entries = self.python.take().map_or_else(Vec::new, |s| s.entries);
                self.python = Some(Session {
                    entries,
                    status: SessionStatus::Exited,
                    ..Session::new()
                });
                let task = self.ensure_python();
                if let Some(s) = &mut self.python {
                    s.push(Entry::Note("Restarted".to_owned()));
                }
                return task;
            }
            PythonEvent::ViewFrame(name) => return self.view_frame(name),
            PythonEvent::RunCell(id, line) => return self.run_cell_at(id, line, false),
            _ => {}
        }
        let Some(s) = self.python.as_mut() else {
            return Task::none();
        };
        match event {
            PythonEvent::Started(requests) => {
                s.status = SessionStatus::Ready;
                for m in std::mem::take(&mut s.queued) {
                    let _closed = requests.0.unbounded_send(m);
                }
                s.requests = Some(requests);
            }
            PythonEvent::Received(m) => return self.python_received(m),
            PythonEvent::Stderr(line) => s.push(Entry::Output {
                text: line + "\n",
                error: true,
            }),
            PythonEvent::Exited(result) => {
                s.status = SessionStatus::Exited;
                s.requests = None;
                s.running = 0;
                s.queued.clear();
                s.waiting.clear();
                s.push(Entry::Note(match result {
                    Ok(Some(0) | None) => "Python exited".to_owned(),
                    Ok(Some(code)) => format!("Python exited with code {code}"),
                    Err(why) => why,
                }));
                return self.maybe_capture();
            }
            PythonEvent::Interrupt => {
                if s.is_busy() {
                    s.send(Dwp::Interrupt);
                }
            }
            PythonEvent::Clear => s.entries.clear(),
            PythonEvent::Restart | PythonEvent::ViewFrame(_) | PythonEvent::RunCell(..) => {}
        }
        Task::none()
    }

    fn python_received(&mut self, m: Dwp) -> Task<Message> {
        let Some(s) = self.python.as_mut() else {
            return Task::none();
        };
        match m {
            Dwp::Welcome { agent, .. } => s.version = Some(agent.language_version),
            Dwp::Stream { name, text, .. } => s.push(Entry::Output {
                text,
                error: name == StreamName::Stderr,
            }),
            Dwp::Display { mime, data, .. } if mime == "text/plain" => {
                s.push(Entry::Result(String::from_utf8_lossy(&data).into_owned()));
            }
            Dwp::Display { mime, data, .. } if mime == "image/png" => {
                match super::Plot::decode(data) {
                    Ok(plot) => s.push(Entry::Plot(plot)),
                    Err(e) => s.push(Entry::Output {
                        text: format!("Could not show the plot: {e}\n"),
                        error: true,
                    }),
                }
            }
            Dwp::Error {
                id,
                name,
                value,
                traceback,
            } => {
                if let Some(var) = s.exports.remove(&id) {
                    let why = format!("Could not open {var}: {name}: {value}");
                    self.log(super::Level::Error, why);
                } else {
                    s.push(Entry::Error(traceback));
                }
            }
            Dwp::ExecuteDone { status, .. } => {
                s.running = s.running.saturating_sub(1);
                if status == ExecStatus::Interrupted {
                    s.push(Entry::Note("Interrupted".to_owned()));
                }
                if let Some(next) = s.waiting.pop_front() {
                    s.push(next);
                }
                let id = s.id();
                s.send(Dwp::ListVariables { id });
            }
            Dwp::Variables { items, .. } => {
                s.variables = items;
                // The end of a run: a screenshot may be due.
                return self.maybe_capture();
            }
            Dwp::FrameExported { id, path, .. } => {
                if let Some(name) = s.exports.remove(&id) {
                    return self.open_frame(PathBuf::from(path), name);
                }
            }
            _ => {}
        }
        Task::none()
    }

    /// Asks the agent to write `DataFrame` `name` to a file, to open as a
    /// table once it is written.
    fn view_frame(&mut self, name: String) -> Task<Message> {
        let path = self.state_dir.join(FRAMES).join(format!("{name}.arrow"));
        let Some(s) = self.python.as_mut() else {
            return Task::none();
        };
        let id = s.id();
        s.exports.insert(id, name.clone());
        s.send(Dwp::ExportFrame {
            id,
            name,
            path: path.display().to_string(),
        });
        Task::none()
    }

    /// Opens the `DataFrame` written to `path` in a tab titled `name`,
    /// reloading the tab if it is open.
    fn open_frame(&mut self, path: PathBuf, name: String) -> Task<Message> {
        let id = if let Some(t) = self.tabs.iter_mut().find(|t| t.path == path) {
            t.content = TabContent::Loading;
            t.id
        } else {
            let id = self.next_id;
            self.next_id += 1;
            self.tabs.push(Tab {
                id,
                path: path.clone(),
                title: name,
                content: TabContent::Loading,
                pinned: false,
                preview: false,
                group: self.focus_group(),
            });
            id
        };
        self.active = Some(id);
        Task::perform(blocking(move || load(&path)), move |r| {
            Message::Opened(id, r)
        })
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::app::tests::app;
    use crate::args::Args;

    /// The agent of a test, run here rather than by iced: its events are
    /// applied to the app as they come.
    pub(crate) struct Agent {
        rt: tokio::runtime::Runtime,
        events: mpsc::Receiver<PythonEvent>,
    }

    impl Agent {
        /// Starts the agent `a` would start; `a` must have asked for a
        /// session (its own start is not run).
        pub(crate) fn spawn(a: &App) -> Self {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            let spec = a.python_spec().unwrap();
            let (tx, events) = mpsc::channel(256);
            rt.spawn(serve(spec, tx));
            Self { rt, events }
        }

        /// Applies events until `done` holds, or ten seconds pass.
        pub(crate) fn until(&mut self, a: &mut App, done: impl Fn(&App) -> bool) {
            let events = &mut self.events;
            self.rt.block_on(async {
                while !done(a) {
                    let next =
                        tokio::time::timeout(std::time::Duration::from_secs(10), events.next())
                            .await;
                    match next {
                        Ok(Some(e)) => {
                            let _task = a.update(Message::Python(e));
                        }
                        _ => break,
                    }
                }
            });
        }
    }

    /// A project whose default environment's Python is the system's, or
    /// `None` where there is no `python3`.
    pub(crate) fn project_with_python() -> Option<(tempfile::TempDir, App)> {
        // Windows keeps Python elsewhere in an environment; these tests
        // run where a symlink can stand in for it.
        if !cfg!(unix) {
            return None;
        }
        let system = which("python3")?;
        let d = tempfile::tempdir().unwrap();
        let prefix = dataworks_env::prefix(d.path(), dataworks_env::DEFAULT_ENVIRONMENT);
        std::fs::create_dir_all(prefix.join("bin")).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(system, prefix.join("bin/python")).unwrap();
        #[cfg(not(unix))]
        drop(system);
        let a = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        Some((d, a))
    }

    fn which(name: &str) -> Option<PathBuf> {
        let path = std::env::var_os("PATH")?;
        std::env::split_paths(&path)
            .map(|d| d.join(name))
            .find(|p| p.is_file())
    }

    fn texts(a: &App) -> Vec<Entry> {
        a.python
            .as_ref()
            .map_or_else(Vec::new, |s| s.entries.clone())
    }

    #[test]
    fn runs_code_and_keeps_its_variables() {
        let Some((d, mut a)) = project_with_python() else {
            return;
        };
        let file = d.path().join("a.py");
        let _task = a.run_python(
            "x = 40\nprint('hi')\nx + 2".into(),
            Some(&file),
            3,
            "a.py".into(),
        );
        assert!(a.tools.is_open(Tool::Python), "the console shows");
        let mut agent = Agent::spawn(&a);
        agent.until(&mut a, |a| {
            a.python
                .as_ref()
                .is_some_and(|s| !s.is_busy() && !s.variables.is_empty())
        });
        let entries = texts(&a);
        assert!(
            entries.contains(&Entry::Output {
                text: "hi\n".into(),
                error: false
            }),
            "{entries:?}"
        );
        assert!(entries.contains(&Entry::Result("42".into())), "{entries:?}");
        let s = a.python.as_ref().unwrap();
        assert_eq!(s.variables[0].name, "x", "listed");
        assert!(s.version.is_some(), "the version");
        assert!(d.path().join(".dataworks").join(AGENT_FILE).is_file());

        // The namespace lasts; errors point at the file's lines.
        let _task = a.run_python("y = x\n1/0".into(), Some(&file), 3, "a.py".into());
        agent.until(&mut a, |a| {
            texts(a).iter().any(|e| matches!(e, Entry::Error(_)))
        });
        let Some(Entry::Error(tb)) = texts(&a).into_iter().find(|e| matches!(e, Entry::Error(_)))
        else {
            unreachable!("an error");
        };
        assert!(tb.iter().any(|l| l.contains("line 5")), "{tb:?}");
        assert_eq!(
            tb.last().map(String::as_str),
            Some("ZeroDivisionError: division by zero")
        );

        // Restarting starts over.
        let _task = a.update(Message::Python(PythonEvent::Restart));
        let mut agent = Agent::spawn(&a);
        agent.until(&mut a, |a| {
            a.python
                .as_ref()
                .is_some_and(|s| s.status == SessionStatus::Ready)
        });
        assert!(texts(&a).contains(&Entry::Note("Restarted".into())));
        let _task = a.update(Message::Python(PythonEvent::Clear));
        assert!(texts(&a).is_empty(), "cleared");
    }

    #[test]
    fn interrupts_running_code() {
        let Some((_d, mut a)) = project_with_python() else {
            return;
        };
        let _task = a.run_python(
            "import time\nprint('go')\nwhile True: time.sleep(0.01)".into(),
            None,
            0,
            "loop".into(),
        );
        let mut agent = Agent::spawn(&a);
        // Printed once it runs: an interrupt before then is ignored.
        agent.until(&mut a, |a| {
            texts(a)
                .iter()
                .any(|e| matches!(e, Entry::Output { text, .. } if text == "go\n"))
        });
        let _task = a.update(Message::Python(PythonEvent::Interrupt));
        agent.until(&mut a, |a| a.python.as_ref().is_some_and(|s| !s.is_busy()));
        assert!(texts(&a).contains(&Entry::Note("Interrupted".into())));
    }

    /// A stand-in `polars` in the project, whose frame writes `fixture`.
    fn fake_polars(dir: &Path, fixture: &Path) {
        std::fs::create_dir_all(dir.join("polars")).unwrap();
        let module = format!(
            "import shutil\n\
             class DataFrame:\n\
             \x20   shape = (3, 1)\n\
             \x20   height, width = shape\n\
             \x20   def write_ipc(self, path):\n\
             \x20       shutil.copy({fixture:?}, path)\n\
             class Series:\n\
             \x20   pass\n",
            fixture = fixture.display().to_string(),
        );
        std::fs::write(dir.join("polars/__init__.py"), module).unwrap();
    }

    #[test]
    fn opens_a_dataframe_as_a_table() {
        use dataworks_data::polars::prelude::*;
        let Some((d, mut a)) = project_with_python() else {
            return;
        };
        // The fixture sits outside the project so it is not indexed.
        let outside = tempfile::tempdir().unwrap();
        let fixture = outside.path().join("fixture.arrow");
        let mut frame = df!("fare" => [1.5, 2.5, 3.5]).unwrap();
        IpcWriter::new(std::fs::File::create(&fixture).unwrap())
            .finish(&mut frame)
            .unwrap();
        fake_polars(d.path(), &fixture);

        let file = d.path().join("a.py");
        let code = "import polars\ntrips = polars.DataFrame()\n";
        let _task = a.run_python(code.into(), Some(&file), 1, "a.py".into());
        let mut agent = Agent::spawn(&a);
        agent.until(&mut a, |a| {
            a.python
                .as_ref()
                .is_some_and(|s| !s.is_busy() && !s.variables.is_empty())
        });
        let s = a.python.as_ref().unwrap();
        let trips = s.variables.iter().find(|v| v.name == "trips").unwrap();
        assert!(trips.is_frame, "{:?}", s.variables);
        assert_eq!(trips.type_name, "polars.DataFrame");
        assert_eq!(trips.summary, "3 rows × 1 columns");

        let _task = a.update(Message::Python(PythonEvent::ViewFrame("trips".into())));
        agent.until(&mut a, |a| a.tabs.iter().any(|t| t.title == "trips"));
        let Some(tab) = a.tabs.iter().find(|t| t.title == "trips") else {
            panic!("{:?}", a.log.iter().map(|l| &l.text).collect::<Vec<_>>())
        };
        assert_eq!(a.active, Some(tab.id), "shown");
        assert!(
            tab.path.starts_with(d.path().join(".dataworks")),
            "{:?}",
            tab.path
        );
        let (id, path) = (tab.id, tab.path.clone());
        let _task = a.update(Message::Opened(id, load(&path)));
        let Some(TabContent::Table(_)) = a.tab_mut(id).map(|t| &t.content) else {
            unreachable!("a table");
        };
    }

    /// A stand-in `matplotlib` in the project: pyplot loads its backend as
    /// matplotlib does, and figures save `fixture`.
    fn fake_matplotlib(dir: &Path, fixture: &Path) {
        let files = [
            (
                "matplotlib/__init__.py",
                "import os\nrcParams = {'backend': os.environ.get('MPLBACKEND', 'agg')}\n"
                    .to_owned(),
            ),
            ("matplotlib/backends/__init__.py", String::new()),
            (
                "matplotlib/backends/backend_agg.py",
                "class FigureCanvasAgg:\n    required_interactive_framework = None\n".to_owned(),
            ),
            (
                "matplotlib/figure.py",
                format!(
                    "class Figure:\n\
                     \x20   dpi = 100.0\n\
                     \x20   def savefig(self, out, format, dpi, bbox_inches):\n\
                     \x20       assert (format, dpi, bbox_inches) == ('png', 200.0, 'tight')\n\
                     \x20       out.write(open({fixture:?}, 'rb').read())\n",
                    fixture = fixture.display().to_string(),
                ),
            ),
            (
                "matplotlib/pyplot.py",
                "import importlib, os\n\
                 from matplotlib.figure import Figure\n\
                 _mod = importlib.import_module(os.environ['MPLBACKEND'][len('module://'):])\n\
                 _canvas = _mod.FigureCanvas\n\
                 _figs = {}\n\
                 def figure(num=None):\n\
                 \x20   num = num or max(_figs, default=0) + 1\n\
                 \x20   if num not in _figs:\n\
                 \x20       _figs[num] = Figure()\n\
                 \x20       _figs[num].number = num\n\
                 \x20   return _figs[num]\n\
                 def get_fignums():\n\
                 \x20   return sorted(_figs)\n\
                 def close(fig):\n\
                 \x20   if fig == 'all':\n\
                 \x20       _figs.clear()\n\
                 \x20   else:\n\
                 \x20       _figs.pop(fig.number, None)\n\
                 def show():\n\
                 \x20   _mod.show()\n"
                    .to_owned(),
            ),
        ];
        for (name, body) in files {
            let path = dir.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, body).unwrap();
        }
    }

    #[test]
    fn shows_plots_inline() {
        let Some((d, mut a)) = project_with_python() else {
            return;
        };
        let outside = tempfile::tempdir().unwrap();
        let fixture = outside.path().join("plot.png");
        let png = crate::app::plot::tests::png_of(64, 32, png::ColorType::Rgb, &[200, 0, 0]);
        std::fs::write(&fixture, &png).unwrap();
        fake_matplotlib(d.path(), &fixture);

        let file = d.path().join("a.py");
        // A figure shown part way, one left open, and one as the value.
        let code = "import matplotlib.pyplot as plt\n\
                    plt.figure()\n\
                    plt.show()\n\
                    print('between')\n\
                    plt.figure()\n";
        let _task = a.run_python(code.into(), Some(&file), 1, "a.py".into());
        let mut agent = Agent::spawn(&a);
        agent.until(&mut a, |a| {
            a.python
                .as_ref()
                .is_some_and(|s| s.status == SessionStatus::Ready && !s.is_busy())
        });
        let entries = texts(&a);
        let shown: Vec<&str> = entries
            .iter()
            .filter_map(|e| match e {
                Entry::Plot(_) => Some("plot"),
                Entry::Output { text, .. } => Some(text.as_str()),
                Entry::Error(_) => Some("error"),
                _ => None,
            })
            .map(str::trim)
            .collect();
        assert_eq!(shown, ["plot", "between", "plot"], "{entries:?}");
        let Some(Entry::Plot(plot)) = entries.iter().find(|e| matches!(e, Entry::Plot(_))) else {
            unreachable!("a plot");
        };
        assert_eq!((plot.width, plot.height), (64, 32));
        assert_eq!(&plot.png[..], &png[..], "the PNG as drawn");

        let code = "from matplotlib.figure import Figure\nFigure()\n";
        let _task = a.run_python(code.into(), Some(&file), 1, "a.py".into());
        agent.until(&mut a, |a| a.python.as_ref().is_some_and(|s| !s.is_busy()));
        let entries = texts(&a);
        assert!(
            matches!(entries.last(), Some(Entry::Plot(_))),
            "a figure value draws: {entries:?}"
        );
        assert!(
            !entries.iter().any(|e| matches!(e, Entry::Result(_))),
            "no repr"
        );
    }

    #[test]
    fn says_why_python_is_missing() {
        let d = tempfile::tempdir().unwrap();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        let _task = a.run_python("1".into(), None, 0, "x".into());
        let s = a.python.as_ref().unwrap();
        assert_eq!(s.status, SessionStatus::Exited);
        assert!(matches!(&s.entries[0], Entry::Note(n) if n.contains("No Python")));
    }

    /// The last code sent to run, and its title.
    /// The last code sent, shown or still waiting behind a run.
    fn last_input(a: &App) -> (String, String) {
        let s = a.python.as_ref().unwrap();
        s.entries
            .iter()
            .chain(&s.waiting)
            .cloned()
            .rev()
            .find_map(|e| match e {
                Entry::Input { title, code } => Some((title, code)),
                _ => None,
            })
            .unwrap()
    }

    fn caret_line(a: &App) -> usize {
        a.active_python().unwrap().1
    }

    fn put_caret(a: &mut App, id: TabId, line: usize) {
        let Some(TabContent::Document(doc)) = a.tab_mut(id).map(|t| &mut t.content) else {
            unreachable!("a document");
        };
        let at = doc.editor.position(line, 0);
        doc.editor.select(at..at);
    }

    #[test]
    fn runs_the_cell_at_the_caret() {
        use crate::keymap::Command;
        let Some((d, mut a)) = project_with_python() else {
            return;
        };
        let file = d.path().join("a.py");
        std::fs::write(&file, "import x\n# %% Load\ny = 1\n# %%\nz = 2\n").unwrap();
        let id = crate::app::tests::open_now(&mut a, file);
        let _task = a.update(Message::Command(Command::FindAction));
        let Some(TabContent::Document(doc)) = a.active_tab().map(|t| &t.content) else {
            unreachable!("a document");
        };
        assert_eq!(doc.cells, [1, 3], "markers found");

        put_caret(&mut a, id, 2);
        let _task = a.update(Message::Command(Command::RunCellAndAdvance));
        assert_eq!(
            last_input(&a),
            ("a.py: Load".into(), "# %% Load\ny = 1\n".into())
        );
        assert_eq!(caret_line(&a), 4, "into the next cell");
        let _task = a.update(Message::Command(Command::RunCell));
        assert_eq!(
            last_input(&a),
            ("a.py, cell 3".into(), "# %%\nz = 2\n".into())
        );
        put_caret(&mut a, id, 0);
        let _task = a.update(Message::Command(Command::RunCell));
        assert_eq!(last_input(&a), ("a.py, cell 1".into(), "import x\n".into()));
        let _task = a.update(Message::Python(PythonEvent::RunCell(id, 1)));
        assert_eq!(last_input(&a).0, "a.py: Load", "from the gutter");

        // A selection, with its shared indent taken off; else the line.
        let Some(TabContent::Document(doc)) = a.tab_mut(id).map(|t| &mut t.content) else {
            unreachable!("a document");
        };
        doc.editor
            .select(doc.editor.position(2, 0)..doc.editor.position(4, 1));
        let _task = a.update(Message::Command(Command::RunSelection));
        assert_eq!(last_input(&a).0, "a.py: lines 3 to 5");
        put_caret(&mut a, id, 2);
        let _task = a.update(Message::Command(Command::RunSelection));
        assert_eq!(last_input(&a), ("a.py: line 3".into(), "y = 1".into()));
    }

    #[test]
    fn runs_a_file_without_cells_whole() {
        use crate::keymap::Command;
        let Some((d, mut a)) = project_with_python() else {
            return;
        };
        let file = d.path().join("b.py");
        std::fs::write(&file, "a = 1\nb = 2\n").unwrap();
        let _id = crate::app::tests::open_now(&mut a, file);
        let _task = a.update(Message::Command(Command::RunCellAndAdvance));
        assert_eq!(last_input(&a), ("b.py".into(), "a = 1\nb = 2\n".into()));
        // Not a Python file: nothing runs.
        let sql = d.path().join("q.sql");
        std::fs::write(&sql, "SELECT 1").unwrap();
        let _id = crate::app::tests::open_now(&mut a, sql);
        let before = texts(&a).len();
        let _task = a.update(Message::Command(Command::RunCell));
        let _task = a.update(Message::Command(Command::RunSelection));
        assert_eq!(texts(&a).len(), before);
    }

    #[test]
    fn dedents_shared_indent() {
        assert_eq!(dedent("    a\n\n      b"), "a\n\n  b");
        assert_eq!(dedent("x"), "x");
    }

    #[test]
    fn joins_printed_text_and_drops_the_oldest() {
        let mut s = Session::new();
        s.push(Entry::Output {
            text: "a".into(),
            error: false,
        });
        s.push(Entry::Output {
            text: "b".into(),
            error: false,
        });
        assert_eq!(s.entries.len(), 1, "joined");
        for i in 0..MAX_ENTRIES + 3 {
            s.push(Entry::Result(i.to_string()));
        }
        assert_eq!(s.entries.len(), MAX_ENTRIES, "capped");
    }
}
