//! The game pause of a Lua script (`pause_game`, `game_paused`, the entry `tick_paused`), with
//! the semantics of the `.as` ones (GS-2a): the same script in both languages leaves the same
//! world and sends the same wishes; an argument that is not a boolean fails the call with
//! `ATL-LUA-0010` and sends nothing. `quit_game()` (GS-2b) is the `.as` call too.

use std::cell::{Cell, RefCell};

use atlas_ecs::{Entity, World};
use atlas_script::{Bindings, EntitySinks, Frame, GamePause};
use atlas_script_as::ScriptSystem;

use super::common::{self, at_rest, get, load, load_code, mover, Mover};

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

fn sinks(game: &Pause) -> EntitySinks<'_> {
    EntitySinks {
        game: Some(game),
        ..EntitySinks::default()
    }
}

/// The same script in both languages: the first mover asks for the pause in its second tick,
/// the second mover's call fails after asking; `tick_paused` counts and asks for the end.
const BOTH_AS: &str = "int ticks = 0;
void tick(Mover& m) {
    if (m.speed == 0.0) ticks += 1;
    m.count += 1;
    if (game_paused()) m.count += 1000;
    if (m.speed == 0.0 && ticks == 2) { if (pause_game(true)) m.count += 10; }
    if (m.speed == 1.0) { pause_game(true); m.count = m.count / 0; }
}
void tick_paused(Mover& m) {
    m.offset.y += 1.0;
    if (game_paused()) m.count += 100;
    if (m.speed == 0.0) pause_game(false);
}
";

const BOTH_LUA: &str = r#"access = { writes = { "Mover" } }
local ticks = 0
function tick(e)
    local m = e.Mover
    if m.speed == 0 then ticks = ticks + 1 end
    m.count = m.count + 1
    if game_paused() then m.count = m.count + 1000 end
    if m.speed == 0 and ticks == 2 then
        if pause_game(true) then m.count = m.count + 10 end
    end
    if m.speed == 1 then
        pause_game(true)
        error("fails after asking")
    end
end
function tick_paused(e)
    local m = e.Mover
    m.offset.y = m.offset.y + 1
    if game_paused() then m.count = m.count + 100 end
    if m.speed == 0 then pause_game(false) end
end
"#;

/// What three ticks left: the movers, the wishes sent, the failed entities.
type Outcome = (Vec<Mover>, Vec<bool>, Vec<Option<Entity>>);

#[test]
fn lua_pause_calls_match_the_as_calls() {
    let types = common::types();
    let mut script =
        ScriptSystem::load("both.as", BOTH_AS, &Bindings::from_registry(&types)).unwrap();
    let mut lua = load(BOTH_LUA);
    let mut outcomes: Vec<Outcome> = Vec::new();
    for as_script in [true, false] {
        let mut world = World::new();
        let entities = [
            world.spawn((mover(0.0, 0.0, 0),)).unwrap(),
            world.spawn((mover(1.0, 0.0, 0),)).unwrap(),
        ];
        let game = Pause::default();
        let mut failed = Vec::new();
        // Two ticks run, then the pause the second asked for, then the game again.
        for paused in [false, false, true, false] {
            game.paused.set(paused);
            let failures = if as_script {
                script.run_with_sinks(&mut world, &types, &frame(), sinks(&game))
            } else {
                lua.run_with_sinks(&mut world, &types, &frame(), sinks(&game))
            };
            failed.extend(failures.into_iter().map(|f| f.entity));
        }
        let movers = entities.iter().map(|e| get(&world, *e)).collect();
        outcomes.push((movers, game.sent.into_inner(), failed));
    }
    let (movers, sent, failed) = &outcomes[0];
    // The first mover counts the ticks: a call that fails keeps nothing in a variable of an
    // `.as` script, and what it wrote in a Lua global (L-script-lua-13).
    assert_eq!(movers[0].count, 1 + 1 + 10 + 100 + 1);
    assert_eq!(movers[0].offset.y, 1.0);
    assert_eq!(movers[1].count, 100, "only the paused tick ended well");
    assert_eq!(sent, &[true, false]);
    assert_eq!(failed.len(), 3);
    assert_eq!(
        outcomes[1], outcomes[0],
        "the Lua script leaves what the .as script leaves"
    );
}

#[test]
fn lua_tick_paused_is_an_entry() {
    assert_eq!(
        load_code("access = {}\nfunction tick_paused(e) end\n"),
        "loaded"
    );
    assert_eq!(load_code("access = {}\n"), "ATL-LUA-0004");
    assert_eq!(
        load_code("access = {}\nfunction tick(e) end\ntick_paused = 3\n"),
        "ATL-LUA-0004"
    );
    let mut world = World::new();
    let a = world.spawn((mover(0.0, 0.0, 0),)).unwrap();
    let mut menu = load(
        "access = { writes = { \"Mover\" } }\nfunction tick_paused(e) e.Mover.count = e.Mover.count + 1 end\n",
    );
    let game = Pause::default();
    let types = common::types();
    assert!(menu
        .run_with_sinks(&mut world, &types, &frame(), sinks(&game))
        .is_empty());
    assert_eq!(get(&world, a).count, 0, "the game runs: nothing to call");
    game.paused.set(true);
    assert!(menu
        .run_with_sinks(&mut world, &types, &frame(), sinks(&game))
        .is_empty());
    assert_eq!(get(&world, a).count, 1);
}

#[test]
fn lua_pause_game_refuses_a_value_that_is_not_a_boolean() {
    for call in [
        "pause_game(1)",
        "pause_game(\"true\")",
        "pause_game(nil)",
        "pause_game()",
    ] {
        let mut world = World::new();
        world.spawn((mover(0.0, 0.0, 0),)).unwrap();
        let text =
            format!("access = {{}}\nfunction tick(e)\n    pause_game(true)\n    {call}\nend\n");
        let mut system = load(&text);
        let game = Pause::default();
        let codes: Vec<String> = system
            .run_with_sinks(&mut world, &common::types(), &frame(), sinks(&game))
            .into_iter()
            .map(|f| f.error.code().to_string())
            .collect();
        assert_eq!(codes, ["ATL-LUA-0010"], "{call}");
        assert!(game.sent.borrow().is_empty(), "{call}: nothing sent");
    }
}

/// The same quitting script in both languages: the first mover asks to quit in its second tick
/// (twice: one quit is sent), the second mover's call asks and then fails.
const QUIT_AS: &str = "int ticks = 0;
void tick(Mover& m) {
    if (m.speed == 0.0) ticks += 1;
    m.count += 1;
    if (m.speed == 0.0 && ticks == 2) { if (quit_game()) m.count += 10; quit_game(); }
    if (m.speed == 1.0) { quit_game(); m.count = m.count / 0; }
}
";

const QUIT_LUA: &str = r#"access = { writes = { "Mover" } }
local ticks = 0
function tick(e)
    local m = e.Mover
    if m.speed == 0 then ticks = ticks + 1 end
    m.count = m.count + 1
    if m.speed == 0 and ticks == 2 then
        if quit_game() then m.count = m.count + 10 end
        quit_game()
    end
    if m.speed == 1 then
        quit_game()
        error("fails after asking")
    end
end
"#;

#[test]
fn lua_quit_game_ends_the_run() {
    let types = common::types();
    let mut script =
        ScriptSystem::load("quit.as", QUIT_AS, &Bindings::from_registry(&types)).unwrap();
    let mut lua = load(QUIT_LUA);
    let mut outcomes = Vec::new();
    for as_script in [true, false] {
        let mut world = World::new();
        let entities = [
            world.spawn((mover(0.0, 0.0, 0),)).unwrap(),
            world.spawn((mover(1.0, 0.0, 0),)).unwrap(),
        ];
        let game = Pause::default();
        let mut quits = Vec::new();
        for _ in 0..3 {
            let failures = if as_script {
                script.run_with_sinks(&mut world, &types, &frame(), sinks(&game))
            } else {
                lua.run_with_sinks(&mut world, &types, &frame(), sinks(&game))
            };
            assert_eq!(failures.len(), 1, "the second mover fails each tick");
            quits.push(game.quits.get());
        }
        let movers: Vec<Mover> = entities.iter().map(|e| get(&world, *e)).collect();
        outcomes.push((movers, quits, game.sent.into_inner()));
    }
    let (movers, quits, sent) = &outcomes[0];
    assert_eq!(quits, &[0, 1, 1], "asked in the second tick, once");
    assert_eq!(movers[0].count, 1 + 1 + 10 + 1);
    assert_eq!(movers[1].count, 0, "the failed calls wrote nothing");
    assert!(sent.is_empty(), "a quit is not a pause");
    assert_eq!(
        outcomes[1], outcomes[0],
        "the Lua script leaves what the .as script leaves"
    );
    // Without a game the call answers `false` and nothing is sent.
    let mut world = World::new();
    let a = world.spawn((mover(0.0, 0.0, 0),)).unwrap();
    let mut alone = load(
        "access = { writes = { \"Mover\" } }\nfunction tick(e) if quit_game() then e.Mover.count = 7 end end\n",
    );
    assert!(alone
        .run_with_sinks(&mut world, &types, &frame(), EntitySinks::default())
        .is_empty());
    assert_eq!(get(&world, a).count, 0);
}
