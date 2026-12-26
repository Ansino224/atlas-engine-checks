//! Pause and Stop over a run in a real child process and real time (SA-17): the child is this
//! test binary again, running [`run_child`] as `atlas run --control --view` does (its control
//! lines from standard input, its frames over the loopback view). A run that never answers is
//! killed within the grace, the buttons work while the game holds the input and while nothing
//! reads the view, and no run outlives the Studio.

use std::io::{Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use atlas_core::Result;
use atlas_platform::{ButtonState, Key as PKey, MouseButton, PlatformEvent};
use atlas_runtime::camera::CameraAt;
use atlas_runtime::{
    read_controls, run_view, Controls, FrameRenderer, ProjectSource, TcpFrameChannel, View,
    ViewInput, ViewListener, ViewOptions, ViewPresenter, ViewTarget, ViewToken,
};

use super::view::{random_token, Frame, FrameSource, LoopbackView, ViewAddress};
use super::{process, Launcher, PlayState, RunChild, ENDING, GRACE};
use crate::session::{Session, ThemeChoice};
use crate::shell::Studio;
use crate::strings::Lang;
use crate::studio_support::{key, options, Folder, SHIFT};

const HELPER: &str = "play::stop_tests::run_child";
const KIND: &str = "ATLAS_STUDIO_TEST_RUN";

const SCENE: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_world\", name: \"World\" },
  ],
}
";

/// Frames of one colour.
struct Plain;

impl FrameRenderer for Plain {
    fn render(&mut self, _view: &View, (w, h): (u32, u32)) -> Result<Vec<u8>> {
        Ok(vec![90; w as usize * h as usize * 4])
    }
}

/// The child's side: nothing unless this process was started as a run by [`Launch`].
#[test]
fn run_child() {
    let var = |name: &str| std::env::var(name).ok();
    let Some(kind) = var(KIND) else { return };
    let get = |name: &str| var(&format!("{KIND}_{name}")).unwrap();
    // Kept open until this process is gone: the test reads its end.
    let mut life = TcpStream::connect(get("LIFE")).unwrap();
    if kind == "sits" {
        // Until the test lets it go, or is gone itself.
        let _ = life.read(&mut [0]);
        std::process::exit(0);
    }
    let target = ViewTarget::parse(&get("VIEW"), &get("TOKEN")).unwrap();
    let channel = TcpFrameChannel::connect(&target).unwrap();
    if kind == "deaf" {
        println!("\natlas run: started deaf scene scenes/main.atl entities 1");
        std::thread::sleep(Duration::from_mins(2));
        std::process::exit(3);
    }
    if kind == "leaves" {
        // It ends and leaves a process that holds its output open.
        println!(
            "
atlas run: started leaving scene scenes/main.atl entities 1"
        );
        let mut child = Command::new(std::env::current_exe().unwrap());
        child
            .args(["--exact", HELPER, "--nocapture"])
            .env(KIND, "sits");
        child.spawn().unwrap();
        std::process::exit(0);
    }
    let run = atlas_cli::run::load(Path::new(&get("FOLDER")), |_| {}).unwrap();
    println!("\n{}", run.started_line());
    let source = ProjectSource::new(run).unwrap();
    let presenter = ViewPresenter::new(Plain, Box::new(channel));
    let view = ViewOptions {
        max_frames: None,
        fps: Some(60.0),
    };
    let lines = read_controls(std::io::stdin());
    let mut poll = || lines.try_recv().ok();
    let mut out = |line: String| println!("{line}");
    let controls = Controls {
        poll: &mut poll,
        out: &mut out,
        errors: None,
    };
    let stats = run_view(source, presenter, view, Some(controls)).unwrap();
    // A game that quits ends its run as `atlas run --view` does (GS-2b): the line, then exit 0.
    if let Some(tick) = stats.frames.quit {
        println!("atlas run: quit at tick {tick}");
    }
    if kind == "slow-end" {
        // It answered; its process then ends when the test says so, as a busy machine takes
        // its time to tear one down (0.26 to 0.78 s measured on a quiet one, 2026-12-07).
        let _ = life.read(&mut [0]);
    }
    std::process::exit(0);
}

/// A view nobody reads: the run connects and its frames fill the socket.
struct Unread;

impl FrameSource for Unread {
    fn take(&mut self) -> Option<Frame> {
        None
    }
    fn resize(&mut self, _size: (u32, u32)) {}
    fn input(&mut self, _input: ViewInput) {}
    fn fps(&self) -> Option<u32> {
        None
    }
    fn wake_with(&mut self, _wake: crate::wake::Wake) {}
}

/// Starts this test binary as the run.
pub(crate) struct Launch {
    kind: &'static str,
    read: bool,
    life: String,
}

impl Launcher for Launch {
    fn launch(&mut self, _folder: &Path) -> Result<Box<dyn RunChild>> {
        unreachable!("the tests play in the Game panel")
    }

    fn open_view(&mut self) -> Result<(Box<dyn FrameSource>, ViewAddress)> {
        if self.read {
            let (view, address) = LoopbackView::open()?;
            return Ok((Box::new(view), address));
        }
        let token = ViewToken::from_bytes(random_token())?;
        let hex = token.to_hex();
        let listener = ViewListener::bind(token)?;
        let address = ViewAddress::new(listener.addr()?.to_string(), hex);
        std::thread::spawn(move || {
            let connection = listener.accept(Duration::from_mins(1));
            std::thread::sleep(Duration::from_mins(1));
            drop(connection);
        });
        Ok((Box::new(Unread), address))
    }

    fn launch_view(
        &mut self,
        folder: &Path,
        view: &ViewAddress,
        _camera: Option<&CameraAt>,
    ) -> Result<Box<dyn RunChild>> {
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args(["--exact", HELPER, "--nocapture", "--test-threads=1"])
            .env(KIND, self.kind)
            .env(format!("{KIND}_FOLDER"), folder)
            .env(format!("{KIND}_VIEW"), &view.addr)
            .env(format!("{KIND}_TOKEN"), &view.token)
            .env(format!("{KIND}_LIFE"), &self.life);
        process::start(command)
    }
}

/// The connections the runs keep open while they live.
pub(crate) struct Life(TcpListener);

impl Life {
    /// The connection of the run that started.
    pub(crate) fn of_run(&self) -> TcpStream {
        self.0.accept().unwrap().0
    }
}

/// Whether the process that holds the other end of `life` ends within `bound`.
pub(crate) fn ends(life: &mut TcpStream, bound: Duration) -> bool {
    life.set_read_timeout(Some(bound)).unwrap();
    match life.read(&mut [0]) {
        Ok(n) => n == 0,
        Err(e) => e.kind() == std::io::ErrorKind::ConnectionReset,
    }
}

/// A launcher of runs of `kind` (`deaf` never reads its control lines) whose view is read or not.
pub(crate) fn launch(kind: &'static str, read: bool) -> (Launch, Life) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let life = listener.local_addr().unwrap().to_string();
    (Launch { kind, read, life }, Life(listener))
}

/// A Studio with a small project open and such a launcher.
pub(crate) fn studio(
    test: &str,
    kind: &'static str,
    read: bool,
) -> (Session<Studio>, Folder, Life) {
    let dir = Folder::project(test, SCENE);
    let mut s = Session::studio(
        crate::tests::bridge(),
        &options((1280, 720), Lang::En, ThemeChoice::Dark),
    );
    s.app_mut().open(dir.path()).unwrap();
    let (launcher, life) = launch(kind, read);
    s.app_mut().set_launcher(Box::new(launcher));
    s.app_mut().shared_mut().play.set_background(true);
    s.settle();
    (s, dir, life)
}

pub(crate) fn state(s: &Session<Studio>) -> PlayState {
    s.app().shared().play.state()
}

fn codes(s: &Session<Studio>) -> Vec<String> {
    let lines = s.app().shared().diagnostics.iter();
    lines.map(|d| d.code.clone()).collect()
}

/// Frames in real time, the first with `events`, until `done`; fails after `bound`. Gives how
/// long it took.
fn until(
    s: &mut Session<Studio>,
    (what, bound): (&str, Duration),
    events: &[PlatformEvent],
    mut done: impl FnMut(&Session<Studio>) -> bool,
) -> Duration {
    let start = Instant::now();
    let mut last = start;
    s.frame(events, Duration::ZERO);
    while !done(s) {
        assert!(start.elapsed() < bound, "never: {what}; {:?}", state(s));
        std::thread::sleep(Duration::from_millis(4));
        let now = Instant::now();
        s.frame(&[], now - last);
        last = now;
    }
    start.elapsed()
}

/// A guard against a hang only (a start, a frame, a pause the test waits for), never a speed
/// claim: three agents' builds stretched short guards past, 2026-12-06.
const SOON: Duration = Duration::from_mins(5);
/// What a stop may take past the grace: the kill and the reading of the end.
const MARGIN: Duration = Duration::from_secs(8);
/// The longest the product lets a stop take (input time, which these frames give in real
/// time): the grace to answer, [`ENDING`] for the process to end, the kill, and as long again
/// before a process the system does not end is let go. The wait is that bound plus [`MARGIN`],
/// never shorter than the product's own (a wait of the grace plus the margin failed a loaded T2
/// on a run that answered, 2026-12-11).
const STOP_BOUND: Duration = GRACE.saturating_add(ENDING.saturating_mul(2));

fn play(s: &mut Session<Studio>) {
    let press = [key(PKey::F(5), true), key(PKey::F(5), false)];
    until(s, ("running", SOON), &press, |s| {
        state(s) == PlayState::Running
    });
}

fn moved((x, y): (f64, f64)) -> PlatformEvent {
    PlatformEvent::MouseMove { x, y }
}

fn left(down: bool) -> PlatformEvent {
    PlatformEvent::MouseButton {
        button: MouseButton::Left,
        state: if down {
            ButtonState::Pressed
        } else {
            ButtonState::Released
        },
    }
}

/// The middle of the button `name` of the play group.
pub(crate) fn button(s: &Session<Studio>, name: &str) -> (f64, f64) {
    use crate::chrome::{HEADER, RUN_BAR};
    let node = s.node(&["studio", HEADER, RUN_BAR, name]).expect("shown");
    let r = s.host().tree().layout_abs_rect(node).expect("laid out");
    (f64::from(r.x + r.w / 2.0), f64::from(r.y + r.h / 2.0))
}

/// A press and a release of the button `name`, as a hand makes them: frames apart.
fn press(s: &mut Session<Studio>, name: &str) {
    let at = button(s, name);
    for e in [moved(at), left(true), left(false)] {
        s.frame(&[e], Duration::from_millis(4));
    }
}

/// A click on the game's picture, which gives it the input.
fn capture(s: &mut Session<Studio>) {
    until(s, ("a frame of the run", SOON), &[], |s| {
        s.app().game_picture(s.host().tree()).is_some()
    });
    let r = s.app().game_rect(s.host().tree()).expect("shown");
    let at = (f64::from(r.x + r.w / 2), f64::from(r.y + r.h / 2));
    for e in [moved(at), left(true), left(false)] {
        s.frame(&[e], Duration::from_millis(4));
    }
    assert!(s.app().game_has_input());
}

/// The text of the play group's buttons.
fn bar_texts(s: &Session<Studio>) -> Vec<String> {
    use crate::chrome::{HEADER, RUN_BAR};
    let tree = s.host().tree();
    let mut stack = vec![s.node(&["studio", HEADER, RUN_BAR]).unwrap()];
    let mut out = Vec::new();
    while let Some(n) = stack.pop() {
        out.extend(tree.text(n).map(str::to_owned));
        stack.extend(tree.children(n));
    }
    out
}

fn stopped(s: &mut Session<Studio>, what: &str) -> Duration {
    until(s, (what, STOP_BOUND + MARGIN), &[], |s| {
        state(s) == PlayState::Stopped
    })
}

/// Frames that give the run no time, until `done`: what the Studio does after a time it does not
/// do here, so the machine's load decides nothing and what happens is the run's own doing.
fn without_time(
    s: &mut Session<Studio>,
    what: &str,
    mut done: impl FnMut(&Session<Studio>) -> bool,
) {
    let start = Instant::now();
    s.frame(&[], Duration::ZERO);
    while !done(s) {
        assert!(start.elapsed() < SOON, "never: {what}; {:?}", state(s));
        std::thread::sleep(Duration::from_millis(4));
        s.frame(&[], Duration::ZERO);
    }
}

fn is_stopped(s: &Session<Studio>) -> bool {
    state(s) == PlayState::Stopped
}

#[test]
fn stop_ends_a_run_that_does_not_answer() {
    let (mut s, _dir, life) = studio("stop-deaf", "deaf", true);
    play(&mut s);
    let mut run = life.of_run();
    press(&mut s, "stop");
    assert_eq!(state(&s), PlayState::Stopping);
    s.frame(&[], Duration::from_millis(4));
    assert!(
        bar_texts(&s).iter().any(|t| t == "Stopping"),
        "{:?}",
        bar_texts(&s)
    );
    let took = stopped(&mut s, "stopped");
    assert!(
        took + Duration::from_millis(100) >= GRACE,
        "asked first: {took:?}"
    );
    assert!(ends(&mut run, MARGIN), "the process is gone");
    assert!(
        codes(&s).iter().any(|c| c == "ATL-RUN-0003"),
        "{:?}",
        codes(&s)
    );
    s.frame(&[], Duration::from_millis(4));
    assert!(!bar_texts(&s).iter().any(|t| t == "Stopping"));
    // The Studio is back at editing: Play plays again.
    play(&mut s);
    drop(life.of_run());
}

#[test]
fn pause_and_stop_work_while_the_game_holds_the_input() {
    let (mut s, _dir, life) = studio("stop-captured", "run", true);
    play(&mut s);
    let mut run = life.of_run();
    capture(&mut s);
    press(&mut s, "pause");
    assert_eq!(state(&s), PlayState::Paused, "the press reached the button");
    assert!(
        !s.app().game_has_input(),
        "a press on the chrome takes the input back"
    );
    until(&mut s, ("the run says it paused", SOON), &[], |s| {
        let mut lines = s.app().shared().diagnostics.iter();
        lines.any(|d| d.message.contains("paused at tick"))
    });
    // The keys work while the game holds the input, as before.
    capture(&mut s);
    s.frame(
        &[key(PKey::F(6), true), key(PKey::F(6), false)],
        Duration::from_millis(4),
    );
    assert_eq!(state(&s), PlayState::Running);
    assert!(s.app().game_has_input());
    press(&mut s, "stop");
    assert!(!s.app().game_has_input());
    assert!(matches!(
        state(&s),
        PlayState::Stopping | PlayState::Stopped
    ));
    without_time(&mut s, "stopped by the button", is_stopped);
    assert!(ends(&mut run, MARGIN), "the process is gone");
    assert!(
        !codes(&s).iter().any(|c| c == "ATL-RUN-0003"),
        "it answered"
    );
    // And Shift+F5.
    play(&mut s);
    let mut run = life.of_run();
    capture(&mut s);
    let keys = [
        key(SHIFT, true),
        key(PKey::F(5), true),
        key(PKey::F(5), false),
        key(SHIFT, false),
    ];
    s.frame(&keys, Duration::from_millis(4));
    without_time(&mut s, "stopped by Shift+F5", is_stopped);
    assert!(ends(&mut run, MARGIN));
}

#[test]
fn a_run_that_answered_is_not_killed_while_its_process_ends() {
    let (mut s, _dir, life) = studio("stop-slow-end", "slow-end", true);
    play(&mut s);
    let mut run = life.of_run();
    press(&mut s, "stop");
    without_time(&mut s, "the run answers", |s| {
        let mut lines = s.app().shared().diagnostics.iter();
        lines.any(|d| d.message.contains("stopped at tick"))
    });
    // Longer than the grace, and its process is still there.
    let frame = Duration::from_millis(100);
    let mut passed = Duration::ZERO;
    while passed < GRACE + Duration::from_secs(1) {
        s.frame(&[], frame);
        passed += frame;
    }
    assert_eq!(state(&s), PlayState::Stopping);
    run.write_all(&[1]).unwrap();
    without_time(&mut s, "stopped", is_stopped);
    assert!(ends(&mut run, SOON), "the process is gone");
    assert!(
        !codes(&s).iter().any(|c| c == "ATL-RUN-0003"),
        "it answered: {:?}",
        codes(&s)
    );
}

#[test]
fn stop_works_while_the_view_is_not_read() {
    let (mut s, _dir, life) = studio("stop-unread", "run", false);
    play(&mut s);
    let mut run = life.of_run();
    // Many frames of the default size: the socket is full.
    let start = Instant::now();
    until(&mut s, ("a second of frames", SOON), &[], |_| {
        start.elapsed() > Duration::from_secs(1)
    });
    press(&mut s, "stop");
    let took = stopped(&mut s, "stopped");
    assert!(ends(&mut run, MARGIN), "the process is gone");
    // It answered and ended by itself: its unread frames did not hold its end until the kill.
    assert!(
        !codes(&s).iter().any(|c| c == "ATL-RUN-0003"),
        "killed after {took:?}: {:?}",
        codes(&s)
    );
}

#[test]
fn closing_the_studio_leaves_no_run_behind() {
    for kind in ["run", "deaf"] {
        let (mut s, dir, life) = studio(&format!("stop-close-{kind}"), kind, true);
        play(&mut s);
        let mut run = life.of_run();
        let start = Instant::now();
        drop(s);
        assert!(start.elapsed() < MARGIN, "{kind}: closing does not wait");
        assert!(ends(&mut run, MARGIN), "{kind}: the process is gone");
        drop(dir);
    }
}

#[test]
fn a_run_that_leaves_a_process_behind_still_ends() {
    let (mut s, _dir, life) = studio("stop-leaves", "leaves", true);
    let press = [key(PKey::F(5), true), key(PKey::F(5), false)];
    until(&mut s, ("running", SOON), &press, |s| {
        state(s) != PlayState::Starting
    });
    drop(life.of_run());
    // The process it left holds its output open until the test lets it go.
    let mut left = life.of_run();
    until(&mut s, ("stopped", SOON), &[], is_stopped);
    assert!(
        !ends(&mut left, Duration::from_millis(1)),
        "the end did not wait for the process it left"
    );
}

/// A script that quits the game in tick 20 (GS-2b).
const QUIT_AS: &str = "int ticks = 0;\nvoid tick() { ticks += 1; if (ticks == 21) quit_game(); }\n";

#[test]
fn a_game_that_quits_stops_play_without_a_crash() {
    let (mut s, dir, life) = studio("stop-quits", "run", true);
    let scripts = dir.path().join("scripts");
    std::fs::create_dir_all(&scripts).unwrap();
    std::fs::write(scripts.join("quit.as"), QUIT_AS).unwrap();
    play(&mut s);
    let mut run = life.of_run();
    // The run ends by itself: no Stop is pressed.
    until(&mut s, ("the game quit", SOON), &[], |s| {
        state(s) != PlayState::Running
    });
    until(&mut s, ("stopped", SOON), &[], |s| {
        state(s) == PlayState::Stopped
    });
    assert!(ends(&mut run, MARGIN), "the process is gone");
    let lines: Vec<String> = s
        .app()
        .shared()
        .diagnostics
        .iter()
        .map(|d| d.message.clone())
        .collect();
    assert!(
        lines.iter().any(|m| m.contains("quit at tick 20")),
        "{lines:?}"
    );
    assert!(
        !codes(&s).iter().any(|c| c == "ATL-RUN-0002"),
        "no crash report: {:?}",
        codes(&s)
    );
    // The Studio is back at editing: Play plays again.
    play(&mut s);
    drop(life.of_run());
}

/// A process the system does not end.
struct Immortal(std::sync::Arc<std::sync::atomic::AtomicBool>);

impl RunChild for Immortal {
    fn send(&mut self, _line: &str) -> bool {
        true
    }
    fn close_input(&mut self) {}
    fn lines(&mut self) -> Vec<String> {
        Vec::new()
    }
    fn exit(&mut self) -> Option<super::Exit> {
        None
    }
    fn kill(&mut self) {
        self.0.store(true, std::sync::atomic::Ordering::SeqCst);
    }
}

impl Launcher for Immortal {
    fn launch(&mut self, _folder: &Path) -> Result<Box<dyn RunChild>> {
        Ok(Box::new(Immortal(self.0.clone())))
    }
}

#[test]
fn a_killed_run_the_system_does_not_end_is_let_go() {
    let killed = std::sync::Arc::<std::sync::atomic::AtomicBool>::default();
    let dead = || killed.load(std::sync::atomic::Ordering::SeqCst);
    let mut play = super::Play::new(GRACE);
    play.set_launcher(Box::new(Immortal(std::sync::Arc::clone(&killed))));
    play.set_mode(super::PlayMode::Headless);
    let mut copy = || Ok(std::path::PathBuf::from("copy").into());
    play.request(super::PlayEvent::Play, &mut copy);
    play.request(super::PlayEvent::Stop, &mut copy);
    let ms = Duration::from_millis;
    play.tick(ms(0));
    play.tick(GRACE.saturating_sub(ms(1)));
    assert!(!dead(), "asked first");
    play.tick(ms(1));
    assert!(dead());
    play.tick(GRACE.saturating_sub(ms(1)));
    assert_eq!(play.state(), PlayState::Stopping);
    play.tick(ms(1));
    assert_eq!(play.state(), PlayState::Stopped);
}
