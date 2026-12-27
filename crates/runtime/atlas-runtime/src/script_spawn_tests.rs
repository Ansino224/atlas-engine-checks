//! Spawn and despawn of prefabs from `.as` and Lua scripts (SPN-4): the handle is known at
//! once and is the entity the spawn makes; the requests of a call that ends well are carried
//! out right after it, so the next script sees them; a call that fails spawns nothing; an
//! unknown prefab answers -1 with the warning `ATL-SCENE-0026`; both languages answer alike.
//! Written before the code.

#![expect(clippy::float_cmp, reason = "handles and places are exact numbers")]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use atlas_reflect::reflect;
use atlas_script::GameValue;

use crate::project::{run_project, ProjectRun, SceneId};

/// A temporary project folder with `files` (path, text) besides its manifest, removed on drop.
struct Folder(PathBuf);

impl Folder {
    fn new(files: &[(&str, &str)]) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "atlas-runtime-script-spawn-{}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let base = [
            (
                "project.atl",
                "//! atlas project 1\n{ name: \"demo\", engine_api: \"0.1..0.2\", trust: \
                 \"full\", entry_scene: \"scenes/main.atl\", settings: \"settings.atl\" }\n",
            ),
            ("settings.atl", "//! atlas settings 1\n{}\n"),
            (
                "scenes/main.atl",
                "//! atlas scene 1\n{ entities: [ { id: \"ent_floor\", transform: { position: \
                 [0.0, -1.0, 0.0] } } ] }\n",
            ),
            ("prefabs/lamp.atl", LAMP),
            ("prefabs/parts.atl", PARTS),
        ];
        for (path, text) in base.iter().chain(files) {
            let full = dir.join(path);
            std::fs::create_dir_all(full.parent().unwrap()).unwrap();
            std::fs::write(full, text).unwrap();
        }
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Marks what a test spawns.
#[derive(Clone, Debug, Default, PartialEq)]
struct Made {
    tick: u64,
}
reflect!(Made { tick: u64 });

/// A lamp: a stand and a globe under it.
const LAMP: &str = "//! atlas prefab 1
{
  entities: [
    { id: \"ent_stand\", transform: { position: [0.0, 0.5, 0.0] }, Made: { tick: 0 } },
    { id: \"ent_globe\", transform: { position: [0.0, 1.0, 0.0] } },
  ],
  relations: [ { kind: \"parent\", from: \"ent_globe\", to: \"ent_stand\" } ],
}
";

/// Three entities with no parent; a script holds the id of the first.
const PARTS: &str = "//! atlas prefab 1
{ entities: [ { id: \"ent_frame\" }, { id: \"ent_wheel\" }, { id: \"ent_glass\" } ] }
";

/// Spawns a lamp in its second tick, asks for one that does not exist, and removes the lamp in
/// its fourth tick.
const SPAWNER_AS: &str = "int ticks = 0;
int64 lamp = -1;
void tick() {
    ticks++;
    if (ticks == 2) {
        lamp = spawn(\"lamp\", 4.0, 0.0, 0.0);
        value_set_number(\"handle\", lamp);
        value_set_number(\"unknown\", spawn(\"lamps\", 0.0, 0.0, 0.0));
    }
    if (ticks == 4) {
        value_set_bool(\"gone\", despawn(lamp));
    }
}
";

/// The same in Lua.
const SPAWNER_LUA: &str = "access = {}
ticks = 0
lamp = -1
function tick()
    ticks = ticks + 1
    if ticks == 2 then
        lamp = spawn(\"lamp\", 4.0, 0.0, 0.0)
        value_set_number(\"handle\", lamp)
        value_set_number(\"unknown\", spawn(\"lamps\", 0.0, 0.0, 0.0))
    end
    if ticks == 4 then
        value_set_bool(\"gone\", despawn(lamp))
    end
end
";

/// Counts, each tick, the entities with `Made` it sees.
const WATCHER_AS: &str = "void tick(Made& m) {
    value_set_number(\"seen\", value_number(\"seen\") + 1.0);
}
";

/// Spawns, then fails in the same call (an index of a contact the entity does not have).
const FAILING_AS: &str = "void tick() {
    spawn(\"lamp\", 0.0, 0.0, 0.0);
    contact_other(7);
}
";

fn run(folder: &Folder) -> ProjectRun {
    run_project(folder.path(), |p| {
        p.register::<Made>();
    })
    .unwrap()
}

fn number(run: &ProjectRun, name: &str) -> Option<f64> {
    match run.game_state()?.value(name)? {
        GameValue::Number(n) => Some(n),
        GameValue::Bool(_) => None,
    }
}

/// The entity whose scene id is `id`, as the id a script sees.
fn script_id(run: &ProjectRun, id: &str) -> Option<i64> {
    let world = &run.host().sim().world;
    world
        .iter_entities()
        .find(|e| world.get::<SceneId>(*e).is_some_and(|s| s.0 == id))
        .map(atlas_script::entity_id)
}

/// The scene id a spawn of `prefab`, the `count`th of the run, gives its entity `id`.
fn spawned(prefab: &str, count: u64, id: &str) -> String {
    let id = atlas_format::StableId::parse(id).unwrap();
    atlas_format::StableId::derive(
        id.prefix(),
        format!("{prefab}/{count}/{}", id.as_str()).as_bytes(),
    )
    .unwrap()
    .as_str()
    .to_owned()
}

/// The handle, the unknown answer, the despawn's answer, the places by tick, the warnings.
type Observed = (
    Option<f64>,
    Option<f64>,
    bool,
    Vec<Vec<(String, [f64; 3])>>,
    Vec<String>,
);

/// What a run of the spawner gives: the handle, the answer for an unknown prefab, the despawn's
/// answer, the places after each tick, and the warning lines.
fn observe(folder: &Folder) -> Observed {
    let mut run = run(folder);
    let mut places = Vec::new();
    for _ in 0..5 {
        run.step().unwrap();
        places.push(run.places().unwrap());
    }
    let gone = run.game_state().and_then(|g| g.value("gone")) == Some(GameValue::Bool(true));
    let lines = run.diagnostic_lines().unwrap();
    (
        number(&run, "handle"),
        number(&run, "unknown"),
        gone,
        places,
        lines,
    )
}

#[test]
fn a_script_spawns_and_gets_the_handle() {
    for (file, text) in [
        ("scripts/spawner.as", SPAWNER_AS),
        ("scripts/spawner.lua", SPAWNER_LUA),
    ] {
        let folder = Folder::new(&[(file, text)]);
        let mut run = run(&folder);
        run.step().unwrap();
        run.step().unwrap();
        let stand = spawned("lamp", 0, "ent_stand");
        let made = script_id(&run, &stand).unwrap_or_else(|| panic!("{file}: the lamp is made"));
        let handle = number(&run, "handle").unwrap();
        assert_eq!(handle, made as f64, "{file}: the handle is the entity made");
        assert!(script_id(&run, &spawned("lamp", 0, "ent_globe")).is_some());
        run.step().unwrap();
        run.step().unwrap();
        assert!(
            script_id(&run, &stand).is_none(),
            "{file}: despawn removes it"
        );
        assert!(script_id(&run, &spawned("lamp", 0, "ent_globe")).is_none());
        assert_eq!(
            run.game_state().unwrap().value("gone"),
            Some(GameValue::Bool(true)),
            "{file}"
        );
    }
}

#[test]
fn a_script_removes_every_root_of_its_spawn() {
    for (file, text) in [
        ("scripts/spawner.as", SPAWNER_AS),
        ("scripts/spawner.lua", SPAWNER_LUA),
    ] {
        let text = text.replace("\"lamp\"", "\"parts\"");
        let folder = Folder::new(&[(file, &text)]);
        let mut run = run(&folder);
        let mut sizes = Vec::new();
        for _ in 0..4 {
            run.step().unwrap();
            sizes.push(run.host().sim().world.len());
        }
        assert_eq!(sizes, [1, 4, 4, 1], "{file}");
    }
}

#[test]
fn the_next_script_sees_the_spawned_entity() {
    let folder = Folder::new(&[
        ("scripts/a_spawner.as", SPAWNER_AS),
        ("scripts/b_watcher.as", WATCHER_AS),
    ]);
    let mut run = run(&folder);
    run.step().unwrap();
    assert_eq!(
        number(&run, "seen"),
        None,
        "nothing to see in the first tick"
    );
    run.step().unwrap();
    assert_eq!(number(&run, "seen"), Some(1.0), "the lamp of this tick");
}

#[test]
fn a_failed_call_spawns_nothing() {
    let folder = Folder::new(&[("scripts/failing.as", FAILING_AS)]);
    let mut run = run(&folder);
    for _ in 0..3 {
        run.step().unwrap();
    }
    assert_eq!(run.host().sim().world.len(), 1, "only the floor");
    let spawns = run
        .host()
        .sim()
        .resources
        .get::<crate::spawns::Spawns>()
        .unwrap();
    assert_eq!(spawns.counter(), 0);
}

#[test]
fn an_unknown_prefab_answers_minus_one_with_a_warning() {
    for (file, text) in [
        ("scripts/spawner.as", SPAWNER_AS),
        ("scripts/spawner.lua", SPAWNER_LUA),
    ] {
        let folder = Folder::new(&[(file, text)]);
        let (_, unknown, _, _, lines) = observe(&folder);
        assert_eq!(unknown, Some(-1.0), "{file}");
        let warning: Vec<_> = lines
            .iter()
            .filter(|l| l.contains("ATL-SCENE-0026"))
            .collect();
        assert_eq!(warning.len(), 1, "{file}: {lines:?}");
        assert!(
            warning[0].contains("lamps") && warning[0].contains("spawner"),
            "{warning:?}"
        );
    }
}

#[test]
fn lua_spawn_matches_the_as_call() {
    let with_as = Folder::new(&[("scripts/spawner.as", SPAWNER_AS)]);
    let with_lua = Folder::new(&[("scripts/spawner.lua", SPAWNER_LUA)]);
    let (as_handle, as_unknown, as_gone, as_places, _) = observe(&with_as);
    let (lua_handle, lua_unknown, lua_gone, lua_places, _) = observe(&with_lua);
    assert!(as_handle.is_some());
    assert_eq!(
        (as_handle, as_unknown, as_gone),
        (lua_handle, lua_unknown, lua_gone)
    );
    assert_eq!(
        as_places, lua_places,
        "the same entities at the same places every tick"
    );
}

/// A project without prefabs has no `Spawns` and no step for them, and its scripts still remove
/// the entities of the scene and are told of a prefab that is not there.
#[test]
fn a_run_without_prefabs_despawns_and_warns_of_a_spawn() {
    // The id of the first entity of the scene is 0.
    let in_as = "void tick() { value_set_bool(\"gone\", despawn(0)); value_set_number(\"unknown\", spawn(\"lamp\", 0.0, 0.0, 0.0)); }";
    let atlas_text = "#! atlas script 1\nsystem remover(t: LocalTransform):\n    values.set_flag(\"gone\", scene.despawn(0))\n    values.set_number(\"unknown\", scene.spawn(\"lamp\", 0.0, 0.0, 0.0))\n";
    let in_lua = "access = {}\nfunction tick()\n  value_set_bool('gone', despawn(0))\n  value_set_number('unknown', spawn('lamp', 0.0, 0.0, 0.0))\nend\n";
    let scene = "//! atlas scene 1\n{ entities: [ { id: \"ent_goes1\", transform: {} }, { id: \"ent_stays1\", transform: {} } ] }\n";
    for (file, text) in [
        ("scripts/remover.as", in_as),
        ("scripts/remover.ats", atlas_text),
        ("scripts/remover.lua", in_lua),
    ] {
        let folder = Folder::new(&[("scenes/main.atl", scene), (file, text)]);
        std::fs::remove_dir_all(folder.path().join("prefabs")).unwrap();
        let mut run = run(&folder);
        run.step().unwrap();
        run.step().unwrap();
        let left: Vec<String> = run.places().unwrap().into_iter().map(|p| p.0).collect();
        assert_eq!(left, ["ent_stays1"], "{file}");
        assert_eq!(number(&run, "unknown"), Some(-1.0), "{file}");
        let lines = run.diagnostic_lines().unwrap();
        assert_eq!(lines.len(), 1, "{file}: {lines:?}");
        let words = ["ATL-SCENE-0026", "`lamp`", "it has: none"];
        assert!(
            words.iter().all(|w| lines[0].contains(w)),
            "{file}: {lines:?}"
        );
        let resources = &run.host().sim().resources;
        assert!(resources.get::<crate::spawns::Spawns>().is_none());
    }
}
