//! The Hub and the Studio as Windows sees them (beta-installer design sections 2.3 and 2.4,
//! WID-1): the process id per mode and build, the window titles, and a Hub window that opens a
//! project by starting the project's Studio as a new process and closing itself; and the
//! taskbar menu's name and command of each window (WID-3).

use std::cell::RefCell;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use atlas_cli::engine_identity::Role;
use atlas_core::err;
use atlas_platform::Key as PKey;

use crate::child::{ProjectStarter, StudioProcess};
use crate::cli::WindowOptions;
use crate::open::Show;
use crate::session::{SessionOptions, ThemeChoice};
use crate::shell::{app_id, relaunch_args, relaunch_name, Mode};
use crate::start_tests::{start, text_of, three, State};
use crate::strings::Lang;
use crate::studio_support::Rig;

/// A starter that writes down what it was asked, or refuses.
#[derive(Clone, Default)]
struct Recorder {
    asked: Rc<RefCell<Vec<(PathBuf, bool)>>>,
    refuse: bool,
}

impl ProjectStarter for Recorder {
    fn start(&mut self, dir: &Path, scene: bool) -> atlas_core::Result<()> {
        self.asked.borrow_mut().push((dir.to_path_buf(), scene));
        if self.refuse {
            return Err(err!(
                crate::errors::PROJECT_START,
                folder = text_of(dir),
                reason = "refused by the test"
            ));
        }
        Ok(())
    }

    fn start_showing(&mut self, dir: &Path, _: &Show) -> atlas_core::Result<()> {
        self.start(dir, true)
    }
}

#[test]
fn app_id_follows_the_mode_and_the_build() {
    assert_eq!(app_id(Mode::Hub, true), "AtlasEngine.Hub");
    assert_eq!(app_id(Mode::Studio, true), "AtlasEngine.Studio");
    assert_eq!(app_id(Mode::Hub, false), "AtlasEngine.Hub.Dev");
    assert_eq!(app_id(Mode::Studio, false), "AtlasEngine.Studio.Dev");
    assert_eq!(Mode::of(None), Mode::Hub, "no --project: the Hub");
    assert_eq!(Mode::of(Some(Path::new("game"))), Mode::Studio);
    // The ids are the identity table's (WID-2), not a copy.
    let table = |role: Role| role.entry().app_id;
    assert_eq!(table(Role::Hub), Some(app_id(Mode::Hub, true).as_str()));
    assert_eq!(
        table(Role::Studio),
        Some(app_id(Mode::Studio, true).as_str())
    );
}

/// The taskbar menu's name (WID-3) is the identity table's product name, and a development build
/// says so, as its process id ends in `.Dev`.
#[test]
fn dev_build_relaunch_name_says_dev() {
    assert_eq!(relaunch_name(Mode::Hub, true), "Atlas Hub");
    assert_eq!(relaunch_name(Mode::Studio, true), "Atlas Studio");
    assert_eq!(relaunch_name(Mode::Hub, false), "Atlas Hub (dev)");
    assert_eq!(relaunch_name(Mode::Studio, false), "Atlas Studio (dev)");
    assert_eq!(
        relaunch_name(Mode::Studio, true),
        Role::Studio.entry().description,
        "the table's name, not a copy"
    );
}

/// The menu's entry starts what the window is: the Hub with no arguments, a project window with
/// its project.
#[test]
fn relaunch_reopens_the_window_project() {
    assert!(relaunch_args(None).is_empty());
    assert_eq!(
        relaunch_args(Some(Path::new("games/one"))),
        vec!["--project".to_owned(), "games/one".to_owned()]
    );
}

#[test]
fn hub_window_is_titled_atlas_hub() {
    let state = State::new("hub_title");
    let mut r = start(&state, Lang::En);
    assert_eq!(r.studio().window_title(), "Atlas Studio", "not a Hub yet");
    r.s.app_mut().set_hub(Box::new(Recorder::default()));
    assert_eq!(r.studio().mode(), Mode::Hub);
    assert_eq!(r.studio().window_title(), "Atlas Hub");
}

#[test]
fn project_window_title_keeps_the_studio_name() {
    let r = Rig::new("hub_project_title");
    assert_eq!(r.studio().mode(), Mode::Studio);
    assert_eq!(
        r.studio().window_title(),
        "main.atl - fixture - Atlas Studio"
    );
    assert_eq!(crate::chrome::PRODUCT, "Atlas Studio");
}

/// The Hub's side of `hub_opens_a_project_in_a_new_process_and_closes` (the process test in
/// `tests/hub.rs`): Enter on the start screen hands the selected project to the starter, opens
/// nothing in this process, and asks the window to close; a refused start keeps the Hub open
/// with the reason.
#[test]
fn hub_hands_a_project_to_a_new_process_and_closes() {
    let state = State::new("hub_hand");
    let dirs = three(&state);
    let mut r = start(&state, Lang::En);
    let recorder = Recorder::default();
    r.s.app_mut().set_hub(Box::new(recorder.clone()));
    r.press_key(PKey::Enter);
    assert_eq!(*recorder.asked.borrow(), vec![(dirs[1].clone(), true)]);
    assert!(r.opened().is_none(), "nothing opens in the Hub's process");
    assert!(r.s.host().close_requested(), "the Hub window closes");

    let state = State::new("hub_refused");
    let dirs = three(&state);
    let mut r = start(&state, Lang::En);
    let refusing = Recorder {
        refuse: true,
        ..Recorder::default()
    };
    r.s.app_mut().set_hub(Box::new(refusing.clone()));
    r.press_key(PKey::Enter);
    assert_eq!(*refusing.asked.borrow(), vec![(dirs[1].clone(), true)]);
    assert!(r.opened().is_none());
    assert!(
        !r.s.host().close_requested(),
        "a refused start keeps the Hub"
    );
    let reported = r.studio().shared().diagnostics.iter();
    assert!(reported.clone().any(|d| d.code == "ATL-STUDIO-0016"));
}

/// The new process is the Studio next to this one, with the project and the window options a
/// test or a person gave the Hub (hidden, frames, state, runner, language, theme).
#[test]
fn the_project_process_keeps_the_hub_options() {
    let mut options = WindowOptions {
        session: SessionOptions {
            size: (1280, 720),
            scale: 1.0,
            lang: Lang::Es,
            theme: ThemeChoice::Light,
        },
        size: None,
        scale: None,
        ui_scale: 1.0,
        script: Some("key Enter".to_owned()),
        stats: false,
        hidden: true,
        paced: false,
        seconds: None,
        frames: Some(90),
        project: None,
        runner: Some(PathBuf::from("bin/atlas")),
        state: Some(PathBuf::from("state")),
        open: None,
        show: Show::Last,
        refused: None,
    };
    let process = StudioProcess::new(PathBuf::from("bin/atlas-studio"), &options);
    assert_eq!(
        process.program(None).unwrap(),
        Path::new("bin/atlas-studio")
    );
    let args = process.args(Path::new("games/one"));
    let words: Vec<OsString> = [
        "--project",
        "games/one",
        "--lang",
        "es",
        "--theme",
        "light",
        "--state",
        "state",
        "--runner",
        "bin/atlas",
        "--hidden",
        "--frames",
        "90",
    ]
    .iter()
    .map(OsString::from)
    .collect();
    assert_eq!(args, words, "the script stays the Hub's");
    // A person's Hub forwards nothing but the project.
    options.session.lang = Lang::En;
    options.session.theme = ThemeChoice::Dark;
    options.state = None;
    options.runner = None;
    options.hidden = false;
    options.frames = None;
    let process = StudioProcess::new(PathBuf::from("atlas-studio"), &options);
    let args = process.args(Path::new("p"));
    assert_eq!(args, vec![OsString::from("--project"), OsString::from("p")]);
}
