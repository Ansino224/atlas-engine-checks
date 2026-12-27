//! A save and the scene it was made in (APP-1): a load goes there or is refused whole.

#![expect(
    clippy::float_cmp,
    reason = "exact by construction: whole steps and copies"
)]

use std::sync::atomic::Ordering;

use atlas_script::GameValue;

use crate::scene_change::saved::{scene_of, scene_text};
use crate::scene_change_tests::{
    faults, game, held, names, one, start, steps, two, until, LEVEL_FILE, MAIN, NEXT_FILE,
};

/// The section of the scene is as version 1 wrote it, and a damaged one is refused.
#[test]
fn old_scene_state_fixtures_load() {
    let v1 = include_str!("../tests/fixtures/formats/scene_state/v1/scene.atl");
    assert_eq!(scene_of("slot", v1.as_bytes()).unwrap(), LEVEL_FILE);
    assert_eq!(scene_text(LEVEL_FILE).unwrap(), v1, "as it is written");
    let newer = v1.replace("scene_state 1", "scene_state 2");
    assert!(scene_of("slot", newer.as_bytes()).is_err());
    for bad in [
        v1.replace("scene_state", "sound_state"),
        v1.replace("scene:", "place:"),
        v1.replace("\"scenes/level.atl\"", "3"),
    ] {
        let error = scene_of("slot", bad.as_bytes()).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-SAVE-0010", "{bad}");
    }
    for bytes in atlas_core::fuzz::mutations(v1.as_bytes(), 300) {
        let _ = scene_of("slot", &bytes);
    }
}

/// A save holds its scene: a load goes there, from a script and from code, and the game is
/// what it was.
#[test]
fn a_save_made_after_the_change_loads_its_scene() {
    let folder = game();
    let mut run = start(&folder, 1);
    until(&mut run, LEVEL_FILE);
    steps(&mut run, 2);
    run.save_slot("level").unwrap();
    let hash = run.state_hash().unwrap();
    until(&mut run, NEXT_FILE);
    run.load_slot("level").unwrap();
    assert_eq!(run.scene(), LEVEL_FILE);
    assert_eq!(run.state_hash().unwrap(), hash);
    assert!(run.run_from_save());
    // Another process, which starts at the menu.
    let mut other = start(&folder, 1);
    other.load_slot("level").unwrap();
    assert_eq!(other.scene(), LEVEL_FILE);
    assert_eq!(other.state_hash().unwrap(), hash);
    assert_eq!(faults(&mut other), Vec::<String>::new());
    // It goes on as the first one did.
    steps(&mut run, 1);
    steps(&mut other, 1);
    assert_eq!(run.state_hash().unwrap(), other.state_hash().unwrap());
    // And back to a save of the menu, whose file says no scene, as those of before.
    let mut menu = start(&folder, 1);
    menu.save_slot("menu").unwrap();
    run.load_slot("menu").unwrap();
    assert_eq!(run.scene(), MAIN);
    assert_eq!(run.state_hash().unwrap(), menu.state_hash().unwrap());
}

/// The same asked by a script in the middle of the game, and in the replay of it.
#[test]
fn a_script_loads_a_save_of_another_scene() {
    let load = "[behaviour]\nvoid tick(LocalTransform& t) {
    t.translation.y += 1.0;
    if (t.translation.y == 3.0) { load_slot(\"far\"); }\n}\n";
    let main = one("ent_first").replace("transform", "Load: {}, transform");
    let folder = two(&main, &one("ent_second"), &[("scripts/Load.as", load)]);
    let mut before = start(&folder, 1);
    before.change_scene("scenes/other.atl").unwrap();
    steps(&mut before, 1);
    before.save_slot("far").unwrap();
    for background in [false, true] {
        let mut run = start(&folder, 1);
        if background {
            run = run.loading_in_background();
        }
        run.record();
        let at = until(&mut run, "scenes/other.atl");
        assert!(at >= 3);
        assert!(run.run_from_save());
        steps(&mut run, 2);
        assert_eq!(faults(&mut run), Vec::<String>::new());
        let hash = run.state_hash().unwrap();
        let ticks = run.ticks();
        let recording = run.take_recording().unwrap();
        let copies = run.take_slot_copies();
        let mut again = start(&folder, 1);
        again.replay_with(&recording, copies).unwrap();
        assert_eq!(until(&mut again, "scenes/other.atl"), at);
        while again.ticks() < ticks {
            again.step().unwrap();
        }
        assert_eq!(again.state_hash().unwrap(), hash);
    }
}

/// A save whose scene the game no longer has, and one that does not read, are refused with
/// their code and the game stays whole.
#[test]
fn a_save_of_a_scene_that_is_gone_is_refused() {
    let folder = two(&one("ent_first"), &one("ent_second"), &[]);
    let mut run = start(&folder, 1);
    run.change_scene("scenes/other.atl").unwrap();
    steps(&mut run, 1);
    run.save_slot("far").unwrap();
    run.change_scene(MAIN).unwrap();
    steps(&mut run, 1);
    let hash = run.state_hash().unwrap();
    std::fs::remove_file(folder.path().join("scenes/other.atl")).unwrap();
    let error = run.load_slot("far").unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-PROJECT-0064");
    assert_eq!(run.scene(), MAIN);
    assert_eq!(run.state_hash().unwrap(), hash);
    // A scene that is there and does not load.
    folder.write("scenes/other.atl", b"//! atlas scene 1\n{ entities: [ {");
    let error = run.load_slot("far").unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-PROJECT-0065");
    assert_eq!(run.scene(), MAIN);
    assert_eq!(run.state_hash().unwrap(), hash);
}

/// The save of the tick that asks holds the scene the game was in, and a load or a restart
/// after the wish takes its place.
#[test]
fn a_later_load_takes_the_place_of_a_scene_on_its_way() {
    let folder = two(&one("ent_first"), &one("ent_second"), &[]);
    let mut run = start(&folder, 1).loading_in_background();
    run.save_slot("here").unwrap();
    let go = held(&mut run);
    run.change_scene("scenes/other.atl").unwrap();
    steps(&mut run, 2);
    assert!(run.changing_to().is_some());
    run.load_slot("here").unwrap();
    assert_eq!(run.changing_to(), None);
    go.store(true, Ordering::Release);
    steps(&mut run, 5);
    assert_eq!(run.scene(), MAIN);
}

/// The slots of the run are the same after a change, and a restart starts the scene of now.
#[test]
fn a_restart_after_a_change_starts_the_scene_of_now() {
    let again = "int n = 0;\nvoid tick(LocalTransform& t) {
    n++;
    t.translation.x += 1.0;
    if (n == 3) { restart_game(); }\n}\n";
    let folder = two(
        &one("ent_first"),
        &one("ent_second"),
        &[("scripts/again.as", again)],
    );
    let mut run = start(&folder, 1);
    run.save_slot("a").unwrap();
    run.change_scene("scenes/other.atl").unwrap();
    steps(&mut run, 3);
    assert_eq!(run.save_slots().unwrap().len(), 1);
    steps(&mut run, 1);
    assert_eq!(names(&mut run), ["ent_second"]);
    assert_eq!(run.places().unwrap()[0].1[0], 1.0);
}

/// A save kind whose entities are in the entry scene does not stop another scene, and its save
/// made there holds the values.
#[test]
fn a_save_kind_goes_on_in_every_scene() {
    let kinds = "//! atlas save_kinds 1
{ values: [ { name: \"coins\", start: 0.0 } ],
  kinds: [ { name: \"checkpoint\", load: \"restart\",
    entities: [ { id: \"ent_first\", keep: [\"LocalTransform\"] } ], values: [\"coins\"] } ] }\n";
    let coins = "void tick(LocalTransform& t) { t.translation.x += 1.0; value_set_number(\"coins\", t.translation.x); }\n";
    let folder = two(
        &one("ent_first"),
        &one("ent_second"),
        &[("saves.atl", kinds), ("scripts/coins.as", coins)],
    );
    let mut run = start(&folder, 1);
    steps(&mut run, 2);
    run.save_slot_as("first", "checkpoint").unwrap();
    run.change_scene("scenes/other.atl").unwrap();
    steps(&mut run, 1);
    assert_eq!(names(&mut run), ["ent_second"]);
    run.save_slot_as("second", "checkpoint").unwrap();
    run.load_slot("first").unwrap();
    assert_eq!(names(&mut run), ["ent_first"], "its entity is there");
    assert_eq!(run.places().unwrap()[0].1[0], 2.0);
    run.load_slot("second").unwrap();
    assert_eq!(names(&mut run), ["ent_second"], "the scene it was made in");
    let coins = run.game_state().unwrap().value("coins");
    assert_eq!(coins, Some(GameValue::Number(1.0)));
}
