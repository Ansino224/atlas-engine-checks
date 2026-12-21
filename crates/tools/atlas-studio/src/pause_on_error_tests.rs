//! Pause on error in the Studio (studio-ux-v2 PT-7), over a fake run process: the checked Run
//! menu item is saved per project and told to every run with the `pause-on-error` line; the
//! run's `paused on error` line shows the run as paused and selects the console line of that
//! error.

use atlas_platform::Key as PKey;
use atlas_ui::commands::{Availability, CommandCatalog, Context};

use crate::commands::{PLAY_PAUSE_ON_ERROR, PLAY_STATE};
use crate::panel::Diagnostic;
use crate::panels::console;
use crate::play::tests::{FakeLauncher, Shared as FakeState};
use crate::play::{Exit, PlayState};
use crate::studio_support::{Rig, CTRL};

fn rig(name: &str) -> (Rig, FakeState) {
    let mut r = Rig::new(name);
    let fake = FakeState::default();
    r.s.app_mut()
        .set_launcher(Box::new(FakeLauncher(fake.clone())));
    (r, fake)
}

fn state(r: &Rig) -> PlayState {
    r.studio().shared().play.state()
}

fn start(r: &mut Rig, fake: &FakeState) {
    r.key(PKey::F(5), &[]);
    assert_eq!(state(r), PlayState::Starting);
    fake.borrow_mut()
        .pending
        .push("atlas run: started fixture scene scenes/main.atl entities 4".into());
    r.settle();
    assert_eq!(state(r), PlayState::Running);
}

#[test]
fn pause_on_error_is_saved_per_project() {
    let base = std::env::temp_dir().join(format!(
        "atlas-studio-pause-on-error-{}",
        std::process::id()
    ));
    let (a, b) = (base.join("a"), base.join("b"));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&a).unwrap();
    std::fs::create_dir_all(&b).unwrap();
    assert!(
        !crate::play::load_pause_on_error(&a),
        "off when nothing is saved"
    );
    crate::play::save_pause_on_error(&a, true).unwrap();
    assert!(crate::play::load_pause_on_error(&a));
    assert!(!crate::play::load_pause_on_error(&b), "another project");
    // The mode and Maximise on play keep it, and it keeps them.
    crate::play::save_maximise(&a, true).unwrap();
    crate::play::save_mode(&a, crate::play::PlayMode::Window).unwrap();
    assert!(crate::play::load_pause_on_error(&a));
    assert!(crate::play::load_maximise(&a));
    assert_eq!(crate::play::load_mode(&a), crate::play::PlayMode::Window);
    // A file written before the line reads as off; the optional lines come in any order.
    let file = a.join(crate::play::MODE_FILE);
    std::fs::write(&file, "atlas-play 1\nmode headless\nmaximise on\n").unwrap();
    assert!(!crate::play::load_pause_on_error(&a));
    assert!(crate::play::load_maximise(&a));
    std::fs::write(
        &file,
        "atlas-play 1\nmode headless\npause-on-error on\nmaximise on\n",
    )
    .unwrap();
    assert!(crate::play::load_pause_on_error(&a) && crate::play::load_maximise(&a));
    assert_eq!(crate::play::load_mode(&a), crate::play::PlayMode::Headless);
    crate::play::save_pause_on_error(&a, false).unwrap();
    assert!(!crate::play::load_pause_on_error(&a));
    assert!(
        crate::play::load_maximise(&a),
        "switching it off keeps the rest"
    );
    let _ = std::fs::remove_dir_all(&base);

    // In the Studio: the Run menu's command switches it and saves it in the open project.
    let (mut r, _fake) = rig("pause-on-error-saved");
    let mut ctx = Context::new();
    ctx.set_bool(crate::commands::PROJECT_OPEN, true);
    ctx.set_str(PLAY_STATE, state(&r).key());
    assert_eq!(
        r.studio()
            .catalog_for_tests()
            .availability(PLAY_PAUSE_ON_ERROR, &ctx),
        Availability::Enabled
    );
    assert!(!r.studio().shared().play.pause_on_error());
    r.s.app_mut().set_play_pause_on_error(None);
    assert!(r.studio().shared().play.pause_on_error());
    assert!(crate::play::load_pause_on_error(r.dir.path()));
    // Opened again, the project brings it back.
    let dir = r.dir.path().to_path_buf();
    r.s.app_mut().set_play_pause_on_error(Some(false));
    crate::play::save_pause_on_error(&dir, true).unwrap();
    r.s.app_mut().open(&dir).unwrap();
    assert!(r.studio().shared().play.pause_on_error());
}

#[test]
fn run_pauses_on_the_tick_of_the_first_error() {
    let (mut r, fake) = rig("pause-on-error-run");
    r.s.app_mut().set_play_pause_on_error(Some(true));
    assert!(fake.borrow().sent.is_empty(), "no run to tell");
    // An older line of the Studio, below the run's lines in the console.
    let older = atlas_core::err!(
        atlas_project::errors::UNKNOWN_COMPONENT,
        component = "Wheel",
        known = "none"
    );
    r.s.app_mut()
        .shared_mut()
        .report(Diagnostic::of(&older, None));
    start(&mut r, &fake);
    assert_eq!(
        fake.borrow().sent,
        ["pause-on-error on"],
        "told at the start"
    );
    let error = "atlas run: tick 3 ATL-SIM-0002 system fail: broken on purpose";
    fake.borrow_mut().pending.extend([
        "atlas run: tick 2 ATL-SIM-0001 system warn: only a warning".to_owned(),
        error.to_owned(),
        "atlas run: paused on error ATL-SIM-0002 after tick 3".to_owned(),
    ]);
    r.settle();
    assert_eq!(state(&r), PlayState::Paused, "the Studio shows Paused");
    let d = &r.studio().shared().diagnostics;
    let line = d.iter().find(|d| d.message == error).unwrap();
    assert_eq!(
        line.level,
        atlas_core::Severity::Error,
        "the run said it is an error"
    );
    // The error's line is selected: a Ctrl+click on the older line adds it, and both copy.
    let c = r.panel(console::ID).unwrap();
    let older_row = r.under(c, &[console::LIST, "d1"]).expect("the older line");
    r.click_node(older_row, &[CTRL]);
    r.key(PKey::Char('C'), &[CTRL]);
    let copied = r.s.app_mut().clipboard_for_tests().unwrap_or_default();
    let copied: Vec<&str> = copied.lines().collect();
    assert_eq!(copied.len(), 2, "{copied:?}");
    assert!(copied[0].contains("ATL-PROJECT-0021"), "{copied:?}");
    assert!(copied[1].contains(error), "{copied:?}");
    // Resume runs on; switched off, the live run is told.
    r.key(PKey::F(5), &[]);
    assert_eq!(state(&r), PlayState::Running);
    r.s.app_mut().set_play_pause_on_error(None);
    assert_eq!(
        fake.borrow().sent,
        ["pause-on-error on", "resume", "pause-on-error off"]
    );
    // Off, the next run is told nothing.
    fake.borrow_mut().exit = Some(Exit::Code(0));
    r.settle();
    fake.borrow_mut().sent.clear();
    r.key(PKey::F(5), &[]);
    assert!(fake.borrow().sent.is_empty());
}

#[test]
fn warnings_do_not_pause() {
    let (mut r, fake) = rig("pause-on-error-warning");
    r.s.app_mut().set_play_pause_on_error(Some(true));
    start(&mut r, &fake);
    fake.borrow_mut()
        .pending
        .push("atlas run: tick 2 ATL-SIM-0001 system warn: only a warning".to_owned());
    // A person's pause is not an error's: the line of a plain pause changes nothing.
    fake.borrow_mut()
        .pending
        .push("atlas run: paused at tick 3".to_owned());
    r.settle();
    assert_eq!(state(&r), PlayState::Running);
}

#[test]
fn resume_runs_until_the_next_error() {
    let (mut r, fake) = rig("pause-on-error-resume");
    r.s.app_mut().set_play_pause_on_error(Some(true));
    start(&mut r, &fake);
    for tick in [2, 6] {
        fake.borrow_mut().pending.extend([
            format!("atlas run: tick {tick} ATL-SIM-0002 system fail: broken"),
            format!("atlas run: paused on error ATL-SIM-0002 after tick {tick}"),
        ]);
        r.settle();
        assert_eq!(state(&r), PlayState::Paused, "tick {tick}");
        r.key(PKey::F(5), &[]);
        assert_eq!(state(&r), PlayState::Running, "tick {tick}");
    }
    assert_eq!(
        fake.borrow().sent,
        ["pause-on-error on", "resume", "resume"]
    );
}
