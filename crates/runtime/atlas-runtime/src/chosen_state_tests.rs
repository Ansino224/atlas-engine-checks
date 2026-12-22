//! Chosen saves in a run (SV-5, chosen-saves design): a save keeps what the save kind lists and
//! nothing else, and its load starts the run again with it, from a script of either language, in
//! the run in progress, in a new process, in a replay and in an exported game.

#![expect(
    clippy::unwrap_used,
    clippy::float_cmp,
    reason = "a test may unwrap, and a load gives the same numbers bit for bit"
)]

use std::collections::BTreeMap;
use std::sync::Arc;

use atlas_reflect::Value;
use atlas_replay::Recording;
use atlas_save::{Chosen, ChosenEntity, SaveFile, CHOSEN_SECTION};
use atlas_scene::LocalTransform;
use atlas_script_as::GameValue;
use atlas_sim::System;

use crate::content::tests::{manifest, pack_with, Folder as Content};
use crate::content::{PackSource, Writes};
use crate::project::{run_project, run_source, Project, ProjectRun, SceneId};
use crate::run_state_tests::{code, entity, hashes, lines_with, Folder, FALLING, GAME};
use crate::saves::SaveService;

/// A component of a native project.
#[derive(Clone, Debug, Default, PartialEq)]
struct Health {
    now: f64,
    max: f64,
}
atlas_reflect::reflect!(Health: Persisted { now: f64, max: f64 });

/// A component made again from the others.
#[derive(Clone, Debug, Default, PartialEq)]
struct Warmth {
    now: f64,
}
atlas_reflect::reflect!(Warmth: Derived { now: f64 });

/// Somebody who walks and is hurt, and a door that opens.
const SCENE: &str = "    { id: \"ent_hero1\", transform: { position: [0.0, 1.0, 0.0] }, \
                     Health: { now: 100.0, max: 100.0 } },\n    \
                     { id: \"ent_door1\", transform: { position: [5.0, 0.0, 0.0] } },\n";

/// The document of section 2 of the design.
const SMALLEST: &str = "//! atlas save_kinds 1
{
  values: [
    { name: \"hero.health\", start: 100.0 },
    { name: \"bag.coins\", start: 0.0 },
    { name: \"bag.red_key\", start: false },
  ],
  kinds: [
    { name: \"checkpoint\", load: \"restart\",
      entities: [ { id: \"ent_hero1\", keep: [\"LocalTransform\"] } ],
      values: [\"hero.health\", \"bag.*\"] },
  ],
}
";

/// Is hurt and takes a coin and the key at once, saves at the end of tick 5 and loads at that of 9.
/// After the load it says how many ticks its own variable counted. The Lua one is a global: a
/// script that keeps state in a `local` is told so when it loads (`ATL-LUA-0011`).
const PLAY_AS: &str = "double runs = 0.0;
void tick() {
    runs += 1.0;
    if (run_from_save()) { value_set_number(\"counted\", runs); return; }
    if (runs == 1.0) {
        value_set_number(\"hero.health\", value_number(\"hero.health\") - 20.0);
        value_set_bool(\"bag.red_key\", true);
    }
    value_set_number(\"bag.coins\", value_number(\"bag.coins\") + 1.0);
    value_set_number(\"score\", 7.0);
    if (runs == 5.0) { save_slot_as(\"slot1\", \"checkpoint\"); }
    if (runs == 9.0) { load_slot(\"slot1\"); }
}
";
const PLAY_LUA: &str = "access = {}
runs = 0.0
function tick()
    runs = runs + 1.0
    if run_from_save() then
        value_set_number(\"counted\", runs)
        return
    end
    if runs == 1.0 then
        value_set_number(\"hero.health\", value_number(\"hero.health\") - 20.0)
        value_set_bool(\"bag.red_key\", true)
    end
    value_set_number(\"bag.coins\", value_number(\"bag.coins\") + 1.0)
    value_set_number(\"score\", 7.0)
    if runs == 5.0 then save_slot_as(\"slot1\", \"checkpoint\") end
    if runs == 9.0 then load_slot(\"slot1\") end
end
";

/// The hero walks a metre along x and loses a point a tick; the door rises a metre.
fn native(p: &mut Project) {
    p.register::<Health>().register::<Warmth>();
    p.add(System::new("walk", |ctx| {
        ctx.world
            .for_each::<(&SceneId, &mut LocalTransform)>(|_, (id, local)| match id.0.as_str() {
                "ent_hero1" => local.0.translation.x += 1.0,
                "ent_door1" => local.0.translation.y += 1.0,
                _ => {}
            })
    }));
    p.add(System::new("hurt", |ctx| {
        ctx.world.for_each::<(&mut Health,)>(|_, (health,)| {
            health.now -= 1.0;
            health.max += 1.0;
        })
    }));
}

/// A project of `entities` with `scripts` and the save kinds `kinds`.
fn project(entities: &str, scripts: &[(&str, &str)], kinds: &str) -> Folder {
    let folder = Folder::new(entities, scripts);
    std::fs::write(folder.path().join("saves.atl"), kinds).unwrap();
    folder
}

fn open(folder: &Folder) -> ProjectRun {
    run_project(folder.path(), native).unwrap()
}

/// The document with the values of the smallest one and a kind `checkpoint` of `entities`.
fn kinds(entities: &str) -> String {
    let at = SMALLEST.find("      entities").unwrap();
    let end = SMALLEST.find("      values").unwrap();
    format!(
        "{}      entities: [ {entities} ],\n{}",
        &SMALLEST[..at],
        &SMALLEST[end..]
    )
}

fn place(run: &ProjectRun, id: &str) -> [f64; 3] {
    let local = run
        .host()
        .sim()
        .world
        .get::<LocalTransform>(entity(run, id));
    let at = local.unwrap().0.translation;
    [at.x, at.y, at.z]
}

fn health(run: &ProjectRun) -> Option<Health> {
    let world = &run.host().sim().world;
    world.get::<Health>(entity(run, "ent_hero1")).cloned()
}

fn value(run: &ProjectRun, name: &str) -> Option<GameValue> {
    run.game_state().and_then(|state| state.value(name))
}

/// What the save in `slot` holds.
fn saved(folder: &Folder, slot: &str) -> Chosen {
    let file = folder.slots().read(slot).unwrap().file;
    let names: Vec<_> = file.header().sections.into_iter().map(|s| s.name).collect();
    assert_eq!(names, [CHOSEN_SECTION]);
    Chosen::decode(slot, file.section(CHOSEN_SECTION).unwrap()).unwrap()
}

/// Puts `chosen` in `slot` by hand.
fn write(folder: &Folder, slot: &str, chosen: &Chosen) {
    write_bytes(folder, slot, chosen.encode().unwrap());
}

fn write_bytes(folder: &Folder, slot: &str, bytes: Vec<u8>) {
    let mut file = SaveFile::new(GAME, slot);
    file.add_section(CHOSEN_SECTION, bytes);
    folder.slots().write(&file).unwrap();
}

/// The run right after the load of the save of tick 5 of the smallest example.
fn is_the_checkpoint(run: &mut ProjectRun) {
    assert!(run.run_from_save());
    assert_eq!(run.host().sim().tick(), 0, "the first tick is to come");
    assert_eq!(place(run, "ent_hero1"), [5.0, 1.0, 0.0], "where it saved");
    assert_eq!(value(run, "hero.health"), Some(GameValue::Number(80.0)));
    assert_eq!(value(run, "bag.coins"), Some(GameValue::Number(5.0)));
    assert_eq!(value(run, "bag.red_key"), Some(GameValue::Bool(true)));
    // The rest is as at the start.
    assert_eq!(
        place(run, "ent_door1"),
        [5.0, 0.0, 0.0],
        "the door is closed"
    );
    assert_eq!(value(run, "score"), None, "a value that is not on the list");
    let start = Health {
        now: 100.0,
        max: 100.0,
    };
    assert_eq!(health(run), Some(start));
    assert_eq!(lines_with(run, "ATL-"), Vec::<String>::new());
}

fn smallest_example(script: (&str, &str)) {
    let folder = project(SCENE, &[script], SMALLEST);
    let mut run = open(&folder);
    assert!(!run.run_from_save());
    hashes(&mut run, 8);
    assert_eq!(place(&run, "ent_hero1"), [8.0, 1.0, 0.0]);
    assert_eq!(value(&run, "score"), Some(GameValue::Number(7.0)));
    let chosen = saved(&folder, "slot1");
    assert_eq!(chosen.kind, "checkpoint");
    assert_eq!(chosen.scene, "scenes/main.atl");
    let kept: Vec<_> = chosen.entities.keys().collect();
    assert_eq!(kept, ["ent_hero1"]);
    let kept: Vec<_> = chosen.entities["ent_hero1"].keep.keys().collect();
    assert_eq!(kept, ["LocalTransform"]);
    let kept: Vec<_> = chosen.values.keys().collect();
    assert_eq!(kept, ["bag.coins", "bag.red_key", "hero.health"]);
    hashes(&mut run, 1);
    is_the_checkpoint(&mut run);
    hashes(&mut run, 3);
    assert_eq!(place(&run, "ent_hero1"), [8.0, 1.0, 0.0], "it walks on");
    let counted = value(&run, "counted");
    assert_eq!(
        counted,
        Some(GameValue::Number(3.0)),
        "the script started again"
    );
    // A new process.
    let mut new = open(&folder);
    new.load_slot("slot1").unwrap();
    is_the_checkpoint(&mut new);
}

#[test]
fn the_smallest_example_saves_place_health_and_bag_only() {
    smallest_example(("play.as", PLAY_AS));
}

#[test]
fn the_smallest_example_in_lua_saves_the_same() {
    smallest_example(("play.lua", PLAY_LUA));
}

#[test]
fn the_smallest_save_is_under_one_kibibyte() {
    let folder = project(SCENE, &[("play.as", PLAY_AS)], SMALLEST);
    hashes(&mut open(&folder), 6);
    let file = folder.slots().path_of("slot1", 0).unwrap();
    let size = std::fs::metadata(file).unwrap().len();
    assert!(size < 1024, "{size} bytes");
}

/// The same project in a pack, as an exported game runs it, saving in the user's folder.
#[test]
fn an_exported_game_saves_and_loads_with_its_kinds() {
    let folder = Content::project("chosen", SCENE);
    folder.write("scripts/play.as", PLAY_AS);
    folder.write("saves.atl", SMALLEST);
    let pack = pack_with(folder.path(), manifest(&[]));
    let user = Content::new("chosen-user");
    let run = || {
        let source = PackSource::open("game.atlaspack", pack.clone()).unwrap();
        let writes = Writes::User(user.path().to_path_buf());
        run_source(Arc::new(source), &writes, native).unwrap()
    };
    let mut first = run();
    hashes(&mut first, 9);
    is_the_checkpoint(&mut first);
    let mut new = run();
    new.load_slot("slot1").unwrap();
    is_the_checkpoint(&mut new);
}

/// Counts the ticks and remembers them in a script variable, which no kind keeps.
const COUNTER: &str = "double runs = 0.0;
void tick() {
    runs += 1.0;
    value_set_number(\"bag.coins\", value_number(\"bag.coins\") + runs);
}
";

#[test]
fn a_restart_in_a_running_game_equals_one_in_a_new_process() {
    let entities = "{ id: \"ent_crate1\", keep: [\"LocalTransform\"] }";
    let mut every = Vec::new();
    for threads in [1, 4] {
        let folder = project(FALLING, &[("counter.as", COUNTER)], &kinds(entities));
        let open = || {
            run_project(folder.path(), |p| {
                native(p);
                p.threads(threads);
            })
            .unwrap()
        };
        let mut run = open();
        // The crate falls for a while, and is saved in the air.
        hashes(&mut run, 20);
        run.save_slot_as("air", "checkpoint").unwrap();
        let at = place(&run, "ent_crate1");
        assert!(at[1] < 6.0 && at[1] > 1.0, "{at:?}");
        hashes(&mut run, 100);
        run.load_slot("air").unwrap();
        assert_eq!(place(&run, "ent_crate1"), at);
        let here = hashes(&mut run, 60);
        let mut new = open();
        new.load_slot("air").unwrap();
        assert_eq!(hashes(&mut new, 60), here, "{threads} threads");
        run.load_slot("air").unwrap();
        assert_eq!(hashes(&mut run, 60), here, "a second load of it");
        every.push(here);
    }
    assert_eq!(every[0], every[1], "1 and 4 threads");
}

#[test]
fn a_field_path_keeps_only_that_field() {
    let entities = "{ id: \"ent_hero1\", keep: [\"Health.now\"] }";
    let folder = project(SCENE, &[], &kinds(entities));
    let mut run = open(&folder);
    hashes(&mut run, 10);
    run.save_slot_as("slot1", "checkpoint").unwrap();
    let keep = &saved(&folder, "slot1").entities["ent_hero1"].keep;
    assert_eq!(keep.get("Health.now"), Some(&Value::Float(90.0)));
    assert_eq!(keep.len(), 1);
    run.load_slot("slot1").unwrap();
    let now = Health {
        now: 90.0,
        max: 100.0,
    };
    assert_eq!(health(&run), Some(now));
    assert_eq!(place(&run, "ent_hero1"), [0.0, 1.0, 0.0]);
    assert_eq!(lines_with(&mut run, "ATL-"), Vec::<String>::new());
}

#[test]
fn the_rules_of_an_entity_are_summed() {
    let entities =
        "{ id: \"ent_hero1\", keep: [\"Health.now\", \"LocalTransform.translation.x\"] }, \
                    { id: \"ent_hero1\", keep: [\"Health\", \"LocalTransform.translation\"] }";
    let folder = project(SCENE, &[], &kinds(entities));
    let mut run = open(&folder);
    hashes(&mut run, 2);
    run.save_slot_as("slot1", "checkpoint").unwrap();
    let chosen = saved(&folder, "slot1");
    let kept: Vec<_> = chosen.entities["ent_hero1"].keep.keys().collect();
    assert_eq!(kept, ["Health", "LocalTransform.translation"]);
}

/// A component kept whole is kept with being there and being enabled.
#[test]
fn a_component_that_is_gone_or_disabled_loads_so() {
    let entities = "{ id: \"ent_hero1\", keep: [\"Health\", \"LocalTransform\"] }";
    let folder = project(SCENE, &[], &kinds(entities));
    let mut run = open(&folder);
    let hero = entity(&run, "ent_hero1");
    let set = |run: &mut ProjectRun, enabled| {
        let sim = run.host.sim_mut();
        let types = &sim.resources.get::<SaveService>().unwrap().types;
        types
            .set_component_enabled(&mut sim.world, hero, "LocalTransform", enabled)
            .unwrap();
    };
    let is = |run: &ProjectRun| {
        let sim = run.host.sim();
        let types = &sim.resources.get::<SaveService>().unwrap().types;
        types.is_component_enabled(&sim.world, hero, "LocalTransform")
    };
    run.save_slot_as("whole", "checkpoint").unwrap();
    set(&mut run, false);
    assert!(run.host.sim_mut().world.remove::<Health>(hero));
    run.save_slot_as("less", "checkpoint").unwrap();
    run.load_slot("whole").unwrap();
    assert!(health(&run).is_some() && is(&run).unwrap());
    run.load_slot("less").unwrap();
    assert!(health(&run).is_none() && !is(&run).unwrap());
    assert_eq!(lines_with(&mut run, "ATL-"), Vec::<String>::new());
}

#[test]
fn declared_values_are_there_before_the_first_tick() {
    let document = "//! atlas save_kinds 1\n{ values: [ { name: \"a\", start: 3 }, \
                    { name: \"b\", start: true } ] }\n";
    let folder = project(SCENE, &[], document);
    let run = open(&folder);
    assert_eq!(value(&run, "a"), Some(GameValue::Number(3.0)));
    assert_eq!(value(&run, "b"), Some(GameValue::Bool(true)));
    let service = run.host().sim().resources.get::<SaveService>().unwrap();
    assert!(service.kinds.is_none(), "no kind, no copy of the start");
}

/// Loads on its first tick, when there is a save.
const OPENER: &str = "void tick() {
    if (!run_from_save() && slot_exists(\"slot1\")) { load_slot(\"slot1\"); }
}
";

#[test]
fn a_script_that_loads_on_its_first_tick_loads_once() {
    let folder = project(SCENE, &[("opener.as", OPENER)], SMALLEST);
    let mut run = open(&folder);
    hashes(&mut run, 4);
    assert_eq!(run.host().sim().tick(), 4, "there is nothing to load yet");
    run.save_slot_as("slot1", "checkpoint").unwrap();
    let mut new = open(&folder);
    hashes(&mut new, 1);
    assert_eq!(new.host().sim().tick(), 0, "it loaded after its first tick");
    hashes(&mut new, 5);
    assert_eq!(new.host().sim().tick(), 5, "and not again");
    assert_eq!(place(&new, "ent_hero1"), [9.0, 1.0, 0.0]);
}

/// A load of a save of the whole run sets it too, and a copy in memory does not.
#[test]
fn a_load_of_a_run_save_says_so() {
    let folder = Folder::new(SCENE, &[]);
    let mut run = open(&folder);
    run.save_slot("whole").unwrap();
    let state = run.capture_state().unwrap();
    run.restore_state(&state).unwrap();
    assert!(!run.run_from_save());
    run.load_slot("whole").unwrap();
    assert!(run.run_from_save());
}

#[test]
fn an_unknown_component_field_or_id_is_refused_at_its_place() {
    let hero = |kept: &str| {
        kinds(&format!(
            "{{ id: \"ent_hero1\", keep: [\"Health\"] }}, {{ id: \"ent_hero1\", keep: [\"Health.max\", \"{kept}\"] }}"
        ))
    };
    let kept = "`kinds[0].entities[1].keep[1]`";
    let id = "{ id: \"ent_nobody\", keep: [\"Health\"] }";
    let long = "a".repeat(65);
    for (document, place, word) in [
        (hero("Helth"), kept, "`Helth`"),
        (hero("Helth.now"), kept, "`Helth`"),
        (hero("Health.new"), kept, "`new`"),
        (hero("Health."), kept, "`Health`"),
        (hero("Health[0]"), kept, "`Health[0]`"),
        (
            hero("LocalTransform.translation[0]"),
            kept,
            "`translation[0]`",
        ),
        (hero("Warmth"), kept, "never saved"),
        (hero("SceneId"), kept, "scene id"),
        (hero("Parent"), kept, "SV-12"),
        (kinds(id), "`kinds[0].entities[0].id`", "`ent_nobody`"),
        (
            SMALLEST.replace("\"bag.coins\"", "\"bag coins\""),
            "`values[1]`",
            "letters",
        ),
        (SMALLEST.replace("bag.coins", &long), "`values[1]`", "64"),
    ] {
        let folder = project(SCENE, &[], &document);
        let error = run_project(folder.path(), native).err().unwrap();
        assert_eq!(code(&error), "ATL-PROJECT-0054", "{error}");
        let text = error.to_string();
        for part in ["`saves.atl`", place, word] {
            assert!(text.contains(part), "{part} in {text}");
        }
    }
}

/// The settings may name another document, which then must be there.
#[test]
fn the_settings_name_the_document_of_the_kinds() {
    let folder = project(SCENE, &[], "not read");
    let settings = "//! atlas settings 1\n{ saves: { kinds: \"kinds.atl\" } }\n";
    std::fs::write(folder.path().join("settings.atl"), settings).unwrap();
    let error = run_project(folder.path(), native).err().unwrap();
    assert_eq!(code(&error), "ATL-PROJECT-0005", "{error}");
    std::fs::write(folder.path().join("kinds.atl"), SMALLEST).unwrap();
    open(&folder).save_slot_as("slot1", "checkpoint").unwrap();
}

/// Asks for a kind nobody has, each tick, and says what it was told.
const ASKS_AS: &str = "void tick() {
    if (save_slot_as(\"slot1\", \"other\")) { value_set_bool(\"taken\", true); }
}
";
const ASKS_LUA: &str = "access = {}
function tick()
    if save_slot_as(\"slot1\", \"other\") then value_set_bool(\"taken\", true) end
end
";

#[test]
fn an_unknown_kind_answers_false_and_warns_once() {
    for script in [("asks.as", ASKS_AS), ("asks.lua", ASKS_LUA)] {
        let folder = project(SCENE, &[script], SMALLEST);
        let mut run = open(&folder);
        hashes(&mut run, 5);
        assert_eq!(value(&run, "taken"), None);
        let lines = lines_with(&mut run, "ATL-SAVE-0015");
        assert_eq!(lines.len(), 1, "{lines:?}");
        for part in ["warning: ", "`other`", "checkpoint"] {
            assert!(lines[0].contains(part), "{part} in {lines:?}");
        }
        assert!(!folder.slots().exists("slot1"));
        let error = run.save_slot_as("slot1", "other").unwrap_err();
        assert_eq!(code(&error), "ATL-SAVE-0015");
    }
    // A project without kinds says that.
    let folder = Folder::new(SCENE, &[]);
    let error = open(&folder).save_slot_as("slot1", "other").unwrap_err();
    assert_eq!(code(&error), "ATL-SAVE-0015");
    assert!(error.to_string().contains("no save kinds"), "{error}");
}

fn a_chosen() -> Chosen {
    Chosen {
        kind: "checkpoint".to_owned(),
        scene: "scenes/main.atl".to_owned(),
        ..Chosen::default()
    }
}

#[test]
fn a_refused_chosen_load_changes_nothing() {
    let folder = project(SCENE, &[("play.as", PLAY_AS)], SMALLEST);
    let mut run = open(&folder);
    hashes(&mut run, 3);
    let gone = Chosen {
        kind: "gone".to_owned(),
        ..a_chosen()
    };
    let elsewhere = Chosen {
        scene: "scenes/other.atl".to_owned(),
        entities: [("ent_hero1".to_owned(), ChosenEntity::default())].into(),
        ..a_chosen()
    };
    write(&folder, "gone", &gone);
    write(&folder, "elsewhere", &elsewhere);
    write_bytes(&folder, "damaged", vec![8, 1]);
    let before = (run.state_hash().unwrap(), run.capture_state().unwrap());
    for (slot, want, word) in [
        ("gone", "ATL-SAVE-0015", "`gone`"),
        ("elsewhere", "ATL-SAVE-0015", "`scenes/other.atl`"),
        ("damaged", "ATL-SAVE-0010", "`damaged`"),
        ("empty", "ATL-SAVE-0007", "`empty`"),
    ] {
        let error = run.load_slot(slot).unwrap_err();
        assert_eq!(code(&error), want, "{error}");
        assert!(error.to_string().contains(word), "{word} in {error}");
        let after = (run.state_hash().unwrap(), run.capture_state().unwrap());
        assert_eq!(after, before, "{slot}");
        assert!(!run.run_from_save());
    }
    // Values alone belong to no scene.
    let values = Chosen {
        values: [("bag.coins".to_owned(), Value::Float(9.0))].into(),
        entities: BTreeMap::new(),
        ..elsewhere
    };
    write(&folder, "values", &values);
    run.load_slot("values").unwrap();
    assert_eq!(value(&run, "bag.coins"), Some(GameValue::Number(9.0)));
}

#[test]
fn a_save_that_differs_from_the_list_loads_the_rest_with_one_warning() {
    let entities = "{ id: \"ent_hero1\", keep: [\"LocalTransform\", \"Health.now\"] }";
    let folder = project(SCENE, &[], &kinds(entities));
    let text = |text: &str| Value::Str(text.to_owned());
    let hero = ChosenEntity {
        keep: [
            ("Health.now".to_owned(), text("full")),
            ("Look".to_owned(), Value::Null),
        ]
        .into(),
        ..ChosenEntity::default()
    };
    let mut chosen = Chosen {
        entities: [("ent_hero1".to_owned(), hero)].into(),
        values: [
            ("hero.health".to_owned(), Value::Bool(true)),
            ("bag.coins".to_owned(), Value::Float(3.0)),
            ("score".to_owned(), Value::Float(1.0)),
        ]
        .into(),
        ..a_chosen()
    };
    write(&folder, "old", &chosen);
    let mut run = open(&folder);
    hashes(&mut run, 4);
    run.load_slot("old").unwrap();
    let lines = lines_with(&mut run, "ATL-SAVE-0016");
    assert_eq!(lines.len(), 1, "{lines:?}");
    for part in [
        "warning: ",
        "`old`",
        "`ent_hero1: LocalTransform` (not in the save)",
        "`ent_hero1: Health.now` (its value does not fit",
        "`ent_hero1: Look` (not on the list)",
        "`hero.health` (its value does not fit)",
        "`score` (not on the list)",
        "`bag.red_key` (not in the save)",
    ] {
        assert!(lines[0].contains(part), "{part} in {lines:?}");
    }
    assert!(!lines[0].contains("bag.coins"), "{lines:?}");
    // What fits is loaded, and the rest is as at the start.
    assert_eq!(value(&run, "bag.coins"), Some(GameValue::Number(3.0)));
    assert_eq!(value(&run, "hero.health"), Some(GameValue::Number(100.0)));
    assert_eq!(value(&run, "bag.red_key"), Some(GameValue::Bool(false)));
    assert_eq!(value(&run, "score"), None);
    assert_eq!(place(&run, "ent_hero1"), [0.0, 1.0, 0.0]);
    assert_eq!(health(&run).unwrap().now, 100.0);
    // Six differences above; with ten more, twelve are named and four counted.
    for n in 0..10 {
        chosen.values.insert(format!("extra{n}"), Value::Bool(true));
    }
    write(&folder, "older", &chosen);
    run.load_slot("older").unwrap();
    let lines = lines_with(&mut run, "ATL-SAVE-0016");
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains("and 4 more"), "{lines:?}");
}

/// An entity that a rule names and that is gone at the save is as at the start after the load.
#[test]
fn a_kept_entity_that_was_removed_comes_back_with_a_warning() {
    let folder = project(SCENE, &[], SMALLEST);
    let mut run = open(&folder);
    let hero = entity(&run, "ent_hero1");
    assert!(run.host.sim_mut().world.despawn(hero));
    run.save_slot_as("slot1", "checkpoint").unwrap();
    assert!(saved(&folder, "slot1").entities.is_empty());
    run.load_slot("slot1").unwrap();
    assert_eq!(place(&run, "ent_hero1"), [0.0, 1.0, 0.0]);
    let lines = lines_with(&mut run, "ATL-SAVE-0016");
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
        lines[0].contains("`ent_hero1: LocalTransform`"),
        "{lines:?}"
    );
}

/// A load of a run save of an older scene gives the entities other identifiers: a save after it
/// still finds them.
#[test]
fn a_save_finds_an_entity_that_a_load_moved() {
    let folder = project(SCENE, &[], SMALLEST);
    let mut run = open(&folder);
    let hero = entity(&run, "ent_hero1");
    let world = &mut run.host.sim_mut().world;
    assert!(world.despawn(hero));
    world
        .spawn((SceneId("ent_hero1".to_owned()), LocalTransform::default()))
        .unwrap();
    hashes(&mut run, 3);
    run.save_slot_as("slot1", "checkpoint").unwrap();
    run.load_slot("slot1").unwrap();
    assert_eq!(place(&run, "ent_hero1"), [3.0, 0.0, 0.0]);
}

#[test]
fn a_replay_of_a_chosen_save_and_load_gives_the_recorded_hashes() {
    let folder = project(SCENE, &[("play.as", PLAY_AS)], SMALLEST);
    let mut run = open(&folder);
    run.record();
    let mut recorded = hashes(&mut run, 3);
    run.save_slot_as("menu", "checkpoint").unwrap();
    recorded.extend(hashes(&mut run, 9));
    run.load_slot("menu").unwrap();
    recorded.extend(hashes(&mut run, 6));
    let recording = run.take_recording().unwrap();
    let recording = Recording::from_atl(&recording.to_atl().unwrap()).unwrap();
    let copies = run.take_slot_copies();
    for slot in ["menu", "slot1"] {
        assert!(folder.slots().delete(slot).unwrap());
    }
    let mut replay = open(&folder);
    replay.replay_with(&recording, copies).unwrap();
    assert_eq!(hashes(&mut replay, 18), recorded);
    assert!(!folder.slots().exists("menu"), "a replay has its own slots");
}

/// The save of the whole run holds the same bytes whether the project has save kinds or not, and
/// a project without them keeps nothing.
#[test]
fn a_run_without_saves_atl_keeps_no_copy_and_the_same_bytes() {
    let save = |folder: &Folder| {
        let mut run = open(folder);
        hashes(&mut run, 7);
        run.save_slot("whole").unwrap();
        let service = run.host().sim().resources.get::<SaveService>().unwrap();
        let file = folder.slots().read("whole").unwrap().file;
        assert!(file.section(CHOSEN_SECTION).is_none());
        let sections = file.header().sections;
        let names: Vec<String> = sections.into_iter().map(|s| s.name).collect();
        let sections: Vec<Vec<u8>> = names
            .iter()
            .map(|name| file.section(name).unwrap().to_vec())
            .collect();
        (service.kinds.is_some(), names, sections)
    };
    let without = save(&Folder::new(SCENE, &[]));
    assert!(!without.0);
    assert!(without.1.iter().any(|name| name == "world"));
    let kind = "//! atlas save_kinds 1\n{ kinds: [ { name: \"k\", load: \"restart\" } ] }\n";
    let with = save(&project(SCENE, &[], kind));
    assert!(with.0);
    assert_eq!((with.1, with.2), (without.1, without.2));
}

/// Every cut and many changes of the section of a real save: loaded or refused, never a panic,
/// and a refused one leaves the run as it was.
#[test]
fn a_damaged_chosen_section_never_panics() {
    let entities = "{ id: \"ent_hero1\", keep: [\"LocalTransform\", \"Health\"] }";
    let folder = project(SCENE, &[], &kinds(entities));
    let mut run = open(&folder);
    hashes(&mut run, 3);
    run.save_slot_as("slot1", "checkpoint").unwrap();
    let file = folder.slots().read("slot1").unwrap().file;
    let bytes = file.section(CHOSEN_SECTION).unwrap().to_vec();
    let sim = run.host.sim_mut();
    let before = crate::run_state::RunState::capture(sim).unwrap();
    for end in 0..bytes.len() {
        let read = crate::chosen_state::restart(sim, "slot1", &bytes[..end]);
        assert!(read.is_err(), "cut at {end}");
    }
    let after = crate::run_state::RunState::capture(sim).unwrap();
    assert_eq!(after, before, "every cut left the run as it was");
    for at in 0..bytes.len() {
        for change in [1, 4, 0x80] {
            let mut damaged = bytes.clone();
            damaged[at] ^= change;
            let _ = crate::chosen_state::restart(sim, "slot1", &damaged);
        }
    }
    crate::chosen_state::restart(sim, "slot1", &bytes).unwrap();
    assert_eq!(place(&run, "ent_hero1"), [3.0, 1.0, 0.0], "the run goes on");
    hashes(&mut run, 2);
}
