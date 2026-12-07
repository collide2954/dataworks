// SPDX-License-Identifier: Apache-2.0
//! Running Python files and pixi tasks with the project's environment,
//! JetBrains style: Run (Shift+F10, ⌃R on macOS) starts the active file, a
//! task starts from the Packages tool window, output streams into the Run
//! tool window, and Stop (Ctrl+F2, ⌘F2) ends it. Tasks run in the system
//! shell (`sh`, or `cmd` on Windows), after the tasks they depend on.
//! The process runs in the project folder with the environment activated
//! the simple way: its folders first on `PATH`, and `CONDA_PREFIX` set.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use iced::Task;
use iced::futures::SinkExt as _;
use iced::task::Handle;
use tokio::io::{AsyncBufReadExt as _, BufReader};

use super::{App, Lang, Language, Level, Message, Tab, TabContent, document};
use crate::tools::Tool;

/// Lines kept per run; older ones are dropped.
const MAX_LINES: usize = 10_000;

/// One line of output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RunLine {
    pub text: String,
    /// Whether it came from standard error.
    pub error: bool,
    /// The source line a traceback frame names, and where in `text`.
    pub link: Option<(Range<usize>, SourceLink)>,
}

impl RunLine {
    pub(crate) const fn new(text: String, error: bool) -> Self {
        Self {
            text,
            error,
            link: None,
        }
    }
}

/// A line of a source file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SourceLink {
    pub path: PathBuf,
    /// 1-based.
    pub line: usize,
}

/// The source line a traceback frame names, and its span in `text`: a
/// Python frame, `  File "analysis/fares.py", line 12, in by_borough`, or
/// an R one, `2: by_borough(trips) at analysis/fares.R#12`. Relative paths
/// are taken from `dir`; `<string>`-style pseudo files are not links.
pub(crate) fn source_link(text: &str, dir: &Path) -> Option<(Range<usize>, SourceLink)> {
    python_frame(text, dir).or_else(|| r_frame(text, dir))
}

/// `N: call at path#line`, as the R agent and R's `traceback()` write it;
/// the span is `path#line`.
fn r_frame(text: &str, dir: &Path) -> Option<(Range<usize>, SourceLink)> {
    const AT: &str = " at ";
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 || !text[digits..].starts_with(": ") {
        return None;
    }
    let start = text.rfind(AT)? + AT.len();
    let (path, number) = text[start..].rsplit_once('#')?;
    if path.is_empty() || number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let line: usize = number.parse().ok().filter(|n| *n > 0)?;
    Some((
        start..text.len(),
        SourceLink {
            path: dir.join(path),
            line,
        },
    ))
}

fn python_frame(text: &str, dir: &Path) -> Option<(Range<usize>, SourceLink)> {
    const OPEN: &str = "File \"";
    let start = text.find(OPEN)? + OPEN.len();
    if !text[..start - OPEN.len()].trim().is_empty() {
        return None;
    }
    let rest = &text[start..];
    let quote = rest.find("\", line ")?;
    let path = &rest[..quote];
    let after = &rest[quote + "\", line ".len()..];
    let digits = after.bytes().take_while(u8::is_ascii_digit).count();
    let number: usize = after[..digits].parse().ok().filter(|n| *n > 0)?;
    if path.starts_with('<') {
        return None;
    }
    let end = start + quote + "\", line ".len() + digits;
    let link = SourceLink {
        path: dir.join(path),
        line: number,
    };
    Some((start - 1..end, link))
}

/// Where a run is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RunStatus {
    Running,
    /// Exited with this code (`None` when killed by a signal), after this
    /// long.
    Exited(Option<i32>, Duration),
    Stopped,
    /// Could not start.
    Failed(String),
}

/// What a run runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RunTarget {
    /// A Python file.
    File(PathBuf),
    /// A pixi task, by name.
    Task(String),
}

impl RunTarget {
    /// How the Run tool window names it.
    pub(crate) fn title(&self) -> String {
        match self {
            Self::File(path) => path
                .file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
            Self::Task(name) => format!("task {name}"),
        }
    }
}

/// The latest run.
#[derive(Debug)]
pub(crate) struct Run {
    pub target: RunTarget,
    pub lines: Vec<RunLine>,
    pub status: RunStatus,
    pub started: Instant,
    /// The command line, as the Run tool window shows it.
    pub command: Option<String>,
    /// Aborts the process (dropping it kills the child).
    pub handle: Option<Handle>,
}

/// Run events.
#[derive(Debug, Clone)]
pub(crate) enum RunEvent {
    /// Run the active Python file.
    Start,
    /// Run a pixi task.
    Task(String),
    /// Open the source line a traceback names.
    Open(SourceLink),
    /// Run the last target again.
    Rerun,
    Stop,
    Output(RunLine),
    /// The process ended: its exit code, or why it could not start.
    Exited(Result<Option<i32>, String>),
}

/// What to start: the program and its arguments, where, and the
/// environment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RunSpec {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub dir: PathBuf,
    pub prefix: PathBuf,
}

fn absolute(p: &Path) -> PathBuf {
    std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf())
}

impl RunSpec {
    /// Running `script` with the Python of the environment at `prefix`, in
    /// `dir`. Paths are made absolute, since the process starts in another
    /// folder.
    pub(crate) fn python(prefix: &Path, script: &Path, dir: &Path) -> Self {
        let prefix = absolute(prefix);
        Self {
            program: python_in(&prefix),
            args: vec![absolute(script).to_string_lossy().into_owned()],
            dir: absolute(dir),
            prefix,
        }
    }

    /// Running `script` with the Rscript of the environment at `prefix`, in
    /// `dir`.
    pub(crate) fn r(prefix: &Path, script: &Path, dir: &Path) -> Self {
        let prefix = absolute(prefix);
        Self {
            program: r_in(&prefix),
            args: vec![absolute(script).to_string_lossy().into_owned()],
            dir: absolute(dir),
            prefix,
        }
    }

    /// Running the R agent `script` with the R of the environment at
    /// `prefix`, in `dir`, without the user's profile or saved workspace.
    /// On Windows that is Rterm itself, as Rscript starts it: Rscript.exe
    /// is a launcher there, which the R Console's interrupt would end.
    pub(crate) fn r_agent(prefix: &Path, script: &Path, dir: &Path) -> Self {
        let mut spec = Self::r(prefix, script, dir);
        let rterm = rterm_in(&spec.prefix);
        if cfg!(windows) && rterm.is_file() {
            spec.program = rterm;
            spec.args = vec![
                "--vanilla".to_owned(),
                "--no-echo".to_owned(),
                format!("--file={}", spec.args[0]),
            ];
        } else {
            spec.args.insert(0, "--vanilla".to_owned());
        }
        spec
    }

    /// Running shell `command` with the environment at `prefix`, in `dir`.
    pub(crate) fn shell(prefix: &Path, command: &str, dir: &Path) -> Self {
        let (shell, flag) = if cfg!(windows) {
            ("cmd", "/C")
        } else {
            ("sh", "-c")
        };
        Self {
            program: shell.into(),
            args: vec![flag.to_owned(), command.to_owned()],
            dir: absolute(dir),
            prefix: absolute(prefix),
        }
    }

    /// `PATH` with the environment's folders first.
    fn path_var(&self) -> std::ffi::OsString {
        let mut dirs = env_dirs(&self.prefix);
        if let Some(path) = std::env::var_os("PATH") {
            dirs.extend(std::env::split_paths(&path));
        }
        std::env::join_paths(dirs).unwrap_or_default()
    }
}

/// The Rscript of the environment at `prefix`.
pub(crate) fn r_in(prefix: &Path) -> PathBuf {
    if cfg!(windows) {
        prefix.join("Scripts").join("Rscript.exe")
    } else {
        prefix.join("bin").join("Rscript")
    }
}

/// Rterm, which Rscript starts on Windows, in the environment at `prefix`.
pub(crate) fn rterm_in(prefix: &Path) -> PathBuf {
    prefix
        .join("Lib")
        .join("R")
        .join("bin")
        .join("x64")
        .join("Rterm.exe")
}

/// The Python interpreter of the environment at `prefix`.
pub(crate) fn python_in(prefix: &Path) -> PathBuf {
    if cfg!(windows) {
        prefix.join("python.exe")
    } else {
        prefix.join("bin").join("python")
    }
}

/// The folders an activated environment puts first on `PATH`.
fn env_dirs(prefix: &Path) -> Vec<PathBuf> {
    if cfg!(windows) {
        [
            "",
            "Library/mingw-w64/bin",
            "Library/usr/bin",
            "Library/bin",
            "Scripts",
            "bin",
        ]
        .iter()
        .map(|d| prefix.join(d))
        .collect()
    } else {
        vec![prefix.join("bin")]
    }
}

/// The process `spec` describes, in the activated environment, without
/// its standard streams set.
pub(crate) fn command(spec: &RunSpec) -> tokio::process::Command {
    let mut c = tokio::process::Command::new(&spec.program);
    c.args(&spec.args)
        .current_dir(&spec.dir)
        .env("PATH", spec.path_var())
        .env("CONDA_PREFIX", &spec.prefix)
        .env("PYTHONUNBUFFERED", "1")
        .env("PYTHONIOENCODING", "utf-8")
        // Plots are drawn off screen; DataWorks shows them.
        .env("MPLBACKEND", "Agg");
    // A console program started from a windowed one would open a console
    // window; this gives it a console without one, and a process group of
    // its own, for which the R Console raises Ctrl+Break to interrupt.
    #[cfg(windows)]
    c.creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);
    c
}

/// Gives a console program a console without a window.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// Puts a process (and those it starts) in a process group of its own.
#[cfg(windows)]
const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;

/// Runs `spec`, calling `emit` for each line of output as it arrives, and
/// returns the exit code.
///
/// # Errors
///
/// Fails when the interpreter cannot be started.
pub(crate) async fn execute(
    spec: &RunSpec,
    mut emit: impl FnMut(RunLine),
) -> Result<Option<i32>, String> {
    let mut child = command(spec)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("{}: {e}", spec.program.display()))?;
    let mut out = child.stdout.take().map(|s| BufReader::new(s).lines());
    let mut err = child.stderr.take().map(|s| BufReader::new(s).lines());
    while out.is_some() || err.is_some() {
        tokio::select! {
            line = next_line(&mut out) => match line {
                Some(text) => emit(RunLine::new(text, false)),
                None => out = None,
            },
            line = next_line(&mut err) => match line {
                Some(text) => emit(RunLine::new(text, true)),
                None => err = None,
            },
        }
    }
    let status = child.wait().await.map_err(|e| e.to_string())?;
    Ok(status.code())
}

/// The next line of a stream that may be closed; pends forever once it is,
/// so `select!` waits on the other one.
pub(crate) async fn next_line<R: tokio::io::AsyncBufRead + Unpin>(
    lines: &mut Option<tokio::io::Lines<R>>,
) -> Option<String> {
    match lines {
        Some(l) => l.next_line().await.ok().flatten(),
        None => std::future::pending().await,
    }
}

impl App {
    pub(super) fn run_event(&mut self, event: RunEvent) -> Task<Message> {
        match event {
            RunEvent::Start => {
                if let Some(tab) = self.active_tab()
                    && matches!(&tab.content, TabContent::Document(d) if d.language == Language::Sql)
                {
                    return self.run_console(tab.id, true);
                }
                let file = self.active_tab().and_then(|t| match &t.content {
                    TabContent::Document(d) if Lang::of(d.language).is_some() => {
                        Some(t.path.clone())
                    }
                    _ => None,
                });
                let Some(file) = file else {
                    self.log(
                        Level::Info,
                        "Run: open a Python, R or SQL file to run it".to_owned(),
                    );
                    return Task::none();
                };
                self.start_run(RunTarget::File(file))
            }
            RunEvent::Task(name) => self.start_run(RunTarget::Task(name)),
            RunEvent::Open(link) => {
                let open = self.open(link.path);
                match self.active {
                    Some(id) => {
                        self.pending_line = Some((id, link.line));
                        Task::batch([open, self.go_to_pending_line()])
                    }
                    None => open,
                }
            }
            RunEvent::Rerun => match self.run.as_ref().map(|r| r.target.clone()) {
                Some(target) => self.start_run(target),
                None => Task::none(),
            },
            RunEvent::Stop => {
                if let Some(run) = &mut self.run
                    && run.status == RunStatus::Running
                {
                    if let Some(h) = run.handle.take() {
                        h.abort();
                    }
                    run.status = RunStatus::Stopped;
                }
                Task::none()
            }
            RunEvent::Output(mut line) => {
                if let Some(root) = &self.explorer.root {
                    line.link = source_link(&line.text, root);
                }
                if let Some(run) = &mut self.run {
                    if run.lines.len() >= MAX_LINES {
                        run.lines.drain(..MAX_LINES / 10);
                    }
                    run.lines.push(line);
                }
                Task::none()
            }
            RunEvent::Exited(result) => {
                if let Some(run) = &mut self.run
                    && run.status == RunStatus::Running
                {
                    run.handle = None;
                    run.status = match result {
                        Ok(code) => RunStatus::Exited(code, run.started.elapsed()),
                        Err(e) => RunStatus::Failed(e),
                    };
                }
                self.maybe_capture()
            }
        }
    }

    /// Selects the pending line once its tab holds a document, focusing
    /// the editor so the selection shows; forgets it if the tab did not
    /// open as a document.
    pub(super) fn go_to_pending_line(&mut self) -> Task<Message> {
        let Some((id, line)) = self.pending_line else {
            return Task::none();
        };
        match self.tabs.iter_mut().find(|t| t.id == id) {
            Some(Tab {
                content: TabContent::Loading,
                ..
            }) => Task::none(),
            Some(Tab {
                content: TabContent::Document(doc),
                ..
            }) => {
                self.pending_line = None;
                doc.select_line(line);
                iced::widget::operation::focus(document::editor_id(id))
            }
            _ => {
                self.pending_line = None;
                Task::none()
            }
        }
    }

    /// Runs `target` with the default environment, replacing the last run
    /// (which is stopped if still going).
    fn start_run(&mut self, target: RunTarget) -> Task<Message> {
        let Some(root) = self.explorer.root.clone() else {
            return Task::none();
        };
        let prefix = dataworks_env::prefix(&root, dataworks_env::DEFAULT_ENVIRONMENT);
        let spec = match &target {
            RunTarget::File(file) => {
                let lang = Lang::of_path(file);
                let spec = lang.file_spec(&prefix, file, &root);
                if spec.program.is_file() {
                    let shown = file.strip_prefix(&root).unwrap_or(file);
                    Ok((spec, format!("{} {}", lang.program(), shown.display())))
                } else {
                    Err(lang.missing())
                }
            }
            RunTarget::Task(name) => match &self.pixi {
                Some(Ok(m)) => m
                    .task_command(name)
                    .map(|command| (RunSpec::shell(&prefix, &command, &root), command)),
                _ => Err("No pixi.toml to read tasks from".to_owned()),
            },
        };
        if let Some(h) = self.run.as_mut().and_then(|r| r.handle.take()) {
            h.abort();
        }
        self.tools.show(Tool::Run);
        // The clock, not the last frame: with nothing animating, `now` can
        // be seconds old, and the run would seem to take that much longer.
        let started = self.tick();
        self.run = Some(Run {
            target,
            lines: Vec::new(),
            status: RunStatus::Running,
            started,
            command: spec.as_ref().ok().map(|(_, shown)| shown.clone()),
            handle: None,
        });
        let spec = match spec {
            Ok((spec, _)) => spec,
            Err(why) => return self.run_event(RunEvent::Exited(Err(why))),
        };
        let stream = iced::stream::channel(256, async move |mut out| {
            let lines = out.clone();
            let result = execute(&spec, move |line| {
                // A full channel drops lines rather than stall the process.
                let _dropped = lines.clone().try_send(RunEvent::Output(line));
            })
            .await;
            let _closed = out.send(RunEvent::Exited(result)).await;
        });
        let (task, handle) = Task::run(stream, Message::Run).abortable();
        if let Some(run) = &mut self.run {
            run.handle = Some(handle.abort_on_drop());
        }
        task
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::app::tests::app;
    use crate::args::Args;

    #[test]
    fn knows_the_interpreter() {
        let p = Path::new("env");
        let spec = RunSpec::python(p, Path::new("a.py"), Path::new("."));
        assert!(spec.program.is_absolute(), "absolute: {:?}", spec.program);
        assert!(spec.program.starts_with(&spec.prefix), "inside the prefix");
        assert!(python_in(p).starts_with(p), "relative stays relative");
        let path = spec.path_var();
        let first = std::env::split_paths(&path).next().unwrap();
        assert!(first.starts_with(&spec.prefix), "environment first on PATH");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn runs_scripts_and_streams_output() {
        let Ok(system) = which("python3") else {
            return;
        };
        let d = tempfile::tempdir().unwrap();
        let prefix = d.path().join("env");
        fs::create_dir_all(prefix.join("bin")).unwrap();
        std::os::unix::fs::symlink(system, prefix.join("bin/python")).unwrap();
        let script = d.path().join("hello.py");
        fs::write(
            &script,
            "import os, sys\nprint('hello')\nprint('oops', file=sys.stderr)\n\
             print(os.environ['CONDA_PREFIX'])\nsys.exit(3)\n",
        )
        .unwrap();
        let spec = RunSpec::python(&prefix, &script, d.path());
        let mut lines = Vec::new();
        let code = execute(&spec, |l| lines.push(l)).await.unwrap();
        assert_eq!(code, Some(3), "exit code");
        assert!(
            lines.contains(&RunLine::new("hello".into(), false)),
            "stdout: {lines:?}"
        );
        assert!(lines.contains(&RunLine::new("oops".into(), true)), "stderr");
        assert!(
            lines.iter().any(|l| l.text == prefix.to_string_lossy()),
            "activated"
        );
        let missing = RunSpec::python(&d.path().join("none"), &script, d.path());
        assert!(execute(&missing, |_| {}).await.is_err(), "no interpreter");
    }

    #[cfg(unix)]
    fn which(name: &str) -> Result<PathBuf, ()> {
        std::env::split_paths(&std::env::var_os("PATH").ok_or(())?)
            .map(|d| d.join(name))
            .find(|p| p.is_file())
            .ok_or(())
    }

    #[test]
    fn a_run_is_timed_from_the_clock() {
        let d = tempfile::tempdir().unwrap();
        let script = d.path().join("a.py");
        fs::write(&script, "print(1)\n").unwrap();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        let _task = a.update(Message::Open(script.clone()));
        let id = a.active.unwrap();
        let _task = a.update(Message::Opened(id, super::super::load(&script)));
        // The last frame was long ago, with nothing animating since.
        if let Some(old) = a.now.checked_sub(Duration::from_secs(30)) {
            a.now = old;
        }
        let _task = a.update(Message::Run(RunEvent::Start));
        let run = a.run.as_ref().unwrap();
        assert!(
            run.started.elapsed() < Duration::from_secs(10),
            "timed from the clock, not the last frame"
        );
    }

    #[test]
    fn run_events_update_the_run() {
        let d = tempfile::tempdir().unwrap();
        let script = d.path().join("a.py");
        fs::write(&script, "print(1)\n").unwrap();
        fs::write(d.path().join("notes.md"), "# hi\n").unwrap();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        let _task = a.update(Message::Run(RunEvent::Start));
        assert!(a.run.is_none(), "nothing open");
        let _task = a.update(Message::Run(RunEvent::Rerun));
        assert!(a.run.is_none(), "nothing to rerun");

        let _task = a.update(Message::Open(d.path().join("notes.md")));
        let id = a.active.unwrap();
        let text = super::super::load(&d.path().join("notes.md"));
        let _task = a.update(Message::Opened(id, text));
        let _task = a.update(Message::Run(RunEvent::Start));
        assert!(a.run.is_none(), "not Python");
        assert!(
            a.log.last().unwrap().text.contains("Python, R or SQL file"),
            "hint"
        );

        let _task = a.update(Message::Open(script.clone()));
        let id = a.active.unwrap();
        let _task = a.update(Message::Opened(id, super::super::load(&script)));
        let _task = a.update(Message::Run(RunEvent::Start));
        let run = a.run.as_ref().unwrap();
        assert!(a.tools.is_open(Tool::Run), "Run tool window shown");
        assert!(
            matches!(&run.status, RunStatus::Failed(e) if e.contains("install")),
            "no environment yet: {:?}",
            run.status
        );

        // Simulate a running process.
        a.run.as_mut().unwrap().status = RunStatus::Running;
        for i in 0..MAX_LINES + 5 {
            let _task = a.update(Message::Run(RunEvent::Output(RunLine::new(
                i.to_string(),
                false,
            ))));
        }
        let lines = &a.run.as_ref().unwrap().lines;
        assert!(lines.len() <= MAX_LINES, "bounded");
        assert_eq!(
            lines.last().unwrap().text,
            (MAX_LINES + 4).to_string(),
            "newest kept"
        );
        let _task = a.update(Message::Run(RunEvent::Stop));
        assert_eq!(
            a.run.as_ref().unwrap().status,
            RunStatus::Stopped,
            "stopped"
        );
        let _task = a.update(Message::Run(RunEvent::Exited(Ok(Some(0)))));
        assert_eq!(
            a.run.as_ref().unwrap().status,
            RunStatus::Stopped,
            "a stopped run stays stopped"
        );
        a.run.as_mut().unwrap().status = RunStatus::Running;
        let _task = a.update(Message::Run(RunEvent::Exited(Ok(Some(0)))));
        assert!(
            matches!(
                a.run.as_ref().unwrap().status,
                RunStatus::Exited(Some(0), _)
            ),
            "exited"
        );
        let _task = a.update(Message::Run(RunEvent::Rerun));
        assert_eq!(
            a.run.as_ref().unwrap().target,
            RunTarget::File(script),
            "same file again"
        );
    }

    #[test]
    fn run_flag_starts_the_first_file() {
        let d = tempfile::tempdir().unwrap();
        let script = d.path().join("a.py");
        fs::write(&script, "print(1)\n").unwrap();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            open: vec![script.clone()],
            run: true,
            ..Args::default()
        });
        assert!(a.run.is_none(), "waits for the file");
        let id = a.active.unwrap();
        let _task = a.update(Message::Opened(id, super::super::load(&script)));
        assert_eq!(
            a.run.as_ref().unwrap().target,
            RunTarget::File(script),
            "started"
        );
    }

    #[test]
    fn runs_tasks_in_the_shell() {
        let d = tempfile::tempdir().unwrap();
        fs::write(
            d.path().join("pixi.toml"),
            "[workspace]\nchannels = []\nplatforms = []\n\n[tasks]\n\
             hello = \"echo hi\"\nloop = { depends-on = [\"loop\"] }\n",
        )
        .unwrap();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            task: Some("hello".into()),
            ..Args::default()
        });
        let run = a.run.as_ref().unwrap();
        assert_eq!(run.target, RunTarget::Task("hello".into()), "task");
        assert_eq!(run.target.title(), "task hello", "title");
        assert_eq!(run.command.as_deref(), Some("echo hi"), "command shown");
        assert_eq!(run.status, RunStatus::Running, "started");
        let _task = a.update(Message::Run(RunEvent::Task("loop".into())));
        assert!(
            matches!(&a.run.as_ref().unwrap().status, RunStatus::Failed(e) if e.contains("cycle")),
            "cycle reported"
        );
        a.pixi = None;
        let _task = a.update(Message::Run(RunEvent::Rerun));
        assert!(
            matches!(&a.run.as_ref().unwrap().status, RunStatus::Failed(e) if e.contains("pixi.toml")),
            "needs a manifest"
        );
    }

    #[tokio::test]
    async fn shell_commands_stream_output() {
        let d = tempfile::tempdir().unwrap();
        let spec = RunSpec::shell(&d.path().join("env"), "echo task-ran", d.path());
        let mut lines = Vec::new();
        let code = execute(&spec, |l| lines.push(l)).await.unwrap();
        assert_eq!(code, Some(0), "exit code");
        assert_eq!(lines[0].text.trim(), "task-ran", "output");
        assert_eq!(
            RunTarget::File("a/b.py".into()).title(),
            "b.py",
            "file title"
        );
    }

    #[test]
    fn finds_traceback_frames() {
        let dir = Path::new("/p");
        let text = r#"  File "analysis/fares.py", line 12, in by_borough"#;
        let (range, link) = source_link(text, dir).unwrap();
        assert_eq!(&text[range], r#""analysis/fares.py", line 12"#, "span");
        assert_eq!(
            link,
            SourceLink {
                path: "/p/analysis/fares.py".into(),
                line: 12
            },
            "relative to the project"
        );
        let abs = source_link(r#"File "/usr/lib/x.py", line 3"#, dir)
            .unwrap()
            .1;
        assert_eq!(abs.path, Path::new("/usr/lib/x.py"), "absolute");
        for not in [
            r#"  File "<string>", line 1, in <module>"#,
            r#"print('File "x.py", line 2')"#,
            r#"  File "x.py", line 0"#,
            r#"  File "x.py", line"#,
            r#"  File "x.py""#,
            "plain output",
        ] {
            assert!(source_link(not, dir).is_none(), "{not}");
        }
    }

    #[test]
    fn finds_r_frames() {
        let dir = Path::new("/p");
        let text = "2: by_borough(trips) at analysis/fares.R#12";
        let (range, link) = source_link(text, dir).unwrap();
        assert_eq!(&text[range], "analysis/fares.R#12", "span");
        assert_eq!(
            link,
            SourceLink {
                path: "/p/analysis/fares.R".into(),
                line: 12
            },
            "relative to the project"
        );
        let abs = source_link("1: f() at /home/a b/x.R#3", dir).unwrap().1;
        assert_eq!(
            abs.path,
            Path::new("/home/a b/x.R"),
            "absolute, with a space"
        );
        for not in [
            "Error in f() : boom",
            "f() at x.R#3",
            "1: f() at x.R#",
            "1: f() at x.R#0",
            "1: f() at x.R#3a",
            "1: f() at #3",
            "12 at x.R#3",
        ] {
            assert!(source_link(not, dir).is_none(), "{not}");
        }
    }

    #[test]
    fn links_open_the_line() {
        let d = tempfile::tempdir().unwrap();
        let script = d.path().join("a.py");
        fs::write(&script, "x = 1\nraise ValueError(x)\n").unwrap();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        a.run = Some(Run {
            target: RunTarget::File(script.clone()),
            lines: Vec::new(),
            status: RunStatus::Running,
            started: a.now,
            command: None,
            handle: None,
        });
        let _task = a.update(Message::Run(RunEvent::Output(RunLine::new(
            r#"  File "a.py", line 2, in <module>"#.into(),
            true,
        ))));
        let (_, link) = a.run.as_ref().unwrap().lines[0].link.clone().unwrap();
        assert_eq!(link.path, script, "linked");
        let _task = a.update(Message::Run(RunEvent::Open(link.clone())));
        let id = a.active.unwrap();
        assert_eq!(a.pending_line, Some((id, 2)), "waits for the file");
        let _task = a.update(Message::Opened(id, super::super::load(&script)));
        assert_eq!(a.pending_line, None, "applied");
        let cursor = |a: &App| match &a.active_tab().unwrap().content {
            TabContent::Document(doc) => doc.cursor(),
            _ => unreachable!("a document"),
        };
        let c = cursor(&a);
        assert_eq!(c.0, (1, 0), "line two");
        assert_eq!(c.1, Some((1, 19)), "whole line");
        // Already open: selected at once; past the end: the last line.
        let _task = a.update(Message::Run(RunEvent::Open(SourceLink {
            line: 99,
            ..link
        })));
        assert_eq!(cursor(&a).0.0, 2, "clamped");
        // Not a document: forgotten.
        a.pending_line = Some((id, 1));
        a.tabs[0].content = TabContent::Failed("x".into());
        let _task = a.go_to_pending_line();
        assert_eq!(a.pending_line, None, "dropped");
    }

    #[test]
    fn line_flag_selects_in_the_first_file() {
        let d = tempfile::tempdir().unwrap();
        let script = d.path().join("a.py");
        fs::write(&script, "a\nb\nc\n").unwrap();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            open: vec![script.clone()],
            line: Some(3),
            ..Args::default()
        });
        let id = a.active.unwrap();
        let _task = a.update(Message::Opened(id, super::super::load(&script)));
        let TabContent::Document(doc) = &a.active_tab().unwrap().content else {
            unreachable!("a document");
        };
        assert_eq!(doc.cursor().0.0, 2, "third line");
    }

    #[test]
    fn sql_files_run_in_duckdb() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("q.sql");
        fs::write(&file, "select 42 as answer\n").unwrap();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        let _task = a.update(Message::Open(file.clone()));
        let id = a.active.unwrap();
        let _task = a.update(Message::Opened(id, super::super::load(&file)));
        let _task = a.update(Message::Run(RunEvent::Start));
        assert!(a.sql.is_waiting(), "queued for DuckDB");
        assert!(a.run.is_none(), "not a process");
    }
}
