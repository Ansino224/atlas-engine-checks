//! The check of the project's files off the interface's thread (SR-1, T-167): a check of any
//! length never holds a frame, one runs at a time, and only the newest answer of the open project
//! is shown.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use atlas_cli::Problem;
use atlas_platform::Key as PKey;

use crate::panels::console;
use crate::play::fakes::{Gate, HANG};
use crate::studio_support::{Folder, Rig, CTRL, FRAME, SCENE};

/// A check that waits at a gate, then tells its number as a problem.
#[derive(Clone, Default)]
struct Slow {
    gate: Gate,
    /// The folders checked, in order.
    asked: Arc<Mutex<Vec<PathBuf>>>,
    /// The checks at work now, and the most there were.
    at_once: Arc<AtomicUsize>,
    most: Arc<AtomicUsize>,
}

impl Slow {
    fn check(&self, root: &Path) -> Vec<Problem> {
        let now = self.at_once.fetch_add(1, Ordering::SeqCst) + 1;
        self.most.fetch_max(now, Ordering::SeqCst);
        let n = {
            let mut asked = self.asked.lock().unwrap();
            asked.push(root.to_path_buf());
            asked.len()
        };
        self.gate.pass();
        self.at_once.fetch_sub(1, Ordering::SeqCst);
        vec![Problem {
            code: "ATL-FORMAT-0001".to_owned(),
            path: "scenes/main.atl".to_owned(),
            message: format!("check {n}"),
            hint: String::new(),
        }]
    }

    fn asked(&self) -> usize {
        self.asked.lock().unwrap().len()
    }
}

/// A Studio that works in the background as the window's does, with a check the test holds.
fn rig(name: &str) -> (Rig, Slow) {
    let mut r = Rig::new(name);
    let slow = Slow::default();
    slow.gate.shut();
    let work = slow.clone();
    let studio = r.s.app_mut();
    studio.set_background(true);
    let check = &mut studio.shared_mut().check;
    check.set_work(Arc::new(move |root: &Path| Ok(work.check(root))));
    r.settle();
    (r, slow)
}

fn until(r: &mut Rig, what: &str, done: impl Fn(&Rig) -> bool) {
    let deadline = Instant::now() + HANG;
    while !done(r) {
        assert!(Instant::now() < deadline, "never: {what}");
        r.s.frame(&[], FRAME);
        std::thread::yield_now();
    }
}

/// The lines of the project check in the console's log.
fn log(r: &Rig) -> Vec<String> {
    let all = r.studio().shared().diagnostics.iter();
    let of_check = all.filter(|d| d.origin == "check");
    of_check.map(|d| d.message.clone()).collect()
}

/// The first text under the console's node `path` that `is` says it is.
fn text_under(r: &Rig, path: &[&str], is: impl Fn(&str) -> bool) -> Option<String> {
    let panel = r.panel(console::ID)?;
    let mut nodes = vec![r.under(panel, path)?];
    while let Some(n) = nodes.pop() {
        match r.tree().text(n) {
            Some(text) if is(text) => return Some(text.to_owned()),
            _ => nodes.extend(r.tree().children(n)),
        }
    }
    None
}

/// The message of the first row of the Problems view.
fn row(r: &Rig) -> Option<String> {
    let path = [console::PROBLEMS, "p0"];
    text_under(r, &path, |t| t.starts_with("check "))
}

/// What the Problems view says in place of a list.
fn says(r: &Rig) -> Option<String> {
    let known = ["Checking", "No problems"];
    text_under(r, &[], |t| known.contains(&t))
}

fn problems(r: &mut Rig) {
    let args = console::shown_problems(None);
    let shared = r.s.app_mut().shared_mut();
    shared.run(console::SHOW_PROBLEMS, args).unwrap();
    r.settle();
}

fn save(r: &mut Rig) {
    r.key(PKey::Char('S'), &[CTRL]);
}

#[test]
fn a_slow_check_never_holds_a_frame() {
    let (mut r, slow) = rig("check-slow");
    save(&mut r);
    until(&mut r, "the check runs", |_| slow.asked() == 1);
    for _ in 0..30 {
        r.s.frame(&[], FRAME);
    }
    r.click_row("ent_gamma", &[]);
    assert_eq!(r.selected(), ["ent_gamma"]);
    assert!(log(&r).is_empty(), "nothing to say yet");
    slow.gate.open();
    until(&mut r, "its problem", |r| !log(r).is_empty());
    assert_eq!(log(&r), ["scenes/main.atl: check 1"]);
    r.settle();
    assert!(!r.studio().unsettled(), "and the Studio rests");
}

/// The Problems view says it is checking until it knows, keeps the last list while a newer check
/// runs, and then shows the newer.
#[test]
fn the_problems_view_keeps_its_list_until_the_next() {
    let (mut r, slow) = rig("check-view");
    problems(&mut r);
    assert_eq!(says(&r).as_deref(), Some("Checking"));
    slow.gate.open();
    until(&mut r, "a problem", |r| row(r).is_some());
    assert_eq!(row(&r).as_deref(), Some("check 1"));
    assert!(log(&r).is_empty(), "only a save tells the log");
    slow.gate.shut();
    save(&mut r);
    until(&mut r, "the next runs", |_| slow.asked() == 2);
    r.settle();
    assert_eq!(row(&r).as_deref(), Some("check 1"), "until the next");
    slow.gate.open();
    until(&mut r, "the next", |r| row(r).as_deref() == Some("check 2"));
    assert_eq!(log(&r), ["scenes/main.atl: check 2"]);
}

#[test]
fn a_check_of_an_old_revision_is_dropped() {
    let (mut r, slow) = rig("check-old");
    save(&mut r);
    until(&mut r, "the first runs", |_| slow.asked() == 1);
    // Saved again before its answer: that answer is about files that are no more.
    save(&mut r);
    slow.gate.open();
    let deadline = Instant::now() + HANG;
    while log(&r).is_empty() {
        assert!(Instant::now() < deadline, "never: the second");
        r.s.frame(&[], FRAME);
    }
    assert_eq!(log(&r), ["scenes/main.atl: check 2"], "never the first");
    assert_eq!(slow.asked(), 2);
}

#[test]
fn only_one_check_runs_at_a_time() {
    let (mut r, slow) = rig("check-one");
    for _ in 0..5 {
        save(&mut r);
        problems(&mut r);
    }
    until(&mut r, "the first runs", |_| slow.asked() > 0);
    assert_eq!(slow.asked(), 1);
    slow.gate.open();
    until(&mut r, "the newest", |r| {
        log(r) == ["scenes/main.atl: check 2"]
    });
    for _ in 0..10 {
        r.s.frame(&[], FRAME);
    }
    assert_eq!(slow.asked(), 2, "one for all that came meanwhile");
    assert_eq!(slow.most.load(Ordering::SeqCst), 1);
}

#[test]
fn closing_the_project_ends_its_tasks() {
    let (mut r, slow) = rig("check-close");
    problems(&mut r);
    save(&mut r);
    until(&mut r, "the check runs", |_| slow.asked() == 1);
    let first = slow.asked.lock().unwrap()[0].clone();
    r.s.app_mut().close_project();
    assert!(!r.studio().shared().check.waits(), "nothing to check");
    r.settle();
    // Another project opens while the check of the first still reads: its list is its own.
    let other = Folder::project("check-other", SCENE);
    r.s.app_mut().open(other.path()).unwrap();
    r.settle();
    assert_eq!(says(&r).as_deref(), Some("Checking"));
    slow.gate.open();
    until(&mut r, "the list of the second", |r| row(r).is_some());
    let asked = slow.asked.lock().unwrap().clone();
    assert_eq!(asked.len(), 2);
    assert_ne!(asked[1], first, "the open project");
    assert_eq!(row(&r).as_deref(), Some("check 2"));
    assert!(log(&r).is_empty(), "the save was of the first project");
    // The Studio closed during a check waits for its end: nothing is cut in the middle.
    slow.gate.shut();
    save(&mut r);
    until(&mut r, "the check of the save", |_| slow.asked() == 3);
    let gate = slow.gate.clone();
    let opener = std::thread::spawn(move || gate.open());
    drop(r);
    assert_eq!(slow.at_once.load(Ordering::SeqCst), 0);
    opener.join().unwrap();
    assert_eq!(slow.most.load(Ordering::SeqCst), 1);
}

/// The list of a project that closed is never the list of the next.
#[test]
fn another_project_starts_with_no_list() {
    let (mut r, slow) = rig("check-first");
    slow.gate.open();
    problems(&mut r);
    until(&mut r, "a problem", |r| row(r).is_some());
    slow.gate.shut();
    let other = Folder::project("check-second", SCENE);
    r.s.app_mut().open(other.path()).unwrap();
    r.settle();
    assert_eq!((row(&r), says(&r).as_deref()), (None, Some("Checking")));
    slow.gate.open();
    until(&mut r, "its own", |r| row(r).as_deref() == Some("check 2"));
}

/// A save while the check reads the files writes them: the reader never stands in its way.
#[test]
fn a_save_during_a_check_writes_the_files() {
    let mut r = Rig::new("check-write");
    let gate = Gate::default();
    gate.shut();
    let pass = gate.clone();
    let studio = r.s.app_mut();
    studio.set_background(true);
    let check = &mut studio.shared_mut().check;
    check.set_work(Arc::new(move |root: &Path| {
        let open = std::fs::File::open(root.join("scenes/main.atl"))?;
        pass.pass();
        drop(open);
        Ok(Vec::new())
    }));
    for name in ["First", "Second"] {
        let args = [
            ("scene", "scenes/main.atl"),
            ("id", "ent_gamma"),
            ("name", name),
        ];
        let args: Vec<_> = args
            .iter()
            .map(|(k, v)| (*k, crate::project::text(v)))
            .collect();
        let shared = r.s.app_mut().shared_mut();
        shared
            .run("scene.entity.rename", crate::project::obj(&args))
            .unwrap();
        save(&mut r);
        until(&mut r, "the check reads", |_| gate.reached());
        let path = r.dir.path().join("scenes/main.atl");
        let disk = std::fs::read_to_string(path).unwrap();
        assert!(disk.contains(name), "{disk}");
    }
    gate.open();
    let said = &r.studio().shared().diagnostics;
    assert!(said.is_empty(), "{said:?}");
}

/// A check that cannot run, or that stops (a defect), is a line; the next save checks again.
#[test]
fn a_check_that_fails_is_a_line_and_the_next_runs() {
    let mut r = Rig::new("check-fails");
    let runs = Arc::new(AtomicUsize::new(0));
    let n = Arc::clone(&runs);
    let studio = r.s.app_mut();
    studio.set_background(true);
    let check = &mut studio.shared_mut().check;
    check.set_work(Arc::new(move |_: &Path| {
        match n.fetch_add(1, Ordering::SeqCst) {
            0 => std::panic::resume_unwind(Box::new("broken")),
            1 => Err(std::io::Error::other("no such disk").into()),
            _ => Ok(Vec::new()),
        }
    }));
    let lines = |r: &Rig| r.studio().shared().diagnostics.len();
    save(&mut r);
    until(&mut r, "the first line", |r| lines(r) == 1);
    save(&mut r);
    until(&mut r, "the second line", |r| lines(r) == 2);
    save(&mut r);
    until(&mut r, "a good check", |_| runs.load(Ordering::SeqCst) == 3);
}

/// A Studio over a script waits at the frame that asks, so its frames are the same on every
/// machine however long the launch and the check take.
#[test]
fn a_scripted_studio_gives_the_same_frames() {
    let run = |name: &str, slow: bool| -> Vec<(String, Vec<u8>)> {
        let mut r = Rig::new(name);
        std::fs::write(r.dir.path().join("scenes/broken.atl"), "{ entities: [ ").unwrap();
        let fake = crate::play::fakes::Shared::default();
        let launcher = crate::play::fakes::FakeLauncher(fake.clone());
        r.s.app_mut().set_launcher(Box::new(launcher));
        if slow {
            let check = &mut r.s.app_mut().shared_mut().check;
            check.set_work(Arc::new(|root: &Path| {
                for _ in 0..1000 {
                    std::thread::yield_now();
                }
                crate::check::check_files(root)
            }));
        }
        let mut frames = Vec::new();
        let mut keep = |r: &Rig| {
            let shared = r.studio().shared();
            let said: Vec<&str> = shared.diagnostics.iter().map(|d| &*d.code).collect();
            frames.push((format!("{:?} {said:?}", shared.play.state()), r.s.png()));
        };
        save(&mut r);
        keep(&r);
        r.key(PKey::F(5), &[]);
        assert_eq!(fake.borrow().launched.len(), 1, "at the press");
        for _ in 0..3 {
            r.s.frame(&[], FRAME);
            keep(&r);
        }
        problems(&mut r);
        keep(&r);
        frames
    };
    let (a, b) = (run("script-a", false), run("script-b", true));
    assert!(a[0].0.contains("ATL-FORMAT"), "{}", a[0].0);
    for (i, (a, b)) in a.iter().zip(&b).enumerate() {
        assert_eq!(a.0, b.0, "frame {i}");
        assert!(a.1 == b.1, "the picture of frame {i}");
    }
}
