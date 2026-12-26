//! Message transports: newline-delimited JSON over any reader and writer (standard input and
//! output in the binary, memory in tests). Reading is bounded: a line over the limit is
//! discarded as it streams in, so a hostile peer cannot make the process allocate without end.

use std::collections::VecDeque;
use std::io::{self, BufRead, Write};

use crate::rpc::request_limits;

/// One unit read from a transport.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Frame {
    /// A line of text (without its line break).
    Message(String),
    /// A line longer than the limit; its content was dropped.
    Oversized,
    /// A line that is not valid UTF-8.
    NotUtf8,
}

/// A way to exchange messages with the client.
pub trait Transport {
    /// The next frame, or `None` at the end of the input.
    ///
    /// # Errors
    /// The I/O error of the underlying reader.
    fn read_frame(&mut self) -> io::Result<Option<Frame>>;

    /// Sends one message; the transport adds the line break.
    ///
    /// # Errors
    /// The I/O error of the underlying writer.
    fn write_line(&mut self, line: &str) -> io::Result<()>;
}

/// Newline-delimited messages over a buffered reader and a writer.
pub struct StdioTransport<R, W> {
    reader: R,
    writer: W,
    max_line: usize,
}

impl<R: BufRead, W: Write> StdioTransport<R, W> {
    /// A transport with the default line limit (the message size limit).
    pub fn new(reader: R, writer: W) -> Self {
        Self::with_max_line(reader, writer, request_limits().max_bytes)
    }

    /// A transport with a chosen line limit in bytes.
    pub fn with_max_line(reader: R, writer: W, max_line: usize) -> Self {
        Self {
            reader,
            writer,
            max_line,
        }
    }

    /// The line limit in bytes.
    #[must_use]
    pub fn max_line(&self) -> usize {
        self.max_line
    }

    /// Gives back the writer.
    pub fn into_writer(self) -> W {
        self.writer
    }
}

impl<R: BufRead, W: Write> Transport for StdioTransport<R, W> {
    fn read_frame(&mut self) -> io::Result<Option<Frame>> {
        let mut line: Vec<u8> = Vec::new();
        let mut oversized = false;
        let mut seen_any = false;
        loop {
            let chunk = self.reader.fill_buf()?;
            if chunk.is_empty() {
                if !seen_any {
                    return Ok(None);
                }
                break;
            }
            seen_any = true;
            let (piece, found) = match chunk.iter().position(|b| *b == b'\n') {
                Some(i) => (&chunk[..i], true),
                None => (chunk, false),
            };
            if oversized || line.len() + piece.len() > self.max_line + 1 {
                oversized = true;
            } else {
                line.extend_from_slice(piece);
            }
            let used = piece.len() + usize::from(found);
            self.reader.consume(used);
            if found {
                break;
            }
        }
        if line.last() == Some(&b'\r') {
            line.pop();
        }
        if oversized || line.len() > self.max_line {
            return Ok(Some(Frame::Oversized));
        }
        Ok(Some(match String::from_utf8(line) {
            Ok(text) => Frame::Message(text),
            Err(_) => Frame::NotUtf8,
        }))
    }

    fn write_line(&mut self, line: &str) -> io::Result<()> {
        self.writer.write_all(line.as_bytes())?;
        self.writer.write_all(b"\n")?;
        self.writer.flush()
    }
}

/// A transport that replays fixed input and records the output, for tests.
#[derive(Debug, Default)]
pub struct MemoryTransport {
    input: VecDeque<Frame>,
    /// Every line written, in order.
    pub output: Vec<String>,
}

impl MemoryTransport {
    /// Input made of the given lines.
    #[must_use]
    pub fn new(lines: &[&str]) -> Self {
        Self::from_frames(
            lines
                .iter()
                .map(|l| Frame::Message((*l).to_owned()))
                .collect(),
        )
    }

    /// Input made of the given frames.
    #[must_use]
    pub fn from_frames(frames: Vec<Frame>) -> Self {
        Self {
            input: frames.into(),
            output: Vec::new(),
        }
    }
}

impl Transport for MemoryTransport {
    fn read_frame(&mut self) -> io::Result<Option<Frame>> {
        Ok(self.input.pop_front())
    }

    fn write_line(&mut self, line: &str) -> io::Result<()> {
        self.output.push(line.to_owned());
        Ok(())
    }
}
