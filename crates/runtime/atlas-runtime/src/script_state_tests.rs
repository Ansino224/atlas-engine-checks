//! The state of scripts in a saved game (SV-2, save-games design 19.4): the variables of the
//! `.as` scripts and the globals of the Lua scripts come back with a load, in the run in
//! progress and in a new process, and what cannot be saved refuses the save by its name.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::path::Path;

use atlas_platform::{
    ButtonState, GamepadAxis, GamepadId, InputState, Key, MouseButton, PlatformEvent,
};
use atlas_save::SaveFile;
use atlas_scene::LocalTransform;
use atlas_script_as::GameValue;

use crate::project::{run_project, ProjectRun};
use crate::run_state_tests::{code, entity, hashes, lines_with, Folder, FALLING, GAME};
use crate::ActiveCamera;

/// The name of the section.
const SCRIPTS: &str = "scripts";

fn write(folder: &Folder, file: &str, text: &str) {
    std::fs::write(folder.path().join("scripts").join(file), text).unwrap();
}

fn open(folder: &Folder) -> ProjectRun {
    run_project(folder.path(), |_| {}).unwrap()
}

/// The game value `name`, which the test scripts write their variables to.
fn value(run: &ProjectRun, name: &str) -> f64 {
    match run.game_state().and_then(|state| state.value(name)) {
        Some(GameValue::Number(number)) => number,
        Some(GameValue::Bool(flag)) => f64::from(u8::from(flag)),
        None => f64::NAN,
    }
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

/// The text of the section `scripts` of the slot.
fn section(folder: &Folder, slot: &str) -> Option<String> {
    let file = folder.slots().read(slot).unwrap().file;
    let bytes = file.section(SCRIPTS)?;
    Some(String::from_utf8(bytes.to_vec()).unwrap())
}

/// The save `from` again in the slot `to`, with `bytes` as its section `scripts`, or without it.
fn with_section(folder: &Folder, from: &str, to: &str, bytes: Option<&[u8]>) {
    let old = folder.slots().read(from).unwrap().file;
    let mut new = SaveFile::new(GAME, to).with_tick(old.tick);
    for name in [
        "world",
        "sounds",
        "physics",
        "game",
        "clock",
        "anim",
        "resources",
    ] {
        if let Some(bytes) = old.section(name) {
            new.add_section(name, bytes.to_vec());
        }
    }
    if let Some(bytes) = bytes {
        new.add_section(SCRIPTS, bytes.to_vec());
    }
    folder.slots().write(&new).unwrap();
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let (from, to) = (entry.path(), to.join(entry.file_name()));
        if !from.is_dir() {
            std::fs::copy(from, to).unwrap();
        } else if entry.file_name() != ".atlas" {
            copy(&from, &to);
        }
    }
}

/// A copy of `samples/third-person`.
fn third_person() -> Folder {
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../samples/third-person");
    let folder = Folder::new("", &[]);
    copy(&sample, folder.path());
    folder
}

/// Runs `ticks` ticks with `events` in the first.
fn play(run: &mut ProjectRun, raw: &mut InputState, ticks: u32, events: &[PlatformEvent]) {
    for tick in 0..ticks {
        raw.begin_frame();
        for event in events.iter().filter(|_| tick == 0) {
            raw.apply(event);
        }
        run.feed(raw);
        run.step().unwrap();
    }
}

fn walk(state: ButtonState) -> PlatformEvent {
    PlatformEvent::Key {
        key: Key::Char('W'),
        state,
        repeat: false,
    }
}

/// The right stick, which turns the camera a quarter turn a second.
fn look(value: f64) -> PlatformEvent {
    PlatformEvent::GamepadAxis {
        id: GamepadId(0),
        axis: GamepadAxis::RightX,
        value,
    }
}

/// How the walker, what is drawn of it and the camera of the last tick stand.
fn stand(run: &ProjectRun) -> (Vec<LocalTransform>, ActiveCamera) {
    let sim = run.host().sim();
    let place = |id| *sim.world.get::<LocalTransform>(entity(run, id)).unwrap();
    let camera = *sim.resources.get::<ActiveCamera>().unwrap();
    (
        ["ent_player1", "ent_mannequin1"].map(place).to_vec(),
        camera,
    )
}

#[test]
fn module_variables_come_back_after_a_load() {
    let folder = third_person();
    let mut run = open(&folder);
    let mut raw = InputState::default();
    raw.apply(&PlatformEvent::GamepadConnected(GamepadId(0)));
    let begin = [look(1.0), walk(ButtonState::Pressed)];
    let end = [look(0.0), walk(ButtonState::Released)];
    // The walker moves while the camera turns, then the camera alone, then both stand still.
    play(&mut run, &mut raw, 70, &begin);
    play(&mut run, &mut raw, 1, &end);
    play(&mut run, &mut raw, 30, &[look(1.0)]);
    play(&mut run, &mut raw, 60, &end);
    run.save_slot("here").unwrap();
    let at_save = stand(&run);
    let mut whole = Vec::new();
    for _ in 0..60 {
        play(&mut run, &mut raw, 1, &[]);
        whole.push(stand(&run));
    }
    assert_eq!(whole[59].0[0].0.rotation, at_save.0[0].0.rotation);
    // Half a turn of the camera, walking.
    play(&mut run, &mut raw, 120, &begin);
    play(&mut run, &mut raw, 1, &end);
    let turned = stand(&run);
    for (now, then) in turned.0.iter().zip(&at_save.0) {
        assert_ne!(now.0.rotation, then.0.rotation, "it turned");
    }
    assert_ne!(turned.1, at_save.1, "it turned");
    let faces = |run: &mut ProjectRun, how: &str| {
        run.load_slot("here").unwrap();
        assert_eq!(stand(run).0, at_save.0, "{how}: as at the save");
        let mut cameras = Vec::new();
        for (tick, then) in whole.iter().enumerate() {
            run.step().unwrap();
            let now = stand(run);
            assert_eq!(now.0, then.0, "{how}: {tick} ticks later");
            // The camera stands where it eased to in the run that went on.
            let (Some(now), Some(then)) = (now.1 .0, then.1 .0) else {
                panic!("a camera");
            };
            let apart = (now.position - then.position).length();
            assert!(apart < 1e-3, "{how}: {tick} ticks later, {apart} m away");
            assert!(now.rotation.dot(then.rotation).abs() > 1.0 - 1e-6, "{how}");
            cameras.push(now);
        }
        assert_eq!(run.diagnostic_lines().unwrap(), Vec::<String>::new());
        cameras
    };
    let running = faces(&mut run, "the run in progress");
    assert_eq!(running, faces(&mut open(&folder), "a new process"));
}

/// Every type, with an entity kept by its id.
const KEEPER_AS: &str = "const double STEP = 0.1;
bool on = false;
int count = 0;
int64 other = -1;
uint small = 4000000000;
uint64 large = 10000000000000000000;
float thin = 0.1f;
double sum = 0.0;
void tick(const RigidBody& body) {
    count += 1;
    on = !on;
    small -= 1;
    large -= 1;
    thin = thin * 1.5f;
    if (thin > 1000.0f) { thin = 0.1f; }
    sum += STEP * thin;
    if (body.ccd) {
        for (int i = 0; i < contact_count(); i++) { other = contact_other(i); }
        value_set_number(\"as.other\", double(other));
        value_set_number(\"as.sum\", sum);
    }
}
";
/// Tables, random numbers, a global made while it runs and an entity kept by its id.
const KEEPER_LUA: &str = "access = { reads = { \"RigidBody\" } }
counters = { total = 0, by_name = {}, list = { 1, 2.5, \"three\" } }
function tick(e)
    if not e.RigidBody.ccd then return end
    counters.total = counters.total + 1
    counters.by_name[\"n\" .. counters.total % 7] = math.random()
    counters.list[#counters.list + 1] = math.random(6)
    if #counters.list > 9 then counters.list = { [1] = true } end
    late = (late or 0) + 1
    for i = 0, contact_count() - 1 do other = contact_other(i) end
    local sum = late
    for _, v in pairs(counters.by_name) do sum = sum + v end
    value_set_number(\"lua.sum\", sum)
    value_set_number(\"lua.total\", counters.total)
    value_set_number(\"lua.other\", other or -1)
end
";

/// A box over a floor, its centre at `height`, and the two scripts.
fn keepers(height: f64) -> Folder {
    let box_shape = "Collider: { shape: \"box\", half_extents: { x: 0.5";
    let layers = "CollisionLayers: { layers: \"\", mask: \"\", contact_events: true }";
    let scene = FALLING
        .replace("[0.0, 6.0, 0.0]", &format!("[0.0, {height:?}, 0.0]"))
        .replace(
            &format!("ccd: false }}, {box_shape}"),
            &format!("ccd: true }}, {layers}, {box_shape}"),
        );
    assert!(scene.contains("contact_events"), "{scene}");
    let scripts = [("keeper.as", KEEPER_AS), ("keeper.lua", KEEPER_LUA)];
    Folder::new(&scene, &scripts)
}

#[test]
fn a_load_in_a_running_game_equals_a_load_in_a_new_process() {
    let folder = keepers(6.0);
    let on = |threads: usize| {
        run_project(folder.path(), |p| {
            p.threads(threads);
        })
        .unwrap()
    };
    let mut saved = Vec::new();
    let mut after = Vec::new();
    for threads in [1, 4] {
        let mut run = on(threads);
        hashes(&mut run, 23);
        run.save_slot("mid").unwrap();
        saved.push(section(&folder, "mid").unwrap());
        hashes(&mut run, 31);
        run.load_slot("mid").unwrap();
        after.push(hashes(&mut run, 20));
        assert_eq!(run.diagnostic_lines().unwrap(), Vec::<String>::new());
        let mut new = on(threads);
        new.load_slot("mid").unwrap();
        after.push(hashes(&mut new, 20));
        assert!(near(value(&new, "lua.total"), 43.0));
    }
    assert_eq!(saved[0], saved[1], "the same bytes at 1 and 4 threads");
    for other in &after[1..] {
        assert_eq!(other, &after[0]);
    }
    // And the scripts of the run that never loaded count the same.
    let mut whole = on(1);
    hashes(&mut whole, 43);
    let mut loaded = on(1);
    loaded.load_slot("mid").unwrap();
    hashes(&mut loaded, 20);
    for name in ["as.sum", "lua.sum", "lua.total"] {
        let (a, b) = (value(&whole, name), value(&loaded, name));
        assert_eq!(a.to_bits(), b.to_bits(), "{name}: {a} and {b}");
    }
}

#[test]
fn an_entity_kept_by_its_number_is_the_same_entity_in_a_new_process() {
    let folder = keepers(0.49);
    let mut saved = Vec::new();
    for threads in [1, 4] {
        let mut run = run_project(folder.path(), |p| {
            p.threads(threads);
        })
        .unwrap();
        hashes(&mut run, 12);
        run.save_slot("on").unwrap();
        saved.push(section(&folder, "on").unwrap());
    }
    assert_eq!(saved[0], saved[1], "the same bytes at 1 and 4 threads");
    let mut new = open(&folder);
    new.load_slot("on").unwrap();
    let floor = atlas_script_as::entity_id(entity(&new, "ent_floor"));
    for ty in ["i64", "int"] {
        let kept = format!("[\"other\", \"{ty}\", {floor}");
        assert!(saved[0].contains(&kept), "{kept} in {}", saved[0]);
    }
    // The scripts of the new process hold it, and ask the engine about it.
    let again = new.capture_state().unwrap().into_sections();
    let (_, again) = again.into_iter().find(|(n, _)| *n == SCRIPTS).unwrap();
    assert_eq!(String::from_utf8(again).unwrap(), saved[0]);
    new.step().unwrap();
    for name in ["as.other", "lua.other"] {
        assert!(near(value(&new, name), floor as f64), "{name}");
    }
}

#[test]
fn a_const_edited_after_the_save_keeps_the_new_value() {
    let text = "const int PRICE = 3;
int spent = 0;
void tick() { spent += PRICE; value_set_number(\"spent\", spent); }
";
    let folder = Folder::new("", &[("shop.as", text)]);
    let mut run = open(&folder);
    hashes(&mut run, 4);
    run.save_slot("shop").unwrap();
    assert!(!section(&folder, "shop").unwrap().contains("PRICE"));
    write(&folder, "shop.as", &text.replace("= 3", "= 50"));
    let mut run = open(&folder);
    run.load_slot("shop").unwrap();
    run.step().unwrap();
    assert!(near(value(&run, "spent"), 62.0));
    assert!(lines_with(&mut run, "ATL-SAVE-0012").is_empty());
}

#[test]
fn a_changed_type_starts_afresh_with_a_warning() {
    let before = "int a = 1;\nint b = 2;\nint gone = 3;
void tick() { a += 10; b += 10; gone += 10; }
";
    let after = "int a = 1;\ndouble b = 0.25;\nint more = 7;
void tick() {
    value_set_number(\"a\", a); value_set_number(\"b\", b); value_set_number(\"more\", more);
}
";
    let folder = Folder::new("", &[("vars.as", before)]);
    let mut run = open(&folder);
    hashes(&mut run, 2);
    run.save_slot("vars").unwrap();
    write(&folder, "vars.as", after);
    let mut run = open(&folder);
    run.load_slot("vars").unwrap();
    let lines = lines_with(&mut run, "ATL-SAVE-0012");
    assert_eq!(lines.len(), 1, "one for the script: {lines:?}");
    for part in ["warning: ", "scripts/vars.as", "`b`", "`more`", "`gone`"] {
        assert!(lines[0].contains(part), "{part} in {lines:?}");
    }
    assert!(!lines[0].contains("`a`"), "{lines:?}");
    run.step().unwrap();
    for (name, expected) in [("a", 21.0), ("b", 0.25), ("more", 7.0)] {
        assert!(near(value(&run, name), expected), "{name}");
    }
}

#[test]
fn a_new_and_a_removed_script_are_named() {
    let count = "int n = 0;\nvoid tick() { n += 1; }\n";
    let lua = "access = {}\nn = 0\nfunction tick() n = n + 1 end\n";
    let folder = Folder::new(
        "",
        &[("old.as", count), ("old.lua", lua), ("same.as", count)],
    );
    let mut run = open(&folder);
    hashes(&mut run, 2);
    run.save_slot("two").unwrap();
    for old in ["old.as", "old.lua"] {
        std::fs::remove_file(folder.path().join("scripts").join(old)).unwrap();
    }
    write(&folder, "new.as", count);
    write(&folder, "new.lua", lua);
    write(&folder, "plain.as", "const int K = 1;\nvoid tick() {}\n");
    let mut run = open(&folder);
    run.load_slot("two").unwrap();
    let lines = lines_with(&mut run, "ATL-SAVE-0012");
    assert_eq!(lines.len(), 4, "one a script: {lines:?}");
    for name in ["old.as", "old.lua", "new.as", "new.lua"] {
        let named = lines.iter().filter(|l| l.contains(name)).count();
        assert_eq!(named, 1, "{name} in {lines:?}");
    }
}

#[test]
fn a_save_without_script_state_starts_the_scripts_again() {
    let folder = keepers(6.0);
    let mut run = open(&folder);
    hashes(&mut run, 15);
    run.save_slot("whole").unwrap();
    with_section(&folder, "whole", "older", None);
    let mut first = open(&folder);
    run.load_slot("older").unwrap();
    first.load_slot("older").unwrap();
    for run in [&mut run, &mut first] {
        let lines = lines_with(run, "ATL-SAVE-0012");
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(lines[0].contains("`scripts`"), "{lines:?}");
    }
    assert_eq!(hashes(&mut run, 9), hashes(&mut first, 9));
    assert!(near(value(&run, "lua.total"), 9.0), "from the start again");
}

#[test]
fn a_number_that_is_not_finite_comes_back_bit_for_bit() {
    let odd = "double nan = 0.0;\ndouble minus = 0.0;\ndouble most = 1.0;\nfloat thin = 0.0f;
void tick() {
    double zero = 0.0;
    nan = zero / zero;
    minus = -zero;
    most = -1.0 / zero;
    thin = 1.0f / thin;
}
";
    let lua = "access = {}\nodd = {}\nfunction tick()
    odd.nan = 0/0; odd.minus = -0.0; odd.most = math.huge; odd.whole = 3.0; odd.int = 3
    odd.tiny = 5e-324; odd.low = math.mininteger
end
";
    let folder = Folder::new("", &[("odd.as", odd), ("odd.lua", lua)]);
    let mut run = open(&folder);
    run.step().unwrap();
    let before = (run.state_hash().unwrap(), run.capture_state().unwrap());
    run.save_slot("odd").unwrap();
    let mut new = open(&folder);
    new.load_slot("odd").unwrap();
    // The bits the scripts hold after the load are written out again.
    let after = (new.state_hash().unwrap(), new.capture_state().unwrap());
    assert_eq!(after, before);
    let text = section(&folder, "odd").unwrap();
    let written = [
        "f64_bits",
        "f32_bits",
        "\"minus\", \"f64\", -0.0",
        "\"minus\", \"float\", -0.0",
        "\"whole\", \"float\", 3.0",
        "\"int\", \"int\", 3]",
        "5e-324",
        "-9223372036854775808",
    ];
    for part in written {
        assert!(text.contains(part), "{part} in {text}");
    }
}

/// A script that runs `first` at its load and `body` each tick, and shows `show`.
fn lua_script(first: &str, body: &str, show: &str) -> String {
    format!(
        "access = {{}}\n{first}\nfunction tick()\n{body}\nvalue_set_number(\"seen\", {show})\nend\n"
    )
}

#[test]
fn lua_globals_come_back_after_a_load() {
    let text = "access = {}
score = 0
shelf = { count = 0, names = { \"first\" }, [7] = \"seven\" }
local alias <const> = shelf
used = true
function bonus() return 2 end
function tick()
    score = score + bonus()
    shelf.count = shelf.count + 1
    shelf.names[#shelf.names + 1] = \"n\" .. score
    shelf[7] = nil
    shelf[\"a key with\\0 and \\255\"] = \"\\255\\0\\\"\"
    value_set_bool(\"used\", used == nil)
    used = nil
    run_made = { deep = { deeper = { 1, 2, 3 } } }
    value_set_number(\"alias\", alias.count)
    value_set_number(\"score\", score)
    value_set_number(\"names\", #shelf.names)
end
";
    let folder = Folder::new("", &[("bag.lua", text)]);
    let mut run = open(&folder);
    hashes(&mut run, 5);
    run.save_slot("bag").unwrap();
    let state = run.capture_state().unwrap();
    hashes(&mut run, 6);
    for mut run in [run, open(&folder)] {
        run.load_slot("bag").unwrap();
        assert_eq!(run.capture_state().unwrap(), state, "every global again");
        assert_eq!(run.diagnostic_lines().unwrap(), Vec::<String>::new());
        run.step().unwrap();
        for (name, expected) in [
            ("alias", 6.0),
            ("score", 12.0),
            ("names", 7.0),
            ("used", 1.0),
        ] {
            assert!(near(value(&run, name), expected), "{name}");
        }
    }
}

#[test]
fn a_lua_function_in_a_table_refuses_the_save_and_keeps_the_slot() {
    let text = lua_script(
        "n = 0\ndoors = { { turn = 1, own = function() end }, { turn = 2 } }",
        "n = n + 1\nif n == 3 then doors[3] = { on_open = function() end } end",
        "n",
    );
    let folder = Folder::new("", &[("doors.lua", &text)]);
    let mut run = open(&folder);
    hashes(&mut run, 2);
    run.save_slot("doors").unwrap();
    let read = || std::fs::read(folder.slots().path_of("doors", 0).unwrap()).unwrap();
    let before = read();
    hashes(&mut run, 2);
    let error = run.save_slot("doors").unwrap_err();
    assert_eq!(code(&error), "ATL-SAVE-0011");
    let said = error.to_string();
    for part in ["scripts/doors.lua", "doors[3].on_open"] {
        assert!(said.contains(part), "{part} in {said}");
    }
    assert_eq!(read(), before, "the slot keeps its file");
    run.load_slot("doors").unwrap();
    run.step().unwrap();
    assert!(near(value(&run, "seen"), 3.0), "it loads");
}

#[test]
fn a_lua_cycle_is_refused_by_its_path() {
    let refused = |first: &str, body: &str| {
        let text = lua_script(first, body, "1");
        let folder = Folder::new("", &[("loop.lua", &text)]);
        let mut run = open(&folder);
        run.step().unwrap();
        assert_eq!(run.diagnostic_lines().unwrap(), Vec::<String>::new());
        let error = run.save_slot("loop").unwrap_err();
        assert_eq!(code(&error), "ATL-SAVE-0011");
        // Its state has a hash all the same: `atlas test` compares it every tick.
        assert_eq!(run.state_hash().unwrap(), run.state_hash().unwrap());
        error.to_string()
    };
    let said = refused("a = { b = {} }", "a.b.up = a");
    assert!(said.contains("`a.b.up`"), "{said}");
    let said = refused("one = {}", "two = { [2] = { one } }");
    assert!(said.contains("`two[2][1]`"), "{said}");
    let said = refused("", "t = { x = setmetatable({}, {}) }");
    assert!(
        said.contains("`t.x`") && said.contains("metatable"),
        "{said}"
    );
    let said = refused("", "t = { [1.5] = 1 }");
    assert!(said.contains("`t`"), "{said}");
    let deep = "t = {}; local at = t; for _ = 1, 33 do at.n = {}; at = at.n end";
    let said = refused("", deep);
    assert!(said.contains("t.n.n") && said.contains("32"), "{said}");
    let said = refused("", "t = {}; for i = 1, 65537 do t[i] = i end");
    assert!(said.contains("65536"), "{said}");
    let said = refused("", "t = string.rep(\"x\", 1048577)");
    assert!(said.contains("`t`") && said.contains("1048576"), "{said}");
}

#[test]
fn a_top_level_local_that_changes_is_reported_at_load() {
    let text = "access = {}
local SPEED = 2.0
local count = 0
local seen = {}
local fixed <const> = { 1, 2 }
local helper = function() return SPEED end
function tick()
    count = count + 1
    seen[count] = helper() + fixed[1]
end
";
    let folder = Folder::new("", &[("local.lua", text)]);
    let mut run = open(&folder);
    let lines = lines_with(&mut run, "ATL-LUA-0011");
    assert_eq!(lines.len(), 2, "{lines:?}");
    for (line, parts) in lines
        .iter()
        .zip([["`count`", "line 3"], ["`seen`", "line 4"]])
    {
        assert!(line.contains("warning: "), "{line}");
        for part in parts.iter().chain(&["scripts/local.lua"]) {
            assert!(line.contains(part), "{part} in {line}");
        }
    }
    run.step().unwrap();
    assert_eq!(run.diagnostic_lines().unwrap(), Vec::<String>::new());
}

#[test]
fn a_run_that_never_saves_pays_nothing_for_script_state() {
    // Nothing to say: no section. A variable: one.
    let quiet = [
        ("plain.as", "const int K = 1;\nvoid tick() {}\n"),
        ("plain.lua", "access = {}\nfunction tick() end\n"),
    ];
    let plain = Folder::new("", &quiet);
    let mut run = open(&plain);
    hashes(&mut run, 2);
    run.save_slot("plain").unwrap();
    assert_eq!(section(&plain, "plain"), None);
    write(&plain, "plain.as", "int k = 1;\nvoid tick() {}\n");
    let run = &mut open(&plain);
    run.save_slot("plain").unwrap();
    assert!(section(&plain, "plain").is_some());
}

#[test]
fn the_generator_of_a_lua_script_comes_back() {
    let text = lua_script("last = 0", "last = math.random()", "last");
    let folder = Folder::new("", &[("dice.lua", &text)]);
    let mut run = open(&folder);
    hashes(&mut run, 3);
    run.save_slot("dice").unwrap();
    run.step().unwrap();
    let fourth = value(&run, "seen");
    hashes(&mut run, 4);
    let good = section(&folder, "dice").unwrap();
    for run in [&mut run, &mut open(&folder)] {
        run.load_slot("dice").unwrap();
        run.step().unwrap();
        assert_eq!(value(run, "seen").to_bits(), fourth.to_bits());
    }
    // The increment of the generator is odd; another is not a state it can have.
    let at = good.find("random: [").unwrap();
    let end = good[at..].find(']').unwrap() + at;
    let (_, increment) = good[at..end].rsplit_once(", ").unwrap();
    let odd: u64 = increment.parse().unwrap();
    let even = good[at..end].replace(&format!(", {increment}"), &format!(", {}", odd - 1));
    let bad = format!("{}{even}{}", &good[..at], &good[end..]);
    with_section(&folder, "dice", "even", Some(bad.as_bytes()));
    let before = run.capture_state().unwrap();
    let error = run.load_slot("even").unwrap_err();
    assert_eq!(code(&error), "ATL-SAVE-0010");
    assert_eq!(run.capture_state().unwrap(), before);
}

#[test]
fn a_kept_sound_handle_never_names_a_new_sound() {
    let folder = third_person();
    let text = "int n = 0;\nuint64 kept = 0;\nuint64 last = 0;
void tick() {
    n += 1;
    if (n == 2) { kept = sound_play(\"sounds/impact.wav\"); }
    if (n > 5) { last = sound_play(\"sounds/impact.wav\"); }
    value_set_number(\"kept\", double(kept)); value_set_number(\"last\", double(last));
    value_set_bool(\"playing\", sound_playing(kept));
}
";
    write(&folder, "keep.as", text);
    let mut run = open(&folder);
    hashes(&mut run, 4);
    assert!(near(value(&run, "playing"), 1.0));
    run.save_slot("sound").unwrap();
    hashes(&mut run, 8);
    let handles = |run: &mut ProjectRun| {
        run.load_slot("sound").unwrap();
        (0..6)
            .map(|_| {
                run.step().unwrap();
                assert!(near(value(run, "playing"), 0.0), "what played is gone");
                let (kept, last) = (value(run, "kept"), value(run, "last"));
                assert!(kept > 0.5 && (last < 0.5 || last > kept), "{kept} {last}");
                last.to_bits()
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(handles(&mut run), handles(&mut open(&folder)));
}

#[test]
fn the_wish_for_the_pointer_comes_back_with_the_scripts() {
    let folder = third_person();
    let mut run = open(&folder);
    let mut raw = InputState::default();
    play(&mut run, &mut raw, 3, &[]);
    run.save_slot("free").unwrap();
    let down = PlatformEvent::MouseButton {
        button: MouseButton::Right,
        state: ButtonState::Pressed,
    };
    play(&mut run, &mut raw, 2, &[down]);
    assert!(run.pointer().wished());
    run.save_slot("held").unwrap();
    run.load_slot("free").unwrap();
    assert!(!run.pointer().wished());
    let mut new = open(&folder);
    new.load_slot("held").unwrap();
    assert!(new.pointer().wished(), "the script believes it holds it");
    // Nothing is down in the new process: the script lets it go by itself.
    play(&mut new, &mut InputState::default(), 1, &[]);
    assert!(!new.pointer().wished());
}

#[test]
fn damaged_script_state_is_refused_or_read_and_never_panics() {
    let folder = keepers(6.0);
    let mut run = open(&folder);
    hashes(&mut run, 12);
    run.save_slot("good").unwrap();
    let good = section(&folder, "good").unwrap().into_bytes();
    let before = run.capture_state().unwrap();
    let mut random = atlas_math::Pcg32::new(7, 1);
    let mut refused = 0;
    for _ in 0..300 {
        let mut bytes = good.clone();
        for _ in 0..=random.next_u32() % 3 {
            let at = random.next_u32() as usize % bytes.len();
            match random.next_u32() % 4 {
                0 => bytes[at] = random.next_u32() as u8,
                1 => bytes.truncate(at.max(1)),
                2 => drop(bytes.remove(at)),
                _ => {
                    let end = (at + 40).min(bytes.len());
                    let piece = bytes[at..end].to_vec();
                    bytes.splice(at..at, piece);
                }
            }
            if bytes.is_empty() {
                bytes.push(b' ');
            }
        }
        with_section(&folder, "good", "bad", Some(&bytes));
        match run.load_slot("bad") {
            // It still reads: the run takes it and goes on.
            Ok(()) => {
                run.step().unwrap();
                run.restore_state(&before).unwrap();
            }
            Err(error) => {
                refused += 1;
                assert!(!code(&error).is_empty());
            }
        }
        assert_eq!(run.capture_state().unwrap(), before);
    }
    assert!(refused > 150, "{refused}");
}
