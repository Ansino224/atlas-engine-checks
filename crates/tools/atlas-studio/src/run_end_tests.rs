//! The end of a run (SA-8): the scene's tab comes back and the Game tab goes, unless the person
//! had it open; View > Panels > Game opens it as a tab beside the view.

use atlas_platform::Key as PKey;

use crate::docking_tests::{card, near, run, tabs, text, view_menu};
use crate::panels::game;
use crate::play::tests::{FakeLauncher, Shared as FakeState};
use crate::play::{Exit, PlayState};
use crate::studio_support::{Rig, CTRL, SHIFT};
use crate::viewport::panel as viewport;

fn rig(name: &str) -> (Rig, FakeState) {
    let mut r = Rig::new(name);
    let fake = FakeState::default();
    r.s.app_mut()
        .set_launcher(Box::new(FakeLauncher(fake.clone())));
    fake.borrow_mut().stops_on_close = true;
    (r, fake)
}

fn play(r: &mut Rig, fake: &FakeState) {
    r.key(PKey::F(5), &[]);
    fake.borrow_mut().exit = None;
    fake.borrow_mut()
        .pending
        .push("atlas run: started fixture scene scenes/main.atl entities 4".into());
    r.settle();
    assert_eq!(r.studio().shared().play.state(), PlayState::Running);
    assert!(
        r.studio().game_rect(r.tree()).is_some(),
        "the Game tab in front"
    );
}

fn stop(r: &mut Rig) {
    r.key(PKey::F(5), &[SHIFT]);
    r.settle();
    assert_eq!(r.studio().shared().play.state(), PlayState::Stopped);
}

/// The scene's tab is in front.
fn scene_in_front(r: &Rig) -> bool {
    r.studio().viewport_rect(r.tree()).is_some()
}

#[test]
fn the_scene_tab_returns_after_stop() {
    let (mut r, fake) = rig("run-end");
    let before = text(&r);
    play(&mut r, &fake);
    stop(&mut r);
    assert!(scene_in_front(&r));
    assert!(
        !r.studio().panels().is_open(game::ID),
        "the tab the run opened goes"
    );
    assert_eq!(text(&r), before, "the layout is what it was");
    assert_eq!(tabs(&r, viewport::ID), [viewport::ID]);
    // Saved during a run, the layout is still the person's after it.
    play(&mut r, &fake);
    r.key(PKey::Char('S'), &[CTRL]);
    r.settle();
    stop(&mut r);
    let saved = r.dir.path().join(crate::shell::LAYOUT_FILE);
    let saved = std::fs::read_to_string(saved).expect("saved");
    assert_eq!(saved, before);
    // A run that ends by itself, or fails, does the same.
    for code in [0, 1] {
        play(&mut r, &fake);
        fake.borrow_mut().exit = Some(Exit::Code(code));
        r.settle();
        assert!(
            scene_in_front(&r) && !r.studio().panels().is_open(game::ID),
            "{code}"
        );
    }
    // The person had it open behind the scene: it stays, behind.
    run(&mut r, "studio.panel.toggle", &[("panel", game::ID)]);
    run(&mut r, "studio.panel.activate", &[("panel", viewport::ID)]);
    play(&mut r, &fake);
    stop(&mut r);
    assert!(scene_in_front(&r) && r.studio().panels().is_open(game::ID));
    // In front: it stays in front.
    run(&mut r, "studio.panel.activate", &[("panel", game::ID)]);
    play(&mut r, &fake);
    stop(&mut r);
    assert!(!scene_in_front(&r), "the person had the game in front");
}

#[test]
fn the_maximised_run_gives_the_scene_back_too() {
    let (mut r, fake) = rig("run-end-max");
    let before = text(&r);
    r.s.app_mut().set_play_maximise(Some(true));
    play(&mut r, &fake);
    stop(&mut r);
    assert!(scene_in_front(&r) && !r.studio().panels().is_open(game::ID));
    let ids = r.studio().panels().dock().panels().len();
    assert_eq!(ids, 5, "{} was {before}", text(&r));
}

#[test]
fn view_game_opens_a_tab_beside_the_view() {
    let mut r = Rig::new("run-view-game");
    let view = card(&r, viewport::ID);
    view_menu(&mut r, &["panels", "atlas_game"]);
    assert!(r.studio().panels().is_open(game::ID));
    let game = card(&r, game::ID);
    assert!(
        near(game.x, view.x)
            && near(game.y, view.y)
            && near(game.w, view.w)
            && near(game.h, view.h),
        "{game:?} in {view:?}"
    );
    let shown = tabs(&r, game::ID);
    assert!(
        shown.contains(&viewport::ID) && shown.contains(&game::ID),
        "{shown:?}"
    );
}
