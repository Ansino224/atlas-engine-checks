//! A save that is killed or refused at any step (SEC-PROJECT): every file stays whole, old or new.

use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use atlas_reflect::Value;

use crate::scene_rig::{code, text, Rig, SCENE, SCENE_PATH};
use crate::testutil::Scratch;
use crate::{Fs, Session, StdFs, MANIFEST_FILE};

const SECOND: &str = "scenes/two.atl";
const FILES: [&str; 3] = [MANIFEST_FILE, SCENE_PATH, SECOND];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Fault {
    Never,
    /// The process ends at this step (from 0); a write gets half of its bytes out first.
    KillAt(usize),
    /// Every write from this one on (from 0) fails after half of its bytes.
    WritesFrom(usize),
    /// Every rename from this one on (from 0) fails, the ones that put a file back too.
    RenamesFrom(usize),
    /// Only this rename fails.
    Rename(usize),
}

#[derive(Clone, Debug, PartialEq)]
enum Step {
    Write(PathBuf),
    Sync(PathBuf),
    Rename(PathBuf),
}

/// The real files behind a fault; it keeps the steps asked for.
#[derive(Clone)]
struct Faulty(Arc<Mutex<(Fault, Vec<Step>)>>);

impl Faulty {
    fn new() -> Self {
        Self(Arc::new(Mutex::new((Fault::Never, Vec::new()))))
    }
    fn arm(&self, fault: Fault) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = (fault, Vec::new());
    }
    fn steps(&self) -> Vec<Step> {
        let state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        state.1.clone()
    }
    /// Records `step`; gives whether it fails. A kill unwinds after `dying`, so nothing that
    /// would clean up in a live process runs, as in a dead one.
    fn step(&self, step: &Step, dying: impl FnOnce()) -> std::io::Result<()> {
        let (fault, all, same) = {
            let mut state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            let kind = std::mem::discriminant(step);
            let same = state
                .1
                .iter()
                .filter(|s| std::mem::discriminant(*s) == kind);
            let same = same.count();
            let all = state.1.len();
            state.1.push(step.clone());
            (state.0, all, same)
        };
        let fails = match (fault, step) {
            (Fault::KillAt(n), _) if n == all => {
                dying();
                resume_unwind(Box::new("killed"));
            }
            (Fault::WritesFrom(n), Step::Write(_)) => {
                if same >= n {
                    dying();
                }
                same >= n
            }
            (Fault::RenamesFrom(n), Step::Rename(_)) => same >= n,
            (Fault::Rename(n), Step::Rename(_)) => same == n,
            _ => false,
        };
        if fails {
            return Err(std::io::Error::other("held"));
        }
        Ok(())
    }
}

impl Fs for Faulty {
    fn write(&self, path: &Path, bytes: &[u8]) -> std::io::Result<()> {
        self.step(&Step::Write(path.to_owned()), || {
            StdFs.write(path, &bytes[..bytes.len() / 2]).unwrap();
        })?;
        StdFs.write(path, bytes)
    }
    fn sync(&self, path: &Path) -> std::io::Result<()> {
        self.step(&Step::Sync(path.to_owned()), || ())?;
        StdFs.sync(path)
    }
    fn rename(&self, from: &Path, to: &Path) -> std::io::Result<()> {
        self.step(&Step::Rename(from.to_owned()), || ())?;
        StdFs.rename(from, to)
    }
}

fn read(dir: &Scratch, file: &str) -> String {
    std::fs::read_to_string(dir.path().join(file)).unwrap_or_else(|e| panic!("{file}: {e}"))
}

fn state_file(dir: &Scratch, name: &str) -> PathBuf {
    dir.path().join(".atlas").join(name)
}

/// The texts of the save files left in the state folder.
fn left(dir: &Scratch) -> Vec<String> {
    std::fs::read_dir(dir.path().join(".atlas"))
        .unwrap()
        .map(|e| e.unwrap())
        .filter(|e| e.file_name().to_string_lossy().starts_with("save-"))
        .map(|e| std::fs::read_to_string(e.path()).unwrap())
        .collect()
}

/// A project of three files.
fn project() -> Scratch {
    let dir = Scratch::project("arena");
    std::fs::create_dir_all(dir.path().join("scenes")).unwrap();
    std::fs::write(dir.path().join(SCENE_PATH), SCENE).unwrap();
    std::fs::write(dir.path().join(SECOND), SCENE).unwrap();
    dir
}

/// The project with all three files changed and not saved, and the texts before and after.
fn three_dirty(fs: &Faulty) -> (Rig, [(String, String); 3]) {
    let dir = project();
    let session = Session::open_with(dir.path(), Box::new(fs.clone())).unwrap();
    let mut rig = Rig::from_session(dir, session);
    rig.run("scene.open", &[("path", text(SECOND))]).unwrap();
    for scene in [SCENE_PATH, SECOND] {
        rig.run(
            "scene.entity.create",
            &[("scene", text(scene)), ("name", text("Door"))],
        )
        .unwrap();
    }
    let session = rig.host.session.as_mut().unwrap();
    session.update(|m| m.name = "changed".into()).unwrap();
    let manifest = session.manifest().to_text().unwrap();
    let new = |path: &str| match session.scene(path) {
        Some(doc) => doc.text().to_owned(),
        None => manifest.clone(),
    };
    let texts = FILES.map(|file| (read(&rig.dir, file), new(file)));
    assert!(texts.iter().all(|(old, new)| old != new));
    (rig, texts)
}

fn save(rig: &mut Rig) -> atlas_core::Result<bool> {
    rig.host.session.as_mut().unwrap().save()
}

#[test]
fn a_save_killed_at_any_step_leaves_every_file_old_or_new() {
    let fs = Faulty::new();
    for at in 0.. {
        fs.arm(Fault::Never);
        let (mut rig, texts) = three_dirty(&fs);
        fs.arm(Fault::KillAt(at));
        let done = catch_unwind(AssertUnwindSafe(|| save(&mut rig)));
        for (file, (old, new)) in FILES.iter().zip(&texts) {
            let now = read(&rig.dir, file);
            assert!(now == *old || now == *new, "step {at}, {file}: {now}");
        }
        if let Ok(result) = done {
            assert!(result.unwrap());
            assert!(at > 6, "three files take more than {at} steps");
            assert!(left(&rig.dir).is_empty());
            break;
        }
        // The next session opens and saves over what the dead one left.
        let Rig { dir, host, .. } = rig;
        drop(host);
        fs.arm(Fault::Never);
        let mut session = Session::open_with(dir.path(), Box::new(fs.clone())).unwrap();
        session.update(|m| m.name = "next".into()).unwrap();
        assert!(session.save().unwrap(), "step {at}");
        assert!(read(&dir, MANIFEST_FILE).contains("\"next\""));
    }
}

/// Backups under the name the saves before 2026-12-25 moved the old file to.
#[test]
fn a_leftover_backup_is_put_back_at_open() {
    let dir = project();
    let moved = |file: &str, name: &str| {
        std::fs::create_dir_all(dir.path().join(".atlas")).unwrap();
        std::fs::rename(dir.path().join(file), state_file(&dir, name)).unwrap();
    };
    let manifest = read(&dir, MANIFEST_FILE);
    moved(MANIFEST_FILE, "save-0.bak");
    drop(Session::open(dir.path()).unwrap());
    assert_eq!(read(&dir, MANIFEST_FILE), manifest);
    assert!(left(&dir).is_empty());

    // Killed at the second file: the first one is in place, and its backup is an older text.
    let older = manifest.replace("arena", "older");
    std::fs::write(state_file(&dir, "save-0.bak"), &older).unwrap();
    moved(SCENE_PATH, "save-1.bak");
    drop(Session::open(dir.path()).unwrap());
    assert_eq!(read(&dir, SCENE_PATH), SCENE);
    assert_eq!(read(&dir, MANIFEST_FILE), manifest);
    assert_eq!(left(&dir), [older], "a file that is there keeps its text");
}

#[test]
fn a_backup_with_no_known_place_is_kept() {
    // No manifest, and the backup is not one: still no project, and the text stays.
    let dir = project();
    std::fs::create_dir_all(dir.path().join(".atlas")).unwrap();
    let manifest = read(&dir, MANIFEST_FILE);
    std::fs::remove_file(dir.path().join(MANIFEST_FILE)).unwrap();
    std::fs::write(state_file(&dir, "save-0.bak"), SCENE).unwrap();
    assert_eq!(code(&Session::open(dir.path())), "ATL-PROJECT-0004");
    assert_eq!(left(&dir), [SCENE]);
    // The entry scene is gone, and the last backup is no scene.
    std::fs::write(dir.path().join(MANIFEST_FILE), &manifest).unwrap();
    std::fs::remove_file(dir.path().join(SCENE_PATH)).unwrap();
    std::fs::write(state_file(&dir, "save-0.bak"), &manifest).unwrap();
    drop(Session::open(dir.path()).unwrap());
    assert!(!dir.path().join(SCENE_PATH).exists());
    assert_eq!(left(&dir), [manifest]);
    // A save of several files does not write over a backup nobody could place.
    let (mut rig, _) = three_dirty(&Faulty::new());
    for i in 0..3 {
        std::fs::write(state_file(&rig.dir, &format!("save-{i}.bak")), "lost").unwrap();
    }
    assert!(save(&mut rig).unwrap());
    assert_eq!(left(&rig.dir), ["lost"; 3]);
}

/// A scanner that holds the files refuses the rename and the one that puts the old file back.
#[test]
fn a_failed_rename_back_keeps_the_last_copy() {
    let fs = Faulty::new();
    for n in 0.. {
        fs.arm(Fault::Never);
        let (mut rig, texts) = three_dirty(&fs);
        fs.arm(Fault::RenamesFrom(n));
        let result = save(&mut rig);
        if result.is_ok() {
            assert!(n >= 3, "three files take three renames");
            break;
        }
        assert_eq!(code(&result), "ATL-PROJECT-0005", "rename {n}");
        assert!(rig.session().is_dirty(), "rename {n}");
        let backups = left(&rig.dir);
        for (file, (old, new)) in FILES.iter().zip(&texts) {
            let now = read(&rig.dir, file);
            assert!(now == *old || now == *new, "rename {n}, {file}: {now}");
            assert!(
                now == *old || backups.contains(old),
                "rename {n}, {file}: the old text is gone"
            );
        }
        // Once the files are free the same session saves, whatever stayed in place.
        fs.arm(Fault::Never);
        assert!(save(&mut rig).unwrap(), "rename {n}");
        for (file, (_, new)) in FILES.iter().zip(&texts) {
            assert_eq!(read(&rig.dir, file), *new, "rename {n}");
        }
        assert!(!rig.session().is_dirty());
    }
}

#[test]
fn a_refused_step_leaves_the_old_files_and_no_copies() {
    let fs = Faulty::new();
    let faults = (0..3).map(Fault::Rename);
    for fault in faults.chain((0..5).map(Fault::WritesFrom)) {
        fs.arm(Fault::Never);
        let (mut rig, texts) = three_dirty(&fs);
        fs.arm(fault);
        assert_eq!(code(&save(&mut rig)), "ATL-PROJECT-0005", "{fault:?}");
        for (file, (old, _)) in FILES.iter().zip(&texts) {
            assert_eq!(read(&rig.dir, file), *old, "{fault:?}");
        }
        assert_eq!(left(&rig.dir), [""; 0], "{fault:?}");
    }
}

#[test]
fn a_saved_file_is_flushed_before_the_rename() {
    let fs = Faulty::new();
    let flushed = |renames: usize| {
        let steps = fs.steps();
        let mut seen = 0;
        for (i, step) in steps.iter().enumerate() {
            let Step::Rename(from) = step else { continue };
            seen += 1;
            let last = steps[..i]
                .iter()
                .rfind(|s| matches!(s, Step::Write(p) | Step::Sync(p) if p == from));
            assert_eq!(last, Some(&Step::Sync(from.clone())), "{steps:?}");
        }
        assert_eq!(seen, renames, "{steps:?}");
    };
    let (mut rig, _) = three_dirty(&fs);
    fs.arm(Fault::Never);
    assert!(save(&mut rig).unwrap());
    flushed(3);
    let writes = fs.steps();
    let writes = writes.iter().filter(|s| matches!(s, Step::Write(_)));
    assert_eq!(
        writes.count(),
        5,
        "three new texts, and a copy of all but the last"
    );
    // The copies that put the old files back are flushed too.
    let (mut rig, _) = three_dirty(&fs);
    fs.arm(Fault::Rename(2));
    assert!(save(&mut rig).is_err());
    flushed(5);
    fs.arm(Fault::Never);
    rig.run(
        "settings.set",
        &[("key", text("boot.rate_hz")), ("value", Value::Int(120))],
    )
    .unwrap();
    flushed(1);
    // The real one opens the file it flushes.
    let gone = rig.dir.path().join("gone");
    assert!(StdFs.sync(&gone).is_err());
    assert!(!gone.exists());
    StdFs.sync(&rig.dir.path().join(MANIFEST_FILE)).unwrap();
}
