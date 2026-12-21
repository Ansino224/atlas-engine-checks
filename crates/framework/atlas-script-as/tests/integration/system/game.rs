//! The game pause of a script (game script calls, GS-2a): `pause_game(pause)` asks for the
//! pause or its end, sent only when the call ends well; `game_paused()` reads the flag of the
//! tick; a script's `tick` runs while the game runs and its `tick_paused` while it is paused;
//! `quit_game()` (GS-2b) asks the run to end after the tick, sent only when the call ends well.

use std::cell::{Cell, RefCell};

use super::{at_rest, get, load, load_error, mover, types};
use atlas_ecs::World;
use atlas_script_as::{EntitySinks, Frame, GamePause, ScriptSystem, PAUSED_ENTRY};

/// The pause of a run: the flag of the tick and the wishes each call that ended well sent.
#[derive(Default)]
struct Pause {
    paused: Cell<bool>,
    sent: RefCell<Vec<bool>>,
    quits: Cell<u32>,
}

impl GamePause for Pause {
    fn paused(&self) -> bool {
        self.paused.get()
    }

    fn pause(&self, pause: bool) {
        self.sent.borrow_mut().push(pause);
    }

    fn quit(&self) {
        self.quits.set(self.quits.get() + 1);
    }
}

fn frame() -> Frame<'static> {
    Frame {
        dt: 0.5,
        actions: &at_rest,
        screens: None,
        sounds: None,
        saves: None,
    }
}

/// Runs `system` once over `world` with the pause `game`; returns the failed entities.
fn run(system: &mut ScriptSystem, world: &mut World, game: Option<&Pause>) -> usize {
    let sinks = EntitySinks {
        game: game.map(|g| g as &dyn GamePause),
        ..EntitySinks::default()
    };
    system
        .run_with_sinks(world, &types(), &frame(), sinks)
        .len()
}

#[test]
fn tick_paused_runs_only_while_paused() {
    assert_eq!(PAUSED_ENTRY, "tick_paused");
    let mut world = World::new();
    let a = world.spawn((mover(0.0, 0.0, 0),)).unwrap();
    let mut system = load(
        "int runs = 0;
        void tick(Mover& m) { runs += 1; m.count += 1; }
        void tick_paused(Mover& m) { runs += 100; m.speed += 1.0; }",
    );
    let game = Pause::default();
    assert_eq!(run(&mut system, &mut world, Some(&game)), 0);
    game.paused.set(true);
    assert_eq!(run(&mut system, &mut world, Some(&game)), 0);
    assert_eq!(run(&mut system, &mut world, Some(&game)), 0);
    game.paused.set(false);
    assert_eq!(run(&mut system, &mut world, Some(&game)), 0);
    let m = get(&world, a);
    assert_eq!((m.count, m.speed), (2, 2.0));
    assert_eq!(
        system.global("runs"),
        Some(atlas_lang::Value::I32(202)),
        "one module for both entries"
    );
    // A run without a pause is never paused: `tick` runs.
    assert_eq!(run(&mut system, &mut world, None), 0);
    assert_eq!(get(&world, a).count, 3);
    // A script without `tick_paused` does nothing while paused.
    let mut plain = load("void tick(Mover& m) { m.count += 1; }");
    game.paused.set(true);
    assert_eq!(run(&mut plain, &mut world, Some(&game)), 0);
    assert_eq!(get(&world, a).count, 3);
}

#[test]
fn a_script_with_only_tick_paused_loads() {
    let mut world = World::new();
    let a = world.spawn((mover(0.0, 0.0, 0),)).unwrap();
    let mut menu = load("void tick_paused(Mover& m) { m.count += 1; }");
    assert_eq!(menu.writes(), ["Mover"]);
    let game = Pause::default();
    assert_eq!(run(&mut menu, &mut world, Some(&game)), 0);
    assert_eq!(get(&world, a).count, 0, "the game runs: nothing to call");
    game.paused.set(true);
    assert_eq!(run(&mut menu, &mut world, Some(&game)), 0);
    assert_eq!(get(&world, a).count, 1);
    // A tick of no components runs once while paused.
    let mut once = load("int n = 0;\nvoid tick_paused() { n += 1; }");
    assert_eq!(run(&mut once, &mut world, Some(&game)), 0);
    assert_eq!(once.global("n"), Some(atlas_lang::Value::I32(1)));
}

#[test]
fn both_entries_declare_the_same_components() {
    for text in [
        "void tick(Mover& m) { }\nvoid tick_paused(const Mover& m) { }",
        "void tick(Mover& m) { }\nvoid tick_paused(Tag& t) { }",
        "void tick(Mover& m) { }\nvoid tick_paused() { }",
        "void tick() { }\nvoid tick_paused(Mover& m) { }",
    ] {
        assert!(
            load_error(text).code().to_string().starts_with("ATL-LANG-"),
            "{text}"
        );
    }
    for text in [
        "void tick_paused(int x) { }",
        "int tick_paused() { return 1; }",
        "void tick_pause() { }",
    ] {
        assert_eq!(
            load_error(text).code().to_string(),
            "ATL-SCR-0021",
            "{text}"
        );
    }
    // The views are names of the entries only: a helper does not see them.
    let error = load_error("void helper() { m.count = 1; }\nvoid tick_paused(Mover& m) { }");
    assert_eq!(error.code().to_string(), "ATL-LANG-0010");
    // A helper function with parameters of its own is not an entry, before or after them.
    let mut world = World::new();
    let a = world.spawn((mover(0.0, 0.0, 0),)).unwrap();
    let mut helped = load(
        "int twice(int x) { return x * 2; }
        void tick(Mover& m) { m.count += twice(3); }
        void tick_paused(Mover& m) { m.count += thrice(1); }
        int thrice(int x) { return x * 3; }",
    );
    let game = Pause::default();
    assert_eq!(run(&mut helped, &mut world, Some(&game)), 0);
    game.paused.set(true);
    assert_eq!(run(&mut helped, &mut world, Some(&game)), 0);
    assert_eq!(get(&world, a).count, 9);
    let both = load("void tick(const Tag& t, Mover& m) { }\nvoid tick_paused(const Tag& t, Mover& m) { m.count = 1; }");
    assert_eq!((both.reads(), both.writes()), (vec!["Tag"], vec!["Mover"]));
}

#[test]
fn a_pause_is_sent_when_the_call_ends_well() {
    let mut world = World::new();
    let a = world.spawn((mover(0.0, 0.0, 0),)).unwrap();
    let b = world.spawn((mover(1.0, 0.0, 0),)).unwrap();
    let c = world.spawn((mover(2.0, 0.0, 0),)).unwrap();
    // Each call asks twice, so the last wish of a call is the one sent; the second entity's
    // call fails after asking and sends nothing.
    let mut system = load(
        "void tick(Mover& m) {
            if (game_paused()) m.count += 100;
            bool taken = pause_game(m.speed != 0.0);
            if (taken) m.count += 1;
            taken = pause_game(m.speed == 0.0);
            if (m.speed == 1.0) m.count = m.count / 0;
        }",
    );
    let game = Pause::default();
    assert_eq!(run(&mut system, &mut world, Some(&game)), 1);
    assert_eq!(*game.sent.borrow(), [true, false]);
    assert_eq!(get(&world, a).count, 1);
    assert_eq!(get(&world, b).count, 0, "the failed call wrote nothing");
    assert_eq!(get(&world, c).count, 1);
    // Without a pause the call answers `false` and nothing is sent.
    assert_eq!(run(&mut system, &mut world, None), 1);
    assert_eq!(get(&world, a).count, 1);
    // `game_paused` reads the flag of the tick.
    let mut reader = load("void tick_paused(Mover& m) { if (game_paused()) m.count += 10; }");
    game.paused.set(true);
    assert_eq!(run(&mut reader, &mut world, Some(&game)), 0);
    assert_eq!(get(&world, a).count, 11);
}

#[test]
fn a_failed_call_does_not_quit() {
    assert_eq!(
        atlas_script_as::GAME_CALLS,
        ["pause_game", "game_paused", "quit_game"]
    );
    let mut world = World::new();
    let a = world.spawn((mover(0.0, 0.0, 0),)).unwrap();
    let b = world.spawn((mover(1.0, 0.0, 0),)).unwrap();
    // The first entity's call asks twice and ends well: one quit is sent; the second entity's
    // call asks and then fails: nothing is sent.
    let mut system = load(
        "void tick(Mover& m) {
            if (quit_game()) m.count += 1;
            quit_game();
            if (m.speed == 1.0) m.count = m.count / 0;
        }",
    );
    let game = Pause::default();
    assert_eq!(run(&mut system, &mut world, Some(&game)), 1);
    assert_eq!(game.quits.get(), 1, "one call ended well");
    assert!(game.sent.borrow().is_empty(), "a quit is not a pause");
    assert_eq!(get(&world, a).count, 1);
    assert_eq!(get(&world, b).count, 0, "the failed call wrote nothing");
    // Without a game the call answers `false` and nothing is sent.
    assert_eq!(run(&mut system, &mut world, None), 1);
    assert_eq!(get(&world, a).count, 1);
    // A quit asked while paused is sent too (a pause menu's Quit).
    let mut menu = load("void tick_paused() { quit_game(); }");
    game.paused.set(true);
    assert_eq!(run(&mut menu, &mut world, Some(&game)), 0);
    assert_eq!(game.quits.get(), 2);
    // `quit_game` takes no argument.
    assert!(load_error("void tick() { quit_game(true); }")
        .code()
        .to_string()
        .starts_with("ATL-LANG-"));
}
