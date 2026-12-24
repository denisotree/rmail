//! What the bridge and the running app say to each other on a connection of
//! their own for each tool call: lines of JSON, and the bytes of files,
//! which never go through JSON. The bridge asks first, and the app has the
//! last word. In between, neither side sends a file before the other says to
//! go ahead, so a refusal is never lost behind bytes nobody reads.

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Map, Value};
use std::{io, time::Duration};
use tokio::io::{
    AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader, ReadHalf,
    WriteHalf,
};

/// Raised whenever what the two say changes incompatibly.
pub(crate) const PROTOCOL: u32 = 2;
/// Larger than any request the tools take. A draft at every limit
/// `super::tools` sets, written in the characters JSON takes most bytes
/// for, comes to about 1.2 MB.
pub(crate) const MAX_REQUEST: u64 = 2 * 1024 * 1024;
/// Larger than any answer the tools give.
pub(crate) const MAX_RESPONSE: u64 = 4 * 1024 * 1024;
/// How long a file's bytes may stand still before the transfer is given up.
const STALLED: Duration = Duration::from_secs(30);
const CHUNK: usize = 64 * 1024;

/// One tool call.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Request {
    pub protocol: u32,
    /// The bridge's version. A running app can be older than the copy on disk.
    pub version: String,
    /// The name the agent's app gave itself.
    pub agent: String,
    pub tool: String,
    #[serde(default)]
    pub arguments: Map<String, Value>,
    /// Files the bridge has open and sends once the app asks for them, in
    /// this order. Their paths stay with the bridge.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<OfferedFile>,
}

/// A file the agent attaches, before its bytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct OfferedFile {
    pub name: String,
    pub size: u64,
}

/// What the app wants of the bridge before it can answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Ask {
    /// Go ahead with the offered files.
    SendFiles,
    /// Where a file by this name would go. Answered with a [`Target`].
    NameTarget { name: String },
    /// Get ready for a file of this many bytes. Answered with a
    /// [`Outcome`], then once more after the bytes.
    TakeFile { size: u64 },
}

/// Where the bridge would save a file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Target {
    /// The folder's own path, with no symbolic link in it.
    pub folder: String,
    pub name: String,
}

/// Whether the bridge could do its part.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Outcome {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// A tool's result, or a step on the way to it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Response {
    pub protocol: u32,
    pub version: String,
    /// What the agent reads.
    pub text: String,
    /// The same as data, for agents that read structured results.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub structured: Option<Value>,
    #[serde(default)]
    pub is_error: bool,
    /// Set on a step, which the bridge carries out. The result has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask: Option<Ask>,
}

impl Response {
    pub(crate) fn ok(text: String, structured: Option<Value>) -> Self {
        Self {
            protocol: PROTOCOL,
            version: env!("CARGO_PKG_VERSION").to_owned(),
            text,
            structured,
            is_error: false,
            ask: None,
        }
    }

    pub(crate) fn error(text: impl Into<String>) -> Self {
        Self {
            is_error: true,
            ..Self::ok(text.into(), None)
        }
    }

    pub(crate) fn ask(ask: Ask) -> Self {
        Self {
            ask: Some(ask),
            ..Self::ok(String::new(), None)
        }
    }
}

pub(crate) trait Stream: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Stream for T {}

/// One side of a connection. A single buffer reads it all, so bytes that
/// arrive along with a line are kept for whoever reads next.
pub(crate) struct Channel {
    reader: BufReader<ReadHalf<Box<dyn Stream>>>,
    writer: WriteHalf<Box<dyn Stream>>,
    stalled: Duration,
}

fn broken(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.to_owned())
}

impl Channel {
    pub(crate) fn new(stream: impl Stream + 'static) -> Self {
        let (reader, writer) = tokio::io::split(Box::new(stream) as Box<dyn Stream>);
        Self {
            reader: BufReader::new(reader),
            writer,
            stalled: STALLED,
        }
    }

    #[cfg(test)]
    pub(crate) fn giving_up_after(mut self, stalled: Duration) -> Self {
        self.stalled = stalled;
        self
    }

    /// Reads one line of JSON of at most `limit` bytes.
    pub(crate) async fn read_line<T: DeserializeOwned>(&mut self, limit: u64) -> io::Result<T> {
        let mut line = Vec::new();
        (&mut self.reader)
            .take(limit)
            .read_until(b'\n', &mut line)
            .await?;
        if line.last() != Some(&b'\n') {
            return Err(broken("the message ended early or was too long"));
        }
        serde_json::from_slice(&line)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
    }

    /// Writes `value` as one line of JSON.
    pub(crate) async fn write_line(&mut self, value: &impl Serialize) -> io::Result<()> {
        let mut line = serde_json::to_vec(value)?;
        line.push(b'\n');
        self.writer.write_all(&line).await?;
        self.writer.flush().await
    }

    /// Sends exactly `size` bytes of `file`.
    pub(crate) async fn send_file(
        &mut self,
        file: &mut (impl AsyncRead + Unpin),
        size: u64,
    ) -> io::Result<()> {
        let mut left = size;
        let mut chunk = vec![0; CHUNK];
        while left > 0 {
            let most = usize::try_from(left).unwrap_or(CHUNK).min(CHUNK);
            let read = file.read(&mut chunk[..most]).await?;
            if read == 0 {
                return Err(broken("the file got shorter while it was read"));
            }
            self.in_time_write(&chunk[..read]).await?;
            left -= read as u64;
        }
        self.writer.flush().await
    }

    async fn in_time_write(&mut self, bytes: &[u8]) -> io::Result<()> {
        tokio::time::timeout(self.stalled, self.writer.write_all(bytes))
            .await
            .unwrap_or_else(|_| Err(io::ErrorKind::TimedOut.into()))
    }

    /// Takes exactly `size` bytes into `file`.
    pub(crate) async fn take_file(
        &mut self,
        file: &mut (impl AsyncWrite + Unpin),
        size: u64,
    ) -> io::Result<()> {
        let mut left = size;
        while left > 0 {
            let bytes = tokio::time::timeout(self.stalled, self.reader.fill_buf())
                .await
                .map_err(|_| io::Error::from(io::ErrorKind::TimedOut))??;
            if bytes.is_empty() {
                return Err(broken("the file ended early"));
            }
            let taken = usize::try_from(left).unwrap_or(usize::MAX).min(bytes.len());
            file.write_all(&bytes[..taken]).await?;
            self.reader.consume(taken);
            left -= taken as u64;
        }
        file.flush().await
    }

    /// Waits until the other side goes away, or says something out of turn.
    pub(crate) async fn gone(&mut self) {
        let _ = self.reader.fill_buf().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair() -> (Channel, Channel) {
        let (one, other) = tokio::io::duplex(1024);
        (Channel::new(one), Channel::new(other))
    }

    #[tokio::test]
    async fn requests_and_answers_are_single_lines_of_json() {
        let request = Request {
            protocol: PROTOCOL,
            version: "1.2.3".into(),
            agent: "Test agent".into(),
            tool: "read_message".into(),
            arguments: serde_json::json!({ "message_id": 7, "text": "two\nlines" })
                .as_object()
                .unwrap()
                .clone(),
            files: vec![OfferedFile {
                name: "a\nb.txt".into(),
                size: 3,
            }],
        };
        let wire = serde_json::to_vec(&request).unwrap();
        assert!(!wire.contains(&b'\n'));
        let (mut bridge, mut app) = pair();
        bridge.write_line(&request).await.unwrap();
        let read: Request = app.read_line(MAX_REQUEST).await.unwrap();
        assert_eq!(read, request);

        // Past the limit, or without its newline, a message is refused.
        bridge.write_line(&request).await.unwrap();
        assert!(app.read_line::<Request>(10).await.is_err());
        let (mut bridge, mut app) = pair();
        bridge.writer.write_all(&wire).await.unwrap();
        drop(bridge);
        assert!(app.read_line::<Request>(MAX_REQUEST).await.is_err());

        let (mut bridge, mut app) = pair();
        app.write_line(&Response::error("Agent access is off."))
            .await
            .unwrap();
        let read: Response = bridge.read_line(MAX_RESPONSE).await.unwrap();
        assert!(read.is_error && read.ask.is_none());
        assert_eq!(read.text, "Agent access is off.");
    }

    #[test]
    fn an_answer_from_the_version_before_still_reads_as_a_result() {
        let read: Response = serde_json::from_str(
            r#"{"protocol":1,"version":"0.1.0","text":"Restart rmail.","is_error":true}"#,
        )
        .unwrap();
        assert!(read.is_error && read.ask.is_none());
        // And the version before reads ours: it only skips what it lacks.
        let request: Request = serde_json::from_str(
            r#"{"protocol":1,"version":"0.1.0","agent":"a","tool":"list_accounts"}"#,
        )
        .unwrap();
        assert!(request.files.is_empty());
    }

    #[tokio::test]
    async fn bytes_that_come_with_a_line_belong_to_the_file_after_it() {
        let (mut bridge, mut app) = pair();
        // One write carries the line, a file and the next line.
        bridge
            .writer
            .write_all(b"{\"error\":null}\nabc{\"error\":\"x\"}\n")
            .await
            .unwrap();
        let _: Outcome = app.read_line(100).await.unwrap();
        let mut file = Vec::new();
        app.take_file(&mut file, 3).await.unwrap();
        assert_eq!(file, b"abc");
        let next: Outcome = app.read_line(100).await.unwrap();
        assert_eq!(next.error.as_deref(), Some("x"));
    }

    #[tokio::test]
    async fn a_file_is_as_long_as_announced_or_an_error() {
        let bytes = vec![7_u8; 200_000];
        let (mut bridge, mut app) = pair();
        let mut file = Vec::new();
        let mut source = bytes.as_slice();
        let (sent, taken) = tokio::join!(
            bridge.send_file(&mut source, 200_000),
            app.take_file(&mut file, 200_000)
        );
        sent.unwrap();
        taken.unwrap();
        assert_eq!(file, bytes);

        // Shorter than it said, on either side.
        let (mut bridge, _app) = pair();
        assert!(bridge.send_file(&mut &b"ab"[..], 3).await.is_err());
        let (mut bridge, mut app) = pair();
        bridge.writer.write_all(b"ab").await.unwrap();
        drop(bridge);
        assert!(app.take_file(&mut Vec::new(), 3).await.is_err());

        // Longer: only what was announced goes.
        let (mut bridge, mut app) = pair();
        bridge.send_file(&mut &b"abcdef"[..], 3).await.unwrap();
        drop(bridge);
        let mut file = Vec::new();
        app.take_file(&mut file, 3).await.unwrap();
        assert_eq!(file, b"abc");
        assert!(app.take_file(&mut file, 1).await.is_err());
    }

    #[tokio::test]
    async fn a_transfer_that_stands_still_is_given_up() {
        let soon = Duration::from_millis(30);
        let (one, other) = tokio::io::duplex(16);
        let (mut bridge, mut app) = (
            Channel::new(one).giving_up_after(soon),
            Channel::new(other).giving_up_after(soon),
        );
        // Nobody sends.
        let taken = app.take_file(&mut Vec::new(), 3).await.unwrap_err();
        assert_eq!(taken.kind(), io::ErrorKind::TimedOut);
        // Nobody takes.
        let sent = bridge.send_file(&mut &[1_u8; 100][..], 100).await;
        assert_eq!(sent.unwrap_err().kind(), io::ErrorKind::TimedOut);
    }
}
