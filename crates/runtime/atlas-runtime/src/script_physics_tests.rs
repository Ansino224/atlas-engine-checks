//! Physics calls from scripts (PH-15, L-physics-27): an `.as` and a Lua script push a body, set
//! its speed, hold a force while a key is down and ask what a ray or a shape hits; the run is
//! the same at 1 and 4 threads, in a replay and after a save is loaded; a body that cannot be
//! pushed, a hit that is not there and a number that is not finite fail the call with a code.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]
#![expect(
    clippy::float_cmp,
    reason = "the counts, flags and velocities compared are exact"
)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use atlas_ecs::Entity;
use atlas_math::Vec3;
use atlas_physics::BodyState;
use atlas_platform::{ButtonState, InputState, Key, PlatformEvent};
use atlas_script_as::{entity_id, GameValue};

use crate::project::{run_project, ProjectRun, SceneId};

/// A temporary project folder with a scene, settings and scripts, removed on drop.
struct Folder(PathBuf);

impl Folder {
    fn new(entities: &str, scripts: &[(&str, &str)]) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "atlas-runtime-script-physics-{}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("scenes")).unwrap();
        std::fs::create_dir_all(dir.join("scripts")).unwrap();
        std::fs::write(
            dir.join("project.atl"),
            "//! atlas project 1\n{ name: \"level\", engine_api: \"0.1..0.2\", trust: \"full\", \
             entry_scene: \"scenes/main.atl\", settings: \"settings.atl\" }\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("settings.atl"),
            "//! atlas settings 1\n{ collision: { layer_names: \"solid, glass, beam\" } }\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("scenes/main.atl"),
            format!("//! atlas scene 1\n{{\n  entities: [\n{entities}  ],\n}}\n"),
        )
        .unwrap();
        for (file, text) in scripts {
            std::fs::write(dir.join("scripts").join(file), text).unwrap();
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

/// An entity line with a box body on the layer `on` (empty: layer 0); `ccd` marks the body the
/// scripts act on.
fn body_on(id: &str, kind: &str, ccd: bool, at: [f64; 3], half: [f64; 3], on: &str) -> String {
    let [x, y, z] = at;
    let [hx, hy, hz] = half;
    format!(
        "    {{ id: \"{id}\", transform: {{ position: [{x:?}, {y:?}, {z:?}] }}, \
         RigidBody: {{ kind: \"{kind}\", ccd: {ccd} }}, \
         Collider: {{ shape: \"box\", half_extents: {{ x: {hx:?}, y: {hy:?}, z: {hz:?} }}, \
         radius: 0.0, half_height: 0.0, boxes: [], friction: 0.5, restitution: 0.0, \
         density: 1000.0 }}, \
         CollisionLayers: {{ layers: \"{on}\", mask: \"\", contact_events: false }} }},\n"
    )
}

fn body(id: &str, kind: &str, ccd: bool, at: [f64; 3], half: [f64; 3]) -> String {
    body_on(id, kind, ccd, at, half, "")
}

const FLOOR: [f64; 3] = [20.0, 0.5, 20.0];
const CUBE: [f64; 3] = [0.5, 0.5, 0.5];

/// A floor with its top at 0 and a crate of 1 m (1000 kg) with its centre at `at`.
fn crate_at(at: [f64; 3]) -> String {
    body("ent_floor", "static", false, [0.0, -0.5, 0.0], FLOOR)
        + &body("ent_crate", "dynamic", true, at, CUBE)
}

/// The same body of a tick in both languages, run for the marked body, with the number of its
/// calls in `seen`: `("push.as", ..)` and `("push.lua", ..)`.
fn both(as_body: &str, lua_body: &str) -> [(&'static str, String); 2] {
    [
        (
            "push.as",
            format!(
                "int seen = 0;\nvoid tick(const RigidBody& body) {{\n    if (!body.ccd) {{ return; }}\n    \
                 seen += 1;\n{as_body}\n}}\n"
            ),
        ),
        (
            "push.lua",
            format!(
                "access = {{ reads = {{ \"RigidBody\" }} }}\nseen = 0\nfunction tick(e)\n    \
                 if not e.RigidBody.ccd then return end\n    seen = seen + 1\n{lua_body}\nend\n"
            ),
        ),
    ]
}

fn start(folder: &Folder, threads: usize) -> ProjectRun {
    run_project(folder.path(), |p| {
        p.threads(threads);
    })
    .unwrap()
}

fn entity(run: &mut ProjectRun, id: &str) -> Entity {
    let mut found = None;
    let world = &mut run.host.sim_mut().world;
    world
        .for_each::<(&SceneId,)>(|entity, (scene_id,)| {
            if scene_id.0 == id {
                found = Some(entity);
            }
        })
        .unwrap();
    found.unwrap()
}

/// The state of the body of `id` after the last step.
fn state(run: &mut ProjectRun, id: &str) -> BodyState {
    let entity = entity(run, id);
    let physics = run.physics().unwrap();
    physics
        .backend()
        .body(physics.body_of(entity).unwrap())
        .unwrap()
}

fn value(run: &ProjectRun, name: &str) -> f64 {
    run.game_state()
        .and_then(|s| s.value(name))
        .map_or(0.0, GameValue::number)
}

/// Steps `ticks` ticks with the key W down in the ticks `held`.
fn play_held(run: &mut ProjectRun, ticks: u64, held: std::ops::Range<u64>) {
    let mut raw = InputState::default();
    for _ in 0..ticks {
        raw.begin_frame();
        let tick = run.ticks();
        for (at, state) in [
            (held.start, ButtonState::Pressed),
            (held.end, ButtonState::Released),
        ] {
            if tick == at && !held.is_empty() {
                raw.apply(&PlatformEvent::Key {
                    key: Key::Char('W'),
                    state,
                    repeat: false,
                });
            }
        }
        run.feed(&raw);
        run.step().unwrap();
    }
}

fn play(run: &mut ProjectRun, ticks: u64) {
    play_held(run, ticks, 0..0);
}

fn lines(run: &mut ProjectRun) -> String {
    run.diagnostic_lines().unwrap().join("\n")
}

#[test]
fn a_script_impulse_moves_the_body_the_same_at_1_and_4_threads() {
    let scripts = both(
        "    if (seen == 20) { add_impulse(2000, 0, 0); }",
        "    if seen == 20 then add_impulse(2000, 0, 0) end",
    );
    for (file, script) in &scripts {
        let folder = Folder::new(&crate_at([0.0, 10.0, 0.0]), &[(file, script)]);
        let mut one = start(&folder, 1);
        one.record();
        play(&mut one, 19);
        assert_eq!(state(&mut one, "ent_crate").linear_velocity.x, 0.0);
        play(&mut one, 1);
        // 2000 N s on 1000 kg, in the step of the tick that asked.
        let speed = state(&mut one, "ent_crate").linear_velocity.x;
        assert!((speed - 2.0).abs() < 1e-9, "{file}: {speed}");
        play(&mut one, 100);
        assert_eq!(lines(&mut one), "", "{file}");
        let (hash, report) = (one.physics_hash(), one.report().unwrap());
        let mut four = start(&folder, 4);
        play(&mut four, 120);
        assert_eq!(four.physics_hash(), hash, "{file}: 4 threads");
        assert_eq!(four.report().unwrap(), report, "{file}: 4 threads");
        let recording = one.take_recording().unwrap();
        let mut replayed = start(&folder, 4);
        replayed.replay(&recording).unwrap();
        play(&mut replayed, 120);
        assert_eq!(replayed.physics_hash(), hash, "{file}: the replay");
    }
}

#[test]
fn a_force_acts_while_its_key_is_held_and_replays_the_same() {
    let scripts = both(
        "    if (action_value(\"move_y\") > 0) { add_force(6000, 0, 0); }",
        "    if action_value(\"move_y\") > 0 then add_force(6000, 0, 0) end",
    );
    for (file, script) in &scripts {
        let folder = Folder::new(&crate_at([0.0, 100.0, 0.0]), &[(file, script)]);
        let mut run = start(&folder, 1);
        run.record();
        play_held(&mut run, 60, 10..40);
        // 30 ticks of 1/60 s of 6 kN on 1000 kg are 3 m/s; none after the key went up.
        let speed = state(&mut run, "ent_crate").linear_velocity.x;
        assert!((speed - 3.0).abs() < 1e-9, "{file}: {speed}");
        assert_eq!(lines(&mut run), "", "{file}");
        let hash = run.physics_hash();
        let recording = run.take_recording().unwrap();
        let mut replayed = start(&folder, 4);
        replayed.replay(&recording).unwrap();
        play(&mut replayed, 60);
        assert_eq!(replayed.physics_hash(), hash, "{file}: the replay");
    }
}

#[test]
fn a_script_sets_and_reads_both_velocities() {
    let scripts = both(
        "    if (seen == 1) { set_velocity(1, 2, 3); set_angular_velocity(0, 4, 0); }
    if (seen == 2) {
        value_set_number(\"x\", body_velocity(0));
        value_set_number(\"z\", body_velocity(2));
        value_set_number(\"spin\", body_angular_velocity(1));
        set_velocity(0, 0, 7);
    }",
        "    if seen == 1 then set_velocity(1, 2, 3) set_angular_velocity(0, 4, 0) end
    if seen == 2 then
        value_set_number(\"x\", body_velocity(0))
        value_set_number(\"z\", body_velocity(2))
        value_set_number(\"spin\", body_angular_velocity(1))
        set_velocity(0, 0, 7)
    end",
    );
    for (file, script) in &scripts {
        let folder = Folder::new(&crate_at([0.0, 50.0, 0.0]), &[(file, script)]);
        let mut run = start(&folder, 1);
        // The first tick's push waits for the body the same tick's step makes.
        play(&mut run, 1);
        assert_eq!(lines(&mut run), "", "{file}");
        let now = state(&mut run, "ent_crate");
        assert_eq!((now.linear_velocity.x, now.linear_velocity.z), (1.0, 3.0));
        play(&mut run, 1);
        assert_eq!((value(&run, "x"), value(&run, "z")), (1.0, 3.0), "{file}");
        assert!((value(&run, "spin") - 4.0).abs() < 1e-9, "{file}");
        let now = state(&mut run, "ent_crate");
        assert_eq!((now.linear_velocity.x, now.linear_velocity.z), (0.0, 7.0));
        assert!(
            (now.angular_velocity.y - 4.0).abs() < 1e-9,
            "{file}: a speed keeps the spin"
        );
    }
}

#[test]
fn a_script_ray_cast_sees_the_last_step() {
    let scripts = both(
        "    if (ray_cast(0, 1, 0, 0, 0, -3, 10, \"\")) {
        value_set_number(\"distance\", hit_distance());
        value_set_number(\"entity\", hit_entity());
        value_set_number(\"point\", hit_point(2));
        value_set_number(\"normal\", hit_normal(2));
    }",
        "    if ray_cast(0, 1, 0, 0, 0, -3, 10, \"\") then
        value_set_number(\"distance\", hit_distance())
        value_set_number(\"entity\", hit_entity())
        value_set_number(\"point\", hit_point(2))
        value_set_number(\"normal\", hit_normal(2))
    end",
    );
    for (file, script) in &scripts {
        let scene = crate_at([5.0, 0.5, 5.0])
            + &body(
                "ent_wall1",
                "kinematic",
                false,
                [0.0, 1.0, -4.0],
                [2.0, 1.0, 0.5],
            );
        let folder = Folder::new(&scene, &[(file, script)]);
        let mut run = start(&folder, 1);
        let wall = entity(&mut run, "ent_wall1");
        // No step was taken before the first tick: a cast hits nothing.
        play(&mut run, 1);
        assert_eq!(value(&run, "distance"), 0.0, "{file}");
        play(&mut run, 1);
        assert!(
            (value(&run, "distance") - 3.5).abs() < 1e-9,
            "{file}: {}",
            value(&run, "distance")
        );
        assert_eq!(value(&run, "entity"), entity_id(wall) as f64, "{file}");
        assert!((value(&run, "point") + 3.5).abs() < 1e-9, "{file}");
        assert!((value(&run, "normal") - 1.0).abs() < 1e-9, "{file}");
        // The wall is moved between ticks: the next tick's script still sees the last step, the
        // one after it the new place.
        run.host
            .sim_mut()
            .world
            .get_mut::<atlas_scene::LocalTransform>(wall)
            .unwrap()
            .0
            .translation
            .z = -6.0;
        play(&mut run, 1);
        assert!((value(&run, "distance") - 3.5).abs() < 1e-9, "{file}");
        play(&mut run, 1);
        assert!(
            (value(&run, "distance") - 5.5).abs() < 1e-9,
            "{file}: {}",
            value(&run, "distance")
        );
        assert_eq!(lines(&mut run), "", "{file}");
    }
}

#[test]
fn a_cast_leaves_out_the_own_body_and_the_other_layers() {
    let cases = [
        // From inside the crate's own collider, down to the floor.
        ("ray_cast(0, 3, 0, 0, -1, 0, 10, \"\")", 3.0, "ent_floor"),
        ("ray_cast(0, 3, 0, 0, 0, -1, 10, \"\")", 1.9, "ent_pane1"),
        (
            "ray_cast(0, 3, 0, 0, 0, -1, 10, \"solid\")",
            4.5,
            "ent_wall1",
        ),
        (
            "ray_cast(0, 3, 0, 0, 0, -1, 10, \"glass, solid\")",
            1.9,
            "ent_pane1",
        ),
        ("ray_cast(0, 3, 0, 0, 0, -1, 10, \"0\")", 4.5, "ent_wall1"),
        (
            "sphere_cast(0.25, 0, 3, 0, 0, 0, -2, 10, \"solid\")",
            4.25,
            "ent_wall1",
        ),
        (
            "box_cast(0.5, 0.5, 1, 0, 3, 0, 0, 0, -1, 10, \"solid\")",
            3.5,
            "ent_wall1",
        ),
        (
            "capsule_cast(0.5, 0.25, 0, 3, 0, 0, -1, 0, 10, \"\")",
            2.25,
            "ent_floor",
        ),
    ];
    let scene = body("ent_floor", "static", false, [0.0, -0.5, 0.0], FLOOR)
        + &body_on("ent_crate", "dynamic", true, [0.0, 3.0, 0.0], CUBE, "beam")
        + &body_on(
            "ent_pane1",
            "static",
            false,
            [0.0, 3.0, -2.0],
            [2.0, 2.0, 0.1],
            "glass",
        )
        + &body(
            "ent_wall1",
            "static",
            false,
            [0.0, 3.0, -5.0],
            [2.0, 2.0, 0.5],
        );
    for (cast, distance, id) in cases {
        let scripts = both(
            &format!(
                "    if (seen == 2 && {cast}) {{ value_set_number(\"d\", hit_distance()); \
                 value_set_number(\"e\", hit_entity()); }}"
            ),
            &format!(
                "    if seen == 2 and {cast} then value_set_number(\"d\", hit_distance()) \
                 value_set_number(\"e\", hit_entity()) end"
            ),
        );
        for (file, script) in &scripts {
            let folder = Folder::new(&scene, &[(file, script)]);
            let mut run = start(&folder, 1);
            play(&mut run, 2);
            assert_eq!(lines(&mut run), "", "{file}: {cast}");
            let found = value(&run, "d");
            assert!((found - distance).abs() < 1e-6, "{file}: {cast}: {found}");
            let id = entity_id(entity(&mut run, id)) as f64;
            assert_eq!(value(&run, "e"), id, "{file}: {cast}");
        }
    }
}

#[test]
fn a_body_call_without_a_body_is_a_script_error() {
    let scene = "    { id: \"ent_empty\", transform: { position: [0.0, 3.0, 0.0] } },\n".to_owned()
        + &crate_at([0.0, 10.0, 0.0])
        + &body("ent_lift1", "kinematic", false, [5.0, 3.0, 0.0], CUBE)
        + "    { id: \"ent_walker\", transform: { position: [8.0, 0.92, 0.0] }, \
           CharacterController: { radius: 0.3, half_height: 0.6, skin: 0.02, max_step: 0.35, \
           max_slope: 45.0, snap: 0.3, speed: 2.0, jump_speed: 5.0, gravity: 9.81, \
           up: { x: 0.0, y: 1.0, z: 0.0 } } },\n";
    for (file, script) in [
        (
            "all.as",
            "void tick(const LocalTransform& t) { add_impulse(0, 1, 0); }\n",
        ),
        (
            "all.lua",
            "access = { reads = { \"LocalTransform\" } }\nfunction tick(e) add_impulse(0, 1, 0) end\n",
        ),
    ] {
        let folder = Folder::new(&scene, &[(file, script)]);
        let mut run = start(&folder, 1);
        play(&mut run, 3);
        let text = lines(&mut run);
        for (id, why) in [
            ("ent_empty", "has no physics body"),
            ("ent_floor", "static"),
            ("ent_lift1", "kinematic"),
            ("ent_walker", "a character"),
        ] {
            assert!(
                text.lines()
                    .any(|l| l.contains("ATL-SCR-0015") && l.contains(id) && l.contains(why)),
                "{file}: {id} {why}: {text}"
            );
        }
        assert!(!text.contains("ent_crate"), "{file}: {text}");
        assert!(run.physics().is_some(), "{file}: the run goes on");
    }
}

#[test]
fn a_call_that_fails_pushes_nothing_and_the_world_stays_sound() {
    for (as_call, lua_call) in [
        // Past the number range the solver froze the body without a word, or panicked.
        ("add_impulse(1.0e51, 0, 0);", "add_impulse(1.0e51, 0, 0)"),
        (
            "sphere_cast(1.0e200, 0, 5, 0, 1, 0, 0, 9, \"\");",
            "sphere_cast(1.0e200, 0, 5, 0, 1, 0, 0, 9, \"\")",
        ),
        (
            "double n = 0; add_impulse(0, n / n, 0);",
            "add_impulse(0, 0 / 0, 0)",
        ),
        (
            "double n = 0; add_force(1 / n, 0, 0);",
            "add_force(1 / 0, 0, 0)",
        ),
        (
            "double n = 0; set_velocity(-1 / n, 0, 0);",
            "set_velocity(-1 / 0, 0, 0)",
        ),
        (
            "ray_cast(0, 0, 0, 0, 0, 0, 5, \"\");",
            "ray_cast(0, 0, 0, 0, 0, 0, 5, \"\")",
        ),
        (
            "ray_cast(0, 0, 0, 1, 0, 0, -5, \"\");",
            "ray_cast(0, 0, 0, 1, 0, 0, -5, \"\")",
        ),
        (
            "sphere_cast(0, 0, 0, 0, 1, 0, 0, 5, \"\");",
            "sphere_cast(0, 0, 0, 0, 1, 0, 0, 5, \"\")",
        ),
    ] {
        let scripts = both(
            &format!("    if (seen == 3) {{ add_impulse(5000, 0, 0); {as_call} }}"),
            &format!("    if seen == 3 then add_impulse(5000, 0, 0) {lua_call} end"),
        );
        for (file, script) in &scripts {
            let folder = Folder::new(&crate_at([0.0, 10.0, 0.0]), &[(file, script)]);
            let mut run = start(&folder, 1);
            play(&mut run, 4);
            let text = lines(&mut run);
            assert!(text.contains("ATL-SCR-0014"), "{file}: {as_call}: {text}");
            let now = state(&mut run, "ent_crate");
            assert_eq!(now.linear_velocity.x, 0.0, "{file}: {as_call}");
        }
    }
}

#[test]
fn an_unknown_layer_and_a_hit_that_is_not_there_are_coded() {
    for (as_call, lua_call, code) in [
        (
            "ray_cast(0, 5, 0, 0, -1, 0, 9, \"nowhere\");",
            "ray_cast(0, 5, 0, 0, -1, 0, 9, \"nowhere\")",
            "ATL-PHYS-0006",
        ),
        (
            "double d = hit_distance();",
            "hit_distance()",
            "ATL-SCR-0016",
        ),
        (
            "ray_cast(0, 50, 0, 0, 1, 0, 9, \"\"); double d = hit_point(0);",
            "ray_cast(0, 50, 0, 0, 1, 0, 9, \"\") hit_point(0)",
            "ATL-SCR-0016",
        ),
    ] {
        let scripts = both(
            &format!("    if (seen == 2) {{ {as_call} }}"),
            &format!("    if seen == 2 then {lua_call} end"),
        );
        for (file, script) in &scripts {
            let folder = Folder::new(&crate_at([0.0, 10.0, 0.0]), &[(file, script)]);
            let mut run = start(&folder, 1);
            play(&mut run, 3);
            let text = lines(&mut run);
            assert!(text.contains(code), "{file}: {as_call}: {text}");
        }
    }
}

/// The largest numbers a script may give leave every other body sound.
#[test]
fn the_largest_numbers_leave_the_other_bodies_sound() {
    let scripts = both(
        "    if (seen == 2) { value_set_bool(\"far\", teleport(1.0e300, 0, 0)); }
    if (seen == 4) {
        value_set_bool(\"hit\", ray_cast(4, 0.5, 8, 1.0e300, 0, 0, 1.0e308, \"\"));
        value_set_bool(\"big\", sphere_cast(1.0e50, 0, 5, 0, 0, 1.0e-300, 0, 1.0e308, \"\"));
        set_velocity(1.0e50, 0, 0); add_impulse(1.0e50, 0, 0); add_force(1.0e50, -1.0e50, 0);
        set_angular_velocity(0, 1, 0);
    }",
        "    if seen == 2 then value_set_bool(\"far\", teleport(1.0e300, 0, 0)) end
    if seen == 4 then
        value_set_bool(\"hit\", ray_cast(4, 0.5, 8, 1.0e300, 0, 0, 1.0e308, \"\"))
        value_set_bool(\"big\", sphere_cast(1.0e50, 0, 5, 0, 0, 1.0e-300, 0, 1.0e308, \"\"))
        set_velocity(1.0e50, 0, 0) add_impulse(1.0e50, 0, 0) add_force(1.0e50, -1.0e50, 0)
        set_angular_velocity(0, 1, 0)
    end",
    );
    for (file, script) in &scripts {
        let scene = crate_at([0.0, 10.0, 0.0])
            + &body("ent_other", "dynamic", false, [8.0, 0.5, 8.0], CUBE);
        let folder = Folder::new(&scene, &[(file, script)]);
        let mut run = start(&folder, 1);
        play(&mut run, 60);
        assert_eq!(lines(&mut run), "", "{file}");
        let thrown = state(&mut run, "ent_crate");
        assert!(
            thrown.position.is_finite() && thrown.position.x > 100.0,
            "{file}: {thrown:?}"
        );
        let other = state(&mut run, "ent_other");
        assert!(
            (other.position - Vec3::new(8.0, 0.5, 8.0)).length() < 0.01,
            "{file}: {other:?}"
        );
        let read = |name: &str| {
            run.game_state()
                .and_then(|s| s.value(name))
                .map(GameValue::flag)
        };
        assert_eq!(read("hit"), Some(true), "{file}");
        assert_eq!(read("big"), Some(true), "{file}");
    }
}

#[test]
fn a_push_wakes_a_sleeping_body() {
    let scripts = both(
        "    if (seen == 300) { add_impulse(0, 5000, 0); }",
        "    if seen == 300 then add_impulse(0, 5000, 0) end",
    );
    for (file, script) in &scripts {
        let folder = Folder::new(&crate_at([0.0, 0.5, 0.0]), &[(file, script)]);
        let mut run = start(&folder, 1);
        play(&mut run, 299);
        assert!(state(&mut run, "ent_crate").sleeping, "{file}");
        play(&mut run, 10);
        let now = state(&mut run, "ent_crate");
        assert!(!now.sleeping && now.position.y > 1.0, "{file}: {now:?}");
    }
}

/// A hit lasts until the end of the call: the next entity of the same tick does not read it.
#[test]
fn a_hit_is_not_read_by_the_next_entity() {
    for (file, script) in [
        (
            "hit.as",
            "int seen = 0;
void tick(const RigidBody& b) {
    if (!b.ccd) { seen += 1; }
    if (seen == 2) {
        if (!b.ccd) { ray_cast(0, 1, 0, 0, 1, 0, 20, \"\"); value_set_number(\"d\", hit_distance()); }
        else { double d = hit_distance(); }
    }
}\n",
        ),
        (
            "hit.lua",
            "access = { reads = { \"RigidBody\" } }
local seen = 0
function tick(e)
    if not e.RigidBody.ccd then seen = seen + 1 end
    if seen == 2 then
        if not e.RigidBody.ccd then
            ray_cast(0, 1, 0, 0, 1, 0, 20, \"\") value_set_number(\"d\", hit_distance())
        else hit_distance() end
    end
end\n",
        ),
    ] {
        // The floor runs first and hits the crate; the crate reads without a cast of its own.
        let folder = Folder::new(&crate_at([0.0, 10.0, 0.0]), &[(file, script)]);
        let mut run = start(&folder, 1);
        play(&mut run, 2);
        assert!(value(&run, "d") > 8.0, "{file}");
        let text = lines(&mut run);
        assert!(
            text.contains("ATL-SCR-0016") && text.contains("ent_crate"),
            "{file}: {text}"
        );
    }
}

#[test]
fn calls_on_one_body_apply_in_system_then_call_order() {
    let set = "void tick(const RigidBody& b) { if (b.ccd) { set_velocity(3, 0, 0); } }\n";
    let add = "void tick(const RigidBody& b) { if (b.ccd) { add_impulse(2000, 0, 0); } }\n";
    let jump = "void tick(const RigidBody& b) { if (b.ccd) { teleport(1, 40, 0); \
                set_velocity(0, 0, 6); teleport_rotated(2, 40, 0, 0, 0, 0, 1); \
                add_impulse(0, 0, 4000); } }\n";
    for (first, second, speed) in [(set, add, 5.0), (add, set, 3.0)] {
        let folder = Folder::new(
            &crate_at([0.0, 50.0, 0.0]),
            &[("a.as", first), ("b.as", second)],
        );
        let mut hashes = Vec::new();
        for threads in [1, 4] {
            let mut run = start(&folder, threads);
            play(&mut run, 2);
            let now = state(&mut run, "ent_crate").linear_velocity.x;
            assert!((now - speed).abs() < 1e-9, "{threads} threads: {now}");
            play(&mut run, 30);
            hashes.push(run.physics_hash());
        }
        assert_eq!(hashes[0], hashes[1], "1 and 4 threads");
    }
    // A teleport clears what was asked for before it and keeps what comes after it.
    let folder = Folder::new(&crate_at([0.0, 50.0, 0.0]), &[("a.as", jump)]);
    let mut run = start(&folder, 1);
    play(&mut run, 3);
    let now = state(&mut run, "ent_crate");
    assert!((now.linear_velocity.z - 4.0).abs() < 1e-9, "{now:?}");
    assert!((now.position.x - 2.0).abs() < 1e-9, "{now:?}");
}

#[test]
fn lua_and_angelscript_calls_give_the_same_world() {
    // A crate that hovers: the lower it is over the floor, the harder it is pushed up.
    let scripts = hover();
    let mut hashes = Vec::new();
    for (file, script) in &scripts {
        let folder = Folder::new(&crate_at([0.0, 4.0, 0.0]), &[(file, script)]);
        let mut run = start(&folder, 1);
        play(&mut run, 240);
        let now = state(&mut run, "ent_crate");
        assert!(now.position.y > 1.0, "{file}: it hovers: {now:?}");
        assert_eq!(lines(&mut run), "", "{file}");
        hashes.push(run.physics_hash().unwrap());
    }
    assert_eq!(hashes[0], hashes[1], "the same physics in both languages");
}

/// A script without module state: a ray down, and a force that grows as the floor is nearer.
fn hover() -> [(&'static str, String); 2] {
    [
        (
            "hover.as",
            "void tick(const RigidBody& body, const LocalTransform& t) {
    if (body.ccd && ray_cast(t.translation.x, t.translation.y, t.translation.z, 0, -1, 0, 3, \"\")) {
        add_force(0, (3 - hit_distance()) * 20000 - body_velocity(1) * 3000, 0);
    }
}\n"
                .to_owned(),
        ),
        (
            "hover.lua",
            "access = { reads = { \"RigidBody\", \"LocalTransform\" } }
function tick(e)
    local t = e.LocalTransform.translation
    if e.RigidBody.ccd and ray_cast(t.x, t.y, t.z, 0, -1, 0, 3, \"\") then
        add_force(0, (3 - hit_distance()) * 20000 - body_velocity(1) * 3000, 0)
    end
end\n"
                .to_owned(),
        ),
    ]
}

/// The requests are part of the tick that made them: between two ticks none waits, so a saved
/// or restored run goes on the same.
#[test]
fn a_restored_physics_state_goes_on_the_same() {
    for (file, script) in &hover() {
        let folder = Folder::new(&crate_at([0.0, 4.0, 0.0]), &[(file, script)]);
        let mut run = start(&folder, 1);
        play(&mut run, 50);
        let save = run.save_physics().unwrap().unwrap();
        play(&mut run, 50);
        let hash = run.physics_hash();
        run.restore_physics(&save).unwrap();
        play(&mut run, 50);
        assert_eq!(run.physics_hash(), hash, "{file}");
    }
}

#[cfg(feature = "saves")]
#[test]
fn a_loaded_save_goes_on_the_same() {
    for (file, script) in &hover() {
        let folder = Folder::new(&crate_at([0.0, 4.0, 0.0]), &[(file, script)]);
        let mut kept = start(&folder, 1);
        play(&mut kept, 50);
        kept.save_slot("middle").unwrap();
        play(&mut kept, 50);
        let mut loaded = start(&folder, 4);
        loaded.load_slot("middle").unwrap();
        play(&mut loaded, 50);
        let (a, b) = (
            state(&mut kept, "ent_crate"),
            state(&mut loaded, "ent_crate"),
        );
        assert_eq!(a, b, "{file}");
        // At rest over the floor, not in free fall for a tick after the load.
        assert_eq!(lines(&mut loaded), "", "{file}");
    }
}

#[test]
fn a_push_while_the_game_is_paused_is_refused() {
    let as_text = "void tick(const RigidBody& b) { if (b.ccd) { pause_game(true); } }
void tick_paused(const RigidBody& b) { if (b.ccd) { add_impulse(1000, 0, 0); } }\n";
    let lua_text = "access = { reads = { \"RigidBody\" } }
function tick(e) if e.RigidBody.ccd then pause_game(true) end end
function tick_paused(e) if e.RigidBody.ccd then add_impulse(1000, 0, 0) end end\n";
    for (file, script) in [("pause.as", as_text), ("pause.lua", lua_text)] {
        let folder = Folder::new(&crate_at([0.0, 9.0, 0.0]), &[(file, script)]);
        let mut run = start(&folder, 1);
        play(&mut run, 5);
        let text = lines(&mut run);
        assert!(
            text.contains("ATL-SCR-0015") && text.contains("paused"),
            "{file}: {text}"
        );
        assert_eq!(state(&mut run, "ent_crate").linear_velocity.x, 0.0);
    }
}
