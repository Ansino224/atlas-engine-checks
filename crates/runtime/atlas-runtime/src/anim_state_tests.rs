//! The animation graphs in a saved game (SV-3, save-games design 19.3, section `anim`): the
//! parameters and the playback of every graph come back with a load, in the middle of a fade
//! from a state or from a frozen pose; a graph that changed after the save starts afresh and
//! says so.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use atlas_anim::Pose;
use atlas_ecs::Entity;
use atlas_save::SaveFile;

use crate::anim::{Animations, Animator, ParamCall};
use crate::project::{run_project, ProjectRun, SceneId};
use crate::run_state_tests::{lines_with, Folder, GAME};

const RIG: &str = include_str!("../tests/data/rig.gltf");

/// Idle; a speed above 0.1 fades into a 1D blend of the wave and the walk; the trigger `jump`
/// fades into a fast walk that does not loop and goes back to the blend once `grounded`.
const GRAPH: &str = "//! atlas anim_graph 1
{
  parameters: [ { name: \"speed\", kind: \"float\", default: 0.0 },
                { name: \"grounded\", kind: \"bool\", default: true },
                { name: \"jump\", kind: \"trigger\" } ],
  states: [
    { name: \"idle\", clip: \"Walk\", speed: 0.5 },
    { name: \"move\", blend: { by: \"speed\", points: [ { at: 0.0, clip: \"Wave\" }, { at: 2.0, clip: \"Walk\" } ] } },
    { name: \"jump\", clip: \"Walk\", speed: 2.0, loop: false },
  ],
  transitions: [
    { from: \"idle\", to: \"move\", when: [ { param: \"speed\", op: \">\", value: 0.1 } ], fade: 0.25 },
    { from: \"move\", to: \"jump\", when: [ { param: \"jump\" } ], fade: 0.1 },
    { from: \"jump\", to: \"move\", when: [ { param: \"grounded\", is: true } ], exit_time: 1.0, fade: 0.2 },
  ],
}
";

/// Sets `speed` every tick, `grounded` to false and back, and pulls `jump` at the tick `JUMP`.
fn driver(jump: u32) -> String {
    format!(
        "int ticks = 0;
void tick(const Animator& a) {{
    ticks += 1;
    anim_set_float(\"speed\", 1.5);
    anim_set_bool(\"grounded\", ticks < 12 || ticks > 40);
    if (ticks == {jump}) {{ anim_trigger(\"jump\"); }}
}}
"
    )
}

/// A project with the rig, the graph, one animated entity and the driver.
fn project(jump: u32) -> Folder {
    let entities = "    { id: \"ent_hero1\", transform: { position: [0.0, 0.0, 0.0] }, \
         Mesh: { path: \"models/rig.gltf\", texture: \"\", color: [] }, \
         Animator: { skeleton: \"models/rig.gltf\", clip: \"\", graph: \"anims/hero.atl\", \
         speed: 1.0, time: 0.0, playing: true, looping: true, pose_hash: 0 } },\n";
    let folder = Folder::new(entities, &[("driver.as", &driver(jump))]);
    for sub in ["models", "anims"] {
        std::fs::create_dir_all(folder.path().join(sub)).unwrap();
    }
    std::fs::write(folder.path().join("models/rig.gltf"), RIG).unwrap();
    std::fs::write(folder.path().join("anims/hero.atl"), GRAPH).unwrap();
    folder
}

fn open(folder: &Folder) -> ProjectRun {
    run_project(folder.path(), |_| {}).unwrap()
}

fn hero(run: &ProjectRun) -> Entity {
    let world = &run.host().sim().world;
    let mut entities = world.iter_entities();
    entities
        .find(|e| {
            world
                .get::<SceneId>(*e)
                .is_some_and(|id| id.0 == "ent_hero1")
        })
        .unwrap()
}

/// What the hero shows now: its pose, the graph state and its animator.
fn shown(run: &ProjectRun) -> Shown {
    let sim = run.host().sim();
    let entity = hero(run);
    let animations = sim.resources.get::<Animations>().unwrap();
    let animator = sim.world.get::<Animator>(entity).unwrap().clone();
    (
        animations.pose(entity).cloned(),
        animations.graph_state(entity).map(str::to_owned),
        animator,
    )
}

/// What the hero shows: its pose, the state of its graph and its animator.
type Shown = (Option<Pose>, Option<String>, Animator);

/// What the hero shows after each of `ticks` ticks, with the state hash.
fn follow(run: &mut ProjectRun, ticks: u32) -> Vec<(u64, Shown)> {
    (0..ticks)
        .map(|_| {
            run.step().unwrap();
            (run.state_hash().unwrap(), shown(run))
        })
        .collect()
}

/// The text of the section `anim` of the slot.
fn section(folder: &Folder, slot: &str) -> String {
    let file = folder.slots().read(slot).unwrap().file;
    String::from_utf8(file.section("anim").unwrap().to_vec()).unwrap()
}

/// Saves at `at`, goes on `ticks` ticks, and checks that a load in the run in progress (after
/// other ticks) and in a new process shows the same at every tick, and the pose of the save at
/// once.
fn goes_on_after_a_load(folder: &Folder, at: u32, ticks: u32) {
    let mut run = open(folder);
    follow(&mut run, at);
    run.save_slot("here").unwrap();
    let saved = shown(&run);
    let whole = follow(&mut run, ticks);
    follow(&mut run, 17);
    for (run, how) in [
        (&mut run, "the run in progress"),
        (&mut open(folder), "a new process"),
    ] {
        run.load_slot("here").unwrap();
        assert_eq!(shown(run), saved, "{how}: the pose of the save at once");
        let back = follow(run, ticks);
        for (tick, (a, b)) in back.iter().zip(&whole).enumerate() {
            assert_eq!(a, b, "{how}: {tick} ticks after the load");
        }
        assert_eq!(lines_with(run, "ATL-"), Vec::<String>::new(), "{how}");
    }
}

#[test]
fn a_fade_goes_on_bit_for_bit_after_a_load() {
    let folder = project(30);
    let mut run = open(&folder);
    follow(&mut run, 5);
    assert_eq!(shown(&run).1.as_deref(), Some("move"));
    run.save_slot("mid").unwrap();
    let text = section(&folder, "mid");
    assert!(text.contains("from: \"idle\""), "a fade from idle: {text}");
    drop(run);
    goes_on_after_a_load(&folder, 5, 60);
}

#[test]
fn a_fade_from_a_frozen_pose_is_restored() {
    // The jump comes while the fade into `move` runs: its fade starts from a frozen pose.
    let folder = project(8);
    let mut run = open(&folder);
    follow(&mut run, 10);
    assert_eq!(shown(&run).1.as_deref(), Some("jump"));
    run.save_slot("frozen").unwrap();
    let text = section(&folder, "frozen");
    assert!(text.contains("frozen"), "a fade from a frozen pose: {text}");
    drop(run);
    goes_on_after_a_load(&folder, 10, 60);
}

#[test]
fn a_waiting_parameter_request_comes_back() {
    let folder = project(1000);
    let mut run = open(&folder);
    follow(&mut run, 20);
    let entity = hero(&run);
    let animations = run
        .host
        .sim_mut()
        .resources
        .get_mut::<Animations>()
        .unwrap();
    animations.set(entity, ParamCall::Trigger("jump".to_owned()));
    run.save_slot("asked").unwrap();
    let whole = follow(&mut run, 20);
    assert!(
        whole.iter().any(|w| w.1 .1.as_deref() == Some("jump")),
        "it jumps"
    );
    let mut new = open(&folder);
    new.load_slot("asked").unwrap();
    assert_eq!(follow(&mut new, 20), whole);
}

#[test]
fn a_graph_without_the_saved_state_starts_afresh_with_a_warning() {
    let folder = project(1000);
    let mut run = open(&folder);
    follow(&mut run, 25);
    assert_eq!(shown(&run).1.as_deref(), Some("move"));
    run.save_slot("before").unwrap();
    // A new version of the game names the state `move` otherwise.
    let renamed = GRAPH.replace("\"move\"", "\"walk\"");
    std::fs::write(folder.path().join("anims/hero.atl"), renamed).unwrap();
    let mut new = open(&folder);
    new.load_slot("before").unwrap();
    let lines = lines_with(&mut new, "ATL-SAVE-0012");
    assert_eq!(lines.len(), 1, "{lines:?}");
    for part in ["warning: ", "ent_hero1", "`move`", "anims/hero.atl"] {
        assert!(lines[0].contains(part), "{part} in {lines:?}");
    }
    assert_eq!(shown(&new).1, None, "as at the start of a run");
    new.step().unwrap();
    assert_eq!(
        shown(&new).1.as_deref(),
        Some("walk"),
        "the fade of the first tick"
    );
    // A save without the section: every graph starts afresh, and the load says so once.
    let whole = folder.slots().read("before").unwrap().file;
    let mut old = SaveFile::new(GAME, "older").with_tick(whole.tick);
    for name in ["world", "scripts", "clock"] {
        old.add_section(name, whole.section(name).unwrap().to_vec());
    }
    folder.slots().write(&old).unwrap();
    run.diagnostic_lines().unwrap();
    run.load_slot("older").unwrap();
    let lines = lines_with(&mut run, "ATL-SAVE-0012");
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains("`anim`"), "{lines:?}");
    assert_eq!(shown(&run).1, None);
}
