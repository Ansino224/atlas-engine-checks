//! A run that stays open keeps no memory and no handle per tick, spawn, sound, save, script
//! error or live reload (`atlas_memtrack_alloc::flat`). The long forms are ignored: the phase
//! close runs them.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::sync::atomic::{AtomicU32, Ordering};

use atlas_memtrack_alloc::{flat, flat_after};

use crate::live_tests::{
    hud, png, settle, watched, Folder, HUD_SCENE, MESH_SCENE, NODES, ONE_BODY,
};
use crate::project::{run_project, ProjectRun};

/// The ground, the ear and a pose that plays; the rest is spawned.
const LEVEL: &str = "//! atlas scene 1
{ entities: [
  { id: \"ent_ground\", transform: { position: [0.0, -0.5, 0.0] },
    RigidBody: { kind: \"static\", ccd: false },
    Collider: { shape: \"box\", half_extents: { x: 20.0, y: 0.5, z: 20.0 } } },
  { id: \"ent_camera\", transform: { position: [0.0, 1.0, 4.0] },
    Camera: { priority: 1, fov_y: 60.0, near: 0.1, far: 100.0, ortho_height: 0.0 },
    AudioListener: {} },
] }
";

/// Two bodies held by a joint, with a look, a model, a lamp and a pose, all under the first: a
/// despawn takes what is under the entity it names.
const THING: &str = "//! atlas prefab 1
{ entities: [
  { id: \"ent_basis\", transform: { position: [0.0, 1.0, 0.0] },
    RigidBody: { kind: \"dynamic\", ccd: false },
    Collider: { shape: \"box\", half_extents: { x: 0.2, y: 0.2, z: 0.2 } },
    Look: { r: 0.2, g: 0.4, b: 0.6, sx: 0.4, sy: 0.4, sz: 0.4 } },
  { id: \"ent_beads\", transform: { position: [0.0, 2.0, 0.0] },
    RigidBody: { kind: \"dynamic\", ccd: false },
    Collider: { shape: \"box\", half_extents: { x: 0.1, y: 0.1, z: 0.1 } },
    Joint: { kind: \"distance\", other: \"ent_basis\", length: 1.2 },
    Light: {} },
  { id: \"ent_dancer\", transform: { position: [2.0, 1.0, 0.0] },
    Mesh: { path: \"models/rig.gltf\", texture: \"\", color: [] },
    Animator: { skeleton: \"models/rig.gltf\", clip: \"Walk\", speed: 1.0, time: 0.0, playing: true, looping: true, pose_hash: 0 } },
], relations: [
  { kind: \"parent\", from: \"ent_beads\", to: \"ent_basis\" },
  { kind: \"parent\", from: \"ent_dancer\", to: \"ent_basis\" },
] }
";

/// Makes the prefab and its sound in one tick, looks at it in the next two, removes it.
const SPAWNER_AS: &str = "int n = 0;
int64 thing = -1;
void tick() {
    n++;
    if (n % 4 == 1) {
        thing = spawn(\"thing\", 0.0, 0.0, 0.0);
        sound_play_at(\"sounds/beep.wav\", 1.0, 0.0, 0.0);
        log_info(\"made\");
    }
    if (n % 4 == 2) { ray_cast(0.0, 9.0, 0.0, 0.0, -1.0, 0.0, 20.0, \"\"); }
    if (n % 4 == 0) { despawn(thing); }
    value_set_number(\"count\", n);
}
";

/// The same in Lua, with tables that point at each other, closures and texts of their own.
const SPAWNER_LUA: &str = "access = {}
n = 0
thing = -1
function tick()
    n = n + 1
    local a, b = {}, {}
    a.other, b.other = b, a
    a.call = function() return a.other, n end
    a.call()
    local text = \"n\" .. n
    if n % 4 == 1 then
        thing = spawn(\"thing\", 5.0, 0.0, 0.0)
        sound_play(\"sounds/beep.wav\")
        log_info(text)
    end
    if n % 4 == 0 then despawn(thing) end
    value_set_bool(\"odd\", n % 2 == 1)
end
";

const RIG: &[u8] = include_bytes!("../tests/data/rig.gltf");

/// The level with these scripts.
fn level(scripts: &[(&str, &str)]) -> Folder {
    let beep = crate::audio_tests::beep();
    let folder = Folder::new(
        LEVEL,
        &[
            ("prefabs/thing.atl", THING.as_bytes()),
            ("models/rig.gltf", RIG),
            ("sounds/beep.wav", &beep),
        ],
    );
    for (path, text) in scripts {
        folder.write(path, text.as_bytes());
    }
    folder
}

fn opened(folder: Folder) -> (ProjectRun, Folder) {
    (run_project(folder.path(), |_| {}).unwrap(), folder)
}

/// `n` ticks and what they said, as the loop of a run reads it.
fn ticks(run: &mut ProjectRun, n: usize) -> Vec<String> {
    let mut lines = Vec::new();
    for _ in 0..n {
        run.step().unwrap();
        lines = run.diagnostic_lines().unwrap();
    }
    lines
}

/// `n` ticks after which the Lua scripts collect their garbage, which otherwise comes and goes
/// in waves of hundreds of ticks.
#[cfg(feature = "lua")]
fn collected(run: &mut ProjectRun, n: usize) {
    crate::lua::COLLECT.store(true, Ordering::Relaxed);
    ticks(run, n);
    crate::lua::COLLECT.store(false, Ordering::Relaxed);
}

fn spawns(cycles: u32) {
    let scripts = [("scripts/a.as", SPAWNER_AS), ("scripts/b.lua", SPAWNER_LUA)];
    let measured = flat_after(
        cycles,
        || {
            let (mut run, folder) = opened(level(&scripts));
            let lines = ticks(&mut run, 4);
            let faults: Vec<_> = lines.iter().filter(|l| l.contains("ATL-")).collect();
            assert!(faults.is_empty(), "{faults:?}");
            assert_eq!(run.host().sim().world.len(), 2, "the things are gone");
            (run, folder)
        },
        |(run, _)| {
            ticks(run, 4);
        },
        |(run, _)| collected(run, 4),
    )
    .unwrap();
    println!("spawns: {measured}");
}

#[test]
fn what_a_script_makes_and_removes_leaves_nothing() {
    spawns(150);
}

#[test]
#[ignore = "minutes: run at the phase close"]
fn what_a_script_makes_and_removes_leaves_nothing_long() {
    spawns(10_000);
}

#[test]
fn a_script_that_fails_in_every_tick_leaves_nothing() {
    let scripts = [
        (
            "scripts/a.as",
            "int n = 0;\nvoid tick() { n++; int zero = n - n; value_set_number(\"x\", n / zero); }\n",
        ),
        (
            "scripts/b.lua",
            "access = {}\nn = 0\nfunction tick() n = n + 1 error(\"broken \" .. n) end\n",
        ),
        (
            "scripts/c.lua",
            "access = {}\nfunction tick() spawn(\"nothing\", 0.0, 0.0, 0.0) sound_play(\"sounds/none.wav\") end\n",
        ),
    ];
    let measured = flat_after(
        400,
        || opened(level(&scripts)),
        |(run, _)| {
            ticks(run, 1);
        },
        |(run, _)| collected(run, 1),
    )
    .unwrap();
    println!("script errors: {measured}");
}

#[test]
fn a_save_and_its_load_leave_nothing() {
    let scripts = [("scripts/a.as", SPAWNER_AS), ("scripts/b.lua", SPAWNER_LUA)];
    let measured = flat_after(
        60,
        || {
            let (mut run, folder) = opened(level(&scripts));
            ticks(&mut run, 2);
            (run, folder)
        },
        |(run, _)| {
            run.save_slot("one").unwrap();
            ticks(run, 3);
            run.load_slot("one").unwrap();
            ticks(run, 1);
        },
        |(run, _)| collected(run, 4),
    )
    .unwrap();
    println!("save and load: {measured}");
}

#[test]
fn a_whole_run_leaves_nothing_in_the_process() {
    let scripts = [("scripts/a.as", SPAWNER_AS), ("scripts/b.lua", SPAWNER_LUA)];
    let measured = flat(
        12,
        || level(&scripts),
        |folder| {
            let mut run = run_project(folder.path(), |_| {}).unwrap();
            ticks(&mut run, 6);
        },
    )
    .unwrap();
    println!("whole run: {measured}");
}

/// Writes another version of `path` in every cycle and runs until it is in.
fn reloads(
    name: &str,
    scene: &str,
    files: &[(&str, &[u8])],
    path: &str,
    text: impl Fn(u32) -> Vec<u8>,
) {
    let next = AtomicU32::new(0);
    let measured = flat(
        25,
        || {
            let folder = Folder::new(scene, files);
            (watched(&folder), folder, 0_u64)
        },
        |(run, folder, at)| {
            folder.write(path, &text(next.fetch_add(1, Ordering::Relaxed)));
            *at += 200;
            assert_eq!(settle(run, *at), 1, "the change was seen");
            ticks(run, 2);
        },
    )
    .unwrap();
    println!("reload of {name}: {measured}");
}

#[test]
fn a_reload_of_an_as_script_leaves_nothing() {
    let text = |n| {
        format!("int n = 0;\nvoid tick(LocalTransform& t) {{ n += {n}; t.translation.x = n; }}\n")
    };
    let first = text(7000).into_bytes();
    let files: &[(&str, &[u8])] = &[("scripts/step.as", &first)];
    reloads("as", ONE_BODY, files, "scripts/step.as", |n| {
        text(n).into_bytes()
    });
}

#[test]
fn a_reload_of_a_lua_script_leaves_nothing() {
    let text = |n| {
        format!(
            "access = {{ writes = {{ \"LocalTransform\" }} }}\nkept = {{}}\n\
             function tick(e) kept.n = {n} e.LocalTransform.translation.x = kept.n end\n"
        )
    };
    let first = text(7000).into_bytes();
    let files: &[(&str, &[u8])] = &[("scripts/step.lua", &first)];
    reloads("lua", ONE_BODY, files, "scripts/step.lua", |n| {
        text(n).into_bytes()
    });
}

#[test]
fn a_reload_of_a_script_that_is_wrong_leaves_nothing() {
    let first = b"void tick() {}\n";
    let files: &[(&str, &[u8])] = &[("scripts/step.as", first)];
    reloads("a wrong script", ONE_BODY, files, "scripts/step.as", |n| {
        format!("void tick() {{ missing{n}(); }}\n").into_bytes()
    });
}

#[test]
fn a_reload_of_a_screen_leaves_nothing() {
    let first = hud("x {}");
    let files: &[(&str, &[u8])] = &[("ui/hud.atl", &first)];
    reloads("a screen", HUD_SCENE, files, "ui/hud.atl", |n| {
        hud(&format!("{n} {{}}"))
    });
}

#[test]
fn a_reload_of_a_picture_leaves_nothing() {
    let first = png([255, 0, 0, 255]);
    let files: &[(&str, &[u8])] = &[("assets/nodes.gltf", NODES), ("assets/paint.png", &first)];
    reloads("a picture", MESH_SCENE, files, "assets/paint.png", |n| {
        png([(n % 251) as u8, (n / 251) as u8, 9, 255])
    });
}

#[test]
fn a_reload_of_a_model_leaves_nothing() {
    let first = png([255, 0, 0, 255]);
    let files: &[(&str, &[u8])] = &[("assets/nodes.gltf", NODES), ("assets/paint.png", &first)];
    reloads("a model", MESH_SCENE, files, "assets/nodes.gltf", |n| {
        // Space at the end of the document: another file, the same model.
        let mut model = NODES.to_vec();
        model.resize(NODES.len() + n as usize % 7 + 1, b' ');
        model
    });
}

#[test]
fn a_reload_of_a_surface_leaves_nothing() {
    let shader = |value: f64| {
        format!(
            "fn surface(input: SurfaceInput) -> SurfaceOutput {{\n    var out = \
             surface_defaults(input);\n    out.roughness = {value:.4};\n    return out;\n}}\n"
        )
        .into_bytes()
    };
    let scene = MESH_SCENE.replace(
        "texture: \"assets/paint.png\"",
        "material: \"assets/stone.material.atl\"",
    );
    let first = shader(0.5);
    let files: &[(&str, &[u8])] = &[
        ("assets/nodes.gltf", NODES),
        (
            "assets/stone.material.atl",
            b"//! atlas material 1\n{ type: \"assets/stone.material-type.atl\" }\n",
        ),
        (
            "assets/stone.material-type.atl",
            b"//! atlas material_type 1\n{ template: \"project::stone\" }\n",
        ),
        ("shaders/stone.wgsl", &first),
    ];
    reloads("a surface", &scene, files, "shaders/stone.wgsl", |n| {
        shader(f64::from(n) / 1000.0)
    });
}

/// The times of the ticks for `--stats`, each a little different.
#[test]
fn the_figures_of_a_long_run_leave_nothing() {
    let measured = flat(
        5000,
        || (crate::stats::TickStats::new(&[], true), 0_u64),
        |(stats, tick)| {
            *tick += 1;
            let took = std::time::Duration::from_nanos(4_000_000 + *tick * 997 % 700_000);
            stats.record(*tick, took, &atlas_profile::Trace::default());
        },
    )
    .unwrap();
    println!("figures of ticks: {measured}");
}
