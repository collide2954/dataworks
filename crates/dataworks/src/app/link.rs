// SPDX-License-Identifier: Apache-2.0
//! The connection to a language agent. Frames go over the agent's standard
//! input and output, or over a TCP connection the agent opens to the IDE on
//! the loopback interface: the R agent's, since Windows opens R's standard
//! output in text mode, which would corrupt frames. Over TCP, what the
//! agent's process prints (a child process's output) is plain text.

use std::net::Ipv4Addr;
use std::process::Stdio;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite};
use tokio::net::{TcpListener, TcpStream};
use tokio::process::{Child, ChildStdout};

use super::run::{RunSpec, command};

/// Where the agent connects: `127.0.0.1:PORT`.
pub(crate) const ADDRESS_VAR: &str = "DATAWORKS_DWP_ADDRESS";
/// What the agent sends first, then a line break, so that only the agent
/// started is taken for it.
pub(crate) const TOKEN_VAR: &str = "DATAWORKS_DWP_TOKEN";
/// How long the agent may take to connect: R starts in about a second.
const PATIENCE: Duration = Duration::from_secs(60);
/// How long a connection may take to say its token.
const TOKEN_PATIENCE: Duration = Duration::from_secs(10);

/// Reading and writing frames, and the agent's plain text.
pub(crate) struct Link {
    pub reader: Box<dyn AsyncRead + Unpin + Send>,
    pub writer: Box<dyn AsyncWrite + Unpin + Send>,
    /// What the agent's process prints, when frames go over TCP.
    pub text: Option<ChildStdout>,
}

/// Starts the agent of `spec` and connects to it: over TCP when `tcp`,
/// else over its standard input and output.
///
/// # Errors
///
/// Fails when the agent cannot start, or ends or waits too long before
/// it connects.
pub(crate) async fn open(spec: &RunSpec, tcp: bool) -> Result<(Child, Link), String> {
    let mut cmd = command(spec);
    cmd.stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let started = |e: std::io::Error| format!("{}: {e}", spec.program.display());
    if !tcp {
        let mut child = cmd.stdin(Stdio::piped()).spawn().map_err(started)?;
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            return Err("the agent's pipes are not open".to_owned());
        };
        let link = Link {
            reader: Box::new(stdout),
            writer: Box::new(stdin),
            text: None,
        };
        return Ok((child, link));
    }
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .map_err(|e| format!("could not listen for the agent: {e}"))?;
    let address = listener.local_addr().map_err(|e| e.to_string())?;
    let token = token();
    let mut child = cmd
        .stdin(Stdio::null())
        .env(ADDRESS_VAR, address.to_string())
        .env(TOKEN_VAR, &token)
        .spawn()
        .map_err(started)?;
    let stream = tokio::select! {
        stream = accept(&listener, &token) => stream?,
        status = child.wait() => {
            let why = early_end(&mut child).await;
            let status = status.map_or_else(|e| e.to_string(), |s| s.to_string());
            return Err(format!("the agent ended before it connected ({status}){why}"));
        }
        () = tokio::time::sleep(PATIENCE) => {
            return Err("the agent did not connect in time".to_owned());
        }
    };
    let (reader, writer) = stream.into_split();
    let link = Link {
        reader: Box::new(reader),
        writer: Box::new(writer),
        text: child.stdout.take(),
    };
    Ok((child, link))
}

/// The first connection that says `token`.
async fn accept(listener: &TcpListener, token: &str) -> Result<TcpStream, String> {
    loop {
        let (mut stream, _) = listener.accept().await.map_err(|e| e.to_string())?;
        let mut said = vec![0_u8; token.len() + 1];
        let read = tokio::time::timeout(TOKEN_PATIENCE, stream.read_exact(&mut said)).await;
        if matches!(read, Ok(Ok(_)))
            && said[..token.len()] == *token.as_bytes()
            && said[token.len()] == b'\n'
        {
            return Ok(stream);
        }
    }
}

/// What the agent wrote to standard error before it ended, after a colon.
async fn early_end(child: &mut Child) -> String {
    let mut text = String::new();
    if let Some(mut stderr) = child.stderr.take() {
        let _read = stderr.read_to_string(&mut text).await;
    }
    let text = text.trim();
    if text.is_empty() {
        String::new()
    } else {
        format!(": {text}")
    }
}

/// A token no other process can guess: 128 bits from the standard
/// library's randomly keyed hasher.
fn token() -> String {
    use std::hash::{BuildHasher, RandomState};
    let a = RandomState::new().hash_one(std::process::id());
    let b = RandomState::new().hash_one(std::time::SystemTime::now());
    format!("{a:016x}{b:016x}")
}

/// Reads what the agent's process printed into `buf`; `None` at its end.
/// Waits forever when there is no such text.
pub(crate) async fn read_text(text: &mut Option<ChildStdout>, buf: &mut [u8]) -> Option<usize> {
    match text {
        Some(t) => match t.read(buf).await {
            Ok(n) if n > 0 => Some(n),
            _ => None,
        },
        None => std::future::pending().await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_differ() {
        let (a, b) = (token(), token());
        assert_eq!(a.len(), 32, "128 bits in hex");
        assert_ne!(a, b, "a new one each time");
    }

    #[tokio::test]
    async fn takes_only_the_connection_that_says_the_token() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        let client = tokio::spawn(async move {
            use tokio::io::AsyncWriteExt;
            let mut stranger = TcpStream::connect(address).await.unwrap();
            stranger.write_all(b"public\n").await.unwrap();
            let mut agent = TcpStream::connect(address).await.unwrap();
            agent.write_all(b"secret\nafter").await.unwrap();
            (stranger, agent)
        });
        let mut stream = accept(&listener, "secret").await.unwrap();
        let mut after = [0_u8; 5];
        stream.read_exact(&mut after).await.unwrap();
        assert_eq!(&after, b"after", "the token is read, the rest left");
        drop(client.await.unwrap());
    }
}
