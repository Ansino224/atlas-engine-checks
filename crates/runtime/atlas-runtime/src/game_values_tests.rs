//! Game values in a project run (GS-1a): `.as` and Lua scripts set values the run keeps in its
//! `GameState`; the values are in the world hash, the same at every thread count and in a
//! replay, kept by a save and put back by its load; a run whose scripts never set one keeps the
//! world hash it had; `ui_shown` answers from the screens of the world.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]
#![expect(clippy::float_cmp, reason = "the places are exact sums")]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use atlas_script_as::GameValue;

use crate::game_state::GameState;
use crate::project::{run_project, ProjectRun};

/// An `.as` script: a clock the run keeps, and the mover lifted to it.
const CLOCK_AS: &str = "void tick(LocalTransform& t) {
    value_set_number(\"course.clock\", value_number(\"course.clock\") + dt());
    t.translation.y = value_number(\"course.clock\");
}
";

/// A Lua script: a lap count and whether it is even, and the mover moved along x to it.
const LAPS_LUA: &str = r#"access = { writes = { "LocalTransform" } }
function tick(e)
    local laps = value_number("course.laps") + 1
    value_set_number("course.laps", laps)
    value_set_bool("course.even", laps % 2 == 0)
    e.LocalTransform.translation.x = laps
end
"#;

/// An `.as` script that sets no value.
const RISE_AS: &str = "void tick(LocalTransform& t) {
    t.translation.y += dt();
}
";

const SCENE: &str = "//! atlas scene 1\n{\n  entities: [\n    \
                     { id: \"ent_mover\", transform: { position: [0.0, 0.0, 0.0] } },\n  ],\n}\n";

/// A temporary project folder with `files` (path, text) besides its manifest and scene,
/// removed on drop.
struct Folder(PathBuf);

impl Folder {
    fn new(files: &[(&str, &str)]) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "atlas-runtime-game-values-{}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let project = "//! atlas project 1\n{ name: \"course\", engine_api: \"0.1..0.2\", \
                       trust: \"full\", entry_scene: \"scenes/main.atl\", settings: \
                       \"settings.atl\" }\n";
        let base = [
            ("project.atl", project),
            ("settings.atl", "//! atlas settings 1\n{}\n"),
            ("scenes/main.atl", SCENE),
        ];
        for (path, text) in base.iter().chain(files) {
            let path = dir.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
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

fn start(folder: &Folder, threads: usize) -> ProjectRun {
    run_project(folder.path(), |p| {
        p.threads(threads);
    })
    .unwrap()
}

fn steps(run: &mut ProjectRun, ticks: u32) {
    for _ in 0..ticks {
        run.step().unwrap();
    }
}

fn state(run: &ProjectRun) -> Option<GameState> {
    run.game_state().cloned()
}

fn values() -> [(&'static str, &'static str); 2] {
    [
        ("scripts/clock.as", CLOCK_AS),
        ("scripts/laps.lua", LAPS_LUA),
    ]
}

#[test]
fn game_values_replay_to_the_same_hash_at_1_and_4_threads() {
    let folder = Folder::new(&values());
    let mut one = start(&folder, 1);
    one.record();
    steps(&mut one, 60);
    assert!(one.diagnostic_lines().unwrap().is_empty());
    let hash = one.world_hash().unwrap();
    let kept = state(&one).unwrap();
    assert_eq!(kept.value("course.laps"), Some(GameValue::Number(60.0)));
    assert_eq!(kept.value("course.even"), Some(GameValue::Bool(true)));
    assert!(matches!(
        kept.value("course.clock"),
        Some(GameValue::Number(_))
    ));
    let clock = kept
        .value("course.clock")
        .map_or(f64::NAN, GameValue::number);
    assert!((clock - 1.0).abs() < 1e-9, "60 ticks of 1/60 s: {clock}");
    // The mover's height is read after the write of its own call: the clock at the start of
    // the call, one tick behind.
    let place = one.places().unwrap()[0].1;
    assert_eq!(place[0], 60.0);
    assert!((place[1] - (clock - 1.0 / 60.0)).abs() < 1e-9, "{place:?}");
    for threads in [1, 4] {
        let mut again = start(&folder, threads);
        steps(&mut again, 60);
        assert_eq!(again.world_hash().unwrap(), hash, "{threads} threads");
        assert_eq!(state(&again).as_ref(), Some(&kept), "{threads} threads");
    }
    let recording = one.take_recording().unwrap();
    let mut replayed = start(&folder, 4);
    replayed.replay(&recording).unwrap();
    steps(&mut replayed, 60);
    assert_eq!(replayed.world_hash().unwrap(), hash, "the replay");
    assert_eq!(state(&replayed), Some(kept));
    // The values are in the hash: the same world with other values hashes otherwise.
    let mut other = GameState::default();
    assert!(other.set("course.laps", GameValue::Number(59.0)));
    replayed.host.sim_mut().resources.insert(other);
    assert_ne!(replayed.world_hash().unwrap(), hash);
}

#[test]
fn a_save_keeps_the_values_and_a_load_goes_on_bit_for_bit() {
    let folder = Folder::new(&values());
    let mut fresh = start(&folder, 1);
    fresh.save_slot("before").unwrap();
    let mut kept = start(&folder, 1);
    steps(&mut kept, 30);
    let at_save = state(&kept).unwrap();
    kept.save_slot("middle").unwrap();
    steps(&mut kept, 30);
    let (hash, after) = (kept.world_hash().unwrap(), state(&kept));

    let mut loaded = start(&folder, 1);
    loaded.load_slot("middle").unwrap();
    assert_eq!(
        state(&loaded).as_ref(),
        Some(&at_save),
        "the load puts the values back"
    );
    steps(&mut loaded, 30);
    assert_eq!(state(&loaded), after);
    assert_eq!(
        loaded.world_hash().unwrap(),
        hash,
        "the loaded run goes on as the run that never saved"
    );
    // A save without values (made before any tick) loads with none.
    loaded.load_slot("before").unwrap();
    assert!(state(&loaded).is_none_or(|s| s.is_empty()));
    steps(&mut loaded, 1);
    assert_eq!(
        state(&loaded).unwrap().value("course.laps"),
        Some(GameValue::Number(1.0))
    );
}

#[test]
fn a_run_without_values_keeps_its_world_hash() {
    let folder = Folder::new(&[("scripts/rise.as", RISE_AS)]);
    let mut run = start(&folder, 1);
    steps(&mut run, 10);
    assert!(
        state(&run).is_none(),
        "a run whose scripts set no value holds no state"
    );
    let hash = run.world_hash().unwrap();
    assert_ne!(hash, 0);
    // An empty state adds nothing to the hash.
    run.host.sim_mut().resources.insert(GameState::default());
    assert_eq!(run.world_hash().unwrap(), hash);
    steps(&mut run, 1);
    let mut twin = start(&folder, 1);
    steps(&mut twin, 11);
    assert_eq!(run.world_hash().unwrap(), twin.world_hash().unwrap());
}

/// The interface project of `tests/ui_project` with a script that counts the ticks the menu
/// and the HUD are shown and hides the menu in its third tick.
const SHOWN_AS: &str = "int n = 0;
void tick(LocalTransform& t) {
    n += 1;
    if (ui_shown(\"menu\")) t.translation.x += 1.0;
    if (ui_shown(\"hud\")) t.translation.z += 1.0;
    if (ui_shown(\"nowhere\")) t.translation.y += 1.0;
    if (n == 3) ui_hide(\"menu\");
}
";

#[cfg(feature = "game-ui")]
#[test]
fn ui_shown_reads_the_screens_of_the_world() {
    let folder = Folder::new(&[
        (
            "scenes/main.atl",
            include_str!("../tests/ui_project/scenes/main.atl"),
        ),
        (
            "ui/menu.atl",
            include_str!("../tests/ui_project/ui/menu.atl"),
        ),
        ("ui/hud.atl", include_str!("../tests/ui_project/ui/hud.atl")),
        ("scripts/shown.as", SHOWN_AS),
    ]);
    let mut run = start(&folder, 1);
    steps(&mut run, 5);
    let place = run
        .places()
        .unwrap()
        .into_iter()
        .find(|(id, _)| id == "ent_player1")
        .unwrap()
        .1;
    assert_eq!(place, [3.0, 0.0, 5.0]);
}
