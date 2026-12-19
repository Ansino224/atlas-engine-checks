//! Tests of the view channel: the frame header, the token check, the size and overlay messages
//! from the Studio, and the off-screen run that sends one frame per drawn frame (a flat fake
//! renderer stands in for the GPU; the loopback socket is real).

use std::io::Write as _;
use std::net::TcpStream;
use std::thread;
use std::time::{Duration, Instant};

use atlas_core::Result;
use atlas_math::Vec3;
use atlas_platform::InputState;
use atlas_render::{Camera, Light};
use proptest::prelude::*;

use crate::view_channel::{
    parse_view_message, FrameHeader, TcpFrameChannel, ViewListener, ViewMessage, ViewTarget,
    ViewToken, DEFAULT_VIEW_SIZE, HEADER_LEN, MAX_FRAME_BYTES,
};
use crate::view_run::{run_view, FrameRenderer, ViewOptions, ViewPresenter, ViewStats};
use crate::{Snapshot, View, ViewSource};

/// How long a test waits for the other side at most (a condition, never a fixed sleep): a guard
/// against a hang only, never a speed claim (loaded builds stretched short guards, 2026-12-06).
const WAIT: Duration = Duration::from_mins(5);

fn token(byte: u8) -> ViewToken {
    ViewToken::from_bytes(vec![byte; 16]).unwrap()
}

/// One tick per frame; with `views` false it never has a picture.
struct Ticking {
    tick: u64,
    views: bool,
}

impl Ticking {
    fn new(views: bool) -> Self {
        Self { tick: 0, views }
    }
}

impl ViewSource for Ticking {
    fn next_view(&mut self, _dt: Duration, _input: &InputState) -> Result<Option<View>> {
        if !self.views {
            return Ok(None);
        }
        self.tick += 1;
        let camera = Camera::looking_at(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, Vec3::Y);
        let light = Light {
            direction: Vec3::new(0.0, 0.0, -1.0),
            ambient: 0.2,
        };
        Ok(Some(View {
            ticks: 1,
            alpha: 1.0,
            snapshot: Snapshot::new(self.tick, camera, light, [0.0; 4]),
        }))
    }

    fn quit_at(&self) -> Option<u64> {
        None
    }
}

/// Every pixel the same opaque grey.
struct Flat(u8);

impl FrameRenderer for Flat {
    fn render(&mut self, _view: &View, (w, h): (u32, u32)) -> Result<Vec<u8>> {
        Ok([self.0, self.0, self.0, 255].repeat(w as usize * h as usize))
    }
}

fn options(max_frames: Option<u64>) -> ViewOptions {
    ViewOptions {
        max_frames,
        fps: Some(240.0),
    }
}

/// A run of `source` on its own thread that connects to `listener` with `token`.
fn start<S: ViewSource + Send + 'static>(
    listener: &ViewListener,
    token: ViewToken,
    source: S,
    max_frames: Option<u64>,
) -> thread::JoinHandle<Result<ViewStats>> {
    let target = ViewTarget {
        addr: listener.addr().unwrap(),
        token,
    };
    thread::spawn(move || {
        let channel = TcpFrameChannel::connect(&target)?;
        let presenter = ViewPresenter::new(Flat(100), Box::new(channel));
        run_view(source, presenter, options(max_frames), None)
    })
}

fn grey(pixels: &[u8]) -> bool {
    pixels.chunks_exact(4).all(|p| p == [100, 100, 100, 255])
}

#[test]
fn run_sends_frames_after_token() {
    let listener = ViewListener::bind(token(7)).unwrap();
    assert!(listener.addr().unwrap().ip().is_loopback());
    let run = start(&listener, token(7), Ticking::new(true), Some(5));
    let mut view = listener.accept(WAIT).unwrap();
    let mut frames = Vec::new();
    while let Some(frame) = view.read_frame().unwrap() {
        frames.push(frame);
    }
    let stats = run.join().unwrap().unwrap();
    assert_eq!(stats.frames.frames, 5);
    assert_eq!(stats.sent, 5, "one frame per drawn frame");
    // The writer keeps only the newest frame when the reader is behind: never more, never none,
    // and the last drawn frame always arrives.
    assert!((1..=5).contains(&frames.len()), "{}", frames.len());
    let ticks: Vec<u64> = frames.iter().map(|(h, _)| h.tick).collect();
    assert!(ticks.windows(2).all(|w| w[0] < w[1]), "{ticks:?}");
    assert_eq!(ticks.last(), Some(&5));
    for (header, pixels) in &frames {
        assert_eq!((header.width, header.height), DEFAULT_VIEW_SIZE);
        assert_eq!(pixels.len(), 1280 * 720 * 4);
        assert!(grey(pixels));
    }
}

#[test]
fn wrong_token_closes_the_view() {
    let listener = ViewListener::bind(token(7)).unwrap();
    let run = start(&listener, token(8), Ticking::new(true), Some(5));
    assert!(listener.accept(WAIT).is_err(), "a wrong token is refused");
    let error = run.join().unwrap().unwrap_err();
    assert!(error.to_string().contains("refused"), "{error}");
    // A client that skips the hello and sends a frame is refused too.
    let mut raw = TcpStream::connect(listener.addr().unwrap()).unwrap();
    let header = FrameHeader {
        width: 1,
        height: 1,
        tick: 0,
        pointer: false,
    };
    raw.write_all(&header.encode()).unwrap();
    raw.write_all(&[0; 4]).unwrap();
    assert!(listener.accept(WAIT).is_err());
    // The comparison looks at every byte and at the length.
    assert!(token(7).matches(&[7; 16]));
    assert!(!token(7).matches(&[7; 15]));
    assert!(!token(7).matches(&[7; 17]));
    let mut last_differs = [7; 16];
    last_differs[15] = 6;
    assert!(!token(7).matches(&last_differs));
    let mut first_differs = [7; 16];
    first_differs[0] = 0;
    assert!(!token(7).matches(&first_differs));
}

/// The end of a run does not wait on a view that takes its frames but never reads them: a
/// stopped run whose Studio did not read lingered until the write timeout (2026-12-11). The
/// injected delay is a write that never times out, so a channel that waits for it never ends.
#[test]
fn the_end_does_not_wait_on_a_view_that_does_not_read() {
    use crate::view_channel::FrameChannel as _;
    let listener = ViewListener::bind(token(9)).unwrap();
    let target = ViewTarget {
        addr: listener.addr().unwrap(),
        token: token(9),
    };
    let (release, held) = std::sync::mpsc::channel::<()>();
    let studio = thread::spawn(move || {
        let view = listener.accept(WAIT).unwrap();
        // Holds the view open, unread, until the test ends.
        let _ = held.recv();
        drop(view);
    });
    let mut channel = TcpFrameChannel::connect_with(&target, None).unwrap();
    // A frame of the largest size: more than a loopback socket holds, so the writer blocks.
    let header = FrameHeader {
        width: 2048,
        height: 2048,
        tick: 0,
        pointer: false,
    };
    for tick in 0..3 {
        let header = FrameHeader { tick, ..header };
        channel.send(header, vec![7; header.byte_len()]).unwrap();
    }
    let (ended, end) = std::sync::mpsc::channel();
    thread::spawn(move || {
        drop(channel);
        let _ = ended.send(());
    });
    assert!(end.recv_timeout(WAIT).is_ok(), "the end waited on the view");
    release.send(()).unwrap();
    studio.join().unwrap();
}

#[test]
fn tokens_and_targets_are_checked_at_the_boundary() {
    let hex = "00112233445566778899aabbccddeeff";
    let t = ViewToken::parse_hex(hex).unwrap();
    assert_eq!(t.to_hex(), hex);
    assert_eq!(
        ViewToken::parse_hex("00112233445566778899AABBCCDDEEFF").unwrap(),
        t
    );
    assert!(
        !format!("{t:?}").contains("0011"),
        "the token never shows in Debug"
    );
    for bad in [
        "",
        "0",
        "zz112233445566778899aabbccddeeff",
        "00112233445566778899aabbccddee", // 15 bytes: too short
        &"ab".repeat(65),                 // 65 bytes: too long
    ] {
        assert!(ViewToken::parse_hex(bad).is_err(), "{bad}");
    }
    assert!(ViewToken::from_bytes(vec![1; 16]).is_ok());
    assert!(ViewToken::from_bytes(vec![1; 64]).is_ok());
    assert!(ViewToken::from_bytes(vec![1; 15]).is_err());
    assert!(ViewToken::from_bytes(vec![1; 65]).is_err());
    let target = ViewTarget::parse("127.0.0.1:4000", hex).unwrap();
    assert_eq!(target.addr.port(), 4000);
    assert!(ViewTarget::parse("[::1]:4000", hex).is_ok());
    for addr in ["10.0.0.1:4000", "0.0.0.0:4000", "localhost", "127.0.0.1"] {
        assert!(ViewTarget::parse(addr, hex).is_err(), "{addr}");
    }
}

proptest! {
    #[test]
    fn frame_header_round_trips(w in 1u32..=2048, h in 1u32..=2048, tick in any::<u64>()) {
        let header = FrameHeader { width: w, height: h, tick, pointer: false };
        prop_assume!(header.byte_len() <= MAX_FRAME_BYTES);
        let bytes = header.encode();
        prop_assert_eq!(bytes.len(), HEADER_LEN);
        prop_assert_eq!(FrameHeader::decode(&bytes).unwrap(), header);
    }
}

#[test]
fn frame_header_refuses_what_it_does_not_know() {
    let header = FrameHeader {
        width: 2,
        height: 3,
        tick: 9,
        pointer: false,
    };
    assert_eq!(header.byte_len(), 24);
    let good = header.encode();
    assert_eq!(&good[..4], b"ATVF");
    let mut magic = good;
    magic[0] = b'X';
    assert!(FrameHeader::decode(&magic).is_err());
    // The length must be the pixels of the size.
    let mut length = good;
    length[20] = 25;
    assert!(FrameHeader::decode(&length).is_err());
    // No empty frame and none over the cap.
    for (w, h) in [(0, 3), (3, 0), (4096, 1025), (u32::MAX, u32::MAX)] {
        let big = FrameHeader {
            width: w,
            height: h,
            tick: 0,
            pointer: false,
        };
        assert!(FrameHeader::decode(&big.encode()).is_err(), "{w}x{h}");
    }
    // Exactly at the cap is accepted.
    let cap = FrameHeader {
        width: 4096,
        height: 1024,
        tick: 0,
        pointer: false,
    };
    assert_eq!(cap.byte_len(), MAX_FRAME_BYTES);
    assert_eq!(FrameHeader::decode(&cap.encode()).unwrap(), cap);
}

#[test]
fn view_messages_are_read_exactly() {
    assert_eq!(
        parse_view_message("size 320 200"),
        Some(ViewMessage::Size(320, 200))
    );
    assert_eq!(
        parse_view_message("  size 4096 1024 "),
        Some(ViewMessage::Size(4096, 1024))
    );
    assert_eq!(
        parse_view_message("size 0 0"),
        Some(ViewMessage::Size(0, 0)),
        "no frames until the next size"
    );
    assert_eq!(
        parse_view_message("overlay on"),
        Some(ViewMessage::Overlay(true))
    );
    assert_eq!(
        parse_view_message("overlay off"),
        Some(ViewMessage::Overlay(false))
    );
    for bad in [
        "size 0 200",
        "size 320 0",
        "size 4096 1025",
        "size 320",
        "size 320 200 1",
        "size -1 200",
        "overlay",
        "overlay maybe",
        "resize 320 200",
        "",
    ] {
        assert_eq!(parse_view_message(bad), None, "{bad}");
    }
    for message in [ViewMessage::Size(640, 480), ViewMessage::Overlay(true)] {
        let line = message.line().unwrap();
        assert_eq!(parse_view_message(&line), Some(message));
    }
    assert_eq!(ViewMessage::Closed.line(), None);
}

#[test]
fn resize_message_changes_the_frame_size() {
    let listener = ViewListener::bind(token(1)).unwrap();
    let run = start(&listener, token(1), Ticking::new(true), None);
    let mut view = listener.accept(WAIT).unwrap();
    let (first, _) = view.read_frame().unwrap().unwrap();
    assert_eq!((first.width, first.height), DEFAULT_VIEW_SIZE);
    view.send(&ViewMessage::Size(320, 200)).unwrap();
    let deadline = Instant::now() + WAIT;
    loop {
        let (header, pixels) = view.read_frame().unwrap().unwrap();
        if (header.width, header.height) == (320, 200) {
            assert_eq!(pixels.len(), 320 * 200 * 4);
            break;
        }
        assert_eq!((header.width, header.height), DEFAULT_VIEW_SIZE);
        assert!(Instant::now() < deadline, "the size never changed");
    }
    // Closing the view ends the run.
    drop(view);
    let stats = run.join().unwrap().unwrap();
    assert_eq!(stats.frames.size, (320, 200));
    assert!(stats.closed);
}

/// The Studio's messages, one given before each frame; counts the frames sent.
struct Scripted {
    messages: std::collections::VecDeque<Option<ViewMessage>>,
    sizes: std::sync::mpsc::Sender<(u32, u32)>,
}

impl crate::FrameChannel for Scripted {
    fn send(&mut self, header: FrameHeader, _pixels: Vec<u8>) -> Result<()> {
        self.sizes.send((header.width, header.height)).unwrap();
        Ok(())
    }

    fn poll(&mut self) -> Option<ViewMessage> {
        self.messages.pop_front().flatten()
    }
}

/// A view nobody sees asks for no frames; the run ticks on and draws again at the next size.
#[test]
fn a_size_of_nothing_draws_no_frames_until_the_next_size() {
    let (sizes, sent) = std::sync::mpsc::channel();
    let hide = Some(ViewMessage::Size(0, 0));
    let show = Some(ViewMessage::Size(320, 200));
    // A poll that gives nothing ends a frame's messages.
    let messages = [None, hide, None, None, None, show, None].into();
    let presenter = ViewPresenter::new(Flat(100), Box::new(Scripted { messages, sizes }));
    let stats = run_view(Ticking::new(true), presenter, options(Some(5)), None).unwrap();
    assert_eq!(stats.frames.ticks, 5, "the run ticks on");
    let sent: Vec<_> = sent.try_iter().collect();
    assert_eq!(sent, [DEFAULT_VIEW_SIZE, (320, 200)]);
}

#[test]
fn no_new_frame_sends_nothing() {
    let listener = ViewListener::bind(token(2)).unwrap();
    let run = start(&listener, token(2), Ticking::new(false), Some(10));
    let mut view = listener.accept(WAIT).unwrap();
    assert!(view.read_frame().unwrap().is_none());
    let stats = run.join().unwrap().unwrap();
    assert_eq!(stats.frames.frames, 10);
    assert_eq!(stats.sent, 0);
}

/// A new data project in a folder of its own, removed on drop.
#[cfg(all(
    feature = "project",
    any(feature = "window", feature = "debug-overlay")
))]
struct Folder(std::path::PathBuf);

#[cfg(all(
    feature = "project",
    any(feature = "window", feature = "debug-overlay")
))]
impl Folder {
    fn new() -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let root =
            std::env::temp_dir().join(format!("atlas-runtime-view-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        atlas_project::create_project(&root).unwrap();
        Self(root)
    }
}

#[cfg(all(
    feature = "project",
    any(feature = "window", feature = "debug-overlay")
))]
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The copy cost of a view frame at 1280 by 720: the render and read-back on the GPU, and the
/// transfer of the frame over loopback to a reader. A measurement, run by hand:
/// `cargo test -p atlas-runtime --features window view_frame_cost -- --ignored --nocapture`.
#[cfg(all(feature = "window", feature = "project"))]
#[test]
#[ignore = "a measurement, run by hand with --ignored --nocapture"]
fn view_frame_cost_at_1280_by_720() {
    use crate::frames::GpuFrames;
    use crate::view_channel::FrameChannel as _;
    use crate::ProjectSource;
    const ROUNDS: usize = 30;
    let folder = Folder::new();
    let run = crate::project::run_project(&folder.0, |_| {}).unwrap();
    let Ok(gpu) = atlas_rhi::Gpu::shared_headless() else {
        return; // no graphics adapter
    };
    let mut frames = GpuFrames::of(&run, std::sync::Arc::new(gpu)).unwrap();
    let mut source = ProjectSource::new(run).unwrap();
    let view = source
        .next_view(Duration::from_millis(17), &InputState::default())
        .unwrap()
        .unwrap();
    let size = DEFAULT_VIEW_SIZE;
    let _ = frames.render(&view, size).unwrap();
    let ms = |d: Duration| d.as_secs_f64() * 1000.0;
    let mut readback = Vec::new();
    for _ in 0..ROUNDS {
        let started = Instant::now();
        let pixels = frames.render(&view, size).unwrap();
        readback.push(started.elapsed());
        assert_eq!(pixels.len(), 1280 * 720 * 4);
    }
    // Loopback: each frame is sent and fully read before the next one.
    let listener = ViewListener::bind(token(4)).unwrap();
    let target = ViewTarget {
        addr: listener.addr().unwrap(),
        token: token(4),
    };
    let (done, arrived) = std::sync::mpsc::channel();
    let studio = thread::spawn(move || {
        let mut view = listener.accept(WAIT).unwrap();
        while let Some(_frame) = view.read_frame().unwrap() {
            done.send(Instant::now()).unwrap();
        }
    });
    let mut channel = TcpFrameChannel::connect(&target).unwrap();
    let header = FrameHeader {
        width: size.0,
        height: size.1,
        tick: 0,
        pointer: false,
    };
    let mut transfer = Vec::new();
    for _ in 0..ROUNDS {
        let pixels = vec![100; header.byte_len()];
        let started = Instant::now();
        channel.send(header, pixels).unwrap();
        transfer.push(arrived.recv().unwrap() - started);
    }
    drop(channel);
    studio.join().unwrap();
    for (name, mut times) in [("render+readback", readback), ("loopback", transfer)] {
        times.sort_unstable();
        // api-style: allow(print) a measurement run by hand prints its figures
        eprintln!(
            "view frame 1280x720 {name}: fastest {:.2} ms, median {:.2} ms",
            ms(times[0]),
            ms(times[ROUNDS / 2])
        );
    }
}

#[cfg(feature = "debug-overlay")]
mod overlay {
    use super::*;
    use crate::view_run::ViewProject;
    use crate::ProjectSource;

    /// Reads frames until one satisfies `want`.
    fn until(view: &mut crate::view_channel::ViewConnection, want: impl Fn(&[u8]) -> bool) {
        let deadline = Instant::now() + WAIT;
        loop {
            let (_, pixels) = view.read_frame().unwrap().unwrap();
            if want(&pixels) {
                return;
            }
            assert!(Instant::now() < deadline, "the frames never changed");
        }
    }

    #[test]
    fn frames_carry_the_overlay_when_on() {
        let folder = Folder::new();
        let listener = ViewListener::bind(token(3)).unwrap();
        let target = ViewTarget {
            addr: listener.addr().unwrap(),
            token: token(3),
        };
        let path = folder.0.clone();
        let run = thread::spawn(move || {
            let project = crate::project::run_project(&path, |_| {})?;
            let channel = TcpFrameChannel::connect(&target)?;
            let presenter = ViewPresenter::new(Flat(100), Box::new(channel));
            let source = ViewProject::new(ProjectSource::new(project)?, &presenter);
            run_view(source, presenter, options(None), None)
        });
        let mut view = listener.accept(WAIT).unwrap();
        let (_, first) = view.read_frame().unwrap().unwrap();
        assert!(grey(&first), "the overlay starts hidden");
        view.send(&ViewMessage::Overlay(true)).unwrap();
        until(&mut view, |pixels| !grey(pixels));
        view.send(&ViewMessage::Overlay(false)).unwrap();
        until(&mut view, grey);
        drop(view);
        let stats = run.join().unwrap().unwrap();
        assert!(stats.closed);
    }
}
