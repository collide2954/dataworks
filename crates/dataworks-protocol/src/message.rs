// SPDX-License-Identifier: Apache-2.0
//! Control messages exchanged between the IDE ("client") and a language
//! agent.
//!
//! Every request carries a [`RequestId`] chosen by the sender; every reply
//! echoes it. Messages are encoded as `MessagePack` maps with a `type` tag so
//! agents in any language can decode them with a stock library.

use serde::{Deserialize, Serialize};

/// Correlates a request with its replies and any Arrow payloads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RequestId(pub u64);

/// Optional features a peer supports, negotiated during the handshake.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    /// Code execution with streamed output.
    Execute,
    /// Runtime-aware completion (live objects, dataframe columns).
    Complete,
    /// Static and runtime diagnostics.
    Diagnostics,
    /// Variable explorer listings.
    Variables,
    /// Streaming dataframes as Arrow IPC.
    ArrowFrames,
    /// Rich display output (PNG, SVG).
    RichDisplay,
    /// The agent cannot read requests while code runs, so an `interrupt`
    /// message waits until the run ends: the client interrupts it with a
    /// signal instead (`SIGINT` on Unix).
    InterruptSignal,
    /// The language's own way to look at a data frame (R's `View`) writes
    /// it to a file and sends [`Message::ShowFrame`].
    ViewFrames,
    /// Documentation for the name at a cursor: [`Message::Inspect`].
    Inspect,
    /// A capability this version does not know, from a newer peer; it is
    /// ignored rather than failing the handshake.
    #[serde(other)]
    Unknown,
}

/// Identifies the IDE in the handshake.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClientInfo {
    /// Client name, e.g. `"dataworks"`.
    pub name: String,
    /// Client semantic version.
    pub version: String,
}

/// Identifies the agent and its language runtime in the handshake.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentInfo {
    /// Language name, e.g. `"python"`.
    pub language: String,
    /// Language runtime version, e.g. `"3.13.1"`.
    pub language_version: String,
    /// Agent semantic version.
    pub agent_version: String,
    /// The process running the code, which may not be the one the client
    /// started (on Windows `Rscript.exe` starts `Rterm.exe`). Optional.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pid: Option<u32>,
}

/// Which output stream a [`Message::Stream`] chunk belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StreamName {
    /// Standard output.
    Stdout,
    /// Standard error.
    Stderr,
}

/// Final status of an execution.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExecStatus {
    /// Completed normally.
    Ok,
    /// Raised an error; an [`Message::Error`] precedes this reply.
    Error,
    /// Interrupted by the user.
    Interrupted,
}

/// Kind of a completion candidate, used for icons and ranking.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompletionKind {
    /// A variable in scope.
    Variable,
    /// A function or callable.
    Function,
    /// A method on an object.
    Method,
    /// A module or package.
    Module,
    /// A class or type.
    Class,
    /// A dataframe column (runtime-aware).
    Column,
    /// A language keyword.
    Keyword,
    /// A function/method parameter.
    Parameter,
    /// Anything else.
    Other,
}

/// A single completion candidate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompletionItem {
    /// Text shown in the completion list.
    pub label: String,
    /// Candidate kind.
    pub kind: CompletionKind,
    /// Short type or signature hint.
    pub detail: Option<String>,
    /// Text inserted on accept, when it differs from `label`.
    pub insert_text: Option<String>,
}

/// Documentation for a name, as Quick Documentation shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Documentation {
    /// The name as written: `mean`, `stats::lm`, `trips$fare`, `np.mean`.
    pub name: String,
    /// Where the name is in the code inspected.
    pub range: TextRange,
    /// The definition line: a call signature such as `mean(x, ...)`, or the
    /// name of a value.
    pub definition: String,
    /// The package or module that defines it; `None` for the user's own.
    pub source: Option<String>,
    /// One line saying what it is: a help page's title, a docstring's first
    /// paragraph, a value's size. May be empty.
    pub summary: String,
    /// The rest of the documentation, in order.
    pub sections: Vec<DocSection>,
}

/// A part of [`Documentation`]: prose, a list of named entries, or both.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocSection {
    /// The heading, such as `Arguments`; empty for the description.
    pub title: String,
    /// Paragraphs separated by blank lines; may be empty.
    pub text: String,
    /// Named entries: arguments, parameters, columns.
    pub items: Vec<DocItem>,
}

/// One named entry of a [`DocSection`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocItem {
    /// The entry's name, such as `x` or `w: float`.
    pub name: String,
    /// What it is.
    pub text: String,
}

/// A half-open byte range `[start, end)` into UTF-8 source text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextRange {
    /// Inclusive start byte offset.
    pub start: u32,
    /// Exclusive end byte offset.
    pub end: u32,
}

impl TextRange {
    /// Creates a range, normalizing reversed bounds.
    #[must_use]
    pub const fn new(a: u32, b: u32) -> Self {
        if a <= b {
            Self { start: a, end: b }
        } else {
            Self { start: b, end: a }
        }
    }

    /// Length of the range in bytes.
    #[must_use]
    pub const fn len(self) -> u32 {
        self.end - self.start
    }

    /// Whether the range is empty.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.start == self.end
    }

    /// Whether `offset` lies inside the range.
    #[must_use]
    pub const fn contains(self, offset: u32) -> bool {
        self.start <= offset && offset < self.end
    }
}

/// Diagnostic severity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    /// Informational hint.
    Hint,
    /// Something that may be wrong.
    Warning,
    /// Something that is wrong.
    Error,
}

/// A problem found in source code.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostic {
    /// Location in the source document.
    pub range: TextRange,
    /// Severity.
    pub severity: Severity,
    /// Human-readable message.
    pub message: String,
    /// Optional rule code, e.g. `"F401"`.
    pub code: Option<String>,
}

/// An entry in the variable explorer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Variable {
    /// Binding name.
    pub name: String,
    /// Runtime type name, e.g. `"polars.DataFrame"`.
    pub type_name: String,
    /// Short human-readable summary, e.g. `"1,204 × 8"`.
    pub summary: String,
    /// Shape for array-like values (rows, columns, ...).
    pub shape: Vec<u64>,
    /// Whether the value can be streamed with [`Message::FetchFrame`].
    pub is_frame: bool,
}

/// A DWP control message.
///
/// Variants are grouped by direction: *client → agent* requests and
/// *agent → client* replies and events.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Message {
    // ---- Handshake -------------------------------------------------------
    /// Client → agent: first message on a new connection.
    Hello {
        /// Protocol version the client speaks.
        protocol_version: u8,
        /// Client identification.
        client: ClientInfo,
        /// Features the client supports.
        capabilities: Vec<Capability>,
    },
    /// Agent → client: handshake reply.
    Welcome {
        /// Protocol version the agent speaks.
        protocol_version: u8,
        /// Agent identification.
        agent: AgentInfo,
        /// Features the agent supports.
        capabilities: Vec<Capability>,
    },

    // ---- Execution -------------------------------------------------------
    /// Client → agent: run code in the session namespace.
    Execute {
        /// Request id.
        id: RequestId,
        /// Source code.
        code: String,
        /// When true the agent does not echo results or record history.
        silent: bool,
        /// The file the code is from, for tracebacks.
        #[serde(default)]
        file: Option<String>,
        /// The 0-based line of `file` the code starts on.
        #[serde(default)]
        line: u32,
    },
    /// Agent → client: a chunk of stdout/stderr produced by a request.
    Stream {
        /// Originating request.
        id: RequestId,
        /// Stream the text was written to.
        name: StreamName,
        /// The text.
        text: String,
    },
    /// Agent → client: rich output such as a rendered plot.
    Display {
        /// Originating request.
        id: RequestId,
        /// MIME type, e.g. `image/png`.
        mime: String,
        /// Raw bytes of the payload.
        #[serde(with = "serde_bytes_compat")]
        data: Vec<u8>,
    },
    /// Agent → client: an exception raised by a request.
    Error {
        /// Originating request.
        id: RequestId,
        /// Exception type name.
        name: String,
        /// Exception message.
        value: String,
        /// Formatted traceback lines.
        traceback: Vec<String>,
    },
    /// Agent → client: execution finished.
    ExecuteDone {
        /// Originating request.
        id: RequestId,
        /// Final status.
        status: ExecStatus,
        /// Wall-clock execution time in microseconds.
        duration_us: u64,
    },
    /// Client → agent: interrupt the running request, if any.
    Interrupt,
    /// Client → agent: the console shows `columns` characters a line, so
    /// printed values should fit it (R's `width` option, `COLUMNS`). No
    /// reply; an agent that cannot use it ignores it.
    SetWidth {
        /// Characters per line.
        columns: u32,
    },

    // ---- Language intelligence -------------------------------------------
    /// Client → agent: request completions at `cursor`.
    Complete {
        /// Request id.
        id: RequestId,
        /// Full document text.
        code: String,
        /// Cursor position as a UTF-8 byte offset.
        cursor: u32,
    },
    /// Agent → client: completion candidates.
    Completions {
        /// Originating request.
        id: RequestId,
        /// Range of text the accepted item replaces.
        replace: TextRange,
        /// Ranked candidates, best first.
        items: Vec<CompletionItem>,
    },
    /// Client → agent: request diagnostics for a document.
    Diagnose {
        /// Request id.
        id: RequestId,
        /// Full document text.
        code: String,
    },
    /// Agent → client: diagnostics for a document.
    Diagnostics {
        /// Originating request.
        id: RequestId,
        /// Problems found.
        items: Vec<Diagnostic>,
    },

    /// Client → agent: document the name at `cursor`. Runs no code.
    Inspect {
        /// Request id.
        id: RequestId,
        /// Full document text.
        code: String,
        /// Cursor position as a UTF-8 byte offset.
        cursor: u32,
    },
    /// Agent → client: what the name at the cursor is; `None` when there is
    /// no name there or the session does not know it.
    Inspection {
        /// Originating request.
        id: RequestId,
        /// The documentation found.
        doc: Option<Documentation>,
    },

    // ---- Data ------------------------------------------------------------
    /// Client → agent: list variables in the session namespace.
    ListVariables {
        /// Request id.
        id: RequestId,
    },
    /// Agent → client: the variable listing.
    Variables {
        /// Originating request.
        id: RequestId,
        /// Variables, sorted by name.
        items: Vec<Variable>,
    },
    /// Client → agent: stream rows `[offset, offset + len)` of a frame
    /// variable. The agent replies with [`Message::FrameChunk`] followed by
    /// one Arrow IPC frame carrying the same id.
    FetchFrame {
        /// Request id.
        id: RequestId,
        /// Variable name.
        name: String,
        /// First row.
        offset: u64,
        /// Maximum number of rows.
        len: u64,
    },
    /// Client → agent: write frame variable `name` to an Arrow IPC file at
    /// `path`, for the IDE to open as a table. The agent replies with
    /// [`Message::FrameExported`], or [`Message::Error`].
    ExportFrame {
        /// Request id.
        id: RequestId,
        /// Variable name.
        name: String,
        /// Where to write the file.
        path: String,
    },
    /// Agent → client: the frame is written.
    FrameExported {
        /// Originating request.
        id: RequestId,
        /// The file written.
        path: String,
        /// Rows written.
        rows: u64,
        /// Columns written.
        columns: u64,
    },
    /// Agent → client: code asked to look at a data frame (R's `View`); it
    /// is written to `path`, which the client opens as a table titled
    /// `name`.
    ShowFrame {
        /// The run that asked.
        id: RequestId,
        /// The title: the expression or the title given.
        name: String,
        /// The file written.
        path: String,
        /// Rows written.
        rows: u64,
        /// Columns written.
        columns: u64,
    },
    /// Agent → client: announces an Arrow payload for `id`.
    FrameChunk {
        /// Originating request.
        id: RequestId,
        /// Total rows in the frame (not just this chunk).
        total_rows: u64,
    },

    // ---- Lifecycle -------------------------------------------------------
    /// Client → agent: shut down cleanly.
    Shutdown,
}

impl Message {
    /// The request id this message refers to, if any.
    #[must_use]
    pub const fn request_id(&self) -> Option<RequestId> {
        match self {
            Self::Execute { id, .. }
            | Self::Stream { id, .. }
            | Self::Display { id, .. }
            | Self::Error { id, .. }
            | Self::ExecuteDone { id, .. }
            | Self::Complete { id, .. }
            | Self::Completions { id, .. }
            | Self::Diagnose { id, .. }
            | Self::Diagnostics { id, .. }
            | Self::Inspect { id, .. }
            | Self::Inspection { id, .. }
            | Self::ListVariables { id }
            | Self::Variables { id, .. }
            | Self::FetchFrame { id, .. }
            | Self::FrameChunk { id, .. }
            | Self::ExportFrame { id, .. }
            | Self::FrameExported { id, .. }
            | Self::ShowFrame { id, .. } => Some(*id),
            Self::Hello { .. }
            | Self::Welcome { .. }
            | Self::Interrupt
            | Self::SetWidth { .. }
            | Self::Shutdown => None,
        }
    }
}

/// Encodes `Vec<u8>` as a `MessagePack` *bin* value instead of an array of
/// integers, which is ~2x smaller and maps to `bytes` in Python.
mod serde_bytes_compat {
    use serde::{Deserializer, Serializer, de};
    use std::fmt;

    pub(super) fn serialize<S: Serializer>(data: &[u8], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_bytes(data)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        d.deserialize_byte_buf(BytesVisitor)
    }

    struct BytesVisitor;

    impl<'de> de::Visitor<'de> for BytesVisitor {
        type Value = Vec<u8>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a byte buffer")
        }

        fn visit_bytes<E: de::Error>(self, v: &[u8]) -> Result<Self::Value, E> {
            Ok(v.to_vec())
        }

        fn visit_byte_buf<E: de::Error>(self, v: Vec<u8>) -> Result<Self::Value, E> {
            Ok(v)
        }

        fn visit_seq<A: de::SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut out = Vec::with_capacity(seq.size_hint().unwrap_or(0));
            while let Some(b) = seq.next_element::<u8>()? {
                out.push(b);
            }
            Ok(out)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_range_normalizes_and_queries() {
        let r = TextRange::new(10, 4);
        assert_eq!(
            r,
            TextRange { start: 4, end: 10 },
            "reversed bounds are swapped"
        );
        assert_eq!(r.len(), 6, "length is end - start");
        assert!(!r.is_empty(), "non-empty range");
        assert!(r.contains(4), "start is inclusive");
        assert!(!r.contains(10), "end is exclusive");
        assert!(TextRange::new(3, 3).is_empty(), "equal bounds are empty");
    }

    /// Peers may send `data` as `bin` (borrowed or owned) or as an int array.
    #[test]
    fn display_bytes_accept_every_encoding() {
        #[derive(Serialize)]
        struct AsArray<'a> {
            r#type: &'a str,
            id: u64,
            mime: &'a str,
            data: Vec<u8>,
        }
        let want = Message::Display {
            id: RequestId(1),
            mime: "x".into(),
            data: vec![1, 2, 3],
        };
        let bin = rmp_serde::to_vec_named(&want).unwrap();
        let borrowed: Message = rmp_serde::from_slice(&bin).unwrap();
        assert_eq!(borrowed, want, "bin from a slice");
        let owned: Message = rmp_serde::from_read(bin.as_slice()).unwrap();
        assert_eq!(owned, want, "bin from a reader");
        let array = AsArray {
            r#type: "display",
            id: 1,
            mime: "x",
            data: vec![1, 2, 3],
        };
        let decoded: Message =
            rmp_serde::from_slice(&rmp_serde::to_vec_named(&array).unwrap()).unwrap();
        assert_eq!(decoded, want, "int array");
    }

    #[test]
    fn display_bytes_reject_other_types() {
        #[derive(Serialize)]
        struct Wrong<'a> {
            r#type: &'a str,
            id: u64,
            mime: &'a str,
            data: bool,
        }
        let bytes = rmp_serde::to_vec_named(&Wrong {
            r#type: "display",
            id: 1,
            mime: "x",
            data: true,
        })
        .unwrap();
        let err = rmp_serde::from_slice::<Message>(&bytes).unwrap_err();
        assert!(
            err.to_string().contains("byte buffer"),
            "descriptive error: {err}"
        );
    }

    /// A newer agent's capabilities do not break the handshake.
    #[test]
    fn unknown_capabilities_are_kept_apart() {
        #[derive(Serialize)]
        struct Welcome<'a> {
            r#type: &'a str,
            protocol_version: u8,
            agent: AgentInfo,
            capabilities: Vec<&'a str>,
        }
        let bytes = rmp_serde::to_vec_named(&Welcome {
            r#type: "welcome",
            protocol_version: 1,
            agent: AgentInfo {
                language: "r".into(),
                language_version: "4.5.1".into(),
                agent_version: "0.1.0".into(),
                pid: None,
            },
            capabilities: vec!["execute", "teleport", "interrupt_signal"],
        })
        .unwrap();
        let Message::Welcome { capabilities, .. } = rmp_serde::from_slice(&bytes).unwrap() else {
            panic!("a welcome");
        };
        assert_eq!(
            capabilities,
            [
                Capability::Execute,
                Capability::Unknown,
                Capability::InterruptSignal
            ],
            "unknown names decode as Unknown"
        );
    }

    #[test]
    fn request_id_is_extracted() {
        let id = RequestId(7);
        let msgs = [
            Message::Execute {
                id,
                code: "1".into(),
                silent: false,
                file: None,
                line: 0,
            },
            Message::ListVariables { id },
            Message::ExportFrame {
                id,
                name: "df".into(),
                path: "df.arrow".into(),
            },
            Message::FrameChunk { id, total_rows: 1 },
        ];
        for m in msgs {
            assert_eq!(m.request_id(), Some(id), "{m:?} carries an id");
        }
        assert_eq!(Message::Interrupt.request_id(), None, "interrupt has no id");
        assert_eq!(Message::Shutdown.request_id(), None, "shutdown has no id");
    }
}
