// SPDX-License-Identifier: Apache-2.0
//! # DataWorks Engine Protocol (DWP)
//!
//! DWP is the wire protocol between the DataWorks IDE and *language agents*:
//! small programs that run inside a pixi environment (Python first, then R)
//! and execute code, answer completion and inspection requests, and stream
//! dataframes back to the IDE.
//!
//! The protocol is deliberately tiny:
//!
//! * A [`frame`] is a fixed 8-byte header followed by a payload.
//! * Control payloads are [`Message`]s encoded as `MessagePack`.
//! * Bulk tabular payloads are Arrow IPC streams, correlated to the control
//!   message that announced them by [`RequestId`].
//!
//! This crate is *sans-IO*: it never touches sockets. Transports (Unix
//! sockets, Windows named pipes) feed bytes into a [`FrameDecoder`] and write
//! the output of [`encode_message`] / [`encode_arrow`].
//!
//! See `docs/protocol.md` in the repository for the normative specification.
#![forbid(unsafe_code)]

pub mod frame;
pub mod message;

pub use frame::{
    Frame, FrameDecoder, FrameError, FrameKind, HEADER_LEN, MAGIC, MAX_PAYLOAD_LEN, encode_arrow,
    encode_message,
};
pub use message::{
    AgentInfo, Capability, ClientInfo, CompletionItem, CompletionKind, Diagnostic, DocItem,
    DocSection, Documentation, ExecStatus, Message, RequestId, Severity, StreamName, TextRange,
    Variable,
};

/// The protocol version spoken by this crate. Bumped on any incompatible
/// change to framing or message schemas; peers refuse mismatched majors.
pub const PROTOCOL_VERSION: u8 = 1;
