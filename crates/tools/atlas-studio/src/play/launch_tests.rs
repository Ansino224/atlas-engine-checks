//! The launch off the interface's thread (SR-1, T-167): a start of any length never holds a
//! frame, Stop and the end of the Studio leave no process, and what a launch says is what it said
//! when the interface waited for it.

use std::path::Path;
use std::time::Instant;

use atlas_core::Result;
use atlas_platform::Key as PKey;

use super::fakes::{fake, FakeLauncher, Gate, Shared as FakeState, HANG};
use super::launch::{Launched, Outcome, Run};
use super::process::Answer;
use super::{CopySource, Play, PlayEvent, PlayMode, PlayOutput, PlayState, Prepared};
use crate::studio_support::{Folder, Rig, CTRL, FRAME, SCENE, SHIFT};

/// A Studio that works in the background as the window's does, over the fake launcher.
fn rig(name: &str) -> (Rig, FakeState) {
    let mut r = Rig::new(name);
    let fake = FakeState::default();
    r.s.app_mut()
        .set_launcher(Box::new(FakeLauncher(fake.clone())));
    r.s.app_mut().set_background(true);
    (r, fake)
}

fn state(r: &Rig) -> PlayState {
    r.studio().shared().play.state()
}

fn attached(r: &Rig) -> bool {
    r.studio().shared().play.game().attached()
}

fn until(r: &mut Rig, what: &str, done: impl Fn(&Rig) -> bool) {
    let deadline = Instant::now() + HANG;
    while !done(r) {
        assert!(Instant::now() < deadline, "never: {what}");
        r.s.frame(&[], FRAME);
        std::thread::yield_now();
    }
}

/// Ticks `play` until `done`, and gives the problems it told.
fn ticks(play: &mut Play, what: &str, done: impl Fn(&Play) -> bool) -> Vec<String> {
    let deadline = Instant::now() + HANG;
    let mut said = Vec::new();
    while !done(play) {
        assert!(Instant::now() < deadline, "never: {what}");
        said.extend(problems(&play.tick(FRAME)));
        std::thread::yield_now();
    }
    said
}

fn problems(out: &[PlayOutput]) -> Vec<String> {
    let text = |o: &PlayOutput| match o {
        PlayOutput::Problem(e) => Some(e.to_string()),
        PlayOutput::Line(_) | PlayOutput::Progress(_) | PlayOutput::PausedOnError(_) => None,
    };
    out.iter().filter_map(text).collect()
}

/// The gate of the process's start, shut.
fn shut(fake: &FakeState) -> Gate {
    let gate = fake.borrow().start_gate.clone();
    gate.shut();
    gate
}

fn reached(gate: &Gate) {
    let deadline = Instant::now() + HANG;
    while !gate.reached() {
        assert!(Instant::now() < deadline, "nothing came to the gate");
        std::thread::yield_now();
    }
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "the shape of the prepare callback"
)]
fn folder() -> Result<Prepared> {
    Ok(std::path::PathBuf::from("copy").into())
}

#[test]
fn a_slow_launch_never_holds_a_frame() {
    let (mut r, fake) = rig("launch-slow");
    let gate = shut(&fake);
    r.key(PKey::F(5), &[]);
    reached(&gate);
    // The process is being started: the Studio works as ever, and says it is starting.
    for _ in 0..30 {
        r.s.frame(&[], FRAME);
    }
    assert_eq!(state(&r), PlayState::Starting);
    r.click_row("ent_gamma", &[]);
    assert_eq!(r.selected(), ["ent_gamma"]);
    assert!(r.studio().shared().play.copying().is_none(), "copied");
    // A second press is the same launch.
    r.key(PKey::F(5), &[]);
    assert!(fake.borrow().launched.is_empty());
    gate.open();
    until(&mut r, "the run is there", attached);
    r.settle();
    assert_eq!(fake.borrow().launched.len(), 1, "one run");
    assert!(r.studio().panels().is_open(crate::panels::game::ID));
    let here = std::thread::current().id();
    let by = fake.borrow().threads.clone();
    // The first question came when the launcher was set, before the window was open.
    assert!(
        by.len() == 3 && by[1..].iter().all(|t| *t != here),
        "{by:?}"
    );
}

#[test]
fn stop_while_launching_leaves_no_process() {
    let (mut r, fake) = rig("launch-stop");
    let gate = shut(&fake);
    r.key(PKey::F(5), &[]);
    reached(&gate);
    r.key(PKey::F(5), &[SHIFT]);
    assert_eq!(state(&r), PlayState::Stopping, "Stop is taken at once");
    gate.open();
    until(&mut r, "stopped", |r| state(r) == PlayState::Stopped);
    assert_eq!(fake.borrow().alive, 0, "the process that started was ended");
    assert!(r.studio().shared().diagnostics.is_empty(), "no error");
    assert!(!r.studio().panels().is_open(crate::panels::game::ID));
    // And Play plays.
    r.settle();
    r.key(PKey::F(5), &[]);
    until(&mut r, "a run", attached);
    assert_eq!(fake.borrow().alive, 1);
}

/// Stop at every moment around the end of a launch: the process is ended by the task, or stopped
/// as any run is when it was there already.
#[test]
fn a_stop_around_the_end_of_a_launch_always_stops() {
    for round in 0..200_u32 {
        let (mut play, f) = fake();
        f.borrow_mut().stops_on_close = true;
        play.set_background(true);
        assert!(play.request(PlayEvent::Play, &mut folder).is_empty());
        for _ in 0..round * 20 {
            std::hint::spin_loop();
        }
        if round % 3 == 0 {
            play.tick(FRAME);
        }
        let mut said = problems(&play.request(PlayEvent::Stop, &mut folder));
        said.extend(ticks(&mut play, "stopped", |p| {
            p.state() == PlayState::Stopped
        }));
        assert!(said.is_empty(), "round {round}: {said:?}");
        assert_eq!(f.borrow().alive, 0, "round {round}");
    }
}

/// A run that came although Stop was pressed is stopped like any other: asked, then killed at the
/// end of its grace.
#[test]
fn a_run_that_came_after_stop_is_asked_then_killed() {
    let (mut play, f) = fake();
    play.set_background(true);
    play.request(PlayEvent::Play, &mut folder);
    play.request(PlayEvent::Stop, &mut folder);
    // The task of this launch is over; what it would have given comes by hand.
    play.launching = None;
    f.borrow_mut().killed = false;
    f.borrow_mut().closed = false;
    let done = Launched {
        fallback: None,
        outcome: Outcome::Started(Run {
            child: FakeLauncher(f.clone()).child(),
            view: None,
            shown: PlayMode::Game,
        }),
    };
    play.arrived(done, &mut Vec::new());
    assert!(f.borrow().closed, "asked");
    assert!(!play.take_launched(), "no panel comes to the front for it");
    assert_eq!(play.state(), PlayState::Stopping);
    assert!(!f.borrow().killed);
    play.tick(std::time::Duration::ZERO);
    play.tick(super::GRACE);
    assert!(f.borrow().killed);
    play.tick(FRAME);
    assert_eq!(play.state(), PlayState::Stopped);
    assert_eq!(f.borrow().alive, 0);
}

#[test]
fn a_failed_launch_gives_the_same_error() {
    type Set = fn(&FakeState);
    let cases: [(&str, Set); 4] = [
        ("the process does not start", |f| f.borrow_mut().fail = true),
        ("an old runner", |f| {
            f.borrow_mut().answer = Some(Answer::Line("atlas 0.0.1".into()));
        }),
        ("no view", |f| f.borrow_mut().view_fails = true),
        ("no view and no process", |f| {
            f.borrow_mut().view_fails = true;
            f.borrow_mut().fail = true;
        }),
    ];
    for (what, set) in cases {
        let run = |background: bool| {
            let (mut play, f) = fake();
            play.set_background(background);
            set(&f);
            let mut said = problems(&play.request(PlayEvent::Play, &mut folder));
            said.extend(ticks(&mut play, what, |p| p.launching.is_none()));
            let refused = play.refused().map(str::to_owned);
            (said, play.state(), play.shown(), refused)
        };
        let waited = run(false);
        assert!(!waited.0.is_empty(), "{what}");
        assert_eq!(run(true), waited, "{what}");
    }
    // A project that cannot be copied.
    let dir = Folder::project("launch-no-copy", SCENE);
    let copy = dir.path().join(super::COPY_DIR);
    std::fs::create_dir_all(copy.parent().unwrap()).unwrap();
    std::fs::write(&copy, "in the way").unwrap();
    let source = CopySource {
        root: dir.path().to_path_buf(),
        ..CopySource::default()
    };
    let run = |background: bool| {
        let (mut play, f) = fake();
        play.set_background(background);
        let mut prepare = || Ok(Prepared::Copy(source.clone()));
        let mut said = problems(&play.request(PlayEvent::Play, &mut prepare));
        said.extend(ticks(&mut play, "no copy", |p| p.launching.is_none()));
        assert_eq!(play.state(), PlayState::Crashed);
        assert!(f.borrow().launched.is_empty());
        said
    };
    assert!(run(false)[0].starts_with("ATL-RUN-0001"));
    assert_eq!(run(true), run(false));
}

/// A launch whose own work stops (a defect) is an error like any other, and Play plays again.
#[test]
fn a_launch_that_stops_by_itself_is_an_error() {
    struct Broken(bool);
    impl super::Launcher for Broken {
        fn launch(&mut self, folder: &Path) -> Result<Box<dyn super::RunChild>> {
            if !std::mem::replace(&mut self.0, true) {
                std::panic::resume_unwind(Box::new("broken"));
            }
            FakeLauncher(FakeState::default()).launch(folder)
        }
    }
    let mut play = Play::default();
    play.set_mode(PlayMode::Headless);
    play.set_launcher(Box::new(Broken(false)));
    play.set_background(true);
    play.request(PlayEvent::Play, &mut folder);
    let said = ticks(&mut play, "crashed", |p| p.state() == PlayState::Crashed);
    assert!(
        said.len() == 1 && said[0].starts_with("ATL-RUN-0001"),
        "{said:?}"
    );
    play.request(PlayEvent::Play, &mut folder);
    ticks(&mut play, "a run", |p| p.child.is_some());
}

/// The person leaves the project while its run starts: the start ends, its process with it, and
/// nothing of it shows in the next project.
#[test]
fn closing_the_project_ends_its_launch() {
    let (mut r, fake) = rig("launch-close");
    let gate = shut(&fake);
    r.key(PKey::F(5), &[]);
    reached(&gate);
    // A restart asked for before goes with its project too.
    r.key(PKey::F(5), &[CTRL, SHIFT]);
    assert_eq!(state(&r), PlayState::Stopping);
    r.s.app_mut().close_project();
    r.settle();
    let dir = r.dir.path().to_path_buf();
    r.s.app_mut().open(&dir).unwrap();
    r.settle();
    gate.open();
    until(&mut r, "stopped", |r| state(r) == PlayState::Stopped);
    for _ in 0..10 {
        r.s.frame(&[], FRAME);
    }
    assert_eq!(state(&r), PlayState::Stopped, "the restart went with it");
    assert_eq!((fake.borrow().alive, fake.borrow().checks), (0, 2));
    assert!(r.studio().shared().diagnostics.is_empty());
}

#[test]
fn the_studio_closed_during_a_launch_leaves_no_process() {
    let (mut r, fake) = rig("launch-exit");
    let gate = shut(&fake);
    r.key(PKey::F(5), &[]);
    reached(&gate);
    // The process comes while the Studio ends: the end waits for it.
    let opener = std::thread::spawn(move || gate.open());
    drop(r);
    opener.join().unwrap();
    let f = fake.borrow();
    assert_eq!((f.alive, f.launched.len()), (0, 1));
    assert!(f.killed, "what started was ended");
}

#[test]
fn a_file_that_changes_while_the_process_starts_is_in_the_run() {
    let (mut play, f) = fake();
    play.set_background(true);
    let dir = Folder::project("launch-late", SCENE);
    let root = dir.path().to_path_buf();
    std::fs::write(root.join("a.txt"), "before").unwrap();
    let gate = shut(&f);
    let source = CopySource {
        root: root.clone(),
        ..CopySource::default()
    };
    play.request(PlayEvent::Play, &mut || Ok(Prepared::Copy(source.clone())));
    reached(&gate);
    std::fs::write(root.join("a.txt"), "after, longer").unwrap();
    // A file of another project is not this copy's.
    play.file_changed(&root.join("other"), "a.txt").unwrap();
    let copied = || std::fs::read_to_string(root.join(super::COPY_DIR).join("a.txt")).unwrap();
    assert_eq!(copied(), "before");
    play.file_changed(&root, "a.txt").unwrap();
    assert_eq!(copied(), "after, longer");
    gate.open();
    ticks(&mut play, "a run", |p| p.child.is_some());
}

/// What was set while the process started reaches it.
#[test]
fn what_is_set_during_a_launch_reaches_the_run() {
    let (mut play, f) = fake();
    play.set_background(true);
    let gate = shut(&f);
    play.request(PlayEvent::Play, &mut folder);
    reached(&gate);
    play.set_scale(200);
    play.set_pause_on_error(true);
    play.game_mut().set_size((640, 360));
    gate.open();
    ticks(&mut play, "a run", |p| p.child.is_some());
    assert_eq!(f.borrow().sent, ["pause-on-error on", "scale 200"]);
    assert_eq!(f.borrow().sizes, [(640, 360)]);
}

/// A busy machine takes its time to answer: Play stays on, a press waits for the answer, and one
/// that never comes is an error of that press, not of the runner (owner, 2026-12-23).
#[test]
fn a_slow_runner_does_not_turn_play_off() {
    let f = FakeState::default();
    let mut play = Play::default();
    play.set_background(true);
    let gate = f.borrow().check_gate.clone();
    gate.shut();
    play.set_launcher(Box::new(FakeLauncher(f.clone())));
    reached(&gate);
    // The answer is on its way: nothing is said and a press is taken.
    for _ in 0..5 {
        assert!(play.tick(super::RECHECK).is_empty());
    }
    assert_eq!((play.state(), play.refused()), (PlayState::Stopped, None));
    assert!(play.request(PlayEvent::Play, &mut folder).is_empty());
    assert_eq!(play.state(), PlayState::Starting);
    gate.open();
    let said = ticks(&mut play, "a run", |p| p.child.is_some());
    assert!(said.is_empty(), "{said:?}");
    assert_eq!(f.borrow().launched.len(), 1, "one run");

    // No answer at all: at the start of the Studio nothing is wrong yet.
    f.borrow_mut().answer = Some(Answer::Silent);
    let mut play = Play::default();
    play.set_launcher(Box::new(FakeLauncher(f.clone())));
    assert!(problems(&play.tick(FRAME)).is_empty());
    assert_eq!((play.state(), play.refused()), (PlayState::Stopped, None));
    // The press says it, and the next press plays.
    let said = problems(&play.request(PlayEvent::Play, &mut folder));
    assert!(
        said.len() == 1 && said[0].starts_with("ATL-RUN-0001"),
        "{said:?}"
    );
    assert_eq!((play.state(), play.refused()), (PlayState::Crashed, None));
    f.borrow_mut().answer = None;
    assert!(problems(&play.request(PlayEvent::Play, &mut folder)).is_empty());
    assert!(play.child.is_some());
}

/// Stop, and the end of the Studio, do not wait for a runner that hangs, whoever asked it.
#[test]
fn stop_does_not_wait_for_a_runner_that_hangs() {
    let f = FakeState::default();
    let gate = f.borrow().check_gate.clone();
    gate.shut();
    let pressed = || {
        let mut play = Play::default();
        play.set_background(true);
        play.set_launcher(Box::new(FakeLauncher(f.clone())));
        play.request(PlayEvent::Play, &mut folder);
        reached(&gate);
        play
    };
    let mut play = pressed();
    play.request(PlayEvent::Stop, &mut folder);
    let said = ticks(&mut play, "stopped", |p| p.state() == PlayState::Stopped);
    assert!(said.is_empty(), "{said:?}");
    assert!(play.refused().is_none());
    drop(pressed());
    assert!(f.borrow().launched.is_empty());
}

/// A refused runner is asked again while Play is disabled: never on a frame.
#[test]
fn a_slow_answer_of_the_runner_never_holds_a_frame() {
    let (mut play, f) = fake();
    play.set_background(true);
    f.borrow_mut().answer = Some(Answer::Missing);
    play.request(PlayEvent::Play, &mut folder);
    let said = ticks(&mut play, "refused", |p| {
        p.state() == PlayState::Unavailable
    });
    assert!(
        said.len() == 1 && said[0].starts_with("ATL-RUN-0005"),
        "{said:?}"
    );
    assert_eq!(play.refused(), Some("ATL-RUN-0005"));
    let gate = f.borrow().check_gate.clone();
    gate.shut();
    let asked = f.borrow().checks;
    play.tick(super::RECHECK);
    reached(&gate);
    for _ in 0..5 {
        assert!(play.tick(super::RECHECK).is_empty());
    }
    f.borrow_mut().answer = None;
    gate.open();
    ticks(&mut play, "back", |p| p.state() == PlayState::Stopped);
    assert_eq!(f.borrow().checks, asked + 1, "one question at a time");
    assert_eq!(play.refused(), None);
}
