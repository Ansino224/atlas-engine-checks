//! Saves in a project run: a run saves its world to a slot and loads it back with the same
//! hash, derived data rebuilt (world matrices, physics bodies), from Rust, from systems, from
//! `.as` scripts and from Lua scripts.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]
#![expect(
    clippy::float_cmp,
    reason = "the places are exact sums of whole numbers"
)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use atlas_sim::System;

use crate::project::{run_project, ProjectRun};
use crate::saves::SaveRequests;
use atlas_scene::LocalTransform;

/// A temporary project folder, removed on drop.
struct Folder(PathBuf);

impl Folder {
    fn new(entities: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("atlas-runtime-saves-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("scripts")).unwrap();
        std::fs::create_dir_all(dir.join("scenes")).unwrap();
        std::fs::write(
            dir.join("project.atl"),
            "//! atlas project 1\n{ name: \"keeper\", id: \"keeper-1\", engine_api: \"0.1..0.2\", trust: \"full\", \
             entry_scene: \"scenes/main.atl\", settings: \"settings.atl\" }\n",
        )
        .unwrap();
        std::fs::write(dir.join("settings.atl"), "//! atlas settings 1\n{}\n").unwrap();
        let scene = format!("//! atlas scene 1\n{{\n  entities: [\n{entities}  ],\n}}\n");
        std::fs::write(dir.join("scenes/main.atl"), scene).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn script(&self, file: &str, text: &str) {
        std::fs::write(self.0.join("scripts").join(file), text).unwrap();
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const TWO: &str = "    { id: \"ent_parent\", transform: { position: [0.0, 1.0, 0.0] }, \
                   Look: { r: 1.0, g: 0.0, b: 0.0 } },\n    \
                   { id: \"ent_child\", transform: { position: [0.0, 0.0, 2.0] } },\n";

/// A parent and a child (the relation is saved by reference).
fn family() -> Folder {
    Folder::new(&format!(
        "{TWO}  ],\n  relations: [\n    {{ kind: \"parent\", from: \"ent_child\", to: \"ent_parent\" }},\n"
    ))
}

/// Moves every transform one metre along x each tick.
fn mover() -> System {
    System::new("mover", |ctx| {
        ctx.world
            .for_each::<(&mut LocalTransform,)>(|_, (local,)| local.0.translation.x += 1.0)
    })
}

fn x_of(run: &mut ProjectRun, id: &str) -> f64 {
    let places = run.places().unwrap();
    places.iter().find(|(i, _)| i == id).unwrap().1[0]
}

/// How many entities draw something.
fn drawn(run: &mut ProjectRun) -> usize {
    let mut count = 0;
    run.host
        .sim_mut()
        .world
        .for_each::<(&crate::Drawable,)>(|_, _| count += 1)
        .unwrap();
    count
}

fn slots(run: &ProjectRun) -> Vec<String> {
    run.save_slots()
        .unwrap()
        .into_iter()
        .map(|s| s.slot)
        .collect()
}

#[test]
fn a_run_loads_the_world_it_saved_with_the_same_hash() {
    let folder = family();
    let mut run = run_project(folder.path(), |p| {
        p.add(mover());
    })
    .unwrap();
    for _ in 0..3 {
        run.step().unwrap();
    }
    let hash = run.world_hash().unwrap();
    let places = run.places().unwrap();
    run.save_slot("one").unwrap();
    assert!(folder.path().join(".atlas/saves/one.atlsave").is_file());
    for _ in 0..4 {
        run.step().unwrap();
    }
    assert_ne!(run.world_hash().unwrap(), hash);
    run.load_slot("one").unwrap();
    assert_eq!(
        run.world_hash().unwrap(),
        hash,
        "the loaded world is the saved one"
    );
    assert_eq!(drawn(&mut run), 1, "the parent still draws its look");
    assert_eq!(
        run.places().unwrap(),
        places,
        "world matrices are rebuilt at once"
    );
    // The child still follows its parent: the relation came back with the right entity.
    run.step().unwrap();
    assert_eq!(x_of(&mut run, "ent_parent"), 4.0);
    assert_eq!(x_of(&mut run, "ent_child"), 8.0);
    assert_eq!(slots(&run), ["one"]);
    assert!(run.delete_slot("one").unwrap());
    let error = run.load_slot("one").unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-SAVE-0007");
}

#[test]
fn a_system_asks_for_saves_and_loads_through_the_resource() {
    let folder = Folder::new(TWO);
    let mut runs = 0_u32;
    let mut run = run_project(folder.path(), |p| {
        p.add(mover());
        p.add(System::new("keeper", move |ctx| {
            runs += 1;
            let requests = ctx.resources.get_mut::<SaveRequests>().unwrap();
            match runs {
                1 => requests.save("auto"),
                3 => requests.load("auto"),
                4 => requests.load("missing"),
                _ => {}
            }
            Ok(())
        }));
    })
    .unwrap();
    run.step().unwrap();
    assert_eq!(x_of(&mut run, "ent_parent"), 1.0);
    run.step().unwrap();
    run.step().unwrap();
    assert_eq!(
        x_of(&mut run, "ent_parent"),
        1.0,
        "loaded at the end of the third tick"
    );
    run.step().unwrap();
    let lines = run.diagnostic_lines().unwrap();
    assert!(
        lines.iter().any(|l| l.contains("ATL-SAVE-0007")),
        "{lines:?}"
    );
}

#[test]
fn physics_bodies_are_rebuilt_after_load() {
    let floor = "    { id: \"ent_floor\", transform: { position: [0.0, -0.5, 0.0] }, \
                 RigidBody: { kind: \"static\", ccd: false }, Collider: { shape: \"box\", \
                 half_extents: { x: 20.0, y: 0.5, z: 20.0 }, radius: 0.0, half_height: 0.0, \
                 boxes: [], friction: 0.5, restitution: 0.0, density: 1000.0 } },\n";
    let falling = "    { id: \"ent_crate1\", transform: { position: [0.0, 6.0, 0.0] }, \
                   RigidBody: { kind: \"dynamic\", ccd: false }, Collider: { shape: \"box\", \
                   half_extents: { x: 0.5, y: 0.5, z: 0.5 }, radius: 0.0, half_height: 0.0, \
                   boxes: [], friction: 0.5, restitution: 0.0, density: 1000.0 } },\n";
    let folder = Folder::new(&format!("{floor}{falling}"));
    let mut run = run_project(folder.path(), |_| {}).unwrap();
    for _ in 0..10 {
        run.step().unwrap();
    }
    let height = |run: &mut ProjectRun| run.places().unwrap()[0].1[1];
    let saved = height(&mut run);
    assert!(saved < 6.0, "it fell: {saved}");
    run.save_slot("one").unwrap();
    for _ in 0..20 {
        run.step().unwrap();
    }
    assert!(height(&mut run) < saved - 0.5);
    run.load_slot("one").unwrap();
    assert_eq!(height(&mut run), saved);
    let physics = run.physics().unwrap();
    assert_eq!(
        physics.bodies(),
        2,
        "the floor and the box have bodies again"
    );
    let world = &run.host.sim().world;
    let mut checked = 0;
    for entity in world.iter_entities() {
        let Some(body) = physics.body_of(entity) else {
            continue;
        };
        let pose = physics.backend().body(body).unwrap();
        let local = world.get::<LocalTransform>(entity).unwrap();
        assert_eq!(
            pose.position, local.0.translation,
            "the body starts at the saved pose"
        );
        checked += 1;
    }
    assert_eq!(checked, 2);
    // It falls on from the saved height, not from where it was before the load.
    run.step().unwrap();
    let after = height(&mut run);
    assert!(
        after < saved && after > saved - 0.5,
        "{after} after {saved}"
    );
}

#[test]
fn script_saves_and_loads_a_slot() {
    let folder = Folder::new(TWO);
    folder.script(
        "saver.as",
        "int runs = 0;
void tick() {
    runs += 1;
    if (runs == 2) { save_slot(\"one\"); }
    if (runs == 5 && slot_exists(\"one\")) { save_slot(\"two\"); load_slot(\"one\"); }
    // The load gave `runs` back too: this is the tick after the save again.
    if (runs == 3 && slot_exists(\"two\")) { delete_slot(\"one\"); }
}
",
    );
    let mut run = run_project(folder.path(), |p| {
        p.add(mover());
    })
    .unwrap();
    for _ in 0..4 {
        run.step().unwrap();
    }
    assert_eq!(x_of(&mut run, "ent_parent"), 4.0);
    run.step().unwrap();
    assert_eq!(
        x_of(&mut run, "ent_parent"),
        2.0,
        "the slot saved after the second tick"
    );
    assert_eq!(slots(&run), ["one", "two"]);
    run.step().unwrap();
    assert_eq!(slots(&run), ["two"]);
    let lines = run.diagnostic_lines().unwrap();
    assert!(lines.is_empty(), "{lines:?}");
}

#[test]
fn lua_saves_and_loads_a_slot() {
    let folder = Folder::new(TWO);
    folder.script(
        "saver.lua",
        r#"access = {}
runs = 0
function tick(e)
    runs = runs + 1
    if runs == 2 then save_slot("one") end
    if runs == 5 and slot_exists("one") then save_slot("two") load_slot("one") end
    if runs == 3 and slot_exists("two") then delete_slot("one") end
end
"#,
    );
    let mut run = run_project(folder.path(), |p| {
        p.add(mover());
    })
    .unwrap();
    for _ in 0..5 {
        run.step().unwrap();
    }
    assert_eq!(x_of(&mut run, "ent_parent"), 2.0);
    assert_eq!(slots(&run), ["one", "two"]);
    run.step().unwrap();
    assert_eq!(slots(&run), ["two"]);
    assert_eq!(run.diagnostic_lines().unwrap(), Vec::<String>::new());
}

/// The diagnostic lines of `run` that name `code`.
fn lines_with(run: &mut ProjectRun, code: &str) -> Vec<String> {
    let lines = run.diagnostic_lines().unwrap();
    lines.into_iter().filter(|l| l.contains(code)).collect()
}

#[test]
fn a_script_load_of_an_empty_slot_says_false_and_the_run_goes_on() {
    let folder = Folder::new(TWO);
    // The answer of each call is written down as a slot: `said` when the load said true,
    // `refused` when it said false.
    folder.script(
        "loader.as",
        "int runs = 0;
void tick() {
    runs += 1;
    if (runs >= 2 && runs <= 4) {
        if (load_slot(\"never\")) { save_slot(\"said\"); } else { save_slot(\"refused\"); }
    }
}
",
    );
    let mut run = run_project(folder.path(), |p| {
        p.add(mover());
    })
    .unwrap();
    // As the Studio's Pause on error asks: a coded error would pause the run.
    run.errors().set(true);
    for _ in 0..6 {
        run.step().unwrap();
    }
    assert_eq!(slots(&run), ["refused"], "the call says false");
    assert_eq!(x_of(&mut run, "ent_parent"), 6.0, "every tick ran");
    let lines = lines_with(&mut run, "ATL-SAVE-0007");
    assert_eq!(lines.len(), 1, "the empty slot is logged once: {lines:?}");
    assert!(
        lines[0].contains("warning: "),
        "a load the script can test is a warning, not an error that pauses the run: {lines:?}"
    );
    assert!(run.errors().take().is_none(), "no error to pause on");
}

#[test]
fn a_lua_load_of_an_empty_slot_says_false() {
    let folder = Folder::new(TWO);
    folder.script(
        "loader.lua",
        r#"access = {}
function tick(e)
    if load_slot("never") then save_slot("said") else save_slot("refused") end
end
"#,
    );
    let mut run = run_project(folder.path(), |_| {}).unwrap();
    run.step().unwrap();
    run.step().unwrap();
    assert_eq!(slots(&run), ["refused"]);
    assert_eq!(lines_with(&mut run, "ATL-SAVE-0007").len(), 1);
}

#[test]
fn a_bad_slot_name_from_a_script_is_refused_by_the_call() {
    let folder = Folder::new(TWO);
    folder.script(
        "bad.lua",
        r#"access = {}
function tick(e)
    if save_slot("Bad Name") then save_slot("never") end
end
"#,
    );
    let mut run = run_project(folder.path(), |_| {}).unwrap();
    run.step().unwrap();
    assert!(slots(&run).is_empty());
}

/// The value `hash_world` gives over the components the run saves.
fn full_hash(run: &ProjectRun) -> u64 {
    let sim = run.host.sim();
    let saves = sim.resources.get::<crate::saves::SaveService>().unwrap();
    atlas_replay::hash_world(&sim.world, &saves.types)
}

/// Every second tick, the first entity goes to the place of the tick.
fn writer() -> System {
    System::new("writer", |ctx| {
        let first = ctx.world.iter_entities().min();
        if let Some(local) = first.and_then(|e| ctx.world.get_mut::<LocalTransform>(e)) {
            local.0.translation.x = f64::from(u32::try_from(ctx.tick).unwrap());
        }
        Ok(())
    })
    .every(2)
}

/// Every seventh tick, the last entity goes and two others come.
fn churner() -> System {
    System::new("churner", |ctx| {
        if let Some(last) = ctx.world.iter_entities().max() {
            ctx.commands.despawn(last);
        }
        ctx.commands.spawn((LocalTransform::default(),));
        ctx.commands.spawn((LocalTransform::default(),));
        Ok(())
    })
    .every(7)
}

#[test]
fn the_hash_of_a_run_equals_hash_world_through_spawns_despawns_and_a_rollback() {
    let folder = family();
    let mut run = run_project(folder.path(), |p| {
        p.add(writer());
        p.add(churner());
    })
    .unwrap();
    let mut hashes = Vec::new();
    let mut at_save = 0;
    for tick in 0..40 {
        run.step().unwrap();
        match tick {
            10 => {
                at_save = run.world_hash().unwrap();
                run.save_slot("back").unwrap();
            }
            20 => {
                run.load_slot("back").unwrap();
                assert_eq!(run.world_hash().unwrap(), at_save, "rolled back");
            }
            _ => {}
        }
        let hash = run.world_hash().unwrap();
        assert_eq!(hash, full_hash(&run), "tick {tick}");
        hashes.push(hash);
    }
    hashes.dedup();
    assert!(hashes.len() > 15, "{} states", hashes.len());
}

#[test]
fn a_run_hashes_only_the_chunks_that_changed() {
    let folder = family();
    let mut run = run_project(folder.path(), |_| {}).unwrap();
    run.step().unwrap();
    let world = &mut run.host.sim_mut().world;
    let one = world.spawn((LocalTransform::default(),)).unwrap();
    world.advance_tick();
    let hash = run.world_hash().unwrap();
    let chunks = run.hashes.stats().rehashed;
    assert!(chunks >= 2, "{chunks}");
    assert_eq!(run.world_hash().unwrap(), hash);
    let kept = run.hashes.stats();
    assert_eq!((kept.rehashed, kept.reused), (0, chunks));
    let world = &mut run.host.sim_mut().world;
    world
        .get_mut::<LocalTransform>(one)
        .unwrap()
        .0
        .translation
        .x = 4.0;
    assert_ne!(run.world_hash().unwrap(), hash);
    let written = run.hashes.stats();
    assert_eq!((written.rehashed, written.reused), (1, chunks - 1));
}

#[test]
fn a_large_run_hashes_and_saves_the_same_at_one_and_four_threads() {
    let folder = family();
    let run_of = |threads: usize, slot: &str| {
        let mut run = run_project(folder.path(), |p| {
            p.threads(threads);
            p.add(mover());
        })
        .unwrap();
        // Enough transforms that the hash uses the threads (`atlas_replay::hash_world_on`).
        let world = &mut run.host.sim_mut().world;
        world
            .spawn_bulk(vec![(LocalTransform::default(),); 40_000])
            .unwrap();
        let hashes: Vec<u64> = (0..3)
            .map(|_| {
                run.step().unwrap();
                run.world_hash().unwrap()
            })
            .collect();
        run.save_slot(slot).unwrap();
        let file = format!(".atlas/saves/{slot}.atlsave");
        let bytes = std::fs::read(folder.path().join(file)).unwrap();
        let saved = atlas_save::SaveFile::decode(slot, &bytes, u64::MAX).unwrap();
        let sections: Vec<_> = saved
            .header()
            .sections
            .iter()
            .map(|s| (s.name.clone(), saved.section(&s.name).map(<[u8]>::to_vec)))
            .collect();
        (run, hashes, sections)
    };
    let (_, one, saved_by_one) = run_of(1, "one");
    let (mut run, four, saved_by_four) = run_of(4, "four");
    assert_eq!(one, four);
    assert!(saved_by_one == saved_by_four, "the sections of the saves");
    run.step().unwrap();
    run.load_slot("one").unwrap();
    assert_eq!(run.world_hash().unwrap(), one[2]);
}

/// A component that changes through a shared reference, which no change tick tells.
#[cfg(debug_assertions)]
#[derive(Debug, Default)]
struct Gauge(AtomicU64);

#[cfg(debug_assertions)]
impl atlas_reflect::Reflect for Gauge {
    fn to_value(&self) -> atlas_reflect::Value {
        atlas_reflect::Value::UInt(self.0.load(Ordering::Relaxed))
    }

    fn apply(&mut self, value: &atlas_reflect::Value) -> atlas_core::Result<()> {
        self.0.get_mut().apply(value)
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

#[cfg(debug_assertions)]
impl atlas_reflect::Describe for Gauge {
    fn type_info() -> atlas_reflect::TypeInfo {
        atlas_reflect::TypeInfo::new("Gauge", Vec::new())
    }
}

#[test]
#[cfg(debug_assertions)]
fn a_debug_run_refuses_a_hash_that_missed_a_change() {
    let folder = family();
    let mut run = run_project(folder.path(), |p| {
        p.register::<Gauge>();
    })
    .unwrap();
    let mut gauge = Gauge::default();
    atlas_reflect::Reflect::apply(&mut gauge, &atlas_reflect::Value::UInt(3)).unwrap();
    assert_eq!(*gauge.0.get_mut(), 3);
    let world = &mut run.host.sim_mut().world;
    let gauge = world.spawn((gauge,)).unwrap();
    world.advance_tick();
    run.world_hash().unwrap();
    let world = &run.host.sim().world;
    world
        .get::<Gauge>(gauge)
        .unwrap()
        .0
        .store(7, Ordering::Relaxed);
    let error = run.world_hash().unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-CORE-0007");
    assert!(error.to_string().contains("change tick"), "{error}");
    assert_eq!(run.world_hash().unwrap(), full_hash(&run), "starts again");
}
