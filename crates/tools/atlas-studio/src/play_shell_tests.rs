//! Play and stop in the Studio shell, over a fake run process: the commands, the context key, the
//! copy of the edit state, the console, and the rule that edits never leak into a run or out of
//! it.

use atlas_platform::Key as PKey;
use atlas_ui::commands::{Availability, CommandCatalog, Context};

use crate::commands::{PAUSE, PLAY, PLAY_STATE, STEP, STOP};
use crate::play::tests::{FakeLauncher, Shared as FakeState};
use crate::play::{Exit, PlayState};
use crate::studio_support::{Rig, SHIFT};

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

fn console(r: &Rig) -> Vec<(String, String)> {
    r.studio()
        .shared()
        .diagnostics
        .iter()
        .map(|d| (d.code.clone(), d.message.clone()))
        .collect()
}

fn available(r: &Rig, id: &str) -> bool {
    let mut ctx = Context::new();
    ctx.set_bool(crate::commands::PROJECT_OPEN, true);
    ctx.set_str(PLAY_STATE, state(r).key());
    r.studio().catalog_for_tests().availability(id, &ctx) == Availability::Enabled
}

#[test]
fn f5_runs_a_copy_of_the_edit_state_with_unsaved_edits() {
    let (mut r, fake) = rig("play-copy");
    r.click_row("ent_gamma", &[]);
    r.key(PKey::Delete, &[]);
    let edited = r.scene_text();
    start(&mut r, &fake);
    let folder = fake.borrow().launched[0].clone();
    assert_eq!(folder, r.dir.path().join(".atlas/play"));
    let copy = std::fs::read_to_string(folder.join("scenes/main.atl")).unwrap();
    assert_eq!(copy, edited, "the run sees the unsaved edit");
    let saved = std::fs::read_to_string(r.dir.path().join("scenes/main.atl")).unwrap();
    assert_eq!(
        saved,
        crate::studio_support::SCENE,
        "nothing was saved to start it"
    );
    assert!(
        console(&r)
            .iter()
            .any(|(_, m)| m.starts_with("atlas run: started fixture")),
        "{:?}",
        console(&r)
    );
}

#[test]
fn the_play_state_key_decides_which_run_commands_are_enabled() {
    let (mut r, fake) = rig("play-when");
    assert!(available(&r, PLAY) && !available(&r, STOP) && !available(&r, PAUSE));
    start(&mut r, &fake);
    assert!(!available(&r, PLAY) && available(&r, STOP) && available(&r, PAUSE));
    assert!(!available(&r, STEP));
    r.s.app_mut().play_control(crate::play::PlayEvent::Pause);
    // Pause is a toggle (`F6`, PT-4): while paused it resumes.
    assert!(available(&r, PLAY) && available(&r, STEP) && available(&r, PAUSE));
    assert_eq!(fake.borrow().sent, ["pause"]);
    r.s.app_mut().play_control(crate::play::PlayEvent::Step);
    assert_eq!(fake.borrow().sent, ["pause", "step"]);
}

#[test]
fn shift_f5_stops_and_the_edit_state_is_what_it_was() {
    let (mut r, fake) = rig("play-stop");
    let before = r.scene_text();
    start(&mut r, &fake);
    fake.borrow_mut().stops_on_close = true;
    r.key(PKey::F(5), &[SHIFT]);
    assert!(fake.borrow().closed);
    r.settle();
    assert_eq!(state(&r), PlayState::Stopped);
    assert_eq!(r.scene_text(), before);
    assert!(!r.studio().shared().project.as_ref().unwrap().is_dirty());
    r.click_row("ent_gamma", &[]);
    r.key(PKey::Delete, &[]);
    assert_eq!(r.entity_count(), 3, "edits work again after the stop");
}

#[test]
fn a_crash_is_shown_in_the_console_with_its_code() {
    let (mut r, fake) = rig("play-crash");
    start(&mut r, &fake);
    fake.borrow_mut()
        .pending
        .push("error: ATL-RUN-0004: The project cannot run".into());
    fake.borrow_mut().exit = Some(Exit::Code(1));
    r.settle();
    assert_eq!(state(&r), PlayState::Crashed);
    let c = console(&r);
    assert!(c.iter().any(|(code, _)| code == "ATL-RUN-0004"), "{c:?}");
    assert!(
        c.iter()
            .any(|(code, m)| code == "ATL-RUN-0002" && m.contains("exit code 1")),
        "{c:?}"
    );
    assert!(available(&r, PLAY), "Play again after a crash");
}

#[test]
fn the_play_mode_follows_the_project_and_reaches_the_launcher() {
    use crate::play::PlayMode;
    let (mut r, fake) = rig("play-mode");
    assert_eq!(r.studio().shared().play.mode(), PlayMode::Game);
    r.s.app_mut().set_play_mode(None);
    assert_eq!(r.studio().shared().play.mode(), PlayMode::Window);
    start(&mut r, &fake);
    assert_eq!(fake.borrow().modes, [PlayMode::Window]);
    fake.borrow_mut().exit = Some(Exit::Code(0));
    r.settle();
    // Another project starts at the default; opening this one again brings its mode back.
    let other =
        crate::studio_support::Folder::project("play-mode-other", crate::studio_support::SCENE);
    r.s.app_mut().open(other.path()).unwrap();
    assert_eq!(r.studio().shared().play.mode(), PlayMode::Game);
    let dir = r.dir.path().to_path_buf();
    r.s.app_mut().open(&dir).unwrap();
    assert_eq!(r.studio().shared().play.mode(), PlayMode::Window);
}

#[test]
fn no_launcher_is_a_coded_start_failure() {
    let mut r = Rig::new("play-none");
    r.key(PKey::F(5), &[]);
    assert_eq!(state(&r), PlayState::Crashed);
    assert!(console(&r).iter().any(|(c, _)| c == "ATL-RUN-0001"));
}
