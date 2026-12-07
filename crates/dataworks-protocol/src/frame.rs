// SPDX-License-Identifier: Apache-2.0
//! Length-prefixed framing.
//!
//! ```text
//! 0      2         3        4                8
//! +------+---------+--------+----------------+-----------------+
//! | "DW" | version | kind   | payload length | payload ...     |
//! |  2B  |   u8    |  u8    |   u32 LE       | `length` bytes  |
//! +------+---------+--------+----------------+-----------------+
//! ```
//!
//! [`FrameKind::Message`] payloads are `MessagePack`-encoded [`Message`]s.
//! [`FrameKind::Arrow`] payloads are an 8-byte little-endian [`RequestId`]
//! followed by an Arrow IPC *stream*.

use bytes::{Buf, BufMut, Bytes, BytesMut};

use crate::PROTOCOL_VERSION;
use crate::message::{Message, RequestId};

/// Frame magic bytes.
pub const MAGIC: [u8; 2] = *b"DW";

/// Size of the fixed frame header in bytes.
pub const HEADER_LEN: usize = 8;

/// Largest payload a peer may send (256 MiB). Larger frames are rejected
/// before any allocation, so a misbehaving agent cannot exhaust memory.
pub const MAX_PAYLOAD_LEN: u32 = 256 * 1024 * 1024;

/// What a frame's payload contains.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum FrameKind {
    /// A `MessagePack` control [`Message`].
    Message = 0,
    /// A request id followed by an Arrow IPC stream.
    Arrow = 1,
}

impl TryFrom<u8> for FrameKind {
    type Error = FrameError;

    fn try_from(v: u8) -> Result<Self, FrameError> {
        match v {
            0 => Ok(Self::Message),
            1 => Ok(Self::Arrow),
            other => Err(FrameError::UnknownKind(other)),
        }
    }
}

/// A fully decoded frame.
#[derive(Debug, Clone, PartialEq)]
pub enum Frame {
    /// A control message.
    Message(Message),
    /// An Arrow IPC stream answering request `id`.
    Arrow {
        /// The request this payload answers.
        id: RequestId,
        /// Raw Arrow IPC stream bytes (zero-copy slice of the read buffer).
        ipc: Bytes,
    },
    /// Bytes between frames that are not a frame: text a process wrote to
    /// the channel outside the protocol, such as a child process the agent
    /// started, which inherits its standard output.
    Stray(Bytes),
}

/// Errors produced while encoding or decoding frames.
#[derive(Debug, thiserror::Error)]
pub enum FrameError {
    /// The stream does not start with [`MAGIC`]; the peer is not speaking DWP.
    #[error("bad frame magic {0:?}")]
    BadMagic([u8; 2]),
    /// The peer speaks a different protocol version.
    #[error("unsupported protocol version {0} (expected {PROTOCOL_VERSION})")]
    UnsupportedVersion(u8),
    /// Unknown [`FrameKind`] discriminant.
    #[error("unknown frame kind {0}")]
    UnknownKind(u8),
    /// Payload exceeds [`MAX_PAYLOAD_LEN`].
    #[error("frame payload of {0} bytes exceeds the {MAX_PAYLOAD_LEN} byte limit")]
    TooLarge(u64),
    /// An Arrow frame is too short to hold its request id.
    #[error("arrow frame is missing its request id")]
    TruncatedArrow,
    /// The control payload is not a valid message.
    #[error("invalid message payload: {0}")]
    Decode(#[from] rmp_serde::decode::Error),
    /// The message could not be encoded.
    #[error("could not encode message: {0}")]
    Encode(#[from] rmp_serde::encode::Error),
}

fn header(kind: FrameKind, len: usize) -> Result<[u8; HEADER_LEN], FrameError> {
    let len = u32::try_from(len)
        .ok()
        .filter(|l| *l <= MAX_PAYLOAD_LEN)
        .ok_or(FrameError::TooLarge(len as u64))?;
    let mut h = [0_u8; HEADER_LEN];
    let mut w = &mut h[..];
    w.put_slice(&MAGIC);
    w.put_u8(PROTOCOL_VERSION);
    w.put_u8(kind as u8);
    w.put_u32_le(len);
    Ok(h)
}

/// Encodes a control message as a complete frame.
///
/// # Errors
///
/// Returns [`FrameError::Encode`] if serialization fails, or
/// [`FrameError::TooLarge`] if the encoded message exceeds
/// [`MAX_PAYLOAD_LEN`].
pub fn encode_message(msg: &Message) -> Result<Bytes, FrameError> {
    let payload = rmp_serde::to_vec_named(msg)?;
    let mut out = BytesMut::with_capacity(HEADER_LEN + payload.len());
    out.put_slice(&header(FrameKind::Message, payload.len())?);
    out.put_slice(&payload);
    Ok(out.freeze())
}

/// Encodes an Arrow IPC stream answering request `id` as a complete frame.
///
/// # Errors
///
/// Returns [`FrameError::TooLarge`] if the payload exceeds
/// [`MAX_PAYLOAD_LEN`].
pub fn encode_arrow(id: RequestId, ipc: &[u8]) -> Result<Bytes, FrameError> {
    let len = ipc.len().saturating_add(8);
    let mut out = BytesMut::with_capacity(HEADER_LEN + len);
    out.put_slice(&header(FrameKind::Arrow, len)?);
    out.put_u64_le(id.0);
    out.put_slice(ipc);
    Ok(out.freeze())
}

/// Incremental, allocation-conscious frame decoder.
///
/// Feed it arbitrary byte chunks with [`FrameDecoder::extend`] and pull
/// complete frames with [`FrameDecoder::next_frame`].
///
/// Until the first frame decodes, anything but a frame is an error: the
/// peer does not speak this protocol (or this version of it). After that,
/// bytes that cannot start a frame come out as [`Frame::Stray`] and decoding
/// picks up at the next frame header. A payload that does not decode is
/// always an error, fatal for the connection.
#[derive(Debug, Default)]
pub struct FrameDecoder {
    buf: BytesMut,
    /// A frame has decoded: the peer speaks the protocol.
    synced: bool,
}

/// Whether `bytes` can be the start of a frame header: as many of its bytes
/// as there are agree with one.
fn could_start_frame(bytes: &[u8]) -> bool {
    let fits = |i: usize, ok: &dyn Fn(u8) -> bool| bytes.get(i).is_none_or(|b| ok(*b));
    fits(0, &|b| b == MAGIC[0])
        && fits(1, &|b| b == MAGIC[1])
        && fits(2, &|b| b == PROTOCOL_VERSION)
        && fits(3, &|b| FrameKind::try_from(b).is_ok())
        && bytes
            .get(4..HEADER_LEN)
            .is_none_or(|l| u32::from_le_bytes([l[0], l[1], l[2], l[3]]) <= MAX_PAYLOAD_LEN)
}

impl FrameDecoder {
    /// Creates an empty decoder.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends bytes read from the transport.
    pub fn extend(&mut self, bytes: &[u8]) {
        self.buf.extend_from_slice(bytes);
    }

    /// Number of buffered bytes not yet decoded.
    #[must_use]
    pub fn buffered(&self) -> usize {
        self.buf.len()
    }

    /// Decodes the next complete frame, if one is buffered.
    ///
    /// # Errors
    ///
    /// Returns an error if the header is malformed, the payload is too large,
    /// or a control payload fails to decode.
    pub fn next_frame(&mut self) -> Result<Option<Frame>, FrameError> {
        if self.synced && !self.buf.is_empty() && !could_start_frame(&self.buf) {
            // Up to where a frame could start, or the end.
            let end = (1..self.buf.len())
                .find(|&i| could_start_frame(&self.buf[i..]))
                .unwrap_or(self.buf.len());
            return Ok(Some(Frame::Stray(self.buf.split_to(end).freeze())));
        }
        let frame = self.decode()?;
        self.synced |= frame.is_some();
        Ok(frame)
    }

    fn decode(&mut self) -> Result<Option<Frame>, FrameError> {
        let Some(h) = self.buf.get(..HEADER_LEN) else {
            return Ok(None);
        };
        let mut h = h;
        let magic = [h.get_u8(), h.get_u8()];
        if magic != MAGIC {
            return Err(FrameError::BadMagic(magic));
        }
        let version = h.get_u8();
        if version != PROTOCOL_VERSION {
            return Err(FrameError::UnsupportedVersion(version));
        }
        let kind = FrameKind::try_from(h.get_u8())?;
        let len = h.get_u32_le();
        if len > MAX_PAYLOAD_LEN {
            return Err(FrameError::TooLarge(u64::from(len)));
        }
        let total = HEADER_LEN + len as usize;
        if self.buf.len() < total {
            return Ok(None);
        }
        let mut frame = self.buf.split_to(total);
        frame.advance(HEADER_LEN);
        let payload = frame.freeze();
        match kind {
            FrameKind::Message => Ok(Some(Frame::Message(rmp_serde::from_slice(&payload)?))),
            FrameKind::Arrow => {
                if payload.len() < 8 {
                    return Err(FrameError::TruncatedArrow);
                }
                let mut p = payload;
                let id = RequestId(p.get_u64_le());
                Ok(Some(Frame::Arrow { id, ipc: p }))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::message::{
        AgentInfo, Capability, ClientInfo, CompletionItem, CompletionKind, Diagnostic, ExecStatus,
        Severity, StreamName, TextRange, Variable,
    };
    use proptest::prelude::*;

    #[allow(clippy::too_many_lines, reason = "one sample per message variant")]
    fn samples() -> Vec<Message> {
        let id = RequestId(42);
        vec![
            Message::Hello {
                protocol_version: PROTOCOL_VERSION,
                client: ClientInfo {
                    name: "dataworks".into(),
                    version: "0.1.0".into(),
                },
                capabilities: vec![Capability::Execute, Capability::ArrowFrames],
            },
            Message::Welcome {
                protocol_version: PROTOCOL_VERSION,
                agent: AgentInfo {
                    language: "python".into(),
                    language_version: "3.13.1".into(),
                    agent_version: "0.1.0".into(),
                    pid: Some(4242),
                },
                capabilities: vec![Capability::Complete, Capability::Diagnostics],
            },
            Message::Execute {
                id,
                code: "import polars as pl".into(),
                silent: false,
                file: Some("analysis/fares.py".into()),
                line: 12,
            },
            Message::FrameExported {
                id,
                path: "df.arrow".into(),
                rows: 3,
                columns: 2,
            },
            Message::Stream {
                id,
                name: StreamName::Stderr,
                text: "warn\n".into(),
            },
            Message::Display {
                id,
                mime: "image/png".into(),
                data: vec![0x89, b'P', b'N', b'G'],
            },
            Message::Error {
                id,
                name: "ValueError".into(),
                value: "bad".into(),
                traceback: vec!["line 1".into()],
            },
            Message::ExecuteDone {
                id,
                status: ExecStatus::Interrupted,
                duration_us: 12,
            },
            Message::Interrupt,
            Message::Complete {
                id,
                code: "df.".into(),
                cursor: 3,
            },
            Message::Completions {
                id,
                replace: TextRange::new(3, 3),
                items: vec![CompletionItem {
                    label: "fare_amount".into(),
                    kind: CompletionKind::Column,
                    detail: Some("f64".into()),
                    insert_text: None,
                }],
            },
            Message::Diagnose {
                id,
                code: "x = ".into(),
            },
            Message::Diagnostics {
                id,
                items: vec![Diagnostic {
                    range: TextRange::new(0, 4),
                    severity: Severity::Error,
                    message: "invalid syntax".into(),
                    code: Some("E999".into()),
                }],
            },
            Message::Inspect {
                id,
                code: "mean(x)".into(),
                cursor: 2,
            },
            Message::Inspection {
                id,
                doc: Some(crate::Documentation {
                    name: "mean".into(),
                    range: TextRange::new(0, 4),
                    definition: "mean(x, ...)".into(),
                    source: Some("base".into()),
                    summary: "Arithmetic Mean".into(),
                    sections: vec![crate::DocSection {
                        title: "Arguments".into(),
                        text: String::new(),
                        items: vec![crate::DocItem {
                            name: "x".into(),
                            text: "An R object.".into(),
                        }],
                    }],
                }),
            },
            Message::Inspection { id, doc: None },
            Message::SetWidth { columns: 100 },
            Message::ListVariables { id },
            Message::Variables {
                id,
                items: vec![Variable {
                    name: "df".into(),
                    type_name: "polars.DataFrame".into(),
                    summary: "10 × 3".into(),
                    shape: vec![10, 3],
                    is_frame: true,
                }],
            },
            Message::FetchFrame {
                id,
                name: "df".into(),
                offset: 0,
                len: 100,
            },
            Message::ShowFrame {
                id,
                name: "trips".into(),
                path: "/tmp/trips.arrow".into(),
                rows: 3,
                columns: 2,
            },
            Message::FrameChunk { id, total_rows: 10 },
            Message::Shutdown,
        ]
    }

    #[test]
    fn every_message_round_trips() {
        let mut dec = FrameDecoder::new();
        for msg in samples() {
            dec.extend(&encode_message(&msg).unwrap());
            assert_eq!(
                dec.next_frame().unwrap(),
                Some(Frame::Message(msg)),
                "round trip"
            );
        }
        assert_eq!(dec.buffered(), 0, "decoder drained");
    }

    fn message() -> Bytes {
        encode_message(&Message::Interrupt).unwrap()
    }

    /// Everything `dec` has decoded so far, strays as text.
    fn drain(dec: &mut FrameDecoder) -> Vec<String> {
        let mut out = Vec::new();
        while let Some(f) = dec.next_frame().unwrap() {
            out.push(match f {
                Frame::Stray(b) => String::from_utf8_lossy(&b).into_owned(),
                Frame::Message(m) => format!("{m:?}"),
                Frame::Arrow { .. } => "arrow".to_owned(),
            });
        }
        out
    }

    #[test]
    fn text_between_frames_comes_out_as_strays() {
        let mut dec = FrameDecoder::new();
        dec.extend(b"not a frame");
        assert!(
            dec.next_frame().is_err(),
            "before the first frame: an error"
        );

        let mut dec = FrameDecoder::new();
        let mut bytes = message().to_vec();
        bytes.extend(b"hello DWARF\n");
        bytes.extend(message());
        dec.extend(&bytes);
        assert_eq!(drain(&mut dec), ["Interrupt", "hello DWARF\n", "Interrupt"]);
        assert_eq!(dec.buffered(), 0, "drained");

        // Text ending in what could start a frame waits for more bytes.
        dec.extend(b"abcD");
        assert_eq!(drain(&mut dec), ["abc"]);
        assert_eq!(dec.buffered(), 1, "the D waits");
        dec.extend(b"x");
        assert_eq!(drain(&mut dec), ["Dx"], "it was text");
        dec.extend(b"D");
        dec.extend(&message());
        assert_eq!(drain(&mut dec), ["D", "Interrupt"], "then a frame");

        // A header that cannot be one: an unknown kind, a huge length.
        let mut bad = b"DW\x01\x07".to_vec();
        bad.extend(b"DW\x01\x00\xff\xff\xff\xff");
        dec.extend(&bad);
        let text: usize = drain(&mut dec).iter().map(|s| s.chars().count()).sum();
        assert_eq!((text, dec.buffered()), (bad.len(), 0), "all text");
    }

    #[test]
    fn limits_are_exact() {
        assert_eq!(MAX_PAYLOAD_LEN, 1 << 28, "256 MiB");
        // A header announcing exactly the maximum is valid: wait for the payload.
        let mut dec = FrameDecoder::new();
        dec.extend(&header(FrameKind::Message, MAX_PAYLOAD_LEN as usize).unwrap());
        assert!(dec.next_frame().unwrap().is_none(), "max size accepted");
        assert_eq!(dec.buffered(), HEADER_LEN, "header stays buffered");
        // An Arrow frame with an empty IPC body is exactly 8 payload bytes.
        let mut dec = FrameDecoder::new();
        dec.extend(&encode_arrow(RequestId(5), b"").unwrap());
        assert_eq!(
            dec.next_frame().unwrap(),
            Some(Frame::Arrow {
                id: RequestId(5),
                ipc: Bytes::new()
            }),
            "empty arrow body"
        );
    }

    #[test]
    fn display_data_is_encoded_as_bin() {
        let msg = Message::Display {
            id: RequestId(1),
            mime: "x".into(),
            data: vec![7; 64],
        };
        let bytes = encode_message(&msg).unwrap();
        // 64 bytes as `bin8` costs 66 bytes; as an int array it would cost 66+.
        assert!(
            bytes.len() < HEADER_LEN + 100,
            "bin encoding is compact: {}",
            bytes.len()
        );
    }

    #[test]
    fn arrow_frames_carry_their_request_id() {
        let mut dec = FrameDecoder::new();
        dec.extend(&encode_arrow(RequestId(9), b"ARROW1").unwrap());
        let frame = dec.next_frame().unwrap().unwrap();
        assert_eq!(
            frame,
            Frame::Arrow {
                id: RequestId(9),
                ipc: Bytes::from_static(b"ARROW1")
            },
            "arrow payload decoded"
        );
    }

    #[test]
    fn partial_input_waits_for_more_bytes() {
        let bytes = encode_message(&Message::Shutdown).unwrap();
        let mut dec = FrameDecoder::new();
        for (i, b) in bytes.iter().enumerate() {
            assert!(
                dec.next_frame().unwrap().is_none(),
                "incomplete at byte {i}"
            );
            dec.extend(&[*b]);
        }
        assert_eq!(
            dec.next_frame().unwrap(),
            Some(Frame::Message(Message::Shutdown)),
            "complete"
        );
    }

    #[test]
    fn rejects_bad_headers() {
        let mut dec = FrameDecoder::new();
        dec.extend(b"XX\x01\x00\x00\x00\x00\x00");
        assert!(
            matches!(dec.next_frame(), Err(FrameError::BadMagic(_))),
            "bad magic"
        );

        let mut dec = FrameDecoder::new();
        dec.extend(b"DW\x63\x00\x00\x00\x00\x00");
        assert!(
            matches!(dec.next_frame(), Err(FrameError::UnsupportedVersion(0x63))),
            "bad version"
        );

        let mut dec = FrameDecoder::new();
        dec.extend(b"DW\x01\x07\x00\x00\x00\x00");
        assert!(
            matches!(dec.next_frame(), Err(FrameError::UnknownKind(7))),
            "bad kind"
        );

        let mut dec = FrameDecoder::new();
        dec.extend(b"DW\x01\x00\xff\xff\xff\xff");
        assert!(
            matches!(dec.next_frame(), Err(FrameError::TooLarge(_))),
            "too large"
        );

        let mut dec = FrameDecoder::new();
        dec.extend(b"DW\x01\x01\x03\x00\x00\x00abc");
        assert!(
            matches!(dec.next_frame(), Err(FrameError::TruncatedArrow)),
            "short arrow"
        );

        let mut dec = FrameDecoder::new();
        dec.extend(b"DW\x01\x00\x01\x00\x00\x00\xc1");
        assert!(
            matches!(dec.next_frame(), Err(FrameError::Decode(_))),
            "garbage payload"
        );
    }

    #[test]
    fn oversized_payloads_are_refused_when_encoding() {
        assert!(
            matches!(
                header(FrameKind::Arrow, usize::MAX),
                Err(FrameError::TooLarge(_))
            ),
            "usize::MAX refused"
        );
        let err = header(FrameKind::Arrow, MAX_PAYLOAD_LEN as usize + 1).unwrap_err();
        assert!(
            err.to_string().contains("exceeds"),
            "error is descriptive: {err}"
        );
    }

    proptest! {
        #[test]
        fn arbitrary_chunking_decodes_identically(
            code in ".{0,200}",
            ipc in proptest::collection::vec(any::<u8>(), 0..512),
            cuts in proptest::collection::vec(1_usize..17, 1..64),
        ) {
            let id = RequestId(3);
            let mut stream = encode_message(&Message::Execute { id, code: code.clone(), silent: true, file: None, line: 0 }).unwrap().to_vec();
            stream.extend_from_slice(&encode_arrow(id, &ipc).unwrap());

            let mut dec = FrameDecoder::new();
            let mut frames = Vec::new();
            let mut rest = &stream[..];
            let mut cut = cuts.iter().cycle();
            while !rest.is_empty() {
                let n = (*cut.next().unwrap()).min(rest.len());
                dec.extend(&rest[..n]);
                rest = &rest[n..];
                while let Some(f) = dec.next_frame().unwrap() {
                    frames.push(f);
                }
            }
            prop_assert_eq!(frames, vec![
                Frame::Message(Message::Execute { id, code, silent: true, file: None, line: 0 }),
                Frame::Arrow { id, ipc: Bytes::from(ipc) },
            ]);
        }

        #[test]
        fn decoder_never_panics_on_garbage(data in proptest::collection::vec(any::<u8>(), 0..256)) {
            let mut dec = FrameDecoder::new();
            dec.extend(&data);
            let _result = dec.next_frame();
        }
    }
}
