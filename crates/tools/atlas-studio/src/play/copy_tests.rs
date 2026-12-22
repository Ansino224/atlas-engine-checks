//! What a run reads (audit finding 1): Play from the Studio on a real sample runs its scripts,
//! loads its model and has its input actions; unsaved documents win over the disk; nothing a run
//! writes reaches the project; a file saved during a run reaches the run's copy.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use atlas_platform::Key as PKey;

use super::tests::{FakeLauncher, Shared as FakeState};
use super::PlayState;
use crate::project::{obj, text};
use crate::session::{Session, ThemeChoice};
use crate::shell::Studio;
use crate::strings::Lang;
use crate::studio_support::{components, key, options, Folder, Rig, FRAME, SCENE};

/// Copies the folder `from` into `to`, its state folder left out.
fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name();
        if name == ".atlas" {
            continue;
        }
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &to.join(&name));
        } else {
            std::fs::copy(entry.path(), to.join(&name)).unwrap();
        }
    }
}

/// The sample `third-person` in a temporary folder.
pub(super) fn sample(test: &str) -> Folder {
    let dir = Folder::project(test, SCENE);
    std::fs::remove_dir_all(dir.path()).unwrap();
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../samples/third-person");
    copy_tree(&sample, dir.path());
    dir
}

fn write(path: &Path, bytes: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

/// Presses Play on `s` and returns the folder the launcher got.
fn play(s: &mut Session<Studio>) -> (PathBuf, FakeState) {
    let fake = FakeState::default();
    s.app_mut()
        .set_launcher(Box::new(FakeLauncher(fake.clone())));
    s.frame(&[key(PKey::F(5), true), key(PKey::F(5), false)], FRAME);
    s.frame(&[], FRAME);
    assert_eq!(s.app().shared().play.state(), PlayState::Starting);
    let folder = fake.borrow().launched[0].clone();
    (folder, fake)
}

type Files = BTreeMap<PathBuf, (Vec<u8>, std::time::SystemTime)>;

/// Every file under `root` but its state folder: its bytes and its time.
fn files(root: &Path) -> Files {
    fn walk(dir: &Path, out: &mut Files) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.file_name().is_some_and(|n| n == ".atlas") {
                continue;
            }
            if path.is_dir() {
                walk(&path, out);
            } else {
                let time = std::fs::metadata(&path).unwrap().modified().unwrap();
                out.insert(path.clone(), (std::fs::read(&path).unwrap(), time));
            }
        }
    }
    let mut out = Files::new();
    walk(root, &mut out);
    out
}

#[test]
fn play_runs_the_projects_scripts_and_models() {
    let dir = sample("play-sample");
    let mut s = Session::studio(
        crate::tests::bridge(),
        &options((1280, 720), Lang::En, ThemeChoice::Dark),
    );
    s.app_mut().set_components(components());
    s.app_mut().open(dir.path()).unwrap();
    s.settle();
    let (folder, _fake) = play(&mut s);
    let mut run = atlas_cli::run::load(&folder, |_| {}).unwrap();
    let in_place = atlas_cli::run::load(dir.path(), |_| {}).unwrap();
    assert!(run.systems() > 0, "the scripts run: {}", run.started_line());
    assert_eq!(run.systems(), in_place.systems(), "every script");
    assert!(!run.uploads().0.is_empty(), "the mannequin is drawn");
    assert_eq!(run.uploads().0.len(), in_place.uploads().0.len());
    let input = run.input_mut().unwrap();
    for action in ["move_x", "jump", "look_x"] {
        let bound = input.bindings("gameplay", action).unwrap();
        assert!(bound.is_some_and(|b| !b.is_empty()), "the action {action}");
    }
    for _ in 0..30 {
        run.step().unwrap();
    }
    let lines = run.diagnostic_lines().unwrap();
    assert!(!lines.iter().any(|l| l.contains("ATL-")), "{lines:?}");
}

/// Play runs at the rate and the seed of the project's settings, like any other run (RN-1).
#[test]
fn play_runs_at_the_rate_and_seed_of_the_settings() {
    let mut r = Rig::new("play-rate");
    let root = r.dir.path().to_path_buf();
    let settings = "//! atlas settings 1\n{ boot: { rate_hz: 30, seed: 7 } }\n";
    write(&root.join("settings.atl"), settings);
    let (folder, _fake) = play(&mut r.s);
    let run = atlas_cli::run::load(&folder, |_| {}).unwrap();
    assert_eq!((run.values().rate_hz, run.values().seed), (30, 7));
    let in_place = atlas_cli::run::load(&root, |_| {}).unwrap();
    assert_eq!(run.values(), in_place.values());
}

#[test]
fn play_uses_unsaved_edits_over_disk() {
    let mut r = Rig::new("play-unsaved");
    let root = r.dir.path().to_path_buf();
    write(&root.join("scripts/a.lua"), "-- saved script\n");
    write(&root.join("scenes/other.atl"), SCENE);
    let project = |r: &mut Rig, id: &str, args: &[(&str, &str)]| {
        let args: Vec<_> = args.iter().map(|(k, v)| (*k, text(v))).collect();
        r.s.app_mut().shared_mut().run(id, obj(&args)).unwrap();
    };
    project(&mut r, "scene.open", &[("path", "scenes/other.atl")]);
    for scene in ["scenes/main.atl", "scenes/other.atl"] {
        let args = [("scene", scene), ("id", "ent_alpha"), ("name", "Unsaved")];
        project(&mut r, "scene.entity.rename", &args);
    }
    r.settle();
    let (folder, _fake) = play(&mut r.s);
    for scene in ["scenes/main.atl", "scenes/other.atl"] {
        let copy = std::fs::read_to_string(folder.join(scene)).unwrap_or_default();
        assert!(copy.contains("\"Unsaved\""), "{scene}: {copy}");
        let disk = std::fs::read_to_string(root.join(scene)).unwrap();
        assert!(!disk.contains("\"Unsaved\""), "{scene} was not saved");
    }
    let script = std::fs::read_to_string(folder.join("scripts/a.lua")).unwrap();
    assert_eq!(script, "-- saved script\n");
    // The same text is not written again (a second Play copies only what changed).
    let stamp = || {
        let copy = std::fs::metadata(folder.join("scenes/main.atl"));
        copy.unwrap().modified().unwrap()
    };
    let before = stamp();
    let project = r.studio().shared().project.as_ref().unwrap();
    let source = project.run_copy().unwrap();
    super::copy_project(&source, &super::CopyProgress::default()).unwrap();
    assert_eq!(stamp(), before);
}

#[test]
fn a_run_never_writes_into_the_project() {
    let mut r = Rig::new("play-writes");
    let root = r.dir.path().to_path_buf();
    write(&root.join("scripts/a.lua"), "-- the project's\n");
    write(&root.join("sounds/hit.wav"), "sound");
    // Not content: other tools' state, tests, and caches (cargo's by name, any by its tag).
    for path in [
        ".git/HEAD",
        "tests/t.atl",
        "target/debug/x.bin",
        "tool/cache/CACHEDIR.TAG",
        "tool/cache/big.bin",
    ] {
        write(&root.join(path), "left out");
    }
    r.settle();
    let before = files(&root);
    let (folder, fake) = play(&mut r.s);
    for path in [".git", "tests", "target", "tool/cache"] {
        assert!(!folder.join(path).exists(), "{path} is not copied");
    }
    assert!(!folder.join(".atlas/play").exists(), "no copy of the copy");
    // What a run may do: write over a file in place, make a new one, delete one, keep a save.
    let script = folder.join("scripts/a.lua");
    assert_eq!(
        std::fs::read_to_string(&script).unwrap_or_default(),
        "-- the project's\n"
    );
    {
        use std::io::Write;
        let mut open = std::fs::OpenOptions::new()
            .append(true)
            .open(&script)
            .unwrap();
        open.write_all(b"-- the run's\n").unwrap();
    }
    write(&folder.join("made.txt"), "the run's");
    write(&folder.join("target/debug/built.bin"), "cargo's");
    std::fs::remove_file(folder.join("sounds/hit.wav")).unwrap();
    write(&folder.join(".atlas/saves/slot.atl"), "a save");
    assert_eq!(files(&root), before, "the project is as it was");
    // The next Play starts from the project again and keeps the run's own state and builds.
    fake.borrow_mut().exit = Some(super::Exit::Code(0));
    r.settle();
    let (folder, _fake) = play(&mut r.s);
    assert_eq!(std::fs::read(&script).unwrap(), b"-- the project's\n");
    assert!(!folder.join("made.txt").exists());
    assert!(folder.join("sounds/hit.wav").exists());
    assert!(folder.join(".atlas/saves/slot.atl").exists());
    assert!(folder.join("target/debug/built.bin").exists());
    assert!(!folder.join("target/debug/x.bin").exists());
    assert_eq!(files(&root), before);
}

/// L-studio-26: the runner's live reload watches the copy, so a file saved during a run is
/// mirrored into it; a scene is not (the edit state never reaches a live run).
#[test]
fn a_file_saved_during_a_run_reaches_its_copy_and_a_scene_does_not() {
    let mut r = Rig::new("play-live");
    let root = r.dir.path().to_path_buf();
    write(&root.join("scripts/a.lua"), "-- one\n");
    write(&root.join("scripts/gone.lua"), "-- gone\n");
    r.settle();
    let (folder, fake) = play(&mut r.s);
    fake.borrow_mut()
        .pending
        .push("atlas run: started fixture scene scenes/main.atl: 4 entities, 0 systems".into());
    let scene = std::fs::read(folder.join("scenes/main.atl")).unwrap();
    for _ in 0..60 {
        r.s.frame(&[], FRAME);
    }
    write(&root.join("scripts/a.lua"), "-- two, longer\n");
    std::fs::remove_file(root.join("scripts/gone.lua")).unwrap();
    write(&root.join("tests/t.atl"), "left out");
    write(
        &root.join("scenes/main.atl"),
        &SCENE.replace("\"Gamma\"", "\"Delta\""),
    );
    let copied = |p: &str| std::fs::read_to_string(folder.join(p)).unwrap_or_default();
    for _ in 0..240 {
        r.s.frame(&[], FRAME);
        if copied("scripts/a.lua") == "-- two, longer\n"
            && r.entity_name("ent_gamma").as_deref() == Some("Delta")
            && !folder.join("scripts/gone.lua").exists()
        {
            break;
        }
    }
    assert_eq!(copied("scripts/a.lua"), "-- two, longer\n");
    assert!(!folder.join("scripts/gone.lua").exists());
    assert!(!folder.join("tests").exists());
    assert_eq!(
        std::fs::read(folder.join("scenes/main.atl")).unwrap(),
        scene
    );
    // With no run the copy stays as it is until the next Play.
    fake.borrow_mut().exit = Some(super::Exit::Code(0));
    r.settle();
    write(&root.join("scripts/a.lua"), "-- three, longest\n");
    for _ in 0..120 {
        r.s.frame(&[], FRAME);
    }
    assert_eq!(copied("scripts/a.lua"), "-- two, longer\n");
}
