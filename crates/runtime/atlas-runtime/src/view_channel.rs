//! The view of a run (studio-ux-v2 section 3.1): the run renders off screen and sends its frames
//! to the Studio's Game view, which draws them under its own interface.
//!
//! - **Transport:** the Studio listens on loopback (`127.0.0.1`, port 0, [`ViewListener`]) and
//!   passes `--view <address> --view-token <hex>`; the run connects ([`TcpFrameChannel`]) and
//!   sends a hello (`ATVH`, the token's length, the token) and waits for one accept byte. The
//!   listener compares the token in constant time ([`ViewToken::matches`]) and closes the
//!   connection on a wrong one, so a refused run sends nothing. It is `std::net` only, behind the
//!   [`FrameChannel`] trait, so the named pipes of the protocol spec can replace it (a recorded
//!   deviation: loopback, local only, token checked).
//! - **Frames:** a header ([`FrameHeader`]: `ATVF`, width, height, tick, byte length, flags,
//!   little endian; flag bit 0: the run holds the mouse pointer, see [`crate::pointer`]) and the
//!   RGBA8 pixels, rows top to bottom; at most [`MAX_FRAME_BYTES`] (the frame cap
//!   of the protocol spec). A frame is sent only when the run drew one; a writer thread keeps
//!   only the newest frame not written yet, so a slow Studio never slows the game.
//! - **Messages from the Studio**, one text line each ([`ViewMessage`]): `size <w> <h>` (the
//!   frames' size; a size over the cap is ignored; `0 0` draws none, as a minimised window, until
//!   the next size) and `overlay on|off` (the debug overlay drawn
//!   into the frames, feature `debug-overlay`), and while the game has the keyboard and mouse its
//!   input events ([`ViewInput`], `key`, `button`, `move` and the other lines of
//!   [`view_input`](crate::view_input)). The end of the Studio's stream closes the view, which
//!   ends the run.
//! - The run's side of the loop (drawing, the overlay, the Studio's messages) is
//!   [`view_run`](crate::view_run).

use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use atlas_core::{AtlasError, Result};

pub use crate::view_input::ViewInput;

/// The first four bytes of a frame header.
pub const FRAME_MAGIC: [u8; 4] = *b"ATVF"; // fixed: the shape of a frame header
/// The first four bytes of the run's hello.
pub const HELLO_MAGIC: [u8; 4] = *b"ATVH"; // fixed: the shape of the hello
/// The byte the Studio answers a hello with when the token is right.
pub const ACCEPTED: u8 = 1; // fixed: the shape of the answer
/// Bytes of a frame header.
pub const HEADER_LEN: usize = 28; // fixed: magic 4, width 4, height 4, tick 8, byte length 4, flags 4
/// The flag of a frame whose run holds the mouse pointer: the Studio holds it over the view.
const POINTER_FLAG: u32 = 1; // fixed: bit 0 of the header's flags
/// The largest frame in bytes.
pub const MAX_FRAME_BYTES: usize = 16 * 1024 * 1024; // fixed: the frame cap of the protocol spec
/// The size of the frames before the Studio asks for one.
pub const DEFAULT_VIEW_SIZE: (u32, u32) = (1280, 720); // fixed: 720p until the panel says
/// The shortest token in bytes.
pub const TOKEN_MIN: usize = 16; // fixed: 128 bits, the session token of the protocol spec
/// The longest token in bytes.
pub const TOKEN_MAX: usize = 64; // fixed: one length byte, far above any random token
/// How long a hello, its answer or one write of a frame may take.
const HANDSHAKE: Duration = Duration::from_secs(10); // fixed: a loaded machine still answers
/// The size of the pieces a frame is written in: the end of a run sees each one go.
const PIECE: usize = 64 * 1024; // fixed: a loopback socket buffer; 57 pieces per 720p frame
/// How long the end of a run waits for a view that takes no piece of its last frame: such a
/// view is not read, and a stop does not wait for it.
const STALL: Duration = Duration::from_secs(2); // fixed: a reading view takes a piece in milliseconds; as long as the stop grace
/// The longest message line of the Studio in bytes.
const LINE_MAX: u64 = 256; // fixed: far above `size 4096 4096`
/// How often a waiting listener looks for a run.
const ACCEPT_POLL: Duration = Duration::from_millis(2); // fixed: short against a run's start

fn refused(reason: &str) -> AtlasError {
    AtlasError::Io(std::io::Error::new(
        ErrorKind::ConnectionRefused,
        format!("the view refused the run: {reason}"),
    ))
}

fn bad(reason: String) -> AtlasError {
    AtlasError::InvalidArgument(reason)
}

/// Whether a frame of `size` is drawn and sent: both sides above zero, the bytes within
/// [`MAX_FRAME_BYTES`].
#[must_use]
pub fn frame_fits((w, h): (u32, u32)) -> bool {
    w > 0 && h > 0 && (u64::from(w) * u64::from(h)).saturating_mul(4) <= MAX_FRAME_BYTES as u64
}

/// The header of a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameHeader {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// The tick drawn.
    pub tick: u64,
    /// The run holds the mouse pointer (a script's `pointer_hold`, given by the run's gate).
    pub pointer: bool,
}

impl FrameHeader {
    /// The bytes of the pixels (four per pixel; `usize::MAX` when it does not fit).
    #[must_use]
    pub fn byte_len(&self) -> usize {
        let bytes = (u64::from(self.width) * u64::from(self.height)).saturating_mul(4);
        usize::try_from(bytes).unwrap_or(usize::MAX)
    }

    /// The header as bytes.
    #[must_use]
    pub fn encode(&self) -> [u8; HEADER_LEN] {
        let mut out = [0; HEADER_LEN];
        let len = u32::try_from(self.byte_len()).unwrap_or(u32::MAX);
        out[..4].copy_from_slice(&FRAME_MAGIC);
        out[4..8].copy_from_slice(&self.width.to_le_bytes());
        out[8..12].copy_from_slice(&self.height.to_le_bytes());
        out[12..20].copy_from_slice(&self.tick.to_le_bytes());
        out[20..24].copy_from_slice(&len.to_le_bytes());
        let flags = if self.pointer { POINTER_FLAG } else { 0 };
        out[24..].copy_from_slice(&flags.to_le_bytes());
        out
    }

    /// Reads a header.
    ///
    /// # Errors
    /// `InvalidArgument` for another magic, an empty size, a frame over [`MAX_FRAME_BYTES`] or a
    /// byte length that is not the pixels of the size.
    pub fn decode(bytes: &[u8; HEADER_LEN]) -> Result<Self> {
        let word = |at: usize| {
            u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
        };
        if bytes[..4] != FRAME_MAGIC {
            return Err(bad("not a frame header".into()));
        }
        let mut tick = [0; 8];
        tick.copy_from_slice(&bytes[12..20]);
        let header = Self {
            width: word(4),
            height: word(8),
            tick: u64::from_le_bytes(tick),
            pointer: word(24) & POINTER_FLAG != 0,
        };
        if !frame_fits((header.width, header.height)) {
            return Err(bad(format!(
                "a frame of {} by {} is empty or over the cap",
                header.width, header.height
            )));
        }
        if usize::try_from(word(20)).ok() != Some(header.byte_len()) {
            return Err(bad("the frame length is not the pixels of its size".into()));
        }
        Ok(header)
    }
}

/// The secret a run shows the Studio's view (16 to 64 bytes, given as hex on the command line).
/// Its `Debug` never shows it.
#[derive(Clone, PartialEq, Eq)]
pub struct ViewToken(Vec<u8>);

impl std::fmt::Debug for ViewToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ViewToken({} bytes)", self.0.len())
    }
}

impl ViewToken {
    /// A token of `bytes`.
    ///
    /// # Errors
    /// `InvalidArgument` outside [`TOKEN_MIN`] to [`TOKEN_MAX`] bytes.
    pub fn from_bytes(bytes: Vec<u8>) -> Result<Self> {
        if (TOKEN_MIN..=TOKEN_MAX).contains(&bytes.len()) {
            Ok(Self(bytes))
        } else {
            Err(bad(format!(
                "a view token has {TOKEN_MIN} to {TOKEN_MAX} bytes, not {}",
                bytes.len()
            )))
        }
    }

    /// A token from hex digits (either case).
    ///
    /// # Errors
    /// `InvalidArgument` for a character that is not a hex digit, an odd count or a length
    /// outside [`TOKEN_MIN`] to [`TOKEN_MAX`] bytes.
    pub fn parse_hex(hex: &str) -> Result<Self> {
        let digits = hex.as_bytes();
        if !digits.len().is_multiple_of(2) || !digits.iter().all(u8::is_ascii_hexdigit) {
            return Err(bad("a view token is an even number of hex digits".into()));
        }
        let value = |d: u8| match d {
            b'0'..=b'9' => d - b'0',
            b'a'..=b'f' => d - b'a' + 10,
            _ => d - b'A' + 10,
        };
        let bytes = digits
            .chunks_exact(2)
            .map(|pair| value(pair[0]) << 4 | value(pair[1]))
            .collect();
        Self::from_bytes(bytes)
    }

    /// The token as lowercase hex.
    #[must_use]
    pub fn to_hex(&self) -> String {
        const DIGITS: &[u8; 16] = b"0123456789abcdef"; // fixed: lowercase hex
        self.0
            .iter()
            .flat_map(|b| [DIGITS[usize::from(b >> 4)], DIGITS[usize::from(b & 15)]])
            .map(char::from)
            .collect()
    }

    /// Whether `presented` is this token. Every byte is compared whatever the first difference,
    /// so the time taken does not tell how much of a guess was right.
    #[must_use]
    pub fn matches(&self, presented: &[u8]) -> bool {
        if presented.len() != self.0.len() {
            return false;
        }
        let diff = self
            .0
            .iter()
            .zip(presented)
            .fold(0u8, |acc, (a, b)| acc | (a ^ b));
        std::hint::black_box(diff) == 0
    }
}

/// Where a run sends its frames: the Studio's loopback listener and its token.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ViewTarget {
    /// The listener (a loopback address).
    pub addr: SocketAddr,
    /// The token the run shows.
    pub token: ViewToken,
}

impl ViewTarget {
    /// Reads `--view <address> --view-token <hex>`.
    ///
    /// # Errors
    /// `InvalidArgument` for an address that is not `ip:port` on loopback (with a port) or a bad
    /// token.
    pub fn parse(addr: &str, token: &str) -> Result<Self> {
        let addr: SocketAddr = addr
            .parse()
            .map_err(|_| bad(format!("`{addr}` is not an address like 127.0.0.1:4000")))?;
        if !addr.ip().is_loopback() || addr.port() == 0 {
            return Err(bad(format!(
                "the view listens on this machine only (loopback with a port), not `{addr}`"
            )));
        }
        Ok(Self {
            addr,
            token: ViewToken::parse_hex(token)?,
        })
    }
}

/// A message of the Studio to the run.
#[derive(Clone, Debug, PartialEq)]
pub enum ViewMessage {
    /// Draw the frames at this size (`size <w> <h>`); `(0, 0)` draws none until the next size.
    Size(u32, u32),
    /// Show or hide the debug overlay in the frames (`overlay on`, `overlay off`).
    Overlay(bool),
    /// An input event while the game has the keyboard and mouse ([`ViewInput`], its lines).
    Input(ViewInput),
    /// The Studio closed the view (the end of its stream; it has no line).
    Closed,
}

impl ViewMessage {
    /// The line the Studio sends for this message (`None` for [`ViewMessage::Closed`]).
    #[must_use]
    pub fn line(&self) -> Option<String> {
        match self {
            Self::Size(w, h) => Some(format!("size {w} {h}")),
            Self::Overlay(on) => Some(format!("overlay {}", if *on { "on" } else { "off" })),
            Self::Input(input) => Some(input.line()),
            Self::Closed => None,
        }
    }
}

/// Reads one line of the Studio (surrounding spaces ignored); `None` for a line it does not know,
/// a size that [`frame_fits`] refuses (but `0 0`) or an input [`ViewInput`] refuses.
#[must_use]
pub fn parse_view_message(line: &str) -> Option<ViewMessage> {
    let mut words = line.split_whitespace();
    let message = match words.next()? {
        "size" => {
            let size = (words.next()?.parse().ok()?, words.next()?.parse().ok()?);
            let shown = size == (0, 0) || frame_fits(size);
            shown.then_some(ViewMessage::Size(size.0, size.1))?
        }
        "overlay" => match words.next()? {
            "on" => ViewMessage::Overlay(true),
            "off" => ViewMessage::Overlay(false),
            _ => return None,
        },
        kind => ViewMessage::Input(ViewInput::parse(kind, &mut words)?),
    };
    words.next().is_none().then_some(message)
}

/// Where a run's frames go and where the Studio's messages come from.
pub trait FrameChannel {
    /// Hands a frame over without waiting for it to be written.
    ///
    /// # Errors
    /// The view is closed, or `pixels` is not the size of `header`.
    fn send(&mut self, header: FrameHeader, pixels: Vec<u8>) -> Result<()>;

    /// The next waiting message, without blocking.
    fn poll(&mut self) -> Option<ViewMessage>;
}

/// The frame a writer thread writes next.
#[derive(Default)]
struct Slot {
    state: Mutex<SlotState>,
    /// A frame is waiting, or the channel is dropped.
    ready: Condvar,
    /// The writer wrote a piece, or ended.
    moved: Condvar,
}

#[derive(Default)]
struct SlotState {
    frame: Option<(FrameHeader, Vec<u8>)>,
    /// The channel is dropped: write what is waiting, then end.
    done: bool,
    /// A write failed: the view is gone.
    failed: bool,
    writer: Writer,
    /// Pieces written so far: the end waits for the writer while this grows.
    written: u64,
}

/// What the thread of the writer is doing.
#[derive(Clone, Copy, Default, PartialEq)]
enum Writer {
    /// It waits for a frame, or for its first turn on the processor.
    #[default]
    Waiting,
    Writing,
    Ended,
}

impl Slot {
    /// Tells the writer to end and waits for it: whether it did. The wait is over when a write
    /// makes no progress for `stall`. A writer that is not writing has not had its turn on the
    /// processor yet, which says nothing of the view: it gets `turn` for that.
    fn end(&self, stall: Duration, turn: Duration) -> bool {
        let mut state = lock(&self.state);
        state.done = true;
        self.ready.notify_one();
        let mut seen = (state.writer, state.written);
        let mut since = Instant::now();
        while state.writer != Writer::Ended {
            let limit = if state.writer == Writer::Writing {
                stall
            } else {
                turn
            };
            let left = limit.saturating_sub(since.elapsed());
            if left.is_zero() {
                break;
            }
            state = match self.moved.wait_timeout(state, left) {
                Ok((state, _)) => state,
                Err(poisoned) => poisoned.into_inner().0,
            };
            if (state.writer, state.written) != seen {
                seen = (state.writer, state.written);
                since = Instant::now();
            }
        }
        state.writer == Writer::Ended
    }
}

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The run's side of a view over loopback TCP.
pub struct TcpFrameChannel {
    stream: TcpStream,
    slot: Arc<Slot>,
    writer: Option<JoinHandle<()>>,
    messages: mpsc::Receiver<ViewMessage>,
}

impl TcpFrameChannel {
    /// Connects to `target`, shows the token and waits for the accept byte.
    ///
    /// # Errors
    /// The connection fails, or the view refuses the run (a wrong token closes it).
    pub fn connect(target: &ViewTarget) -> Result<Self> {
        Self::connect_with(target, Some(HANDSHAKE))
    }

    /// [`Self::connect`] whose frame writes give up after `write_timeout` (`None`: never, the
    /// tests' stand-in for a view that is not read).
    pub(crate) fn connect_with(
        target: &ViewTarget,
        write_timeout: Option<Duration>,
    ) -> Result<Self> {
        let mut stream = TcpStream::connect_timeout(&target.addr, HANDSHAKE)?;
        stream.set_nodelay(true)?;
        let token = &target.token.0;
        let mut hello = HELLO_MAGIC.to_vec();
        hello.push(u8::try_from(token.len()).unwrap_or(u8::MAX));
        hello.extend_from_slice(token);
        stream.write_all(&hello)?;
        stream.set_read_timeout(Some(HANDSHAKE))?;
        let mut answer = [0; 1];
        match stream.read(&mut answer) {
            Ok(1) if answer[0] == ACCEPTED => {}
            Ok(_) => return Err(refused("it closed the connection (a wrong token)")),
            Err(error) => return Err(refused(&error.to_string())),
        }
        stream.set_read_timeout(None)?;
        stream.set_write_timeout(write_timeout)?;
        let messages = read_messages(stream.try_clone()?);
        let slot = Arc::new(Slot::default());
        let mut out = stream.try_clone()?;
        let writing = Arc::clone(&slot);
        let writer = std::thread::spawn(move || write_frames(&writing, &mut out));
        Ok(Self {
            stream,
            slot,
            writer: Some(writer),
            messages,
        })
    }
}

/// Reads the Studio's lines on a thread of its own; the end of the stream, a read error or a
/// line over [`LINE_MAX`] is a [`ViewMessage::Closed`].
fn read_messages(stream: TcpStream) -> mpsc::Receiver<ViewMessage> {
    let (send, receive) = mpsc::channel();
    std::thread::spawn(move || {
        let mut reader = BufReader::new(stream);
        let mut line = Vec::new();
        loop {
            line.clear();
            match (&mut reader).take(LINE_MAX).read_until(b'\n', &mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) if line.last() != Some(&b'\n') => break,
                Ok(_) => {}
            }
            let message = std::str::from_utf8(&line).ok().and_then(parse_view_message);
            if let Some(message) = message {
                if send.send(message).is_err() {
                    return;
                }
            }
        }
        let _ = send.send(ViewMessage::Closed);
    });
    receive
}

/// Writes the newest waiting frame until the channel is dropped or a write fails.
fn write_frames(slot: &Slot, out: &mut TcpStream) {
    loop {
        let (header, pixels) = {
            let mut state = lock(&slot.state);
            while state.frame.is_none() && !state.done {
                state = slot
                    .ready
                    .wait(state)
                    .unwrap_or_else(PoisonError::into_inner);
            }
            let Some(frame) = state.frame.take() else {
                break;
            };
            state.writer = Writer::Writing;
            frame
        };
        slot.moved.notify_all();
        let encoded = header.encode();
        let pieces = std::iter::once(&encoded[..]).chain(pixels.chunks(PIECE));
        let mut failed = false;
        for piece in pieces {
            if out.write_all(piece).is_err() {
                failed = true;
                break;
            }
            lock(&slot.state).written += 1;
            slot.moved.notify_all();
        }
        let mut state = lock(&slot.state);
        state.writer = Writer::Waiting;
        state.failed = failed;
        if failed {
            break;
        }
    }
    let _ = out.shutdown(Shutdown::Write);
    lock(&slot.state).writer = Writer::Ended;
    slot.moved.notify_all();
}

impl FrameChannel for TcpFrameChannel {
    fn send(&mut self, header: FrameHeader, pixels: Vec<u8>) -> Result<()> {
        if pixels.len() != header.byte_len() || !frame_fits((header.width, header.height)) {
            return Err(bad("the pixels are not the size of the frame".into()));
        }
        let mut state = lock(&self.slot.state);
        if state.failed {
            return Err(refused("the view is closed"));
        }
        // A frame not written yet is replaced: the newest wins.
        state.frame = Some((header, pixels));
        drop(state);
        self.slot.ready.notify_one();
        Ok(())
    }

    fn poll(&mut self) -> Option<ViewMessage> {
        self.messages.try_recv().ok()
    }
}

impl Drop for TcpFrameChannel {
    /// Writes the frame still waiting while the view reads, then closes the connection (the
    /// Studio reads its end). A view that took nothing for [`STALL`] is not read: the end does
    /// not wait for it (a stopped run lingered until the write timeout, 2026-12-11).
    fn drop(&mut self) {
        let ended = self.slot.end(STALL, HANDSHAKE);
        let writer = self.writer.take();
        let _ = self.stream.shutdown(Shutdown::Both);
        // A writer held by a view that does not read is let go: its write fails at the timeout,
        // or the process ends first.
        if let Some(writer) = writer.filter(|_| ended) {
            let _ = writer.join();
        }
    }
}

/// The Studio's side: a loopback listener that accepts a run showing its token.
pub struct ViewListener {
    listener: TcpListener,
    token: ViewToken,
}

impl ViewListener {
    /// Listens on `127.0.0.1` at a port the system picks, for a run showing `token`.
    ///
    /// # Errors
    /// The socket cannot be opened.
    pub fn bind(token: ViewToken) -> Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        listener.set_nonblocking(true)?;
        Ok(Self { listener, token })
    }

    /// The address to pass with `--view`.
    ///
    /// # Errors
    /// The socket has no address.
    pub fn addr(&self) -> Result<SocketAddr> {
        Ok(self.listener.local_addr()?)
    }

    /// Waits up to `wait` for a run, reads its hello and answers it when the token is right.
    ///
    /// # Errors
    /// No run within `wait`; a hello that is not one or shows another token (the connection is
    /// closed and nothing is read from it).
    pub fn accept(&self, wait: Duration) -> Result<ViewConnection> {
        let deadline = Instant::now() + wait;
        let stream = loop {
            match self.listener.accept() {
                Ok((stream, _)) => break stream,
                Err(error) if error.kind() == ErrorKind::WouldBlock => {
                    if Instant::now() >= deadline {
                        return Err(AtlasError::Io(ErrorKind::TimedOut.into()));
                    }
                    std::thread::sleep(ACCEPT_POLL);
                }
                Err(error) => return Err(error.into()),
            }
        };
        stream.set_nonblocking(false)?;
        self.hello(stream)
    }

    fn hello(&self, mut stream: TcpStream) -> Result<ViewConnection> {
        stream.set_read_timeout(Some(HANDSHAKE))?;
        let mut head = [0; 5];
        stream.read_exact(&mut head)?;
        let len = usize::from(head[4]);
        if head[..4] != HELLO_MAGIC || !(TOKEN_MIN..=TOKEN_MAX).contains(&len) {
            return Err(refused("not a hello"));
        }
        let mut presented = vec![0; len];
        stream.read_exact(&mut presented)?;
        if !self.token.matches(&presented) {
            return Err(refused("a wrong token"));
        }
        stream.write_all(&[ACCEPTED])?;
        stream.set_nodelay(true)?;
        stream.set_read_timeout(None)?;
        Ok(ViewConnection { stream })
    }
}

/// The Studio's side of an accepted view: reads frames, sends messages.
pub struct ViewConnection {
    stream: TcpStream,
}

impl ViewConnection {
    /// The next frame; `None` when the run ended (its stream ended or was reset between frames).
    ///
    /// # Errors
    /// A header [`FrameHeader::decode`] refuses, or a stream that ends inside a frame.
    pub fn read_frame(&mut self) -> Result<Option<(FrameHeader, Vec<u8>)>> {
        let mut head = [0; HEADER_LEN];
        match self.stream.read(&mut head[..1]) {
            Ok(0) => return Ok(None),
            Ok(_) => {}
            Err(e)
                if matches!(
                    e.kind(),
                    ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted
                ) =>
            {
                return Ok(None)
            }
            Err(e) => return Err(e.into()),
        }
        self.stream.read_exact(&mut head[1..])?;
        let header = FrameHeader::decode(&head)?;
        let mut pixels = vec![0; header.byte_len()];
        self.stream.read_exact(&mut pixels)?;
        Ok(Some((header, pixels)))
    }

    /// Sends `message` to the run ([`ViewMessage::Closed`] closes the connection).
    ///
    /// # Errors
    /// The run is gone.
    pub fn send(&mut self, message: &ViewMessage) -> Result<()> {
        send_line(&mut self.stream, message)
    }

    /// A second handle that sends messages, for a thread of its own while this one reads frames
    /// (so input reaches the run without waiting for its next frame).
    ///
    /// # Errors
    /// The socket cannot be shared.
    pub fn sender(&self) -> Result<ViewSender> {
        Ok(ViewSender {
            stream: self.stream.try_clone()?,
        })
    }
}

/// Sends the Studio's messages on an accepted view ([`ViewConnection::sender`]).
pub struct ViewSender {
    stream: TcpStream,
}

impl ViewSender {
    /// Sends `message` to the run ([`ViewMessage::Closed`] closes the connection).
    ///
    /// # Errors
    /// The run is gone.
    pub fn send(&mut self, message: &ViewMessage) -> Result<()> {
        send_line(&mut self.stream, message)
    }
}

fn send_line(stream: &mut TcpStream, message: &ViewMessage) -> Result<()> {
    match message.line() {
        // One write per line: with no delay each write is a packet.
        Some(line) => stream.write_all(format!("{line}\n").as_bytes())?,
        None => stream.shutdown(Shutdown::Both)?,
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHORT: Duration = Duration::from_millis(50);
    const LONG: Duration = Duration::from_mins(1);

    fn waiting(side: u32) -> Slot {
        let header = FrameHeader {
            width: side,
            height: side,
            tick: 1,
            pointer: false,
        };
        let slot = Slot::default();
        lock(&slot.state).frame = Some((header, vec![9; header.byte_len()]));
        slot
    }

    fn pair() -> (TcpStream, TcpStream) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let out = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        (out, listener.accept().unwrap().0)
    }

    /// On a loaded machine the thread of the writer may get its first turn after the channel is
    /// dropped: the last frame is still sent (a T2 lost one, 2026-12-23).
    #[test]
    fn a_writer_that_starts_late_still_sends_the_last_frame() {
        let (slot, (mut out, mut view)) = (waiting(8), pair());
        std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(SHORT * 6);
                write_frames(&slot, &mut out);
            });
            assert!(slot.end(SHORT, LONG), "the end waited for its turn");
        });
        let mut got = Vec::new();
        view.read_to_end(&mut got).unwrap();
        assert_eq!(got.len(), HEADER_LEN + 8 * 8 * 4);
    }

    #[test]
    fn a_writer_with_no_turn_at_all_does_not_hold_the_end() {
        assert!(!waiting(8).end(LONG, SHORT));
    }

    #[test]
    fn a_write_that_makes_no_progress_does_not_hold_the_end() {
        let (slot, (mut out, view)) = (waiting(2048), pair());
        std::thread::scope(|scope| {
            scope.spawn(|| write_frames(&slot, &mut out));
            assert!(!slot.end(SHORT * 6, LONG), "nobody reads the view");
            drop(view);
        });
    }
}
