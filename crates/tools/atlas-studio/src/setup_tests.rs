//! The setup window and the uninstall window (INS-7 of the beta installer design), with no window:
//! their states as pictures, what their buttons do, and the runs without a window. Every place is
//! a folder of the test's own (install folder, Start menu, taskbar pins) and the registry is in
//! memory: nothing here touches the person's profile, Start menu, taskbar or registry.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use atlas_install::{
    write_payload, write_setup, Group, MemoryRegistry, Places, Progress, Registry, RelPath,
    Release, RunningLock, Watch, ZipWriter,
};

use crate::cli::{parse, Command};
use crate::session::{Session, SessionOptions, ThemeChoice};
use crate::setup::machine::{inside, root_of};
use crate::setup::view::{self, ROOT};
use crate::setup::{
    arguments, install_folder, run_quiet, Row, Screen, SetupApp, SharedRegistry, Task,
};
use crate::strings::{Lang, Strings};
use crate::tests::{bridge, golden};

const VERSION: &str = "0.1.0-beta.1";
/// Only ever written into a `MemoryRegistry`.
const KEY: &str = r"HKCU\Software\AtlasEngineTest\Uninstall\AtlasEngine";
/// As [`KEY`].
const CLASSES: &str = r"HKCU\Software\AtlasEngineTest\Classes";
const DATE: &str = "2026-12-12";
/// A guard against a hang only, never a speed claim.
const HANG: Duration = Duration::from_mins(5);

/// A machine of the test's own with a payload and the one-file setup that carries it.
pub(crate) struct Machine {
    pub(crate) dir: PathBuf,
    payload: PathBuf,
    setup: PathBuf,
    registry: Arc<Mutex<MemoryRegistry>>,
}

impl Drop for Machine {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn put(path: &Path, bytes: &[u8]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

impl Machine {
    pub(crate) fn new(test: &str) -> Self {
        let name = format!("atlas-studio-setup-{test}-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&dir);
        for folder in ["Local", "Programs", "Pins"] {
            fs::create_dir_all(dir.join(folder)).unwrap();
        }
        let source = dir.join("release");
        let files = ["hub/atlas-hub.exe", "atlas-studio.exe"];
        for file in files {
            put(&source.join(file), format!("MZ {file}").as_bytes());
        }
        let payload = dir.join("payload.zip");
        let mut zip = ZipWriter::new("payload", File::create(&payload).unwrap());
        let release = Release {
            version: VERSION.to_owned(),
            channel: "beta".to_owned(),
            date: DATE.to_owned(),
            files: Vec::new(),
        };
        let paths = files.map(|file| RelPath::new(file).unwrap());
        write_payload(&mut zip, &source, release, &paths).unwrap();
        zip.finish().unwrap();
        let setup = dir.join("AtlasSetup-test.exe");
        write_setup(
            &mut &b"MZ setup"[..],
            &mut File::open(&payload).unwrap(),
            &mut File::create(&setup).unwrap(),
            &setup,
        )
        .unwrap();
        Self {
            dir,
            payload,
            setup,
            registry: Arc::new(Mutex::new(MemoryRegistry::new())),
        }
    }

    pub(crate) fn root(&self) -> PathBuf {
        self.dir.join("Local").join("Atlas")
    }

    fn places(&self) -> Places {
        Places {
            root: self.root(),
            start_menu: self.dir.join("Programs"),
            uninstall_key: KEY.to_owned(),
            classes_key: CLASSES.to_owned(),
            system_folders: vec![self.dir.join("Windows")],
            user_folders: vec![self.dir.join("Local")],
        }
    }

    pub(crate) fn watch(&self) -> Watch {
        Watch {
            shortcuts: vec![self.dir.join("Programs").join("Atlas Hub.lnk")],
            owned_keys: vec![KEY.to_owned()],
            shared_keys: Vec::new(),
            pin_folders: vec![self.dir.join("Pins")],
        }
    }

    pub(crate) fn shared(&self) -> SharedRegistry {
        self.registry.clone()
    }

    fn install(&self) -> Task {
        Task::install(&self.setup, self.places(), DATE.to_owned()).unwrap()
    }

    /// Installs, then the uninstall of that install.
    pub(crate) fn uninstall(&self) -> Task {
        let done = run_quiet(&self.install(), &self.shared());
        assert_eq!(done.code, 0, "{:?}", done.stderr);
        Task::uninstall(&self.root(), Vec::new(), self.watch(), None).unwrap()
    }

    /// What the install made: every file with its bytes (the install folder, the Start menu) and
    /// the registry.
    pub(crate) fn state(&self) -> (BTreeMap<String, Vec<u8>>, MemoryRegistry) {
        let mut files = BTreeMap::new();
        let mut stack = vec![self.dir.join("Local"), self.dir.join("Programs")];
        while let Some(dir) = stack.pop() {
            for entry in fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    files.insert(path.display().to_string(), Vec::new());
                    stack.push(path);
                } else {
                    files.insert(path.display().to_string(), fs::read(&path).unwrap());
                }
            }
        }
        (files, self.registry.lock().unwrap().clone())
    }
}

fn options(task: &Task, lang: Lang, theme: ThemeChoice) -> SessionOptions {
    SessionOptions {
        size: view::window_size(Some(task)),
        scale: 1.0,
        lang,
        theme,
    }
}

pub(crate) fn session(task: Task, registry: SharedRegistry, lang: Lang) -> Session<SetupApp> {
    let options = options(&task, lang, ThemeChoice::Dark);
    let app = SetupApp::new(Ok(task), registry, lang, ThemeChoice::Dark);
    let mut s = Session::with_app(bridge(), &options, app);
    s.settle();
    s
}

pub(crate) fn click(s: &mut Session<SetupApp>, path: &[&str]) {
    let whole: Vec<&str> = [ROOT].iter().chain(path).copied().collect();
    let node = s.node(&whole).unwrap_or_else(|| panic!("no {whole:?}"));
    let r = s.host().tree().layout_abs_rect(node).unwrap();
    let (x, y) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
    s.run_script(&format!("move {x} {y}; down left; up left"))
        .unwrap();
    s.settle();
}

/// Frames until the work in the background ended.
pub(crate) fn finish(s: &mut Session<SetupApp>) {
    let start = Instant::now();
    while s.app().working() {
        assert!(start.elapsed() < HANG, "the work did not end");
        std::thread::sleep(Duration::from_millis(2));
        s.settle();
    }
}

fn shown(s: &Session<SetupApp>, path: &[&str]) -> bool {
    let whole: Vec<&str> = [ROOT].iter().chain(path).copied().collect();
    s.node(&whole).is_some()
}

#[test]
fn setup_yes_equals_atlas_install() {
    let machine = Machine::new("yes");
    let mut request = {
        let Task::Install { request, .. } = machine.install() else {
            panic!("an install")
        };
        request
    };
    let from_setup = request.clone();
    // `atlas install` from the payload, then everything away, then the setup into the same place.
    request.source.clone_from(&machine.payload);
    request.adopt = true;
    atlas_install::install(&request, &mut *machine.registry.lock().unwrap()).unwrap();
    let by_command = machine.state();
    assert!(by_command.0.len() > 8, "{:?}", by_command.0.keys());
    fs::remove_dir_all(machine.root()).unwrap();
    fs::remove_file(machine.dir.join("Programs").join("Atlas Hub.lnk")).unwrap();
    *machine.registry.lock().unwrap() = MemoryRegistry::new();

    let task = Task::Install {
        request: from_setup,
        version: VERSION.to_owned(),
    };
    let done = run_quiet(&task, &machine.shared());
    assert_eq!(done.code, 0, "{:?}", done.stderr);
    assert!(done.stdout[0].contains(VERSION), "{:?}", done.stdout);
    assert_eq!(machine.state(), by_command);
}

#[test]
fn setup_window_installs_and_opens_the_hub() {
    let machine = Machine::new("window");
    let mut s = session(machine.install(), machine.shared(), Lang::En);
    let opened = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&opened);
    s.app_mut().set_opener(Box::new(move |hub| {
        seen.lock().unwrap().push(hub.to_path_buf());
        Ok(())
    }));
    assert!(
        !machine.root().exists(),
        "nothing is written before Install"
    );
    assert!(!shown(&s, &[view::ACTIONS, view::OPEN]));
    click(&mut s, &[view::ACTIONS, view::GO]);
    finish(&mut s);
    assert_eq!(*s.app().screen(), Screen::Done);
    let hub = machine.root().join("hub").join("atlas-hub.exe");
    assert!(hub.is_file());
    assert!(opened.lock().unwrap().is_empty());
    click(&mut s, &[view::ACTIONS, view::OPEN]);
    assert_eq!(*opened.lock().unwrap(), [hub]);
    assert!(s.host().close_requested(), "the setup closes");
    assert_eq!(s.app().exit_code(), 0);
}

/// Another program opens the `.atl` files: the window offers them, the box clear, and only a
/// ticked box takes them.
#[test]
fn the_association_of_another_program_is_taken_only_by_the_box() {
    let extension = format!(r"{CLASSES}\.atl");
    let box_of = [view::BODY, view::ASSOCIATE, view::BOX];
    for ticked in [false, true] {
        let machine = Machine::new(if ticked { "take" } else { "leave" });
        assert!(!shown(
            &session(machine.install(), machine.shared(), Lang::En),
            &box_of
        ));
        let mut registry = machine.registry.lock().unwrap();
        registry.set(&extension, "", "Other.Template");
        drop(registry);
        let mut s = session(machine.install(), machine.shared(), Lang::En);
        assert_eq!(s.app().associate(), Some(false));
        if ticked {
            click(&mut s, &box_of);
            assert_eq!(s.app().associate(), Some(true));
        }
        click(&mut s, &[view::ACTIONS, view::GO]);
        finish(&mut s);
        assert_eq!(*s.app().screen(), Screen::Done);
        let class = machine.registry.lock().unwrap().value(&extension, "");
        let wanted = if ticked {
            atlas_install::DOCUMENT_CLASS
        } else {
            "Other.Template"
        };
        assert_eq!(
            class.unwrap(),
            Some(atlas_install::RegValue::Text(wanted.to_owned()))
        );
    }
}

#[test]
fn folders_of_a_development_build_are_asked_about() {
    let machine = Machine::new("adopt");
    put(&machine.root().join("state").join("recent.atl"), b"recent");
    let mut s = session(machine.install(), machine.shared(), Lang::En);
    click(&mut s, &[view::ACTIONS, view::GO]);
    finish(&mut s);
    assert_eq!(*s.app().screen(), Screen::Adopt(vec!["state".to_owned()]));
    assert!(!machine.root().join("hub").exists());
    click(&mut s, &[view::ACTIONS, view::BACK]);
    assert_eq!(*s.app().screen(), Screen::Ready);
    click(&mut s, &[view::ACTIONS, view::GO]);
    finish(&mut s);
    click(&mut s, &[view::ACTIONS, view::GO]);
    finish(&mut s);
    assert_eq!(*s.app().screen(), Screen::Done);
    let recent = machine.root().join("state").join("recent.atl");
    assert_eq!(fs::read(recent).unwrap(), b"recent");
}

#[test]
fn a_failure_is_shown_and_can_be_tried_again() {
    let machine = Machine::new("failure");
    let setup = fs::read(&machine.setup).unwrap();
    let mut s = session(machine.install(), machine.shared(), Lang::En);
    fs::remove_file(&machine.setup).unwrap();
    click(&mut s, &[view::ACTIONS, view::GO]);
    finish(&mut s);
    let Screen::Failed(reason) = s.app().screen() else {
        panic!("{:?}", s.app().screen())
    };
    assert!(reason.starts_with("ATL-INSTALL-0007"), "{reason}");
    assert_eq!(s.app().exit_code(), 1);
    fs::write(&machine.setup, setup).unwrap();
    click(&mut s, &[view::ACTIONS, view::GO]);
    finish(&mut s);
    assert_eq!(*s.app().screen(), Screen::Done);
    assert_eq!(s.app().exit_code(), 0);
}

#[test]
fn a_setup_without_its_payload_says_so() {
    let error = Task::install(
        Path::new("none.exe"),
        Machine::new("none").places(),
        DATE.into(),
    );
    let error = error.unwrap_err();
    let registry: SharedRegistry = Arc::new(Mutex::new(MemoryRegistry::new()));
    let app = SetupApp::new(Err(error), registry, Lang::En, ThemeChoice::Dark);
    let options = SessionOptions {
        size: view::window_size(None),
        scale: 1.0,
        lang: Lang::En,
        theme: ThemeChoice::Dark,
    };
    let mut s = Session::with_app(bridge(), &options, app);
    s.settle();
    assert!(matches!(s.app().screen(), Screen::Failed(_)));
    assert!(
        !shown(&s, &[view::ACTIONS, view::GO]),
        "nothing to try again"
    );
    click(&mut s, &[view::ACTIONS, view::CLOSE]);
    assert!(s.host().close_requested());
    assert_eq!(s.app().exit_code(), 1);
}

#[test]
fn uninstall_window_starts_with_settings_kept() {
    let machine = Machine::new("uninstall");
    let task = machine.uninstall();
    let recent = machine.root().join("state").join("recent.atl");
    put(&recent, b"recent");
    put(&machine.root().join("cache").join("a.bin"), b"cached");
    let Task::Uninstall { rows, .. } = &task else {
        panic!("an uninstall")
    };
    let checked: Vec<(Group, bool)> = rows.iter().map(|r| (r.group.clone(), r.remove)).collect();
    assert_eq!(
        checked,
        [
            (Group::Release(VERSION.to_owned()), true),
            (Group::Hub, true),
            (Group::Caches, true),
            (Group::Settings, false),
        ]
    );
    let mut s = session(task, machine.shared(), Lang::En);
    click(&mut s, &[view::ACTIONS, view::GO]);
    finish(&mut s);
    assert_eq!(*s.app().screen(), Screen::Done);
    assert_eq!(fs::read(&recent).unwrap(), b"recent");
    for gone in ["engines", "hub", "cache"] {
        assert!(!machine.root().join(gone).exists(), "{gone}");
    }
    assert!(machine
        .registry
        .lock()
        .unwrap()
        .value_names(KEY)
        .unwrap()
        .is_none());
}

#[test]
fn a_ticked_box_goes_and_an_unticked_one_stays() {
    let machine = Machine::new("boxes");
    let mut s = session(machine.uninstall(), machine.shared(), Lang::En);
    // Row 3 is the settings, row 1 the Hub.
    click(&mut s, &[view::BODY, view::ROWS, "row3", view::BOX]);
    click(&mut s, &[view::BODY, view::ROWS, "row1", view::BOX]);
    click(&mut s, &[view::ACTIONS, view::GO]);
    finish(&mut s);
    assert_eq!(*s.app().screen(), Screen::Done);
    assert!(!machine.root().join("state").exists());
    assert!(machine.root().join("hub").join("atlas-hub.exe").is_file());
    assert!(machine
        .registry
        .lock()
        .unwrap()
        .value_names(KEY)
        .unwrap()
        .is_some());
}

#[test]
fn with_no_box_ticked_there_is_nothing_to_uninstall() {
    let machine = Machine::new("no-box");
    let mut s = session(machine.uninstall(), machine.shared(), Lang::En);
    for row in ["row0", "row1", "row2"] {
        click(&mut s, &[view::BODY, view::ROWS, row, view::BOX]);
    }
    let before = machine.state();
    click(&mut s, &[view::ACTIONS, view::GO]);
    assert_eq!(*s.app().screen(), Screen::Ready);
    assert_eq!(machine.state(), before);
    click(&mut s, &[view::ACTIONS, view::CLOSE]);
    assert!(s.host().close_requested());
}

#[test]
fn an_uninstall_waits_for_a_running_studio() {
    let machine = Machine::new("running");
    let mut s = session(machine.uninstall(), machine.shared(), Lang::En);
    let before = machine.state();
    let lock = RunningLock::hold(&machine.root().join("state"), "game").unwrap();
    click(&mut s, &[view::ACTIONS, view::GO]);
    finish(&mut s);
    let Screen::Failed(reason) = s.app().screen() else {
        panic!("{:?}", s.app().screen())
    };
    assert!(reason.starts_with("ATL-INSTALL-0016"), "{reason}");
    drop(lock);
    let _ = fs::remove_dir(machine.root().join("state").join("running"));
    assert_eq!(machine.state(), before);
    click(&mut s, &[view::ACTIONS, view::GO]);
    finish(&mut s);
    assert_eq!(*s.app().screen(), Screen::Done);
}

#[test]
fn a_quiet_uninstall_keeps_the_settings_and_names_what_it_left() {
    let machine = Machine::new("quiet");
    let task = machine.uninstall();
    put(&machine.root().join("state").join("recent.atl"), b"recent");
    put(&machine.root().join("hub").join("notes.txt"), b"by hand");
    let done = run_quiet(&task, &machine.shared());
    assert_eq!(done.code, 0, "{:?}", done.stderr);
    let text = done.stdout.join("\n");
    assert!(text.contains("hub/notes.txt"), "{text}");
    assert!(text.contains("settings"), "{text}");
    assert!(machine.root().join("state").join("recent.atl").is_file());
    assert!(machine.root().join("hub").join("notes.txt").is_file());
    assert!(!machine.root().join("engines").exists());
}

#[test]
fn a_chosen_folder_is_never_filled_among_other_files() {
    let machine = Machine::new("folder");
    let empty = machine.dir.join("Empty");
    fs::create_dir_all(&empty).unwrap();
    assert_eq!(install_folder(&empty), empty);
    let used = machine.dir.join("Used");
    put(&used.join("photo.png"), b"x");
    assert_eq!(install_folder(&used), used.join("Atlas Engine"));
    let _ = run_quiet(&machine.install(), &machine.shared());
    assert_eq!(install_folder(&machine.root()), machine.root());
    // The person's choice is where the install goes.
    let mut s = session(machine.install(), machine.shared(), Lang::En);
    s.app_mut().choose(&used);
    let Some(Task::Install { request, .. }) = s.app().task() else {
        panic!("an install")
    };
    assert_eq!(request.places.root, used.join("Atlas Engine"));
}

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn the_command_line_reads_the_setup_and_the_uninstall() {
    let Ok(Command::Setup(o)) = parse(&args(&["--setup", "p.zip", "--root", "r", "--yes"])) else {
        panic!("a setup")
    };
    assert!(!o.uninstall && o.yes);
    assert_eq!(o.payload.as_deref(), Some(Path::new("p.zip")));
    assert_eq!(o.root.as_deref(), Some(Path::new("r")));
    // The strings of the entry in Settings > Apps.
    for (list, yes) in [
        (&["--uninstall"][..], false),
        (&["--uninstall", "--yes"], true),
    ] {
        let Ok(Command::Setup(o)) = parse(&args(list)) else {
            panic!("{list:?}")
        };
        assert!(o.uninstall);
        assert_eq!((o.yes, o.payload, o.from_copy), (yes, None, None));
    }
    // A setup started by a person or a script has no option that names it.
    let Ok(Command::Setup(o)) = parse(&args(&["--yes"])) else {
        panic!("a quiet setup")
    };
    assert!(!o.uninstall && o.yes);
    let Ok(Command::Setup(o)) = parse(&args(&[
        "--screenshot",
        "o.png",
        "--uninstall",
        "--lang",
        "es",
    ])) else {
        panic!("a picture")
    };
    assert_eq!(o.screenshot.as_deref(), Some(Path::new("o.png")));
    assert_eq!(o.session.lang, Lang::Es);
    for bad in [
        &["--setup"][..],
        &["--uninstall", "--setup", "p.zip"],
        &["--uninstall", "--project", "p"],
        &["--screenshot", "o.png", "--uninstall", "--yes"],
        &["--from-copy", "x.exe"],
    ] {
        assert!(parse(&args(bad)).is_err(), "{bad:?}");
    }
    // The copy of the uninstaller gets back what the first one was given.
    let Ok(Command::Setup(first)) = parse(&args(&["--uninstall", "--lang", "es", "--yes"])) else {
        panic!("an uninstall")
    };
    let exe = Path::new("hub").join("atlas-hub.exe");
    let Ok(Command::Setup(copy)) = parse(&first.for_copy(Path::new("root"), &exe)) else {
        panic!("the copy's command line")
    };
    assert!(copy.uninstall && copy.yes);
    assert_eq!(copy.session.lang, Lang::Es);
    assert_eq!(copy.root.as_deref(), Some(Path::new("root")));
    assert_eq!(copy.from_copy.as_deref(), Some(exe.as_path()));
}

#[test]
fn setup_strings_exist_in_both_languages() {
    let strings = Strings::new().unwrap();
    for key in view::KEYS {
        for lang in [Lang::En, Lang::Es] {
            let args = [("folders", "x"), ("version", "1"), ("path", "p")];
            let text = strings.get(lang, key, &args);
            assert!(
                text != *key && !text.contains('{'),
                "{key} in {lang:?}: {text}"
            );
        }
    }
}

/// A picture of `task` in `screen`; nothing runs and no place it names is read.
fn picture(task: Task, screen: Screen, lang: Lang, theme: ThemeChoice) -> Vec<u8> {
    picture_over(MemoryRegistry::new(), task, screen, lang, theme)
}

/// [`picture`] on a machine with `registry`.
fn picture_over(
    registry: MemoryRegistry,
    task: Task,
    screen: Screen,
    lang: Lang,
    theme: ThemeChoice,
) -> Vec<u8> {
    let registry: SharedRegistry = Arc::new(Mutex::new(registry));
    let options = options(&task, lang, theme);
    let mut app = SetupApp::new(Ok(task), registry, lang, theme);
    app.show(screen);
    let mut s = Session::with_app(bridge(), &options, app);
    s.settle();
    s.png()
}

#[test]
fn setup_states_match_goldens() {
    let machine = Machine::new("goldens");
    let install = || {
        let Task::Install { mut request, .. } = machine.install() else {
            panic!("an install")
        };
        request.places.root = PathBuf::from(r"C:\Users\name\AppData\Local\Atlas");
        Task::Install {
            request,
            version: "0.1.0-beta.3".to_owned(),
        }
    };
    let uninstall = || {
        let Task::Uninstall { request, .. } = machine.uninstall() else {
            panic!("an uninstall")
        };
        let row = |group, bytes, remove| Row {
            group,
            bytes: Some(bytes),
            remove,
        };
        Task::Uninstall {
            request,
            rows: vec![
                row(Group::Release("0.1.0-beta.2".into()), 141_000_000, true),
                row(Group::Release("0.1.0-beta.3".into()), 142_300_000, true),
                row(Group::Hub, 61_000_000, true),
                row(Group::Caches, 2_400_000_000, true),
                row(Group::Settings, 48_000, false),
            ],
            parent: None,
        }
    };
    let half = || {
        Screen::Working(Progress {
            done: 45,
            total: 100,
        })
    };
    let (en, es) = (Lang::En, Lang::Es);
    let (dark, light) = (ThemeChoice::Dark, ThemeChoice::Light);
    let reason = "ATL-INSTALL-0005 The folder cannot be an install folder: it holds files and no \
                  sentinel (.atlas-root)";
    let mut owned = MemoryRegistry::new();
    owned.set_machine_class(".atl", "Other.Template");
    for (name, png) in [
        (
            "setup_owned_en_dark",
            picture_over(owned, install(), Screen::Ready, en, dark),
        ),
        (
            "setup_ready_en_dark",
            picture(install(), Screen::Ready, en, dark),
        ),
        (
            "setup_ready_es_light",
            picture(install(), Screen::Ready, es, light),
        ),
        (
            "setup_working_en_dark",
            picture(install(), half(), en, dark),
        ),
        (
            "setup_done_en_dark",
            picture(install(), Screen::Done, en, dark),
        ),
        (
            "setup_failed_en_dark",
            picture(install(), Screen::Failed(reason.to_owned()), en, dark),
        ),
        (
            "setup_adopt_es_dark",
            picture(
                install(),
                Screen::Adopt(vec!["cache".into(), "state".into()]),
                es,
                dark,
            ),
        ),
        (
            "uninstall_en_dark",
            picture(uninstall(), Screen::Ready, en, dark),
        ),
        (
            "uninstall_es_light",
            picture(uninstall(), Screen::Ready, es, light),
        ),
    ] {
        golden(name, &png);
    }
}

#[test]
fn sizes_are_short_and_never_say_less() {
    for (bytes, en, es) in [
        (0, "0 KB", "0 KB"),
        (1, "1 KB", "1 KB"),
        (999_999, "1000 KB", "1000 KB"),
        (1_000_000, "1.0 MB", "1,0 MB"),
        (9_910_001, "10 MB", "10 MB"),
        (142_000_001, "143 MB", "143 MB"),
        (2_400_000_000, "2.4 GB", "2,4 GB"),
    ] {
        assert_eq!(view::size_text(bytes, Lang::En), en);
        assert_eq!(view::size_text(bytes, Lang::Es), es);
    }
    assert!(view::size_text(u64::MAX, Lang::En).ends_with(" GB"));
}

#[test]
fn a_program_with_a_payload_is_a_setup() {
    let machine = Machine::new("arguments");
    let setup = machine.setup.to_string_lossy().into_owned();
    let hub = machine
        .dir
        .join("release")
        .join("hub")
        .join("atlas-hub.exe");
    // Renamed by the browser or the person, it is still a setup; the Hub is not one.
    let renamed = machine.dir.join("download (1).exe");
    fs::copy(&machine.setup, &renamed).unwrap();
    let named = renamed.to_string_lossy().into_owned();
    assert_eq!(arguments(&machine.setup, Vec::new()), ["--setup", &setup]);
    assert_eq!(
        arguments(&renamed, args(&["--yes"])),
        ["--yes", "--setup", &named]
    );
    assert!(arguments(&hub, Vec::new()).is_empty());
    // Without its payload it says so instead of opening the Hub.
    let cut = machine.dir.join("AtlasSetup-cut.exe");
    fs::copy(&hub, &cut).unwrap();
    assert_eq!(arguments(&cut, Vec::new())[0], "--setup");
    for own in [&["--setup", "p.zip"][..], &["--uninstall"], &["--help"]] {
        assert_eq!(arguments(&machine.setup, args(own)), args(own));
    }
}

#[test]
fn the_hub_finds_its_own_install() {
    let machine = Machine::new("own");
    assert_eq!(run_quiet(&machine.install(), &machine.shared()).code, 0);
    let hub = machine.root().join("hub").join("atlas-hub.exe");
    assert_eq!(root_of(&hub), Some(machine.root()));
    assert!(inside(&hub, &machine.root()));
    let outside = machine
        .dir
        .join("release")
        .join("hub")
        .join("atlas-hub.exe");
    assert_eq!(root_of(&outside), None);
    assert!(!inside(&outside, &machine.root()));
    // A folder whose name only starts as the install's is another folder.
    assert!(!inside(
        &machine.dir.join("Local").join("Atlas2").join("a.exe"),
        &machine.root()
    ));
}

#[test]
fn a_held_window_does_nothing() {
    let machine = Machine::new("still");
    let mut s = session(machine.install(), machine.shared(), Lang::En);
    s.app_mut().hold_still();
    click(&mut s, &[view::ACTIONS, view::GO]);
    click(&mut s, &[view::ACTIONS, view::CLOSE]);
    assert!(!s.app().working() && !s.host().close_requested());
    assert!(!machine.root().exists());
}

#[test]
fn the_language_button_changes_every_text() {
    let machine = Machine::new("language");
    let mut s = session(machine.install(), machine.shared(), Lang::En);
    assert_eq!(s.app().title(), "Atlas Setup");
    click(&mut s, &[view::ACTIONS, view::LANG]);
    let go = s.node(&[ROOT, view::ACTIONS, view::GO]).unwrap();
    assert_eq!(s.host().tree().text(go), Some("Instalar")); // lang-ignore
    assert!(!machine.root().exists());
}

/// A file another program holds is named, and the same window finishes once it is free.
#[cfg(windows)]
#[test]
fn a_file_in_use_is_named_and_retry_finishes() {
    use std::os::windows::fs::OpenOptionsExt as _;
    let machine = Machine::new("locked");
    let mut s = session(machine.uninstall(), machine.shared(), Lang::En);
    let hub = machine.root().join("hub").join("atlas-hub.exe");
    let held = fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(&hub)
        .unwrap();
    click(&mut s, &[view::ACTIONS, view::GO]);
    finish(&mut s);
    let Screen::Failed(reason) = s.app().screen() else {
        panic!("{:?}", s.app().screen())
    };
    assert!(reason.contains("atlas-hub.exe"), "{reason}");
    assert!(machine
        .registry
        .lock()
        .unwrap()
        .value_names(KEY)
        .unwrap()
        .is_some());
    drop(held);
    click(&mut s, &[view::ACTIONS, view::GO]);
    finish(&mut s);
    assert_eq!(*s.app().screen(), Screen::Done);
    assert!(!hub.exists());
}
