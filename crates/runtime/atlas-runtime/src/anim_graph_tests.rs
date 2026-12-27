//! Animation graphs in a project run (AN-6r): an `Animator` that names an `anim_graph` document
//! plays the graph, and the scripts (`.as` and Lua) set its parameters through `anim_set_float`,
//! `anim_set_bool` and `anim_trigger`; the pose hash per tick is the graph's, the same at any
//! thread count and in a replay.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use atlas_anim::{compile, evaluate, pose_hash, Clip, CompiledGraph, GraphState, Params, Pose};
use atlas_import::{GltfImporter, ImportSettings, Imported, Importer};

use crate::anim::{Animations, Animator};
use crate::project::{run_project, ProjectRun, SceneId};

const RIG: &str = include_str!("../tests/data/rig.gltf");

/// Idle walks slowly; a speed above 0.1 fades into a 1D blend of the wave and the walk; the trigger
/// `jump` fades into a fast walk that does not loop, which goes back to the blend at its end.
const GRAPH: &str = "//! atlas anim_graph 1
{
  parameters: [ { name: \"speed\", kind: \"float\", default: 0.0 }, { name: \"jump\", kind: \"trigger\" } ],
  states: [
    { name: \"idle\", clip: \"Walk\", speed: 0.5 },
    { name: \"move\", blend: { by: \"speed\", points: [ { at: 0.0, clip: \"Wave\" }, { at: 2.0, clip: \"Walk\" } ] } },
    { name: \"jump\", clip: \"Walk\", speed: 2.0, loop: false },
  ],
  transitions: [
    { from: \"idle\", to: \"move\", when: [ { param: \"speed\", op: \">\", value: 0.1 } ], fade: 0.25 },
    { from: \"move\", to: \"jump\", when: [ { param: \"jump\" } ], fade: 0.1 },
    { from: \"jump\", to: \"move\", when: [], exit_time: 1.0, fade: 0.2 },
  ],
}
";

/// The tick at which the scripts pull the trigger.
const JUMP_TICK: usize = 20;

/// Sets `speed` every tick and pulls `jump` at its twentieth call; also sets a parameter the
/// graph does not have.
const DRIVER_AS: &str = "int ticks = 0;
void tick(const Animator& a) {
    ticks += 1;
    anim_set_float(\"speed\", 1.5);
    if (ticks == 20) { anim_trigger(\"jump\"); }
    if (ticks == 3) { anim_set_bool(\"missing\", true); }
}
";

/// The same driver in Lua (on `LocalTransform`: Lua cannot hold an `Animator`, whose
/// `pose_hash` passes the largest integer Lua has).
const DRIVER_LUA: &str = "ticks = 0
access = { reads = { \"LocalTransform\" } }
function tick(e)
    ticks = ticks + 1
    anim_set_float(\"speed\", 1.5)
    if ticks == 20 then anim_trigger(\"jump\") end
end
";

/// A temporary project with the rig, the graph at `anims/hero.atl`, one animated entity and the
/// scripts `scripts`, removed on drop.
struct Folder(PathBuf);

impl Folder {
    fn new(scripts: &[(&str, &str)]) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "atlas-runtime-anim-graph-{}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        for sub in ["scenes", "models", "anims", "scripts"] {
            std::fs::create_dir_all(dir.join(sub)).unwrap();
        }
        std::fs::write(
            dir.join("project.atl"),
            "//! atlas project 1\n{ name: \"dancer\", engine_api: \"0.1..0.2\", trust: \"full\", \
             entry_scene: \"scenes/main.atl\", settings: \"settings.atl\" }\n",
        )
        .unwrap();
        std::fs::write(dir.join("settings.atl"), "//! atlas settings 1\n{}\n").unwrap();
        std::fs::write(dir.join("models/rig.gltf"), RIG).unwrap();
        std::fs::write(dir.join("anims/hero.atl"), GRAPH).unwrap();
        for (path, text) in scripts {
            std::fs::write(dir.join(path), text).unwrap();
        }
        let scene = "//! atlas scene 1\n{\n  entities: [\n    { id: \"ent_hero1\", \
             transform: { position: [0.0, 0.0, 0.0] }, \
             Mesh: { path: \"models/rig.gltf\", texture: \"\", color: [] }, \
             Animator: { skeleton: \"models/rig.gltf\", clip: \"\", graph: \"anims/hero.atl\", \
             speed: 1.0, time: 0.0, playing: true, looping: true, pose_hash: 0 } },\n  ],\n}\n";
        std::fs::write(dir.join("scenes/main.atl"), scene).unwrap();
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

/// The graph played here without the run: compiled against the rig's clips, as the run does.
struct Reference {
    graph: CompiledGraph,
    clips: Vec<Clip>,
    skeleton: atlas_anim::Skeleton,
    params: Params,
    state: GraphState,
    pose: Pose,
}

impl Reference {
    fn new() -> Self {
        let imported = GltfImporter::default()
            .import(RIG.as_bytes(), &ImportSettings::default())
            .unwrap();
        let Imported::Model(model) = imported else {
            unreachable!("the rig is a model")
        };
        let names = ["Walk", "Wave"];
        let mut clips = Vec::new();
        let mut skeleton = None;
        for name in names {
            let (s, c) = atlas_import::model_animation(&model, "models/rig.gltf", name).unwrap();
            clips.push(c);
            skeleton = Some(s);
        }
        let skeleton = skeleton.unwrap();
        let desc = atlas_import::anim_graph_of("anims/hero.atl", GRAPH).unwrap();
        let graph = compile(&desc, &names).unwrap();
        let params = Params::new(&graph);
        let state = GraphState::new(&graph, skeleton.len());
        let pose = Pose::new(skeleton.len());
        Self {
            graph,
            clips,
            skeleton,
            params,
            state,
            pose,
        }
    }

    /// One tick of `dt` seconds, with the driver's calls first when `driven`; the pose hash.
    fn tick(&mut self, tick: usize, dt: f64, driven: bool) -> u64 {
        if driven {
            self.params.set_float(&self.graph, "speed", 1.5).unwrap();
            if tick == JUMP_TICK {
                self.params.trigger(&self.graph, "jump").unwrap();
            }
        }
        evaluate(
            &self.graph,
            &self.clips,
            &self.skeleton,
            &mut self.params,
            dt as f32,
            &mut self.state,
            &mut self.pose,
        )
        .unwrap();
        pose_hash(&self.pose)
    }

    fn state_name(&self) -> &str {
        self.graph.state_name(self.state.state()).unwrap()
    }
}

fn hero(run: &mut ProjectRun) -> (atlas_ecs::Entity, Animator) {
    let mut found = None;
    run.host
        .sim_mut()
        .world
        .for_each::<(&SceneId, &Animator)>(|entity, (id, animator)| {
            if id.0 == "ent_hero1" {
                found = Some((entity, animator.clone()));
            }
        })
        .unwrap();
    found.unwrap()
}

/// The name of the graph state the hero plays.
fn state_of(run: &mut ProjectRun) -> String {
    let (entity, _) = hero(run);
    let animations = run.host.sim().resources.get::<Animations>().unwrap();
    animations.graph_state(entity).unwrap().to_owned()
}

/// Steps `ticks` ticks and checks each pose hash against the reference; returns them.
fn follow(run: &mut ProjectRun, ticks: usize, driven: bool) -> Vec<u64> {
    let dt = run.host.sim().step_seconds();
    let mut reference = Reference::new();
    let mut hashes = Vec::new();
    for tick in 1..=ticks {
        run.step().unwrap();
        let want = reference.tick(tick, dt, driven);
        let (_, animator) = hero(run);
        assert_eq!(animator.pose_hash, want, "tick {tick}");
        hashes.push(animator.pose_hash);
        if tick == JUMP_TICK + 1 && driven {
            assert_eq!(reference.state_name(), "jump");
            assert_eq!(state_of(run), "jump", "tick {tick}");
        }
    }
    hashes
}

#[test]
fn animator_with_a_graph_plays_it_in_a_run() {
    let folder = Folder::new(&[]);
    let mut run = run_project(folder.path(), |_| {}).unwrap();
    assert!(run.diagnostic_lines().unwrap().is_empty());
    assert!(run.system_order().unwrap().iter().any(|s| s == "anim.play"));
    let dt = run.host.sim().step_seconds();
    let hashes = follow(&mut run, 30, false);
    // The idle wave moves: the pose changes from tick to tick.
    assert!(hashes.windows(2).any(|w| w[0] != w[1]), "{hashes:?}");
    assert_eq!(state_of(&mut run), "idle");
    // The time of a graph is the graph time played: `speed` times the step per tick.
    let (_, animator) = hero(&mut run);
    assert!(
        (animator.time - 30.0 * dt).abs() < 1e-9,
        "{}",
        animator.time
    );
}

#[test]
fn script_anim_calls_drive_the_graph() {
    let folder = Folder::new(&[("scripts/driver.as", DRIVER_AS)]);
    let mut run = run_project(folder.path(), |_| {}).unwrap();
    assert!(run.diagnostic_lines().unwrap().is_empty());
    follow(&mut run, 60, true);
    assert_eq!(state_of(&mut run), "move");
    // A parameter the graph does not have is a diagnostic naming the entity, once.
    let lines = run.diagnostic_lines().unwrap();
    let missing: Vec<&String> = lines
        .iter()
        .filter(|l| l.contains("ATL-ANIM-0011"))
        .collect();
    assert_eq!(missing.len(), 1, "{lines:?}");
    assert!(
        missing[0].contains("missing") && missing[0].contains("ent_hero1"),
        "{lines:?}"
    );
}

#[test]
fn lua_anim_calls_drive_the_graph() {
    let folder = Folder::new(&[("scripts/driver.lua", DRIVER_LUA)]);
    let mut run = run_project(folder.path(), |_| {}).unwrap();
    assert!(run.diagnostic_lines().unwrap().is_empty());
    follow(&mut run, 60, true);
    assert_eq!(state_of(&mut run), "move");
    assert!(run.diagnostic_lines().unwrap().is_empty());
}

/// The pose hash per tick and the final world hash of `ticks` ticks on `threads` threads.
fn run_on(folder: &Folder, threads: usize, ticks: usize) -> (Vec<u64>, u64) {
    let mut run = run_project(folder.path(), |p| {
        p.threads(threads);
    })
    .unwrap();
    let mut hashes = Vec::new();
    for _ in 0..ticks {
        run.step().unwrap();
        hashes.push(hero(&mut run).1.pose_hash);
    }
    (hashes, run.world_hash().unwrap())
}

#[test]
fn graph_run_pose_hash_same_at_1_and_n_threads() {
    let folder = Folder::new(&[("scripts/driver.as", DRIVER_AS)]);
    let one = run_on(&folder, 1, 45);
    assert!(one.0.iter().all(|h| *h != 0));
    for threads in [2, 4, 8] {
        assert_eq!(run_on(&folder, threads, 45), one, "{threads} threads");
    }
    // A golden replay: the recorded run played again gives the same hash at every tick.
    let mut run = run_project(folder.path(), |_| {}).unwrap();
    run.record();
    let mut recorded = Vec::new();
    for _ in 0..45 {
        run.step().unwrap();
        recorded.push(hero(&mut run).1.pose_hash);
    }
    assert_eq!(recorded, one.0);
    let recording = run.take_recording().unwrap();
    let mut replayed = run_project(folder.path(), |p| {
        p.threads(4);
    })
    .unwrap();
    replayed.replay(&recording).unwrap();
    let mut again = Vec::new();
    for _ in 0..45 {
        replayed.step().unwrap();
        again.push(hero(&mut replayed).1.pose_hash);
    }
    assert_eq!(again, recorded);
    assert_eq!(replayed.world_hash().unwrap(), run.world_hash().unwrap());
}
