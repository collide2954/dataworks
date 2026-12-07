// SPDX-License-Identifier: Apache-2.0
//! Language sessions: for Python and for R, one agent process in the
//! project's environment that runs cells and selections in a namespace kept
//! between runs, as the Python Console of JetBrains IDEs does, lists its
//! variables and opens its data frames as tables.
//!
//! The agents (`agent/dataworks_agent.py`, `agent/dataworks_agent.R`) are
//! written into the project's state folder when a session starts and speak
//! the DataWorks Engine Protocol on their standard input and output, or over
//! a local TCP connection (see [`super::link`]). All the app knows of a
//! language is here, in [`Lang`]; the rest goes by protocol.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};

use dataworks_protocol::{
    Capability, ClientInfo, ExecStatus, Frame, FrameDecoder, Message as Dwp, PROTOCOL_VERSION,
    RequestId, StreamName, Variable, encode_message,
};
use iced::Task;
use iced::futures::channel::mpsc;
use iced::futures::{SinkExt, StreamExt};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};

use super::link;
use super::run::{RunSpec, next_line};
use super::{App, Language, Message, Tab, TabContent, TabId, blocking, load};
use crate::tools::Tool;

/// Where data frames are written to open as tables, inside the state
/// folder.
const FRAMES: &str = "frames";
/// The most transcript entries kept; older ones are dropped.
const MAX_ENTRIES: usize = 5000;

/// A language with a console.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Lang {
    Python,
    R,
}

impl Lang {
    /// The language of files in `language`, if it has a console.
    pub(crate) const fn of(language: Language) -> Option<Self> {
        match language {
            Language::Python => Some(Self::Python),
            Language::R => Some(Self::R),
            Language::Sql | Language::Plain => None,
        }
    }

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Python => "Python",
            Self::R => "R",
        }
    }

    /// The console's tool window.
    pub(crate) const fn tool(self) -> Tool {
        match self {
            Self::Python => Tool::Python,
            Self::R => Tool::R,
        }
    }

    /// What the variables list calls opening a data frame.
    pub(crate) const fn view_frame(self) -> &'static str {
        match self {
            Self::Python => "View as DataFrame",
            Self::R => "View Table",
        }
    }

    /// Whether the agent speaks over TCP rather than its standard input and
    /// output: R's, as Windows opens R's standard output in text mode.
    pub(crate) const fn over_tcp(self) -> bool {
        matches!(self, Self::R)
    }

    /// The agent's source and where it is written in the state folder.
    const fn agent(self) -> (&'static str, &'static str) {
        match self {
            Self::Python => (
                include_str!("../../agent/dataworks_agent.py"),
                "agent/dataworks_agent.py",
            ),
            Self::R => (
                include_str!("../../agent/dataworks_agent.R"),
                "agent/dataworks_agent.R",
            ),
        }
    }

    /// The language of the file at `path`, Python unless it is R.
    pub(crate) fn of_path(path: &Path) -> Self {
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        Self::of(Language::from_extension(ext)).unwrap_or(Self::Python)
    }

    /// The program that runs files, as the Run tool window shows it.
    pub(crate) const fn program(self) -> &'static str {
        match self {
            Self::Python => "python",
            Self::R => "Rscript",
        }
    }

    /// How to run file `script` with the language of the environment at
    /// `prefix`, in `dir`.
    pub(crate) fn file_spec(self, prefix: &Path, script: &Path, dir: &Path) -> RunSpec {
        match self {
            Self::Python => RunSpec::python(prefix, script, dir),
            Self::R => RunSpec::r(prefix, script, dir),
        }
    }

    /// How to start `agent`: as a file, and for R without the user's
    /// profile, whose output would mix with the protocol, or a saved
    /// workspace.
    fn agent_spec(self, prefix: &Path, agent: &Path, dir: &Path) -> RunSpec {
        let mut spec = self.file_spec(prefix, agent, dir);
        if self == Self::R {
            spec.args.insert(0, "--vanilla".to_owned());
        }
        spec
    }

    /// Why there is no session: the environment lacks the language.
    pub(crate) fn missing(self) -> String {
        match self {
            Self::Python => {
                "No Python in the default environment: install it from the Packages tool window"
                    .to_owned()
            }
            Self::R => "No R in the default environment: add r-base from the Packages tool window"
                .to_owned(),
        }
    }
}

/// The sessions, one per language, each once code has run in it.
#[derive(Debug, Default)]
pub(crate) struct Consoles {
    pub python: Option<Session>,
    pub r: Option<Session>,
}

impl Consoles {
    pub(crate) const fn get(&self, lang: Lang) -> Option<&Session> {
        match lang {
            Lang::Python => self.python.as_ref(),
            Lang::R => self.r.as_ref(),
        }
    }

    pub(crate) const fn slot(&mut self, lang: Lang) -> &mut Option<Session> {
        match lang {
            Lang::Python => &mut self.python,
            Lang::R => &mut self.r,
        }
    }

    /// The sessions there are.
    pub(crate) fn iter(&self) -> impl Iterator<Item = &Session> {
        self.python.iter().chain(self.r.iter())
    }

    /// The sessions there are, to change.
    pub(crate) fn iter_mut(&mut self) -> impl Iterator<Item = &mut Session> {
        self.python.iter_mut().chain(self.r.iter_mut())
    }
}

/// The way to send requests to a running agent.
#[derive(Debug, Clone)]
pub(crate) struct Requests(mpsc::UnboundedSender<Dwp>);

/// What happens to a session.
#[derive(Debug, Clone)]
pub(crate) enum ConsoleEvent {
    /// The agent started, as process `pid`; requests go through this.
    Started(Requests, Option<u32>),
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
    /// Open data frame variable `name` as a table.
    ViewFrame(String),
    /// Run the cell of a tab starting on a line (its gutter marker).
    RunCell(TabId, usize),
    /// The transcript shows this many characters a line.
    Width(u32),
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
    /// An error's traceback, ending with the language's error line.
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

/// A session and what it has shown.
#[derive(Debug)]
pub(crate) struct Session {
    pub lang: Lang,
    pub status: SessionStatus,
    requests: Option<Requests>,
    /// The agent's process, as started.
    pid: Option<u32>,
    /// The process running the code, as the agent says in its welcome.
    agent_pid: Option<u32>,
    /// Requests made before the agent was ready, sent once it is.
    queued: Vec<Dwp>,
    pub entries: Vec<Entry>,
    pub variables: Vec<Variable>,
    /// Runs sent and not yet done.
    pub running: usize,
    /// The code of runs waiting behind the one running, shown as each
    /// starts so output follows its code.
    waiting: VecDeque<Entry>,
    /// The language's version, once the agent says.
    pub version: Option<String>,
    /// What the agent said it can do.
    capabilities: Vec<Capability>,
    /// The characters a line the agent was told the console shows.
    columns: Option<u32>,
    /// The completion request in flight.
    pub(super) asked: Option<super::complete::Asked>,
    /// Files sent to be checked: the tab, and the revision sent.
    pub(super) checking: HashMap<RequestId, (TabId, u64)>,
    /// The documentation request in flight.
    pub(super) inspecting: Option<super::quick_doc::Inspecting>,
    next_id: u64,
    /// Frame exports in flight, and the variable each is for.
    exports: HashMap<RequestId, String>,
    handle: Option<iced::task::Handle>,
}

impl Session {
    pub(crate) fn new(lang: Lang) -> Self {
        Self {
            lang,
            status: SessionStatus::Starting,
            requests: None,
            pid: None,
            agent_pid: None,
            queued: Vec::new(),
            entries: Vec::new(),
            variables: Vec::new(),
            running: 0,
            waiting: VecDeque::new(),
            version: None,
            capabilities: Vec::new(),
            columns: None,
            asked: None,
            checking: HashMap::new(),
            inspecting: None,
            next_id: 1,
            exports: HashMap::new(),
            handle: None,
        }
    }

    /// Tells the agent the console shows `columns` characters a line, when
    /// that changed.
    fn set_width(&mut self, columns: u32) {
        if self.columns != Some(columns) {
            self.columns = Some(columns);
            self.send(Dwp::SetWidth { columns });
        }
    }

    /// Whether the agent said it can do `c`.
    pub(super) fn can(&self, c: Capability) -> bool {
        self.capabilities.contains(&c)
    }

    pub(super) fn id(&mut self) -> RequestId {
        let id = RequestId(self.next_id);
        self.next_id += 1;
        id
    }

    /// Sends `m`, or keeps it until the agent is ready.
    pub(super) fn send(&mut self, m: Dwp) {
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

    /// Interrupts the run: by the protocol, and with a signal for an agent
    /// that only reads it once the run is over.
    fn interrupt(&mut self) {
        if !self.is_busy() {
            return;
        }
        if self.can(Capability::InterruptSignal)
            && let Some(pid) = self.pid
            && let Err(why) = signal_interrupt(pid, self.agent_pid)
        {
            self.push(Entry::Note(format!("Could not interrupt: {why}")));
        }
        self.send(Dwp::Interrupt);
    }
}

/// Sends `SIGINT` to process `pid` (which runs the code: Rscript and
/// Python replace themselves, so `agent` is the same).
#[cfg(unix)]
fn signal_interrupt(pid: u32, _agent: Option<u32>) -> Result<(), String> {
    use nix::sys::signal::{Signal, kill};
    let pid = i32::try_from(pid).map_err(|e| e.to_string())?;
    kill(nix::unistd::Pid::from_raw(pid), Signal::SIGINT).map_err(|e| e.to_string())
}

/// Raises Ctrl+Break for the process group of `pid` (the process started,
/// which leads it) on the console of `agent`, the process running the code,
/// as Windows has no signals.
#[cfg(windows)]
fn signal_interrupt(pid: u32, agent: Option<u32>) -> Result<(), String> {
    dataworks_platform::interrupt_console(agent.unwrap_or(pid), pid)
}

#[cfg(not(any(unix, windows)))]
fn signal_interrupt(_pid: u32, _agent: Option<u32>) -> Result<(), String> {
    Err("signals are not available here".to_owned())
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
async fn write(to: &mut (dyn AsyncWrite + Unpin + Send), m: &Dwp) -> Result<(), String> {
    let frame = encode_message(m).map_err(|e| e.to_string())?;
    to.write_all(&frame).await.map_err(|e| e.to_string())?;
    to.flush().await.map_err(|e| e.to_string())
}

/// Runs the agent of `spec`, over TCP when `tcp`, passing requests in and
/// messages out until it ends; then says how it ended.
async fn serve(spec: RunSpec, tcp: bool, mut out: mpsc::Sender<ConsoleEvent>) {
    let result = talk(&spec, tcp, &mut out).await;
    let _closed = out.send(ConsoleEvent::Exited(result)).await;
}

async fn talk(
    spec: &RunSpec,
    tcp: bool,
    out: &mut mpsc::Sender<ConsoleEvent>,
) -> Result<Option<i32>, String> {
    let (mut child, mut conn) = link::open(spec, tcp).await?;
    let mut stderr = child.stderr.take().map(|s| BufReader::new(s).lines());
    let (tx, mut rx) = mpsc::unbounded();
    let _closed = out
        .send(ConsoleEvent::Started(Requests(tx), child.id()))
        .await;
    write(&mut conn.writer, &hello()).await?;
    let mut decoder = FrameDecoder::new();
    let mut stray = Vec::new();
    let mut buf = vec![0_u8; 64 * 1024];
    let mut text_buf = vec![0_u8; 8 * 1024];
    let mut asking = true;
    loop {
        tokio::select! {
            request = rx.next(), if asking => {
                let m = request.unwrap_or_else(|| {
                    // The app let the session go: end it.
                    asking = false;
                    Dwp::Shutdown
                });
                if write(&mut conn.writer, &m).await.is_err() {
                    break;
                }
            }
            read = conn.reader.read(&mut buf) => {
                let n = read.map_err(|e| e.to_string())?;
                if n == 0 {
                    break;
                }
                decoder.extend(&buf[..n]);
                while let Some(frame) = decoder.next_frame().map_err(|e| e.to_string())? {
                    match frame {
                        Frame::Message(m) => {
                            let _closed = out.send(ConsoleEvent::Received(m)).await;
                        }
                        Frame::Stray(bytes) => printed(&mut stray, &bytes, out).await,
                        Frame::Arrow { .. } => {}
                    }
                }
            }
            read = link::read_text(&mut conn.text, &mut text_buf) => match read {
                Some(n) => printed(&mut stray, &text_buf[..n], out).await,
                None => conn.text = None,
            },
            line = next_line(&mut stderr) => match line {
                Some(text) => {
                    let _closed = out.send(ConsoleEvent::Stderr(text)).await;
                }
                None => stderr = None,
            },
        }
    }
    let status = child.wait().await.map_err(|e| e.to_string())?;
    Ok(status.code())
}

/// A child process of the agent printed `bytes`: its text shows as output,
/// where it came in the stream, once its characters are whole.
async fn printed(stray: &mut Vec<u8>, bytes: &[u8], out: &mut mpsc::Sender<ConsoleEvent>) {
    stray.extend_from_slice(bytes);
    if let Some(text) = whole_text(stray) {
        let m = Dwp::Stream {
            id: RequestId(0),
            name: StreamName::Stdout,
            text,
        };
        let _closed = out.send(ConsoleEvent::Received(m)).await;
    }
}

/// Writes the agent of `lang` under `state` if it is missing or out of
/// date, and returns its path.
fn install_agent(state: &Path, lang: Lang) -> Result<PathBuf, String> {
    let (source, file) = lang.agent();
    let path = state.join(file);
    if std::fs::read_to_string(&path).ok().as_deref() != Some(source) {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        std::fs::write(&path, source).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(path)
}

impl App {
    /// How to start the agent of `lang`: the default environment's
    /// interpreter, in the project folder.
    pub(super) fn console_spec(&self, lang: Lang) -> Result<RunSpec, String> {
        let root = self.explorer.root.as_deref().ok_or("No project open")?;
        let agent = install_agent(&self.state_dir, lang)?;
        let prefix = dataworks_env::prefix(root, dataworks_env::DEFAULT_ENVIRONMENT);
        let spec = lang.agent_spec(&prefix, &agent, root);
        if spec.program.is_file() {
            Ok(spec)
        } else {
            Err(lang.missing())
        }
    }

    /// Starts the session of `lang` unless one is running.
    fn ensure_console(&mut self, lang: Lang) -> Task<Message> {
        if self
            .consoles
            .get(lang)
            .is_some_and(|s| s.status != SessionStatus::Exited)
        {
            return Task::none();
        }
        let mut session = Session::new(lang);
        if let Some(old) = self.consoles.slot(lang).take() {
            session.entries = old.entries;
            // The new agent prints to the same width.
            if let Some(columns) = old.columns {
                session.set_width(columns);
            }
        }
        let spec = match self.console_spec(lang) {
            Ok(spec) => spec,
            Err(why) => {
                session.status = SessionStatus::Exited;
                session.push(Entry::Note(why));
                *self.consoles.slot(lang) = Some(session);
                return Task::none();
            }
        };
        let stream = iced::stream::channel(256, async move |out| {
            serve(spec, lang.over_tcp(), out).await;
        });
        let (task, handle) = Task::run(stream, move |e| Message::Console(lang, e)).abortable();
        session.handle = Some(handle.abort_on_drop());
        *self.consoles.slot(lang) = Some(session);
        task
    }

    /// Runs `code` from `file`, starting on its 0-based `line`, in the
    /// session of `lang`; `title` says where it came from in the transcript.
    pub(super) fn run_code(
        &mut self,
        lang: Lang,
        code: String,
        file: Option<&Path>,
        line: usize,
        title: String,
    ) -> Task<Message> {
        self.tools.show(lang.tool());
        let task = self.ensure_console(lang);
        let Some(s) = self.consoles.slot(lang).as_mut() else {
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

    /// The active tab, if it is a file of a language with a console: its
    /// id and caret line.
    pub(super) fn active_source(&self) -> Option<(TabId, usize)> {
        let tab = self.active_tab()?;
        match &tab.content {
            TabContent::Document(doc) if Lang::of(doc.language).is_some() => {
                let head = doc.editor.selections().primary().head;
                Some((tab.id, doc.editor.rope().char_to_line(head)))
            }
            _ => None,
        }
    }

    /// Runs the cell holding the caret of the active file, or the whole file
    /// when it has no cells (Run Cell); with `advance`, the caret then moves
    /// into the next cell.
    pub(super) fn run_cell(&mut self, advance: bool) -> Task<Message> {
        match self.active_source() {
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
        let Some(lang) = Lang::of(doc.language) else {
            return Task::none();
        };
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
        self.run_code(lang, code, Some(&path), cell.start, title)
    }

    /// Runs every cell of tab `id`, top to bottom.
    pub(super) fn run_all_cells(&mut self, id: TabId) -> Task<Message> {
        let starts = match self.tab_mut(id).map(|t| &mut t.content) {
            Some(TabContent::Document(doc)) if Lang::of(doc.language).is_some() => {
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

    /// Runs the selection of the active file, or the caret's line (Execute
    /// Selection in Console).
    pub(super) fn run_selection(&mut self) -> Task<Message> {
        let Some(tab) = self.active_tab() else {
            return Task::none();
        };
        let TabContent::Document(doc) = &tab.content else {
            return Task::none();
        };
        let Some(lang) = Lang::of(doc.language) else {
            return Task::none();
        };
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
        self.run_code(lang, dedent(&code), Some(&path), first, title)
    }

    pub(super) fn console_event(&mut self, lang: Lang, event: ConsoleEvent) -> Task<Message> {
        match event {
            ConsoleEvent::Restart => {
                let (entries, columns) = self
                    .consoles
                    .slot(lang)
                    .take()
                    .map_or_else(|| (Vec::new(), None), |s| (s.entries, s.columns));
                *self.consoles.slot(lang) = Some(Session {
                    entries,
                    columns,
                    status: SessionStatus::Exited,
                    ..Session::new(lang)
                });
                let task = self.ensure_console(lang);
                if let Some(s) = self.consoles.slot(lang) {
                    s.push(Entry::Note("Restarted".to_owned()));
                }
                return task;
            }
            ConsoleEvent::ViewFrame(name) => return self.view_frame(lang, name),
            ConsoleEvent::RunCell(id, line) => return self.run_cell_at(id, line, false),
            _ => {}
        }
        let Some(s) = self.consoles.slot(lang).as_mut() else {
            return Task::none();
        };
        match event {
            ConsoleEvent::Started(requests, pid) => {
                s.status = SessionStatus::Ready;
                s.pid = pid;
                for m in std::mem::take(&mut s.queued) {
                    let _closed = requests.0.unbounded_send(m);
                }
                s.requests = Some(requests);
            }
            ConsoleEvent::Received(m) => return self.console_received(lang, m),
            ConsoleEvent::Stderr(line) => s.push(Entry::Output {
                text: line + "\n",
                error: true,
            }),
            ConsoleEvent::Exited(result) => {
                s.status = SessionStatus::Exited;
                s.requests = None;
                s.pid = None;
                s.running = 0;
                s.queued.clear();
                s.waiting.clear();
                let name = lang.name();
                s.push(Entry::Note(match result {
                    Ok(Some(0) | None) => format!("{name} exited"),
                    Ok(Some(code)) => format!("{name} exited with code {code}"),
                    Err(why) => why,
                }));
                return self.maybe_capture();
            }
            ConsoleEvent::Interrupt => s.interrupt(),
            ConsoleEvent::Clear => s.entries.clear(),
            ConsoleEvent::Width(columns) => s.set_width(columns),
            ConsoleEvent::Restart | ConsoleEvent::ViewFrame(_) | ConsoleEvent::RunCell(..) => {}
        }
        Task::none()
    }

    fn console_received(&mut self, lang: Lang, m: Dwp) -> Task<Message> {
        let Some(s) = self.consoles.slot(lang).as_mut() else {
            return Task::none();
        };
        match m {
            Dwp::Welcome {
                agent,
                capabilities,
                ..
            } => {
                s.version = Some(agent.language_version);
                s.agent_pid = agent.pid;
                s.capabilities = capabilities;
            }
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
                if !s.is_busy() && self.pending_type.is_some() {
                    return self.type_pending();
                }
                // The end of a run: a screenshot may be due.
                return self.maybe_capture();
            }
            Dwp::FrameExported { id, path, .. } => {
                if let Some(name) = s.exports.remove(&id) {
                    return self.open_frame(PathBuf::from(path), name);
                }
            }
            m => return self.about_code_received(lang, m),
        }
        Task::none()
    }

    /// Replies about the code in the editors, and frames the code shows.
    fn about_code_received(&mut self, lang: Lang, m: Dwp) -> Task<Message> {
        match m {
            Dwp::Diagnostics { id, items } => {
                self.diagnostics_received(lang, id, items);
                // `--type` has typed: a screenshot may be due.
                if self.pending_type.is_none() {
                    return self.maybe_capture();
                }
            }
            Dwp::Completions { id, replace, items } => {
                if self.completions_received(lang, id, replace, items) {
                    return self.maybe_capture();
                }
            }
            Dwp::Inspection { id, doc } => {
                if self.inspection_received(lang, id, doc) {
                    return self.maybe_capture();
                }
            }
            Dwp::ShowFrame { name, path, .. } => {
                return self.open_frame(PathBuf::from(path), name);
            }
            _ => {}
        }
        Task::none()
    }

    /// Asks the agent of `lang` to write data frame `name` to a file, to
    /// open as a table once it is written.
    fn view_frame(&mut self, lang: Lang, name: String) -> Task<Message> {
        let path = self
            .state_dir
            .join(FRAMES)
            .join(lang.name().to_ascii_lowercase())
            .join(format!("{name}.arrow"));
        let Some(s) = self.consoles.slot(lang).as_mut() else {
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

    /// Opens the data frame written to `path` in a tab titled `name`,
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

/// The text in `bytes` up to a character cut off at its end, which stays
/// for the bytes that complete it; `None` if there is none yet.
fn whole_text(bytes: &mut Vec<u8>) -> Option<String> {
    // Only a sequence cut off at the end waits; invalid bytes are replaced.
    let whole = match std::str::from_utf8(bytes) {
        Err(e) if e.error_len().is_none() => e.valid_up_to(),
        _ => bytes.len(),
    };
    (whole > 0).then(|| {
        let rest = bytes.split_off(whole);
        let text = String::from_utf8_lossy(bytes).into_owned();
        *bytes = rest;
        text
    })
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
        events: mpsc::Receiver<ConsoleEvent>,
        lang: Lang,
    }

    impl Agent {
        /// Starts the agent `a` would start; `a` must have asked for a
        /// session (its own start is not run).
        pub(crate) fn spawn(a: &App) -> Self {
            Self::spawn_for(a, Lang::Python)
        }

        /// Starts the agent of `lang` that `a` would start.
        pub(crate) fn spawn_for(a: &App, lang: Lang) -> Self {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            let spec = a.console_spec(lang).unwrap();
            let (tx, events) = mpsc::channel(256);
            rt.spawn(serve(spec, lang.over_tcp(), tx));
            Self { rt, events, lang }
        }

        /// Applies events until `done` holds, or ten seconds pass.
        pub(crate) fn until(&mut self, a: &mut App, done: impl Fn(&App) -> bool) {
            let lang = self.lang;
            let events = &mut self.events;
            self.rt.block_on(async {
                while !done(a) {
                    let next =
                        tokio::time::timeout(std::time::Duration::from_secs(10), events.next())
                            .await;
                    match next {
                        Ok(Some(e)) => {
                            let _task = a.update(Message::Console(lang, e));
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
        a.consoles
            .python
            .as_ref()
            .map_or_else(Vec::new, |s| s.entries.clone())
    }

    #[test]
    fn runs_code_and_keeps_its_variables() {
        let Some((d, mut a)) = project_with_python() else {
            return;
        };
        let file = d.path().join("a.py");
        let _task = a.run_code(
            Lang::Python,
            "x = 40\nprint('hi')\nx + 2".into(),
            Some(&file),
            3,
            "a.py".into(),
        );
        assert!(a.tools.is_open(Tool::Python), "the console shows");
        let mut agent = Agent::spawn(&a);
        agent.until(&mut a, |a| {
            a.consoles
                .python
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
        let s = a.consoles.python.as_ref().unwrap();
        assert_eq!(s.variables[0].name, "x", "listed");
        assert!(s.version.is_some(), "the version");
        assert!(
            d.path()
                .join(".dataworks")
                .join(Lang::Python.agent().1)
                .is_file()
        );

        // The namespace lasts; errors point at the file's lines.
        let _task = a.run_code(
            Lang::Python,
            "y = x\n1/0".into(),
            Some(&file),
            3,
            "a.py".into(),
        );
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
        let _task = a.update(Message::Console(Lang::Python, ConsoleEvent::Restart));
        let mut agent = Agent::spawn(&a);
        agent.until(&mut a, |a| {
            a.consoles
                .python
                .as_ref()
                .is_some_and(|s| s.status == SessionStatus::Ready)
        });
        assert!(texts(&a).contains(&Entry::Note("Restarted".into())));
        let _task = a.update(Message::Console(Lang::Python, ConsoleEvent::Clear));
        assert!(texts(&a).is_empty(), "cleared");
    }

    #[test]
    fn interrupts_running_code() {
        let Some((_d, mut a)) = project_with_python() else {
            return;
        };
        let _task = a.run_code(
            Lang::Python,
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
        let _task = a.update(Message::Console(Lang::Python, ConsoleEvent::Interrupt));
        agent.until(&mut a, |a| {
            a.consoles.python.as_ref().is_some_and(|s| !s.is_busy())
        });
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
        let _task = a.run_code(Lang::Python, code.into(), Some(&file), 1, "a.py".into());
        let mut agent = Agent::spawn(&a);
        agent.until(&mut a, |a| {
            a.consoles
                .python
                .as_ref()
                .is_some_and(|s| !s.is_busy() && !s.variables.is_empty())
        });
        let s = a.consoles.python.as_ref().unwrap();
        let trips = s.variables.iter().find(|v| v.name == "trips").unwrap();
        assert!(trips.is_frame, "{:?}", s.variables);
        assert_eq!(trips.type_name, "polars.DataFrame");
        assert_eq!(trips.summary, "3 rows × 1 columns");

        let _task = a.update(Message::Console(
            Lang::Python,
            ConsoleEvent::ViewFrame("trips".into()),
        ));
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
        let _task = a.run_code(Lang::Python, code.into(), Some(&file), 1, "a.py".into());
        let mut agent = Agent::spawn(&a);
        agent.until(&mut a, |a| {
            a.consoles
                .python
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
        let _task = a.run_code(Lang::Python, code.into(), Some(&file), 1, "a.py".into());
        agent.until(&mut a, |a| {
            a.consoles.python.as_ref().is_some_and(|s| !s.is_busy())
        });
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

    /// A project whose R is a stand-in: the Python agent saying it is R and
    /// that only a signal interrupts it, as the R agent does. That is all
    /// the app knows of a language, so the app's side of R is tested
    /// where R is not installed (the R agent itself is tested by
    /// `tests/agents.rs`).
    fn project_with_fake_r() -> Option<(tempfile::TempDir, App)> {
        let (d, a) = project_with_python()?;
        let python = which("python3")?;
        let agents = Path::new(env!("CARGO_MANIFEST_DIR")).join("agent");
        let script = format!(
            "#!{}\n{}",
            python.display(),
            FAKE_R.replace("AGENTS", &format!("{:?}", agents.display().to_string()))
        );
        let rscript = super::super::run::r_in(&dataworks_env::prefix(
            d.path(),
            dataworks_env::DEFAULT_ENVIRONMENT,
        ));
        std::fs::write(&rscript, script).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&rscript, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        Some((d, a))
    }

    const FAKE_R: &str = r#"import os, sys
sys.path.insert(0, AGENTS)
import dataworks_agent as agent

def hello(self, message):
    self.send({"type": "welcome", "protocol_version": 1,
               "agent": {"language": "r", "language_version": "4.5.2", "agent_version": "0"},
               "capabilities": ["execute", "variables", "rich_display", "interrupt_signal"]})
    # As a child process of R would: plain text on the standard output, a
    # character cut in two.
    assert os.environ["DATAWORKS_DWP_ADDRESS"].startswith("127.0.0.1:")
    for part in (b"from-child \xc3", b"\xbc\n"):
        os.write(1, part)

agent.Agent.on_hello = hello
# Like R, it reads no interrupt while code runs: only the signal stops it.
agent.interrupt_main = lambda: None
assert sys.argv[1] == "--vanilla", sys.argv
sys.argv = sys.argv[:1]
agent.main()
"#;

    #[test]
    fn keeps_a_cut_character_for_the_next_bytes() {
        let mut b = b"ab\xc3".to_vec();
        assert_eq!(whole_text(&mut b).as_deref(), Some("ab"));
        assert_eq!(b, b"\xc3", "kept");
        assert_eq!(whole_text(&mut b), None, "nothing whole yet");
        b.extend(b"\xbc!");
        assert_eq!(whole_text(&mut b).as_deref(), Some("ü!"));
        assert!(b.is_empty(), "all used");
        let mut bad = b"x\xff".to_vec();
        assert_eq!(
            whole_text(&mut bad).as_deref(),
            Some("x\u{fffd}"),
            "invalid: replaced"
        );
    }

    #[test]
    fn tells_the_agent_the_console_width() {
        let Some((_d, mut a)) = project_with_python() else {
            return;
        };
        let widths = |a: &App| -> Vec<u32> {
            a.consoles.python.as_ref().map_or_else(Vec::new, |s| {
                s.queued
                    .iter()
                    .filter_map(|m| match m {
                        Dwp::SetWidth { columns } => Some(*columns),
                        _ => None,
                    })
                    .collect()
            })
        };
        let _task = a.run_code(Lang::Python, "1".into(), None, 0, "cell".into());
        let width = |a: &mut App, columns| {
            let _task = a.update(Message::Console(Lang::Python, ConsoleEvent::Width(columns)));
        };
        width(&mut a, 80);
        width(&mut a, 80);
        width(&mut a, 96);
        assert_eq!(widths(&a), [80, 96], "sent when it changes");

        let _task = a.update(Message::Console(Lang::Python, ConsoleEvent::Restart));
        assert_eq!(widths(&a), [96], "a restarted agent is told");

        let _task = a.update(Message::Console(
            Lang::Python,
            ConsoleEvent::Exited(Ok(Some(0))),
        ));
        let _task = a.run_code(Lang::Python, "1".into(), None, 0, "cell".into());
        assert_eq!(widths(&a), [96], "so is one started after an exit");
    }

    #[test]
    fn opens_the_frames_code_views() {
        let d = tempfile::tempdir().unwrap();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        a.consoles.r = Some(Session::new(Lang::R));
        let csv = d.path().join("trips.csv");
        std::fs::write(&csv, "city,fare\na,1.5\nb,2\n").unwrap();
        let show = |a: &mut App, name: &str| {
            let _task = a.update(Message::Console(
                Lang::R,
                ConsoleEvent::Received(Dwp::ShowFrame {
                    id: RequestId(1),
                    name: name.into(),
                    path: csv.display().to_string(),
                    rows: 2,
                    columns: 2,
                }),
            ));
        };
        show(&mut a, "trips");
        let tab = a.active_tab().expect("a tab for the frame");
        assert_eq!((tab.title.as_str(), &tab.path), ("trips", &csv), "titled");
        let n = a.tabs.len();
        show(&mut a, "trips");
        assert_eq!(a.tabs.len(), n, "viewed again: the same tab");
    }

    #[test]
    fn runs_r_files_in_the_r_console() {
        use crate::keymap::Command;
        let Some((d, mut a)) = project_with_fake_r() else {
            return;
        };
        let file = d.path().join("a.R");
        std::fs::write(
            &file,
            "# %% setup\nimport time\n# %% slow\nprint('sleeping', flush=True)\ntime.sleep(60)\n",
        )
        .unwrap();
        let id = crate::app::tests::open_now(&mut a, file);
        put_caret(&mut a, id, 1);
        let _task = a.update(Message::Command(Command::RunCellAndAdvance));
        assert!(a.tools.is_open(Tool::R), "the R Console shows");
        assert!(a.consoles.python.is_none(), "not Python's");
        let mut agent = Agent::spawn_for(&a, Lang::R);
        // Plain text comes apart from the frames: it may come last.
        let child_printed = |s: &Session| {
            s.entries
                .iter()
                .any(|e| matches!(e, Entry::Output { text, error: false } if text.contains("from-child ü\n")))
        };
        agent.until(&mut a, |a| {
            a.consoles
                .r
                .as_ref()
                .is_some_and(|s| !s.is_busy() && child_printed(s))
        });
        let s = a.consoles.r.as_ref().unwrap();
        assert_eq!(s.version.as_deref(), Some("4.5.2"), "from the welcome");
        assert!(
            child_printed(s),
            "text outside the protocol shows: {:?}",
            s.entries
        );
        assert!(s.can(Capability::InterruptSignal), "said in the welcome");

        // A signal between runs is dropped; the session goes on.
        let pid = a.consoles.r.as_ref().and_then(|s| s.pid).unwrap();
        signal_interrupt(pid, None).unwrap();
        let _task = a.update(Message::Command(Command::RunCell));
        agent.until(&mut a, |a| {
            a.consoles.r.as_ref().is_some_and(|s| {
                s.entries
                    .iter()
                    .any(|e| matches!(e, Entry::Output { text, .. } if text.contains("sleeping")))
            })
        });
        let started = std::time::Instant::now();
        let _task = a.update(Message::Console(Lang::R, ConsoleEvent::Interrupt));
        agent.until(&mut a, |a| {
            a.consoles.r.as_ref().is_some_and(|s| !s.is_busy())
        });
        assert!(
            started.elapsed() < std::time::Duration::from_secs(20),
            "the signal stopped the sleep"
        );
        let s = a.consoles.r.as_ref().unwrap();
        assert!(
            s.entries.contains(&Entry::Note("Interrupted".into())),
            "{:?}",
            s.entries
        );
    }

    #[test]
    fn says_why_r_is_missing() {
        let d = tempfile::tempdir().unwrap();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        let _task = a.run_code(Lang::R, "1".into(), None, 0, "x".into());
        let s = a.consoles.r.as_ref().unwrap();
        assert_eq!(s.status, SessionStatus::Exited);
        let Entry::Note(n) = &s.entries[0] else {
            unreachable!("a note");
        };
        assert!(n.contains("No R"), "{n}");
    }

    #[test]
    fn knows_its_languages() {
        assert_eq!(Lang::of(Language::R), Some(Lang::R), "R");
        assert_eq!(Lang::of(Language::Sql), None, "SQL has its own consoles");
        assert_eq!(Lang::of_path(Path::new("a/b.R")), Lang::R, "by extension");
        assert_eq!(Lang::of_path(Path::new("b.py")), Lang::Python, "python");
        assert_eq!(
            (Lang::R.tool(), Lang::R.program(), Lang::R.view_frame()),
            (Tool::R, "Rscript", "View Table"),
            "R"
        );
        let spec = Lang::R.agent_spec(Path::new("/env"), Path::new("/a.R"), Path::new("/p"));
        assert_eq!(spec.args[0], "--vanilla", "the agent skips the profile");
        let spec = Lang::R.file_spec(Path::new("/env"), Path::new("/a.R"), Path::new("/p"));
        assert_eq!(spec.args.len(), 1, "a file does not");
        let mut consoles = Consoles::default();
        *consoles.slot(Lang::R) = Some(Session::new(Lang::R));
        assert!(consoles.get(Lang::R).is_some() && consoles.get(Lang::Python).is_none());
        assert_eq!(consoles.iter().count(), 1, "one session");
    }

    #[test]
    fn says_why_python_is_missing() {
        let d = tempfile::tempdir().unwrap();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        let _task = a.run_code(Lang::Python, "1".into(), None, 0, "x".into());
        let s = a.consoles.python.as_ref().unwrap();
        assert_eq!(s.status, SessionStatus::Exited);
        assert!(matches!(&s.entries[0], Entry::Note(n) if n.contains("No Python")));
    }

    /// The last code sent to run, and its title.
    /// The last code sent, shown or still waiting behind a run.
    fn last_input(a: &App) -> (String, String) {
        let s = a.consoles.python.as_ref().unwrap();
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
        a.active_source().unwrap().1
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
        let _task = a.update(Message::Console(Lang::Python, ConsoleEvent::RunCell(id, 1)));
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
        let mut s = Session::new(Lang::Python);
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
