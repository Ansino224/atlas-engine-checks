//! A double-click on an `.atl` file (INS-10): `--open <file>` finds the file's project and starts
//! its Studio with the file; the Studio's side, `--scene` and `--select`; and the refusals, each a
//! coded error the Hub shows.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use crate::child::{wire, ProjectStarter, StudioProcess};
use crate::cli::{parse, Command, WindowOptions};
use crate::files_tests::{codes, rig, row};
use crate::open::{find, open_file, Show};
use crate::panels::files;
use crate::start_tests::{start, State};
use crate::strings::Lang;
use crate::studio_support::{Folder, Rig, SCENE};

/// A guard against a hang only: a condition ends the wait.
const HANG: Duration = Duration::from_mins(5);
const SETTINGS: &str = "//! atlas config 1\n{}\n";

/// What it was asked to start.
#[derive(Default)]
struct Recorder(Vec<(PathBuf, Show)>);

impl ProjectStarter for Recorder {
    fn start(&mut self, _: &Path, _: bool) -> atlas_core::Result<()> {
        panic!("a file is opened with what it shows")
    }

    fn start_showing(&mut self, dir: &Path, show: &Show) -> atlas_core::Result<()> {
        self.0.push((dir.to_path_buf(), show.clone()));
        Ok(())
    }
}

fn project(test: &str) -> Folder {
    let dir = Folder::project(test, SCENE);
    std::fs::write(dir.path().join("scenes/second.atl"), SCENE).unwrap();
    std::fs::create_dir_all(dir.path().join("settings")).unwrap();
    std::fs::write(dir.path().join("settings/window.atl"), SETTINGS).unwrap();
    dir
}

fn window(line: &[&str]) -> WindowOptions {
    let args: Vec<String> = line.iter().map(|a| (*a).to_owned()).collect();
    match parse(&args) {
        Ok(Command::Window(options)) => options,
        other => panic!("{other:?}"),
    }
}

fn scene_of(r: &Rig) -> String {
    let project = r.studio().shared().project.as_ref().unwrap();
    project.scene().unwrap().path().to_owned()
}

#[test]
fn open_a_scene_starts_its_project_with_the_scene() {
    let dir = project("open-scene");
    let file = dir.path().join("scenes").join("second.atl");
    let mut asked = Recorder::default();
    open_file(&file, &mut asked).unwrap();
    let show = Show::Scene("scenes/second.atl".to_owned());
    assert_eq!(asked.0, [(dir.path().to_path_buf(), show.clone())]);
    assert!(
        !dir.path().join(".atlas/session.lock").exists(),
        "the project is free for its Studio"
    );
    // The process it starts, and what that process reads.
    let process = StudioProcess::new(PathBuf::from("atlas-studio"), &window(&[]));
    let line = process.args_showing(dir.path(), &show);
    let words = ["--project", "", "--scene", "scenes/second.atl"];
    let mut words = words.map(OsString::from);
    words[1] = dir.path().into();
    assert_eq!(line, words);
    let line: Vec<&str> = line.iter().map(|a| a.to_str().unwrap()).collect();
    assert_eq!(window(&line).show, show);
    // And the Studio opens it, now and the next time.
    let mut r = rig("open-scene-shown");
    let (root, before) = (dir.path(), r.dir.path().to_path_buf());
    assert_eq!(scene_of(&r), "scenes/main.atl");
    r.s.app_mut().open_showing(root, &show).unwrap();
    r.settle();
    assert_eq!(codes(&r), Vec::<String>::new());
    assert_eq!(scene_of(&r), "scenes/second.atl");
    r.s.app_mut().open(&before).unwrap();
    r.s.app_mut().open(root).unwrap();
    r.settle();
    assert_eq!(scene_of(&r), "scenes/second.atl");
}

#[test]
fn open_a_settings_file_selects_it_in_files() {
    let dir = project("open-settings");
    let file = dir.path().join("settings").join("window.atl");
    let mut asked = Recorder::default();
    open_file(&file, &mut asked).unwrap();
    let show = Show::File("settings/window.atl".to_owned());
    assert_eq!(asked.0, [(dir.path().to_path_buf(), show.clone())]);
    let process = StudioProcess::new(PathBuf::from("atlas-studio"), &window(&[]));
    let line = process.args_showing(Path::new("p"), &show);
    assert_eq!(line, ["--project", "p", "--select", "settings/window.atl"]);
    assert_eq!(window(&["--project", "p", "--select", "a.atl"]).show, {
        Show::File("a.atl".to_owned())
    });

    // The Studio shows it once Files has listed the project, its folder unfolded.
    let mut r = rig("open-settings-shown");
    crate::docking_tests::run(&mut r, "studio.panel.toggle", &[("panel", files::ID)]);
    // As in the window: the listing comes from a thread, frames after the project opened.
    r.s.app_mut().set_wake(&crate::wake::Wake::new(|| {}));
    r.s.app_mut().open_showing(dir.path(), &show).unwrap();
    r.s.frame(&[], Duration::from_millis(16));
    assert!(r.studio().panels().is_open(files::ID));
    let deadline = Instant::now() + HANG;
    while row(&r, "settings/window.atl").is_none() {
        assert!(Instant::now() < deadline, "never listed");
        std::thread::sleep(Duration::from_millis(2));
        r.s.frame(&[], Duration::from_millis(16));
    }
    r.settle();
    // Its row is the pressed one: a command with no path acts on it.
    crate::docking_tests::run(&mut r, files::COPY_PATH, &[]);
    r.settle();
    assert_eq!(
        r.s.app_mut().clipboard_for_tests().as_deref(),
        Some("settings/window.atl")
    );
    assert_eq!(scene_of(&r), "scenes/main.atl");
}

#[test]
fn open_the_manifest_opens_the_project() {
    let dir = project("open-manifest");
    let (root, show) = find(&dir.path().join("project.atl")).unwrap();
    assert_eq!((root.as_path(), show), (dir.path(), Show::Last));
    let process = StudioProcess::new(PathBuf::from("atlas-studio"), &window(&[]));
    assert_eq!(
        process.args_showing(&root, &Show::Last),
        process.args(&root)
    );
    // A project inside a project: the nearest one. A hidden folder has no row in Files.
    let inner = dir.path().join("inner");
    std::fs::create_dir_all(inner.join(".atlas")).unwrap();
    atlas_project::create_project(&inner).unwrap();
    std::fs::write(inner.join(".atlas/layout.atl"), SETTINGS).unwrap();
    let scene = find(&inner.join("scenes/main.atl")).unwrap();
    assert_eq!(scene.0, inner);
    std::fs::create_dir_all(inner.join(".notes")).unwrap();
    std::fs::write(inner.join(".notes/own.atl"), SETTINGS).unwrap();
    for hidden in [".atlas/layout.atl", ".notes/own.atl"] {
        let found = find(&inner.join(hidden)).unwrap();
        assert_eq!(found, (inner.clone(), Show::Last));
    }
}

#[test]
fn open_a_file_outside_a_project_is_a_coded_error() {
    let dir = std::env::temp_dir().join(format!("atlas-studio-open-out-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("loose.atl");
    std::fs::write(&file, SCENE).unwrap();
    let mut asked = Recorder::default();
    for (path, why) in [
        (&file, "holds an Atlas project"),
        (&dir.join("gone.atl"), "not there"),
        (&dir, "not there"),
    ] {
        let error = open_file(path, &mut asked).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-STUDIO-0018");
        assert!(error.to_string().contains(why), "{error}");
    }
    assert!(asked.0.is_empty());
    let error = open_file(&file, &mut asked).unwrap_err();
    let _ = std::fs::remove_dir_all(&dir);

    // The Hub's window opens and says why.
    let state = State::new("open-out");
    let mut r = start(&state, Lang::En);
    let mut options = window(&["--open", "loose.atl"]);
    assert_eq!(options.open.as_deref(), Some(Path::new("loose.atl")));
    options.refused = Some(Rc::new(error));
    wire(r.s.app_mut(), &options);
    r.settle();
    let shown = r.studio().shared().diagnostics.iter();
    assert!(shown.clone().any(|d| d.code == "ATL-STUDIO-0018"));
    let mut texts = Vec::new();
    let tree = r.s.host().tree();
    let mut stack: Vec<_> = tree.root().into_iter().collect();
    while let Some(node) = stack.pop() {
        texts.extend(tree.text(node).map(str::to_owned));
        stack.extend(tree.children(node));
    }
    assert!(
        texts.iter().any(|t| t.contains("ATL-STUDIO-0018")),
        "{texts:?}"
    );
}

/// The new process would end with no window to say it, so the Hub asks first.
#[test]
fn a_project_already_open_is_said_by_the_hub() {
    let dir = project("open-locked");
    let held = atlas_project::Session::open(dir.path()).unwrap();
    let mut asked = Recorder::default();
    let file = dir.path().join("scenes").join("main.atl");
    let error = open_file(&file, &mut asked).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-PROJECT-0003");
    assert!(asked.0.is_empty());
    drop(held);
    open_file(&file, &mut asked).unwrap();
    assert_eq!(asked.0.len(), 1);
}

#[test]
fn a_scene_that_is_gone_is_said_and_the_last_one_opens() {
    let mut r = rig("open-gone");
    let root = r.dir.path().to_path_buf();
    let gone = Show::Scene("scenes/gone.atl".to_owned());
    r.s.app_mut().open_showing(&root, &gone).unwrap();
    r.settle();
    assert_eq!(scene_of(&r), "scenes/main.atl");
    assert!(codes(&r).contains(&"ATL-STUDIO-0018".to_owned()));
}

#[test]
fn open_goes_with_the_window_only() {
    for bad in [
        &["--open"][..],
        &["--open", "a.atl", "--project", "p"],
        &["--open", "a.atl", "--screenshot", "a.png"],
        &["--open", "a.atl", "--profile"],
        &["--open", "a.atl", "--gate-a"],
        &["--open", "a.atl", "--uninstall"],
        &["--scene", "a.atl"],
        &["--select", "a.atl"],
        &["--project", "p", "--scene", "a.atl", "--select", "b.atl"],
        &["--project", "p", "--scene", "../a.atl"],
        &[
            "--project",
            "p",
            "--scene",
            "a.atl",
            "--screenshot",
            "a.png",
        ],
    ] {
        let args: Vec<String> = bad.iter().map(|a| (*a).to_owned()).collect();
        assert!(parse(&args).is_err(), "{bad:?}");
    }
    // A file is named as it is, whatever it holds.
    let odd = r"C:\My games\a & b\--project.atl";
    assert_eq!(window(&["--open", odd]).open, Some(PathBuf::from(odd)));
}

/// The installed Hub has no `atlas` beside it: it names no runner, so the Studio it starts uses
/// the one of its own release.
#[test]
fn the_hub_names_no_runner_of_its_own() {
    let beside = || Some(PathBuf::from("bin/atlas"));
    let mut hub = window(&[]);
    hub.default_runner(beside());
    assert_eq!(hub.runner, None);
    let mut studio = window(&["--project", "p"]);
    studio.default_runner(beside());
    assert_eq!(studio.runner, beside());
    let mut given = window(&["--runner", "own/atlas"]);
    given.default_runner(beside());
    assert_eq!(given.runner, Some(PathBuf::from("own/atlas")));
}
