// SPDX-License-Identifier: Apache-2.0
//! DWP conformance: every language agent is driven through the same
//! conversation and must answer with messages the normative Rust types in
//! `dataworks-protocol` decode. An agent whose interpreter is not installed
//! is skipped (CI installs Python and R).
#![allow(missing_docs, reason = "integration test crate")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stderr,
    clippy::tests_outside_test_module,
    reason = "integration test crate: every item is a test or fixture"
)]

use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use dataworks_protocol::{
    Capability, ClientInfo, CompletionItem, CompletionKind, Diagnostic, Documentation, ExecStatus,
    Frame, FrameDecoder, Message, PROTOCOL_VERSION, RequestId, Severity, StreamName,
    encode_message,
};

/// How long one reply may take: R starts in about a second, CI is slow.
const PATIENCE: Duration = Duration::from_secs(60);

/// A language agent and the code that exercises it.
struct Profile {
    language: &'static str,
    interpreter: &'static str,
    args: &'static [&'static str],
    agent: &'static str,
    /// Prints `hello` and a line of text.
    print: &'static str,
    /// An expression whose value is shown as `42`.
    value: &'static str,
    /// Writes `oops` to standard error.
    stderr: &'static str,
    /// Raises an error whose message holds `boom`, from a function `f`.
    error: &'static str,
    /// Binds `n` to 3 and `trips` to a 3-row, 2-column table.
    bind: &'static str,
    /// Runs for a minute unless interrupted.
    slow: &'static str,
    /// Prints a string of this many `x`, then `ü€😀`.
    long: fn(usize) -> String,
    /// Draws a plot.
    plot: &'static str,
    /// Prints `one`, writes `two` to standard error, prints `three`.
    interleaved: &'static str,
    /// Prints `a` without a line break, then `b` with one.
    partial: &'static str,
    /// Code ending in `fa`, the start of a column of `trips`.
    column: &'static str,
    /// Two lines, the second with a stray `)`.
    broken: &'static str,
    /// Valid code that binds `never`.
    binds_never: &'static str,
    /// Starts a child process that prints `from-child`.
    child: &'static str,
    /// One statement that prints `tick` and `tock`, then runs for a minute.
    ticking: &'static str,
    /// A call to a function of the language's own library, with what its
    /// documentation starts with and where it comes from.
    builtin: (&'static str, &'static str, &'static str),
    /// Defines a function `area`, and the definition line it is shown with.
    area: (&'static str, &'static str),
    /// Prints the width the language prints to.
    width: &'static str,
    /// Whether the agent speaks over TCP, as the IDE starts it.
    tcp: bool,
}

const PYTHON: Profile = Profile {
    language: "python",
    interpreter: "python3",
    args: &[],
    agent: "dataworks_agent.py",
    print: "print('hello')\nprint('second line')",
    value: "6 * 7",
    stderr: "import sys\nsys.stderr.write('oops\\n')",
    error: "def f():\n    raise ValueError('boom')\nf()",
    bind: "n = 3\ntrips = {'city': ['a', 'b', 'c'], 'fare': [1.5, 2, 3.25]}",
    slow: "import time\ntime.sleep(60)",
    long: |n| format!("print('x' * {n})\nprint('ü€😀')"),
    plot: "import matplotlib.pyplot as plt\nplt.plot([1, 2, 3])",
    interleaved: "import sys\nprint('one')\nsys.stderr.write('two\\n')\nprint('three')",
    partial: "print('a', end='')\nprint('b')",
    column: "trips['fa",
    broken: "x = 1\ny = )\n",
    binds_never: "never = 1",
    child: "import os\nos.system('echo from-child')",
    ticking: "import time\nif True:\n    print('tick')\n    print('tock')\n    time.sleep(60)",
    builtin: ("len(x)", "len(obj", "builtins"),
    area: (
        "def area(w, h=2):\n    '''Area of a rectangle.'''\n    return w * h",
        "area(w, h=2)",
    ),
    width: "import shutil\nprint(shutil.get_terminal_size().columns)",
    tcp: false,
};

const R: Profile = Profile {
    language: "r",
    interpreter: "Rscript",
    args: &["--vanilla"],
    agent: "dataworks_agent.R",
    print: "print('hello')\ncat('second line\\n')",
    value: "6 * 7",
    stderr: "message('oops')",
    error: "f <- function() stop('boom')\nf()",
    bind: "n <- 3\ntrips <- data.frame(city = c('a', 'b', 'c'), fare = c(1.5, 2, 3.25))",
    slow: "Sys.sleep(60)",
    long: |n| format!("cat(strrep('x', {n}), '\\n', sep = '')\ncat('ü€😀\\n')"),
    plot: "plot(1:10)",
    interleaved: "cat('one\\n')\nmessage('two')\ncat('three\\n')",
    partial: "cat('a')\ncat('b\\n')",
    column: "trips$fa",
    broken: "x <- 1\ny <- )\n",
    binds_never: "never <- 1",
    child: "system('echo from-child')",
    ticking: "local({\n  cat('tick\\n')\n  print('tock')\n  Sys.sleep(60)\n})",
    builtin: ("mean(x)", "mean(x", "base"),
    area: ("area <- function(w, h = 2) w * h", "area(w, h = 2)"),
    width: "cat(getOption('width'), '\\n')",
    tcp: true,
};

/// A running agent.
struct Agent {
    child: Child,
    stdin: Box<dyn Write + Send>,
    replies: Receiver<Message>,
    next: u64,
    capabilities: Vec<Capability>,
    language: String,
    /// The process running the code, from the welcome.
    pid: Option<u32>,
    /// What the agent's process wrote outside the protocol.
    stray: Arc<Mutex<Vec<u8>>>,
}

fn which(program: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).find_map(|dir| {
        [program.to_owned(), format!("{program}.exe")]
            .into_iter()
            .map(|name| dir.join(name))
            .find(|p| p.is_file())
    })
}

/// Starts the agent `command` runs and connects to it: over TCP when
/// `tcp`, else over its standard input and output. Over TCP, what the
/// process prints is plain text, kept in `stray`.
#[allow(clippy::type_complexity, reason = "the three ends of a connection")]
fn connect(
    mut command: Command,
    tcp: bool,
    stray: &Arc<Mutex<Vec<u8>>>,
) -> (Child, Box<dyn Write + Send>, Box<dyn Read + Send>) {
    if !tcp {
        let mut child = command
            .stdin(Stdio::piped())
            .spawn()
            .expect("the interpreter starts");
        let stdin = child.stdin.take().unwrap();
        let stdout = child.stdout.take().unwrap();
        return (child, Box::new(stdin), Box::new(stdout));
    }
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    command
        .stdin(Stdio::null())
        .env(
            "DATAWORKS_DWP_ADDRESS",
            listener.local_addr().unwrap().to_string(),
        )
        .env("DATAWORKS_DWP_TOKEN", "conformance");
    let mut child = command.spawn().expect("the interpreter starts");
    let mut text = child.stdout.take().unwrap();
    let strays = Arc::clone(stray);
    std::thread::spawn(move || {
        let mut buf = [0_u8; 4096];
        while let Ok(n @ 1..) = text.read(&mut buf) {
            strays.lock().unwrap().extend_from_slice(&buf[..n]);
        }
    });
    let stream = accept(&listener, &mut child);
    (
        child,
        Box::new(stream.try_clone().unwrap()),
        Box::new(stream),
    )
}

/// The messages read from `from`; bytes outside frames go to `stray`.
fn frames(mut from: Box<dyn Read + Send>, stray: Arc<Mutex<Vec<u8>>>) -> Receiver<Message> {
    let (tx, replies) = mpsc::channel();
    std::thread::spawn(move || {
        let mut decoder = FrameDecoder::new();
        let mut buf = vec![0_u8; 64 * 1024];
        while let Ok(n) = from.read(&mut buf) {
            if n == 0 {
                return;
            }
            decoder.extend(&buf[..n]);
            loop {
                match decoder.next_frame() {
                    Ok(Some(Frame::Message(m))) => {
                        if tx.send(m).is_err() {
                            return;
                        }
                    }
                    Ok(Some(Frame::Arrow { .. })) => {}
                    Ok(Some(Frame::Stray(bytes))) => stray.lock().unwrap().extend(bytes),
                    Ok(None) => break,
                    Err(e) => panic!("the agent broke the framing: {e}"),
                }
            }
        }
    });
    replies
}

/// The agent's connection to `listener`, after it says its token.
fn accept(listener: &TcpListener, child: &mut Child) -> TcpStream {
    listener.set_nonblocking(true).unwrap();
    let deadline = Instant::now() + PATIENCE;
    loop {
        match listener.accept() {
            Ok((mut stream, _)) => {
                stream.set_nonblocking(false).unwrap();
                stream.set_nodelay(true).unwrap();
                let mut token = [0_u8; 12];
                stream.read_exact(&mut token).unwrap();
                assert_eq!(&token, b"conformance\n", "the agent says its token");
                return stream;
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                assert!(
                    child.try_wait().unwrap().is_none(),
                    "the agent ended before it connected"
                );
                assert!(Instant::now() < deadline, "the agent did not connect");
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(e) => panic!("accept: {e}"),
        }
    }
}

fn agent_path(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("agent")
        .join(name)
}

impl Agent {
    /// Starts the agent of `p` in `dir` and shakes hands, or `None` when its
    /// interpreter is missing.
    fn start(p: &Profile, dir: &Path) -> Option<Self> {
        let Some(program) = which(p.interpreter) else {
            eprintln!("skipped: no {} on PATH", p.interpreter);
            return None;
        };
        // In R's bin folder or next to it in bin/x64, as PATH has it.
        let rterm = program.parent().and_then(|bin| {
            [bin.join("x64").join("Rterm.exe"), bin.join("Rterm.exe")]
                .into_iter()
                .find(|p| p.is_file())
        });
        let mut command = match rterm {
            // As the IDE does on Windows: R itself, not the Rscript.exe
            // launcher, which Ctrl+Break would end.
            Some(rterm) if p.language == "r" && cfg!(windows) => {
                let mut c = Command::new(rterm);
                c.args(p.args).args([
                    "--no-echo".to_owned(),
                    format!("--file={}", agent_path(p.agent).display()),
                ]);
                c
            }
            _ => {
                let mut c = Command::new(program);
                c.args(p.args).arg(agent_path(p.agent));
                c
            }
        };
        command
            .current_dir(dir)
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit());
        // As the IDE starts agents: with a console of their own, without a
        // window, and a process group of their own for Ctrl+Break.
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0200);
        let stray = Arc::new(Mutex::new(Vec::new()));
        let (child, stdin, stdout) = connect(command, p.tcp, &stray);
        let replies = frames(stdout, Arc::clone(&stray));
        let mut agent = Self {
            child,
            stdin,
            replies,
            stray,
            next: 1,
            capabilities: Vec::new(),
            language: String::new(),
            pid: None,
        };
        agent.send(&Message::Hello {
            protocol_version: PROTOCOL_VERSION,
            client: ClientInfo {
                name: "conformance".into(),
                version: "0".into(),
            },
            capabilities: Vec::new(),
        });
        match agent.recv() {
            Message::Welcome {
                protocol_version,
                agent: info,
                capabilities,
            } => {
                assert_eq!(
                    protocol_version, PROTOCOL_VERSION,
                    "{}: version",
                    p.language
                );
                assert!(!info.language_version.is_empty(), "a language version");
                assert!(!info.agent_version.is_empty(), "an agent version");
                assert!(
                    info.pid.is_some(),
                    "{}: the process running the code",
                    p.language
                );
                agent.pid = info.pid;
                agent.capabilities = capabilities;
                agent.language = info.language;
            }
            other => panic!("{}: expected welcome, got {other:?}", p.language),
        }
        Some(agent)
    }

    fn send(&mut self, m: &Message) {
        self.stdin.write_all(&encode_message(m).unwrap()).unwrap();
        self.stdin.flush().unwrap();
    }

    fn send_raw(&mut self, payload: &[u8]) {
        let mut frame = b"DW".to_vec();
        frame.extend([PROTOCOL_VERSION, 0]);
        frame.extend(u32::try_from(payload.len()).unwrap().to_le_bytes());
        frame.extend(payload);
        self.stdin.write_all(&frame).unwrap();
        self.stdin.flush().unwrap();
    }

    fn recv(&self) -> Message {
        match self.replies.recv_timeout(PATIENCE) {
            Ok(m) => m,
            Err(RecvTimeoutError::Timeout) => panic!("no reply in {PATIENCE:?}"),
            Err(RecvTimeoutError::Disconnected) => panic!("the agent closed its output"),
        }
    }

    fn id(&mut self) -> RequestId {
        self.next += 1;
        RequestId(self.next)
    }

    /// Runs `code` and returns what the agent sent up to `execute_done`,
    /// which is last.
    fn execute(&mut self, code: &str) -> Vec<Message> {
        let id = self.id();
        self.send(&Message::Execute {
            id,
            code: code.to_owned(),
            silent: false,
            file: None,
            line: 0,
        });
        self.until_done(id)
    }

    fn until_done(&self, id: RequestId) -> Vec<Message> {
        let mut got = Vec::new();
        loop {
            let m = self.recv();
            assert_eq!(
                m.request_id(),
                Some(id),
                "replies carry the request's id: {m:?}"
            );
            let done = matches!(m, Message::ExecuteDone { .. });
            got.push(m);
            if done {
                return got;
            }
        }
    }

    /// Ends the session; the agent must exit cleanly.
    fn shutdown(mut self) {
        self.send(&Message::Shutdown);
        let started = Instant::now();
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                assert!(
                    status.success(),
                    "{}: exits cleanly: {status}",
                    self.language
                );
                return;
            }
            assert!(started.elapsed() < PATIENCE, "the agent exits on shutdown");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for Agent {
    fn drop(&mut self) {
        let _gone = self.child.kill();
        let _reaped = self.child.wait();
    }
}

fn status(replies: &[Message]) -> ExecStatus {
    match replies.last() {
        Some(Message::ExecuteDone { status, .. }) => *status,
        other => panic!("execute_done ends a run, not {other:?}"),
    }
}

fn stream(replies: &[Message], which: StreamName) -> String {
    replies
        .iter()
        .filter_map(|m| match m {
            Message::Stream { name, text, .. } if *name == which => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

fn text_values(replies: &[Message]) -> Vec<String> {
    replies
        .iter()
        .filter_map(|m| match m {
            Message::Display { mime, data, .. } if mime == "text/plain" => {
                Some(String::from_utf8(data.clone()).expect("text/plain is UTF-8"))
            }
            _ => None,
        })
        .collect()
}

/// Runs `test` against every agent whose interpreter is installed.
fn each(test: impl Fn(&Profile, &mut Agent)) {
    for p in [&PYTHON, &R] {
        let dir = tempfile::tempdir().unwrap();
        if let Some(mut agent) = Agent::start(p, dir.path()) {
            assert_eq!(agent.language, p.language, "welcome names the language");
            test(p, &mut agent);
            agent.shutdown();
        }
    }
}

#[test]
fn shakes_hands_and_says_what_it_can_do() {
    each(|p, a| {
        for needed in [
            Capability::Execute,
            Capability::Variables,
            Capability::RichDisplay,
        ] {
            assert!(
                a.capabilities.contains(&needed),
                "{}: {needed:?} in {:?}",
                p.language,
                a.capabilities
            );
        }
    });
}

#[test]
fn streams_printed_output() {
    each(|p, a| {
        let replies = a.execute(p.print);
        assert_eq!(status(&replies), ExecStatus::Ok, "{}", p.language);
        let out = stream(&replies, StreamName::Stdout);
        assert!(out.contains("hello"), "{}: {out:?}", p.language);
        assert!(out.ends_with("second line\n"), "{}: {out:?}", p.language);
    });
}

#[test]
fn shows_the_last_value() {
    each(|p, a| {
        let replies = a.execute(p.value);
        assert_eq!(status(&replies), ExecStatus::Ok, "{}", p.language);
        let values = text_values(&replies);
        assert_eq!(values.len(), 1, "{}: one value: {replies:?}", p.language);
        assert!(values[0].contains("42"), "{}: {values:?}", p.language);
        assert!(
            stream(&replies, StreamName::Stdout).is_empty(),
            "{}: a value is not printed output: {replies:?}",
            p.language
        );
    });
}

#[test]
fn keeps_output_in_the_order_written() {
    each(|p, a| {
        let replies = a.execute(p.interleaved);
        assert_eq!(status(&replies), ExecStatus::Ok, "{}", p.language);
        let order: Vec<(StreamName, &str)> = replies
            .iter()
            .filter_map(|m| match m {
                Message::Stream { name, text, .. } => Some((*name, text.as_str())),
                _ => None,
            })
            .collect();
        let at = |s: &str| order.iter().position(|(_, t)| t.contains(s));
        assert!(
            at("one") < at("two") && at("two") < at("three") && at("one").is_some(),
            "{}: {order:?}",
            p.language
        );
        let replies = a.execute(p.partial);
        assert_eq!(
            stream(&replies, StreamName::Stdout),
            "ab\n",
            "{}",
            p.language
        );
    });
}

#[test]
fn reports_warnings_after_the_output() {
    each(|p, a| {
        if p.language != "r" {
            return; // Python prints warnings itself, as a stderr write.
        }
        let replies =
            a.execute("f <- function() { warning('careful'); 1 }\nx <- f()\ncat('done\\n')");
        assert_eq!(
            status(&replies),
            ExecStatus::Ok,
            "a warning is not an error"
        );
        let err = stream(&replies, StreamName::Stderr);
        assert_eq!(err, "Warning message:\nIn f() : careful\n", "as R says it");
        assert_eq!(
            stream(&replies, StreamName::Stdout),
            "done\n",
            "output goes on"
        );
    });
}

#[test]
fn sends_standard_error_apart() {
    each(|p, a| {
        let replies = a.execute(p.stderr);
        assert_eq!(status(&replies), ExecStatus::Ok, "{}", p.language);
        let err = stream(&replies, StreamName::Stderr);
        assert!(err.contains("oops"), "{}: {err:?}", p.language);
        assert!(
            stream(&replies, StreamName::Stdout).is_empty(),
            "nothing on stdout"
        );
    });
}

#[test]
fn reports_errors_with_a_traceback() {
    each(|p, a| {
        let replies = a.execute(p.error);
        assert_eq!(status(&replies), ExecStatus::Error, "{}", p.language);
        let Some(Message::Error {
            name,
            value,
            traceback,
            ..
        }) = replies.iter().find(|m| matches!(m, Message::Error { .. }))
        else {
            panic!("{}: an error message in {replies:?}", p.language);
        };
        assert!(!name.is_empty(), "the error has a name");
        assert!(value.contains("boom"), "{}: {value:?}", p.language);
        let text = traceback.join("\n");
        assert!(
            text.contains("boom"),
            "{}: the traceback ends with it: {text}",
            p.language
        );
        assert!(
            text.contains('f'),
            "{}: names the function: {text}",
            p.language
        );
        assert!(
            !text.contains("dataworks_agent"),
            "{}: no agent frames: {text}",
            p.language
        );
        // The session goes on.
        assert_eq!(
            status(&a.execute(p.value)),
            ExecStatus::Ok,
            "{}",
            p.language
        );
    });
}

#[test]
fn lists_variables() {
    each(|p, a| {
        assert_eq!(status(&a.execute(p.bind)), ExecStatus::Ok, "{}", p.language);
        let id = a.id();
        a.send(&Message::ListVariables { id });
        let Message::Variables { id: got, items } = a.recv() else {
            panic!("{}: a variables reply", p.language);
        };
        assert_eq!(got, id, "the id is echoed");
        let names: Vec<&str> = items.iter().map(|v| v.name.as_str()).collect();
        let mut sorted = names.clone();
        sorted.sort_unstable();
        assert_eq!(names, sorted, "{}: sorted by name", p.language);
        let n = items.iter().find(|v| v.name == "n").expect("n is listed");
        assert!(n.summary.contains('3'), "{}: {n:?}", p.language);
        assert!(!n.is_frame, "a number is not a frame");
        if p.language == "r" {
            let trips = items.iter().find(|v| v.name == "trips").unwrap();
            assert!(trips.is_frame, "a data.frame is: {trips:?}");
            assert_eq!(trips.shape, [3, 2], "rows and columns");
            assert_eq!(trips.summary, "3 rows × 2 columns", "summed up");
        }
    });
}

#[test]
fn keeps_long_and_unicode_text_intact() {
    each(|p, a| {
        let n = 70_000;
        let replies = a.execute(&(p.long)(n));
        assert_eq!(status(&replies), ExecStatus::Ok, "{}", p.language);
        let out = stream(&replies, StreamName::Stdout);
        assert_eq!(out, format!("{}\nü€😀\n", "x".repeat(n)), "{}", p.language);
    });
}

#[test]
fn ignores_messages_it_does_not_know() {
    each(|p, a| {
        // {"type": "teleport", "id": 1}
        a.send_raw(&[
            0x82, 0xa4, b't', b'y', b'p', b'e', 0xa8, b't', b'e', b'l', b'e', b'p', b'o', b'r',
            b't', 0xa2, b'i', b'd', 0x01,
        ]);
        assert_eq!(
            status(&a.execute(p.value)),
            ExecStatus::Ok,
            "{}",
            p.language
        );
    });
}

#[test]
fn reports_line_numbers_of_the_file() {
    each(|p, a| {
        let id = a.id();
        let file = format!("analysis.{}", if p.language == "r" { "R" } else { "py" });
        a.send(&Message::Execute {
            id,
            code: p.error.to_owned(),
            silent: false,
            file: Some(file.clone()),
            line: 9,
        });
        let replies = a.until_done(id);
        let Some(Message::Error { traceback, .. }) =
            replies.iter().find(|m| matches!(m, Message::Error { .. }))
        else {
            panic!("an error");
        };
        let text = traceback.join("\n");
        assert!(
            text.contains(&file),
            "{}: names the file: {text}",
            p.language
        );
        // The error comes from the file's line 11: `f()` in R, `raise` in
        // Python.
        let line = if p.language == "r" { "#11" } else { "line 11" };
        assert!(
            text.contains(line),
            "{}: {line} of the file: {text}",
            p.language
        );
    });
}

#[test]
fn interrupts_a_run() {
    each(|p, a| {
        // Twice: the first interrupt leaves the session able to take more.
        for _ in 0..2 {
            let id = a.id();
            a.send(&Message::Execute {
                id,
                code: p.slow.to_owned(),
                silent: false,
                file: None,
                line: 0,
            });
            std::thread::sleep(Duration::from_millis(500));
            stop(p, a, id);
        }
    });
}

/// Interrupts run `id`, which must end soon after, and checks that the
/// agent goes on.
fn stop(p: &Profile, a: &mut Agent, id: RequestId) {
    if a.capabilities.contains(&Capability::InterruptSignal) {
        signal_interrupt(&a.child, a.pid);
    }
    // Sent either way: an agent that reads it later must ignore it.
    a.send(&Message::Interrupt);
    let started = Instant::now();
    let replies = a.until_done(id);
    assert!(started.elapsed() < Duration::from_secs(30), "stopped early");
    assert_eq!(status(&replies), ExecStatus::Interrupted, "{}", p.language);
    assert_eq!(
        status(&a.execute(p.value)),
        ExecStatus::Ok,
        "{}: goes on",
        p.language
    );
}

#[test]
fn streams_output_while_a_statement_runs() {
    each(|p, a| {
        let id = a.id();
        a.send(&Message::Execute {
            id,
            code: p.ticking.to_owned(),
            silent: false,
            file: None,
            line: 0,
        });
        let mut got = Vec::new();
        loop {
            let out = stream(&got, StreamName::Stdout);
            if out.contains("tick") && out.contains("tock") {
                break;
            }
            let m = a.recv();
            assert!(
                !matches!(m, Message::ExecuteDone { .. }),
                "{}: output came only at the end: {got:?}",
                p.language
            );
            got.push(m);
        }
        stop(p, a, id);
    });
}

#[cfg(unix)]
fn signal_interrupt(child: &Child, _agent: Option<u32>) {
    let ok = Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status()
        .unwrap();
    assert!(ok.success(), "kill -INT");
}

/// Raises Ctrl+Break for the agent's process group, as the IDE does on
/// Windows.
#[cfg(windows)]
fn signal_interrupt(child: &Child, agent: Option<u32>) {
    dataworks_platform::interrupt_console(agent.unwrap_or(child.id()), child.id()).unwrap();
}

#[cfg(not(any(unix, windows)))]
fn signal_interrupt(_child: &Child, _agent: Option<u32>) {
    panic!("no interrupts here");
}

#[test]
fn sends_plots_as_png() {
    each(|p, a| {
        let replies = a.execute(p.plot);
        if p.language == "python" && status(&replies) == ExecStatus::Error {
            eprintln!("skipped: no matplotlib");
            return;
        }
        assert_eq!(
            status(&replies),
            ExecStatus::Ok,
            "{}: {replies:?}",
            p.language
        );
        let pngs: Vec<&Vec<u8>> = replies
            .iter()
            .filter_map(|m| match m {
                Message::Display { mime, data, .. } if mime == "image/png" => Some(data),
                _ => None,
            })
            .collect();
        assert_eq!(pngs.len(), 1, "{}: one plot", p.language);
        assert!(pngs[0].starts_with(b"\x89PNG"), "a PNG");
        // A run that draws nothing sends no picture.
        let replies = a.execute(p.value);
        assert!(
            !replies
                .iter()
                .any(|m| matches!(m, Message::Display { mime, .. } if mime == "image/png")),
            "{}: no stray plot",
            p.language
        );
    });
}

#[test]
fn exports_data_frames_as_files() {
    each(|p, a| {
        if p.language != "r" {
            return; // Python needs polars or pandas; the app tests cover it.
        }
        assert_eq!(status(&a.execute(p.bind)), ExecStatus::Ok, "bound");
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("frames").join("trips.arrow");
        let id = a.id();
        a.send(&Message::ExportFrame {
            id,
            name: "trips".into(),
            path: path.display().to_string(),
        });
        match a.recv() {
            Message::FrameExported {
                id: got,
                path: written,
                rows,
                columns,
            } => {
                assert_eq!(got, id, "id echoed");
                assert_eq!((rows, columns), (3, 2), "its size");
                let written = PathBuf::from(written);
                assert!(written.is_file(), "{} is written", written.display());
                assert_eq!(written.parent(), path.parent(), "next to the asked path");
            }
            other => panic!("frame_exported, not {other:?}"),
        }
        let id = a.id();
        a.send(&Message::ExportFrame {
            id,
            name: "nothing".into(),
            path: path.display().to_string(),
        });
        assert!(
            matches!(a.recv(), Message::Error { id: got, .. } if got == id),
            "a missing variable is an error"
        );
    });
}

/// Asks for completions of `code` with the cursor at its end; returns the
/// part replaced and the labels offered.
fn complete(a: &mut Agent, code: &str) -> (String, Vec<CompletionItem>) {
    let id = a.id();
    let cursor = u32::try_from(code.len()).unwrap();
    a.send(&Message::Complete {
        id,
        code: code.to_owned(),
        cursor,
    });
    let Message::Completions {
        id: got,
        replace,
        items,
    } = a.recv()
    else {
        panic!("a completions reply");
    };
    assert_eq!(got, id, "the id is echoed");
    assert_eq!(replace.end, cursor, "the range ends at the cursor");
    let start = usize::try_from(replace.start).unwrap();
    assert!(
        code.is_char_boundary(start),
        "the range starts on a character"
    );
    (code[start..].to_owned(), items)
}

#[test]
fn completes_names_and_columns() {
    each(|p, a| {
        assert!(
            a.capabilities.contains(&Capability::Complete),
            "{}: declares complete",
            p.language
        );
        assert_eq!(status(&a.execute(p.bind)), ExecStatus::Ok, "{}", p.language);
        // A character of several bytes before the cursor checks the offsets
        // are counted in bytes.
        let (typed, items) = complete(a, "# ü€😀\ntri");
        assert_eq!(typed, "tri", "{}: the word typed is replaced", p.language);
        let trips = items.iter().find(|i| i.label == "trips");
        assert!(
            trips.is_some(),
            "{}: trips is offered: {items:?}",
            p.language
        );
        let (typed, items) = complete(a, p.column);
        assert_eq!(typed, "fa", "{}: the column typed is replaced", p.language);
        let fare = items
            .iter()
            .find(|i| i.label == "fare")
            .unwrap_or_else(|| panic!("{}: fare is offered: {items:?}", p.language));
        assert_eq!(
            fare.insert_text.as_deref().unwrap_or("fare"),
            "fare",
            "{}",
            p.language
        );
        if p.language == "r" {
            assert_eq!(fare.kind, CompletionKind::Column, "a data.frame column");
            assert_eq!(fare.detail.as_deref(), Some("numeric"), "its class");
        }
        let (_, items) = complete(a, "");
        assert!(items.len() <= 200, "{}: a bounded list", p.language);
    });
}

/// Asks for the diagnostics of `code`.
fn diagnose(a: &mut Agent, code: &str) -> Vec<Diagnostic> {
    let id = a.id();
    a.send(&Message::Diagnose {
        id,
        code: code.to_owned(),
    });
    let Message::Diagnostics { id: got, items } = a.recv() else {
        panic!("a diagnostics reply");
    };
    assert_eq!(got, id, "the id is echoed");
    items
}

#[test]
fn diagnoses_syntax_errors_without_running_code() {
    each(|p, a| {
        assert!(
            a.capabilities.contains(&Capability::Diagnostics),
            "{}: declares diagnostics",
            p.language
        );
        let items = diagnose(a, p.broken);
        assert_eq!(items.len(), 1, "{}: one error: {items:?}", p.language);
        let d = &items[0];
        assert_eq!(d.severity, Severity::Error, "{}", p.language);
        assert!(!d.message.is_empty(), "{}: says what is wrong", p.language);
        let range = d.range.start as usize..d.range.end as usize;
        assert_eq!(
            p.broken.get(range),
            Some(")"),
            "{}: points at the stray parenthesis: {d:?}",
            p.language
        );
        assert!(
            diagnose(a, p.value).is_empty(),
            "{}: valid code",
            p.language
        );
        assert!(diagnose(a, "").is_empty(), "{}: no code", p.language);
        assert!(diagnose(a, p.binds_never).is_empty(), "{}", p.language);
        let id = a.id();
        a.send(&Message::ListVariables { id });
        let Message::Variables { items, .. } = a.recv() else {
            panic!("a variables reply");
        };
        assert!(
            items.iter().all(|v| v.name != "never"),
            "{}: diagnosing runs nothing",
            p.language
        );
    });
}

/// The `show_frame` messages among `replies`: title, file, rows, columns.
fn shown(replies: &[Message]) -> Vec<(String, String, u64, u64)> {
    replies
        .iter()
        .filter_map(|m| match m {
            Message::ShowFrame {
                name,
                path,
                rows,
                columns,
                ..
            } => Some((name.clone(), path.clone(), *rows, *columns)),
            _ => None,
        })
        .collect()
}

#[test]
fn shows_frames_the_code_asks_to_view() {
    each(|p, a| {
        if p.language == "r" {
            assert!(
                a.capabilities.contains(&Capability::ViewFrames),
                "R has View()"
            );
        }
        if !a.capabilities.contains(&Capability::ViewFrames) {
            return;
        }
        assert_eq!(status(&a.execute(p.bind)), ExecStatus::Ok, "{}", p.language);
        let replies = a.execute("print('before')\nView(trips)\nprint('after')");
        assert_eq!(status(&replies), ExecStatus::Ok, "{replies:?}");
        let views = shown(&replies);
        assert_eq!(views.len(), 1, "{replies:?}");
        let (name, path, rows, columns) = &views[0];
        assert_eq!(
            (name.as_str(), *rows, *columns),
            ("trips", 3, 2),
            "{views:?}"
        );
        assert!(Path::new(path).is_file(), "written: {path}");
        // Output before the view is sent before it.
        let order: Vec<&str> = replies
            .iter()
            .filter_map(|m| match m {
                Message::Stream { text, .. } if text.contains("before") => Some("before"),
                Message::Stream { text, .. } if text.contains("after") => Some("after"),
                Message::ShowFrame { .. } => Some("view"),
                _ => None,
            })
            .collect();
        assert_eq!(order, ["before", "view", "after"], "in order");

        let replies = a.execute("View(1:4, 'Counts')");
        let views = shown(&replies);
        assert_eq!(views.len(), 1, "{replies:?}");
        assert_eq!(
            (views[0].0.as_str(), views[0].2, views[0].3),
            ("Counts", 4, 1)
        );
        let replies = a.execute("View(function() 1)");
        assert_eq!(
            status(&replies),
            ExecStatus::Error,
            "not a table: {replies:?}"
        );
        assert!(shown(&replies).is_empty(), "nothing shown");
    });
}

#[test]
fn child_processes_do_not_break_the_protocol() {
    each(|p, a| {
        if cfg!(windows) {
            return; // `echo` is a shell builtin there.
        }
        assert_eq!(
            status(&a.execute(p.child)),
            ExecStatus::Ok,
            "{}",
            p.language
        );
        assert_eq!(
            status(&a.execute(p.value)),
            ExecStatus::Ok,
            "{}: goes on",
            p.language
        );
        // Python points the process's own output at standard error; R
        // cannot, so what the child prints comes as plain text, apart from
        // the frames over TCP and between them over standard output.
        if p.language == "r" {
            let deadline = Instant::now() + PATIENCE;
            let stray = loop {
                let stray = String::from_utf8(a.stray.lock().unwrap().clone()).unwrap();
                if !stray.is_empty() || Instant::now() > deadline {
                    break stray;
                }
                std::thread::sleep(Duration::from_millis(20));
            };
            assert_eq!(stray, "from-child\n", "shown as it came");
        }
    });
}

fn inspect(a: &mut Agent, code: &str, cursor: usize) -> Option<Documentation> {
    let id = a.id();
    a.send(&Message::Inspect {
        id,
        code: code.to_owned(),
        cursor: u32::try_from(cursor).unwrap(),
    });
    match a.recv() {
        Message::Inspection { id: got, doc } => {
            assert_eq!(got, id, "the reply carries the request's id");
            doc
        }
        other => panic!("expected inspection, got {other:?}"),
    }
}

#[test]
fn documents_the_name_at_the_cursor() {
    each(|p, a| {
        if !a.capabilities.contains(&Capability::Inspect) {
            return;
        }
        let (call, starts, home) = p.builtin;
        let doc = inspect(a, call, 1).expect("the library's function");
        assert!(
            doc.definition.starts_with(starts),
            "{}: {doc:?}",
            p.language
        );
        assert_eq!(doc.source.as_deref(), Some(home), "{}", p.language);
        assert!(!doc.summary.is_empty(), "{}: {doc:?}", p.language);
        let name = u32::try_from(call.find('(').unwrap()).unwrap();
        assert_eq!(
            (doc.range.start, doc.range.end),
            (0, name),
            "{}",
            p.language
        );
        if p.language == "r" {
            let arguments = doc.sections.iter().find(|s| s.title == "Arguments");
            assert!(
                arguments.is_some_and(|s| s.items.iter().any(|i| i.name == "x")),
                "r: help's arguments: {doc:?}"
            );
        }

        assert_eq!(status(&a.execute(p.area.0)), ExecStatus::Ok);
        let doc = inspect(a, "y = area(2)", 6).expect("the user's function");
        assert_eq!(doc.definition, p.area.1, "{}", p.language);
        assert_eq!(doc.source, None, "{}: the user's own", p.language);

        assert_eq!(status(&a.execute(p.bind)), ExecStatus::Ok);
        let doc = inspect(a, "trips", 5).expect("a value");
        let named: Vec<&str> = doc
            .sections
            .iter()
            .flat_map(|s| &s.items)
            .map(|i| i.name.as_str())
            .collect();
        assert_eq!(named, ["city", "fare"], "{}: {doc:?}", p.language);

        assert_eq!(inspect(a, "   ", 1), None, "{}: no name", p.language);
        assert_eq!(
            inspect(a, "never_defined_anywhere", 3),
            None,
            "{}: unknown",
            p.language
        );
    });
}

#[test]
fn prints_to_the_console_width() {
    each(|p, a| {
        a.send(&Message::SetWidth { columns: 47 });
        let out = stream(&a.execute(p.width), StreamName::Stdout);
        assert_eq!(out.trim(), "47", "{}", p.language);
        // Later runs keep it.
        let out = stream(&a.execute(p.width), StreamName::Stdout);
        assert_eq!(out.trim(), "47", "{}: kept", p.language);
    });
}
