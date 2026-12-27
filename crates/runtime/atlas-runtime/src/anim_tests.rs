//! Animation in a project run (AN-4): an `Animator` plays a clip of its model's skin at the
//! fixed tick, with the same pose hash at any thread count and after save, restore and replay.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use atlas_anim::{pose_hash, sample, Clip, Pose};
use atlas_import::{GltfImporter, ImportSettings, Imported, Importer};
use atlas_sim::System;

use crate::anim::Animator;
use crate::project::{run_project, ProjectRun, SceneId};

const RIG: &str = include_str!("../tests/data/rig.gltf");
const NODES: &[u8] = include_bytes!("../tests/data/nodes.gltf");

/// A temporary project folder with the rig at `models/rig.gltf` and a model without a skin at
/// `models/plain.gltf`, removed on drop.
struct Folder(PathBuf);

impl Folder {
    fn new(entities: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("atlas-runtime-anim-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("scenes")).unwrap();
        std::fs::create_dir_all(dir.join("models")).unwrap();
        std::fs::write(
            dir.join("project.atl"),
            "//! atlas project 1\n{ name: \"dancer\", engine_api: \"0.1..0.2\", trust: \"full\", \
             entry_scene: \"scenes/main.atl\", settings: \"settings.atl\" }\n",
        )
        .unwrap();
        std::fs::write(dir.join("settings.atl"), "//! atlas settings 1\n{}\n").unwrap();
        std::fs::write(dir.join("models/rig.gltf"), RIG).unwrap();
        std::fs::write(dir.join("models/plain.gltf"), NODES).unwrap();
        let scene = format!("//! atlas scene 1\n{{\n  entities: [\n{entities}  ],\n}}\n");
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

/// One scene entity with a skinned model and an `Animator`.
fn animated(id: &str, model: &str, clip: &str, rest: &str) -> String {
    format!(
        "    {{ id: \"{id}\", transform: {{ position: [0.0, 0.0, 0.0] }}, \
         Mesh: {{ path: \"models/rig.gltf\", texture: \"\", color: [] }}, \
         Animator: {{ skeleton: \"{model}\", clip: \"{clip}\", {rest}, pose_hash: 0 }} }},\n"
    )
}

/// Four animators: walking at normal speed, at half speed, a paused wave and a walk at double
/// speed that does not loop.
fn dancers() -> String {
    [
        animated(
            "ent_hero1",
            "models/rig.gltf",
            "Walk",
            "speed: 1.0, time: 0.0, playing: true, looping: true",
        ),
        animated(
            "ent_hero2",
            "models/rig.gltf",
            "Walk",
            "speed: 0.5, time: 0.0, playing: true, looping: true",
        ),
        animated(
            "ent_hero3",
            "models/rig.gltf",
            "Wave",
            "speed: 1.0, time: 0.3, playing: false, looping: true",
        ),
        animated(
            "ent_hero4",
            "models/rig.gltf",
            "Walk",
            "speed: 2.0, time: 0.0, playing: true, looping: false",
        ),
    ]
    .concat()
}

/// The animators of the run, by scene id in id order.
fn animators(run: &mut ProjectRun) -> Vec<(String, Animator)> {
    let mut out = Vec::new();
    run.host
        .sim_mut()
        .world
        .for_each::<(&SceneId, &Animator)>(|_, (id, animator)| {
            out.push((id.0.clone(), animator.clone()));
        })
        .unwrap();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

fn animator(run: &mut ProjectRun, id: &str) -> Animator {
    animators(run).into_iter().find(|(i, _)| i == id).unwrap().1
}

/// The rig's clip `name`, bound by `atlas-import` as the run binds it.
fn rig_clip(name: &str) -> Clip {
    let imported = GltfImporter::default()
        .import(RIG.as_bytes(), &ImportSettings::default())
        .unwrap();
    let Imported::Model(model) = imported else {
        unreachable!("the rig is a model")
    };
    atlas_import::model_animation(&model, "models/rig.gltf", name)
        .unwrap()
        .1
}

/// The pose hash of `clip` sampled at `time`, computed here without the run.
fn hash_at(clip: &Clip, time: f64) -> u64 {
    let mut pose = Pose::new(clip.bone_count());
    sample(clip, time as f32, &mut pose).unwrap();
    pose_hash(&pose)
}

fn steps(run: &mut ProjectRun, n: usize) {
    for _ in 0..n {
        run.step().unwrap();
    }
}

#[test]
fn animator_advances_by_tick_not_wall_time() {
    let folder = Folder::new(&dancers());
    let mut run = run_project(folder.path(), |_| {}).unwrap();
    assert!(
        run.system_order().unwrap().iter().any(|s| s == "anim.play"),
        "a scene with an animator runs the animation system"
    );
    let dt = run.host.sim().step_seconds();
    let walk = rig_clip("Walk");
    let wave = rig_clip("Wave");
    assert_eq!(walk.duration().to_bits(), 1.0_f32.to_bits());
    // The time each walker should have after `ticks` ticks of `speed`, wrapping at the end.
    let walked = |ticks: usize, speed: f64| {
        let mut t = 0.0_f64;
        for _ in 0..ticks {
            t = (t + speed * dt).rem_euclid(1.0);
        }
        t
    };
    steps(&mut run, 30);
    let hero1 = animator(&mut run, "ent_hero1");
    assert_eq!(hero1.time.to_bits(), walked(30, 1.0).to_bits());
    assert!((hero1.time - 0.5).abs() < 1e-9, "{}", hero1.time);
    assert_eq!(hero1.pose_hash, hash_at(&walk, hero1.time));
    let hero2 = animator(&mut run, "ent_hero2");
    assert!((hero2.time - 0.25).abs() < 1e-9, "{}", hero2.time);
    assert_eq!(hero2.pose_hash, hash_at(&walk, hero2.time));
    assert_ne!(hero1.pose_hash, hero2.pose_hash);
    // Paused: the time stays, the pose is the pose at that time.
    let hero3 = animator(&mut run, "ent_hero3");
    assert_eq!(hero3.time.to_bits(), 0.3_f64.to_bits());
    assert_eq!(hero3.pose_hash, hash_at(&wave, 0.3));
    // Past the end without looping: it stops at the end.
    let hero4 = animator(&mut run, "ent_hero4");
    assert!((hero4.time - 1.0).abs() < 1e-9, "{}", hero4.time);
    steps(&mut run, 45);
    let hero1 = animator(&mut run, "ent_hero1");
    assert_eq!(hero1.time.to_bits(), walked(75, 1.0).to_bits());
    assert!(
        (hero1.time - 0.25).abs() < 1e-9,
        "it wrapped: {}",
        hero1.time
    );
    assert_eq!(hero1.pose_hash, hash_at(&walk, hero1.time));
    let hero4 = animator(&mut run, "ent_hero4");
    assert_eq!(hero4.time.to_bits(), 1.0_f64.to_bits());
    assert_eq!(hero4.pose_hash, hash_at(&walk, 1.0));
}

/// The animators and the world hash after `ticks` ticks on `threads` threads.
fn run_on(folder: &Folder, threads: usize, ticks: usize) -> (Vec<(String, Animator)>, u64) {
    let mut run = run_project(folder.path(), |p| {
        p.threads(threads);
    })
    .unwrap();
    steps(&mut run, ticks);
    (animators(&mut run), run.world_hash().unwrap())
}

#[test]
fn pose_hash_same_at_1_2_4_8_threads() {
    let folder = Folder::new(&dancers());
    let one = run_on(&folder, 1, 45);
    assert!(one.0.iter().all(|(_, a)| a.pose_hash != 0), "{:?}", one.0);
    for threads in [2, 4, 8] {
        assert_eq!(run_on(&folder, threads, 45), one, "{threads} threads");
    }
    // The pose hash is part of the world hash through the component.
    assert_ne!(run_on(&folder, 1, 44).1, one.1);
}

#[test]
fn pose_hash_same_after_save_restore_and_replay() {
    let folder = Folder::new(&dancers());
    let mut run = run_project(folder.path(), |_| {}).unwrap();
    run.record();
    steps(&mut run, 20);
    run.save_slot("one").unwrap();
    steps(&mut run, 25);
    let (poses, hash) = (animators(&mut run), run.world_hash().unwrap());
    let recording = run.take_recording().unwrap();
    run.load_slot("one").unwrap();
    steps(&mut run, 25);
    assert_eq!(animators(&mut run), poses, "after the restore");
    assert_eq!(run.world_hash().unwrap(), hash);
    let mut replayed = run_project(folder.path(), |_| {}).unwrap();
    replayed.replay(&recording).unwrap();
    steps(&mut replayed, 45);
    assert_eq!(animators(&mut replayed), poses, "after the replay");
    assert_eq!(replayed.world_hash().unwrap(), hash);
}

#[test]
fn animator_without_skeleton_is_a_coded_error() {
    let entities = [
        animated(
            "ent_empty1",
            "",
            "Walk",
            "speed: 1.0, time: 0.0, playing: true, looping: true",
        ),
        animated(
            "ent_plain1",
            "models/plain.gltf",
            "Walk",
            "speed: 1.0, time: 0.0, playing: true, looping: true",
        ),
        animated(
            "ent_noclip1",
            "models/rig.gltf",
            "Run",
            "speed: 1.0, time: 0.0, playing: true, looping: true",
        ),
        animated(
            "ent_hero1",
            "models/rig.gltf",
            "Walk",
            "speed: 1.0, time: 0.0, playing: true, looping: true",
        ),
    ]
    .concat();
    let folder = Folder::new(&entities);
    let mut run = run_project(folder.path(), |_| {}).unwrap();
    let lines = run.diagnostic_lines().unwrap();
    let line = |id: &str| {
        lines
            .iter()
            .find(|l| l.contains(id))
            .unwrap_or_else(|| panic!("no line for {id}: {lines:?}"))
            .clone()
    };
    assert!(line("ent_empty1").contains("ATL-ANIM-0007"), "{lines:?}");
    let plain = line("ent_plain1");
    assert!(
        plain.contains("ATL-ANIM-0007") && plain.contains("models/plain.gltf"),
        "{plain}"
    );
    let noclip = line("ent_noclip1");
    assert!(
        noclip.contains("ATL-ANIM-0008") && noclip.contains("Walk"),
        "{noclip}"
    );
    assert!(lines.iter().all(|l| l.starts_with("atlas run: warning: ")));
    steps(&mut run, 5);
    assert!(
        run.diagnostic_lines().unwrap().is_empty(),
        "a broken animator is reported once"
    );
    assert_eq!(animator(&mut run, "ent_empty1").pose_hash, 0);
    assert_eq!(animator(&mut run, "ent_noclip1").pose_hash, 0);
    assert_ne!(animator(&mut run, "ent_hero1").pose_hash, 0);
}

#[test]
fn a_clip_set_by_a_system_plays_from_the_next_tick() {
    let folder = Folder::new(&animated(
        "ent_hero1",
        "models/rig.gltf",
        "Walk",
        "speed: 1.0, time: 0.0, playing: true, looping: true",
    ));
    let mut run = run_project(folder.path(), |p| {
        p.add(System::new("director", |ctx| {
            let tick = ctx.world.tick();
            ctx.world.for_each::<(&mut Animator,)>(|_, (animator,)| {
                if tick == 3 {
                    animator.clip = "Wave".to_owned();
                    animator.time = 0.0;
                }
                if tick == 6 {
                    animator.clip = "Run".to_owned();
                }
            })
        }));
    })
    .unwrap();
    assert!(run.diagnostic_lines().unwrap().is_empty());
    steps(&mut run, 5);
    let hero = animator(&mut run, "ent_hero1");
    assert_eq!(hero.clip, "Wave");
    assert_eq!(hero.pose_hash, hash_at(&rig_clip("Wave"), hero.time));
    steps(&mut run, 5);
    let lines = run.diagnostic_lines().unwrap();
    assert_eq!(
        lines.iter().filter(|l| l.contains("ATL-ANIM-0008")).count(),
        1,
        "{lines:?}"
    );
}

/// The renderer mesh id of the skinned part of entity `id`.
fn skinned_mesh(run: &mut ProjectRun, id: &str) -> usize {
    let mut found = None;
    run.host
        .sim_mut()
        .world
        .for_each::<(&SceneId, &crate::Drawable)>(|_, (scene_id, drawable)| {
            if scene_id.0 == id {
                found = drawable.0.first().map(|p| p.mesh);
            }
        })
        .unwrap();
    found.unwrap()
}

#[test]
fn skinned_parts_draw_with_the_pose_palette() {
    let folder = Folder::new(&dancers());
    let mut run = run_project(folder.path(), |_| {}).unwrap();
    steps(&mut run, 5);
    let snapshot = run.extract();
    // Four animators: four copies of the rig's skinned mesh, each with its own palette.
    let ids: Vec<usize> = snapshot.skins.iter().map(|(mesh, _)| *mesh).collect();
    assert_eq!(ids.len(), 4, "{ids:?}");
    assert!(ids.windows(2).all(|w| w[0] < w[1]), "one id each, in order");
    let (meshes, _) = run.uploads();
    for (mesh, palette) in &snapshot.skins {
        assert!(meshes[*mesh].skin.is_some(), "mesh {mesh} is skinned");
        assert_eq!(palette.len(), 2, "the rig has two joints");
    }
    // The palette of ent_hero1 is its clip's pose at its time, through the rig's skeleton.
    let hero = animator(&mut run, "ent_hero1");
    let imported = GltfImporter::default()
        .import(RIG.as_bytes(), &ImportSettings::default())
        .unwrap();
    let Imported::Model(model) = imported else {
        unreachable!("the rig is a model")
    };
    let (skeleton, clip) =
        atlas_import::model_animation(&model, "models/rig.gltf", "Walk").unwrap();
    let mut pose = Pose::new(clip.bone_count());
    sample(&clip, hero.time as f32, &mut pose).unwrap();
    let (mut model_space, mut want) = (Vec::new(), Vec::new());
    atlas_anim::local_to_model(&skeleton, &pose, &mut model_space).unwrap();
    atlas_anim::skinning_palette(&skeleton, &model_space, &mut want).unwrap();
    let mesh = skinned_mesh(&mut run, "ent_hero1");
    let got = &snapshot.skins.iter().find(|(m, _)| *m == mesh).unwrap().1;
    assert_eq!(got, &want);
    // The walk moves the hip: the palette is not the bind pose.
    let moved = got[0]
        .iter()
        .zip(atlas_anim::IDENTITY_MATRIX)
        .any(|(a, b)| (a - b).abs() > 1e-6);
    assert!(moved, "{:?}", got[0]);
}
