//! The Studio's side of a run's view (studio-ux-v2 section 3.1, PT-3): a loopback listener with a
//! random token ([`LoopbackView`]) that the run connects to with `--view <address> --view-token
//! <hex>`; a thread reads its frames and keeps only the newest ([`LatestSlot`]), so a Studio that
//! falls behind never slows the game. [`GameView`] is what the Game panel shows: the last frame,
//! its generation and the frames a second as they arrived ([`FrameMeter`]).

use std::hash::{BuildHasher, Hasher, RandomState};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use atlas_core::Result;
use atlas_runtime::{ViewInput, ViewListener, ViewMessage, ViewToken};

use super::meter::FrameMeter;
use crate::wake::Wake;

/// How long a view waits for its run to connect (a data run connects within a second; a run
/// that never comes ends the thread).
const CONNECT_WAIT: Duration = Duration::from_mins(1); // fixed: far above a data run's start
/// One wait of the accept loop, between looks at whether the view was dropped.
const ACCEPT_STEP: Duration = Duration::from_millis(50); // fixed: a dropped view ends its thread soon
/// The size that asks a run for no frames.
const HIDDEN: (u32, u32) = (0, 0); // fixed: a minimised window's size
/// The bytes of a view token.
const TOKEN_BYTES: usize = 16; // fixed: 128 bits, the session token of the protocol spec

/// A frame of the run: RGBA8, rows top to bottom.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// The tick drawn.
    pub tick: u64,
    /// `width * height * 4` bytes.
    pub pixels: Vec<u8>,
    /// The run holds the mouse pointer: the Studio holds it while the game has the input.
    pub pointer: bool,
}

/// Where a run sends its frames: `--view <addr> --view-token <token>`. `Debug` hides the token.
#[derive(Clone, PartialEq, Eq)]
pub struct ViewAddress {
    /// The listener (`127.0.0.1:<port>`).
    pub addr: String,
    /// The token as hex.
    pub token: String,
}

impl ViewAddress {
    /// An address and its token.
    #[must_use]
    pub fn new(addr: impl Into<String>, token: impl Into<String>) -> Self {
        Self {
            addr: addr.into(),
            token: token.into(),
        }
    }
}

impl std::fmt::Debug for ViewAddress {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ViewAddress")
            .field("addr", &self.addr)
            .finish_non_exhaustive()
    }
}

/// Where the Game panel's frames come from.
pub trait FrameSource: Send {
    /// The newest frame that arrived since the last call; older ones are dropped.
    fn take(&mut self) -> Option<Frame>;
    /// Asks the run to draw at `size` (physical pixels of the panel's picture).
    fn resize(&mut self, size: (u32, u32));
    /// Sends the run an input event while the game has the keyboard and mouse (PT-4).
    fn input(&mut self, input: ViewInput);
    /// The frames a second as they arrived from the run; `None` before there is a reading.
    fn fps(&self) -> Option<u32>;
    /// Calls `wake` when a frame arrives.
    fn wake_with(&mut self, wake: Wake);
}

/// The newest frame not taken yet (a newer one replaces it), and the rate they arrive at.
#[derive(Clone, Debug, Default)]
pub struct LatestSlot(Arc<Mutex<(Option<Frame>, FrameMeter, Wake)>>);

impl LatestSlot {
    /// Keeps `frame`, which arrived at `at`, dropping the one not taken yet.
    pub fn put(&self, frame: Frame, at: Instant) {
        let mut slot = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        slot.0 = Some(frame);
        slot.1.arrived(at);
        let wake = slot.2.clone();
        drop(slot);
        wake.wake();
    }

    /// Calls `wake` after each frame kept from now on.
    pub fn wake_with(&self, wake: Wake) {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).2 = wake;
    }

    /// The frames a second at `now`, taken or not.
    #[must_use]
    pub fn fps(&self, now: Instant) -> Option<u32> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .1
            .fps(now)
    }

    /// The frame kept, if any.
    #[must_use]
    pub fn take(&self) -> Option<Frame> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .0
            .take()
    }
}

/// A token of [`TOKEN_BYTES`] random bytes: `SipHash` outputs under the keys the standard library
/// draws from the system's random source, over the time and a counter, so no new dependency.
#[must_use]
pub fn random_token() -> Vec<u8> {
    let state = RandomState::new();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let mut out = Vec::with_capacity(TOKEN_BYTES);
    let mut round = 0u64;
    while out.len() < TOKEN_BYTES {
        let mut h = state.build_hasher();
        h.write_u128(nanos);
        h.write_u32(std::process::id());
        h.write_u64(round);
        out.extend_from_slice(&h.finish().to_le_bytes());
        round += 1;
    }
    out.truncate(TOKEN_BYTES);
    out
}

/// The Studio's view over loopback: the listener thread accepts the run that shows the token,
/// then reads frames into a [`LatestSlot`]; a writer thread sends the run the asked sizes and the
/// input as they come, without waiting for a frame. Dropping it ends both threads (the
/// connection closes, which ends the run's view).
#[derive(Debug)]
pub struct LoopbackView {
    slot: LatestSlot,
    messages: mpsc::Sender<ViewMessage>,
    closed: Arc<AtomicBool>,
}

impl LoopbackView {
    /// Opens a listener on `127.0.0.1` with a new random token.
    ///
    /// # Errors
    /// The socket cannot be opened.
    pub fn open() -> Result<(Self, ViewAddress)> {
        let token = ViewToken::from_bytes(random_token())?;
        let hex = token.to_hex();
        let listener = ViewListener::bind(token)?;
        let address = ViewAddress::new(listener.addr()?.to_string(), hex);
        let slot = LatestSlot::default();
        let closed = Arc::new(AtomicBool::new(false));
        let (messages, waiting) = mpsc::channel();
        let (into, done) = (slot.clone(), Arc::clone(&closed));
        std::thread::spawn(move || serve(&listener, &into, waiting, &done));
        Ok((
            Self {
                slot,
                messages,
                closed,
            },
            address,
        ))
    }
}

/// The thread of a [`LoopbackView`]: accept, start the writer, then read frames until the run
/// or the view ends.
fn serve(
    listener: &ViewListener,
    slot: &LatestSlot,
    waiting: mpsc::Receiver<ViewMessage>,
    closed: &AtomicBool,
) {
    let deadline = Instant::now() + CONNECT_WAIT;
    let mut connection = loop {
        if closed.load(Ordering::Relaxed) || Instant::now() >= deadline {
            return;
        }
        if let Ok(c) = listener.accept(ACCEPT_STEP) {
            break c;
        }
    };
    let Ok(mut sender) = connection.sender() else {
        return;
    };
    // The messages in order, as they come; the end of the view (its sender dropped) closes the
    // connection, which also ends the read below.
    std::thread::spawn(move || {
        for message in waiting {
            if sender.send(&message).is_err() {
                return;
            }
        }
        let _ = sender.send(&ViewMessage::Closed);
    });
    loop {
        if closed.load(Ordering::Relaxed) {
            return;
        }
        match connection.read_frame() {
            Ok(Some((header, pixels))) => {
                let frame = Frame {
                    width: header.width,
                    height: header.height,
                    tick: header.tick,
                    pixels,
                    pointer: header.pointer,
                };
                slot.put(frame, Instant::now());
            }
            Ok(None) | Err(_) => return,
        }
    }
}

impl FrameSource for LoopbackView {
    fn take(&mut self) -> Option<Frame> {
        self.slot.take()
    }

    fn resize(&mut self, size: (u32, u32)) {
        let _ = self.messages.send(ViewMessage::Size(size.0, size.1));
    }

    fn input(&mut self, input: ViewInput) {
        let _ = self.messages.send(ViewMessage::Input(input));
    }

    fn fps(&self) -> Option<u32> {
        self.slot.fps(Instant::now())
    }

    fn wake_with(&mut self, wake: Wake) {
        self.slot.wake_with(wake);
    }
}

impl Drop for LoopbackView {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::Relaxed);
    }
}

/// What the Game panel shows of a run: its last frame (kept after the run ends), the frames a
/// second, and the size asked of the run.
#[derive(Default)]
pub struct GameView {
    source: Option<Box<dyn FrameSource>>,
    frame: Option<Frame>,
    generation: u64,
    asked: Option<(u32, u32)>,
    fps: Option<u32>,
    wake: Wake,
    /// The window is minimised: no picture is shown, whatever its size.
    minimised: bool,
}

impl std::fmt::Debug for GameView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GameView")
            .field("generation", &self.generation)
            .field("fps", &self.fps)
            .finish_non_exhaustive()
    }
}

impl GameView {
    /// Shows the frames of `source` (a new run): no rate yet, the last frame stays
    /// until the first new one.
    pub fn attach(&mut self, mut source: Box<dyn FrameSource>) {
        if let Some(size) = self.asked {
            source.resize(size);
        }
        source.wake_with(self.wake.clone());
        self.source = Some(source);
        self.fps = None;
    }

    /// Calls `wake` when a frame of the next runs arrives.
    pub fn set_wake(&mut self, wake: Wake) {
        self.wake = wake;
    }

    /// Stops reading (the run ended); the last frame stays shown.
    pub fn detach(&mut self) {
        self.source = None;
    }

    /// Whether a run's frames are read (a Game run is live).
    #[must_use]
    pub fn attached(&self) -> bool {
        self.source.is_some()
    }

    /// Sends the run an input event; `false` when no run is attached.
    pub fn input(&mut self, input: ViewInput) -> bool {
        match self.source.as_mut() {
            Some(source) => {
                source.input(input);
                true
            }
            None => false,
        }
    }

    /// Takes the newest frame and the rate; `true` when what the stats bar shows changed (a
    /// reading of the frames a second, or the first frame).
    pub fn pump(&mut self) -> bool {
        let Some(source) = self.source.as_mut() else {
            return false;
        };
        let mut changed = false;
        if let Some(frame) = source.take() {
            changed = self.frame.is_none();
            self.frame = Some(frame);
            self.generation += 1;
        }
        let fps = source.fps();
        changed |= fps != self.fps;
        self.fps = fps;
        changed
    }

    /// Asks the run to draw at `size` when it differs from the last size asked.
    pub fn set_size(&mut self, size: (u32, u32)) {
        if self.minimised {
            return self.hide();
        }
        if self.asked == Some(size) || size.0 == 0 || size.1 == 0 {
            return;
        }
        self.asked = Some(size);
        if let Some(source) = self.source.as_mut() {
            source.resize(size);
        }
    }

    /// The window is minimised, or shown again: the next size asks for frames.
    pub fn set_minimised(&mut self, on: bool) {
        self.minimised = on;
    }

    /// Asks a live run for no frames while its picture is not shown; [`GameView::set_size`]
    /// asks for them again.
    pub fn hide(&mut self) {
        if self.asked == Some(HIDDEN) {
            return;
        }
        if let Some(source) = self.source.as_mut() {
            self.asked = Some(HIDDEN);
            source.resize(HIDDEN);
        }
    }

    /// The last frame.
    #[must_use]
    pub fn frame(&self) -> Option<&Frame> {
        self.frame.as_ref()
    }

    /// Moves with every new frame (the window uploads a frame once).
    #[must_use]
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// The frames a second, once there is a reading.
    #[must_use]
    pub fn fps(&self) -> Option<u32> {
        self.fps
    }
}
