//! The run copy off the interface's thread (SA-15): the Studio stays usable while it is made, its
//! progress shows, Stop cancels it, its errors are the console's, and it is the same copy.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use atlas_platform::Key as PKey;

use super::tests::{FakeLauncher, Shared as FakeState};
use super::{copy_project, CopyProgress, CopySource, CopyTask, PlayState};
use crate::chrome::{STATUS, STATUS_H};
use crate::project::{obj, text};
use crate::studio_support::{Rig, FRAME, SCENE, SHIFT};

/// How long a test waits for the copy before it calls it hung: a guard against a hang only,
/// never a speed claim (three agents' builds stretched short guards past, 2026-12-06).
const HANG: Duration = Duration::from_mins(5);

/// A Studio that copies in the background, its copies held until the test lets them go.
fn rig(name: &str) -> (Rig, FakeState, Arc<AtomicBool>) {
    let mut r = Rig::new(name);
    let fake = FakeState::default();
    r.s.app_mut()
        .set_launcher(Box::new(FakeLauncher(fake.clone())));
    let play = &mut r.s.app_mut().shared_mut().play;
    play.set_background(true);
    let hold = Arc::clone(&play.hold);
    hold.store(true, Ordering::Relaxed);
    (r, fake, hold)
}

fn state(r: &Rig) -> PlayState {
    r.studio().shared().play.state()
}

/// Runs frames until `done`, or fails after a minute.
fn until(r: &mut Rig, what: &str, done: impl Fn(&Rig) -> bool) {
    let deadline = Instant::now() + HANG;
    while !done(r) {
        assert!(Instant::now() < deadline, "never: {what}");
        r.s.frame(&[], FRAME);
        std::thread::yield_now();
    }
}

fn percent(r: &Rig) -> Option<String> {
    let node = r.s.node(&["studio", STATUS, "copy", "percent"])?;
    r.tree().text(node).map(str::to_owned)
}

fn console(r: &Rig) -> String {
    let all = &r.studio().shared().diagnostics;
    let lines: Vec<String> = all
        .iter()
        .map(|d| format!("{} {}", d.code, d.message))
        .collect();
    lines.join("\n")
}

#[test]
fn a_large_first_copy_does_not_block_the_interface() {
    let (mut r, fake, hold) = rig("copy-large");
    let root = r.dir.path().to_path_buf();
    std::fs::create_dir_all(root.join("data")).unwrap();
    for i in 0..300_u32 {
        let byte = u8::try_from(i % 251).unwrap();
        std::fs::write(root.join(format!("data/{i}.bin")), vec![byte; 20_000]).unwrap();
    }
    std::fs::write(root.join("data/huge.bin"), vec![7; 5_000_000]).unwrap();
    r.settle();
    r.key(PKey::F(5), &[]);
    // The press returned with the copy under way: no run yet, and its progress in the status bar.
    assert_eq!(state(&r), PlayState::Starting);
    assert!(fake.borrow().launched.is_empty(), "no run before its copy");
    r.settle();
    assert_eq!(percent(&r).as_deref(), Some("0%"));
    let bar = r.s.node(&["studio", STATUS]).unwrap();
    assert!((r.tree().layout_abs_rect(bar).unwrap().h - STATUS_H).abs() < 0.5);
    // The interface works meanwhile: select, rename, undo.
    r.click_row("ent_gamma", &[]);
    assert_eq!(r.selected(), ["ent_gamma"]);
    let rename = [
        ("scene", "scenes/main.atl"),
        ("id", "ent_gamma"),
        ("name", "Late"),
    ];
    let rename: Vec<_> = rename.iter().map(|(k, v)| (*k, text(v))).collect();
    let shared = r.s.app_mut().shared_mut();
    shared.run("scene.entity.rename", obj(&rename)).unwrap();
    r.settle();
    assert_eq!(r.entity_name("ent_gamma").as_deref(), Some("Late"));
    assert_eq!(state(&r), PlayState::Starting, "still copying");
    // A file that changes on disk during the copy is in it.
    let changed = root.join("data/0.bin");
    std::fs::write(&changed, b"changed during the copy").unwrap();
    for _ in 0..90 {
        r.s.frame(&[], FRAME);
    }
    hold.store(false, Ordering::Relaxed);
    until(&mut r, "the run starts", |_| {
        !fake.borrow().launched.is_empty()
    });
    assert_eq!(state(&r), PlayState::Starting);
    let folder = fake.borrow().launched[0].clone();
    for i in 1..300_u32 {
        let made = std::fs::read(folder.join(format!("data/{i}.bin"))).unwrap();
        let byte = u8::try_from(i % 251).unwrap();
        assert!(
            made.len() == 20_000 && made.iter().all(|b| *b == byte),
            "{i}"
        );
    }
    assert_eq!(
        std::fs::read(folder.join("data/huge.bin")).unwrap(),
        vec![7; 5_000_000]
    );
    let made = std::fs::read(folder.join("data/0.bin")).unwrap();
    assert_eq!(made, b"changed during the copy");
    // The documents are those of the press.
    let scene = std::fs::read_to_string(folder.join("scenes/main.atl")).unwrap();
    assert_eq!(scene, SCENE);
    r.settle();
    assert_eq!(percent(&r), None, "the progress goes when the run starts");
    assert!(r.studio().panels().is_open(crate::panels::game::ID));
}

#[test]
fn stop_cancels_the_copy_and_play_starts_again() {
    let (mut r, fake, hold) = rig("copy-cancel");
    let root = r.dir.path().to_path_buf();
    std::fs::write(root.join("a.bin"), vec![1; 100_000]).unwrap();
    r.key(PKey::F(5), &[]);
    assert_eq!(state(&r), PlayState::Starting);
    r.key(PKey::F(5), &[SHIFT]);
    // The held copy ends by the cancel alone, with no run, no error and no kill.
    until(&mut r, "stopped", |r| state(r) == PlayState::Stopped);
    r.settle();
    assert!(fake.borrow().launched.is_empty());
    assert!(!console(&r).contains("ATL-RUN"), "{}", console(&r));
    assert_eq!(percent(&r), None);
    // Closing the project ends a copy too.
    r.key(PKey::F(5), &[]);
    assert_eq!(state(&r), PlayState::Starting);
    r.s.app_mut().close_project();
    assert_eq!(state(&r), PlayState::Stopped);
    let dir = r.dir.path().to_path_buf();
    r.s.app_mut().open(&dir).unwrap();
    hold.store(false, Ordering::Relaxed);
    r.settle();
    r.key(PKey::F(5), &[]);
    until(&mut r, "the run starts", |_| {
        !fake.borrow().launched.is_empty()
    });
    let folder = fake.borrow().launched[0].clone();
    assert_eq!(
        std::fs::read(folder.join("a.bin")).unwrap(),
        vec![1; 100_000]
    );
}

#[test]
fn a_copy_that_fails_is_a_console_line() {
    let (mut r, fake, hold) = rig("copy-fails");
    hold.store(false, Ordering::Relaxed);
    // A file where the copy's folder goes.
    let copy = r.dir.path().join(super::COPY_DIR);
    std::fs::create_dir_all(copy.parent().unwrap()).unwrap();
    std::fs::write(&copy, "in the way").unwrap();
    r.key(PKey::F(5), &[]);
    until(&mut r, "crashed", |r| state(r) == PlayState::Crashed);
    r.settle();
    assert!(fake.borrow().launched.is_empty());
    assert!(console(&r).contains("ATL-RUN-0001"), "{}", console(&r));
}

#[test]
fn a_cancelled_copy_stops_inside_a_file_and_is_made_whole_next_time() {
    let dir = crate::studio_support::Folder::project("copy-cut", SCENE);
    let big = dir.path().join("big.bin");
    std::fs::write(&big, vec![9; 3_000_000]).unwrap();
    let source = CopySource {
        root: dir.path().to_path_buf(),
        ..CopySource::default()
    };
    let held = Arc::new(AtomicBool::new(true));
    let task = CopyTask::start(source.clone(), CopyTask::held(&held)).unwrap();
    assert!(!task.ended());
    task.cancel();
    assert_eq!(task.finish().unwrap(), None);
    let progress = CopyProgress::default();
    let folder = copy_project(&source, &progress).unwrap().unwrap();
    assert_eq!(
        std::fs::read(folder.join("big.bin")).unwrap().len(),
        3_000_000
    );
    assert_eq!(progress.percent(), 100);
    // A copy of the right length cut before its end has not the file's time: it is made again.
    let cut = folder.join("big.bin");
    std::fs::write(&cut, vec![0; 3_000_000]).unwrap();
    copy_project(&source, &CopyProgress::default()).unwrap();
    assert!(std::fs::read(&cut).unwrap().iter().all(|b| *b == 9));
}

#[test]
fn a_cancelled_copy_writes_no_file() {
    let dir = crate::studio_support::Folder::project("copy-none", SCENE);
    let (from, to) = (dir.path().join("from.bin"), dir.path().join("to.bin"));
    std::fs::write(&from, "new").unwrap();
    std::fs::write(&to, "what was there").unwrap();
    let progress = CopyProgress::default();
    progress.cancel();
    super::copy::copy_files(&[(from, to.clone())], &progress).unwrap();
    assert_eq!(std::fs::read(&to).unwrap(), b"what was there");
}

/// A file copied before it changed is copied again before the run starts.
#[test]
fn a_file_that_changes_behind_the_copy_is_in_the_run() {
    let dir = crate::studio_support::Folder::project("copy-late", SCENE);
    let root = dir.path().to_path_buf();
    for name in ["a.txt", "b.txt"] {
        std::fs::write(root.join(name), "before").unwrap();
    }
    let (mut play, fake) = super::tests::fake();
    play.set_background(true);
    let source = CopySource {
        root: root.clone(),
        ..CopySource::default()
    };
    let mut prepare = || Ok(super::Prepared::Copy(source.clone()));
    assert!(play
        .request(super::PlayEvent::Play, &mut prepare)
        .is_empty());
    let deadline = Instant::now() + HANG;
    while !play.copy.as_ref().is_some_and(CopyTask::ended) {
        assert!(Instant::now() < deadline, "the copy never ended");
        std::thread::yield_now();
    }
    for name in ["a.txt", "b.txt"] {
        std::fs::write(root.join(name), "after, longer").unwrap();
    }
    play.file_changed(&root, "a.txt").unwrap();
    play.file_changed(&root, "a.txt").unwrap();
    // A file of another project is not this copy's.
    play.file_changed(&root.join("other"), "b.txt").unwrap();
    assert!(fake.borrow().launched.is_empty());
    assert!(play.tick(FRAME).is_empty());
    let folder = fake.borrow().launched[0].clone();
    let copied = |name: &str| std::fs::read_to_string(folder.join(name)).unwrap();
    assert_eq!(copied("a.txt"), "after, longer");
    assert_eq!(copied("b.txt"), "before");
}
