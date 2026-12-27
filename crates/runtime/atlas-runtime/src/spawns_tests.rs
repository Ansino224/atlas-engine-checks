//! Tests of spawn and despawn of prefabs from native code (SPN-3): a spawn appears in the tick
//! that asked, its ids are derived from the prefab and a counter of the run, so they are the
//! same at any thread count, in a replay and after a load; a despawn takes the children; the
//! limit of a tick is kept. Written before the code.

#![expect(
    clippy::float_cmp,
    reason = "places are compared rounded to millimetres"
)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use atlas_ecs::{Entity, World};
use atlas_format::StableId;
use atlas_math::Vec3;
use atlas_reflect::reflect;
use atlas_scene::Parent;
use atlas_sim::System;

use super::{Place, Spawns, SPAWN_LIMIT};
use crate::project::{run_project, Project, ProjectRun, SceneId};

/// A temporary project folder with `files` (path, text) besides its manifest, removed on drop.
struct Folder(PathBuf);

impl Folder {
    fn new(scene: &str, files: &[(&str, &str)]) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("atlas-runtime-spawns-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let write = |relative: &str, text: &str| {
            let full = dir.join(relative);
            std::fs::create_dir_all(full.parent().unwrap()).unwrap();
            std::fs::write(full, text).unwrap();
        };
        write(
            "project.atl",
            "//! atlas project 1\n{ name: \"demo\", engine_api: \"0.1..0.2\", trust: \"full\", \
             entry_scene: \"scenes/main.atl\", settings: \"settings.atl\" }\n",
        );
        write("settings.atl", "//! atlas settings 1\n{}\n");
        write("scenes/main.atl", scene);
        for (path, text) in files {
            write(path, text);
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

/// Marks what a test spawns, with the tick that asked.
#[derive(Clone, Debug, Default, PartialEq)]
struct Made {
    tick: u64,
}
reflect!(Made { tick: u64 });

/// A lamp: a stand with a look, and a globe under it that lights.
const LAMP: &str = "//! atlas prefab 1
{
  entities: [
    { id: \"ent_stand\", transform: { position: [0.0, 0.5, 0.0] }, Made: { tick: 0 },
      Look: { r: 0.5, g: 0.5, b: 0.5, sx: 1.0, sy: 1.0, sz: 1.0 } },
    { id: \"ent_globe\", transform: { position: [0.0, 1.0, 0.0] },
      Light: { kind: \"point\", intensity: 100.0, range: 5.0 } },
  ],
  relations: [ { kind: \"parent\", from: \"ent_globe\", to: \"ent_stand\" } ],
}
";

/// A crate of one entity.
const CRATE: &str = "//! atlas prefab 1
{ entities: [ { id: \"ent_crate\", Made: { tick: 0 } } ] }
";

/// Three entities with no parent, one of them with a child.
const PARTS: &str = "//! atlas prefab 1
{
  entities: [
    { id: \"ent_frame\", Made: { tick: 0 } },
    { id: \"ent_wheel\", transform: { position: [1.0, 0.0, 0.0] } },
    { id: \"ent_tyres\" },
    { id: \"ent_glass\" },
  ],
  relations: [ { kind: \"parent\", from: \"ent_tyres\", to: \"ent_wheel\" } ],
}
";

/// The child is written before its parent, so the first entity is not a root.
const UPSIDE: &str = "//! atlas prefab 1
{
  entities: [ { id: \"ent_globe\" }, { id: \"ent_stand\" } ],
  relations: [ { kind: \"parent\", from: \"ent_globe\", to: \"ent_stand\" } ],
}
";

/// A scene of one entity.
const SCENE: &str = "//! atlas scene 1
{ entities: [ { id: \"ent_floor\", transform: { position: [0.0, -1.0, 0.0] } } ] }
";

/// The scene id a spawn of `prefab`, the `count`th of the run, gives its entity `id`.
fn spawned(prefab: &str, count: u64, id: &str) -> String {
    let id = StableId::parse(id).unwrap();
    StableId::derive(
        id.prefix(),
        format!("{prefab}/{count}/{}", id.as_str()).as_bytes(),
    )
    .unwrap()
    .as_str()
    .to_owned()
}

/// The entity whose scene id is `id`, if any.
fn find(run: &ProjectRun, id: &str) -> Option<Entity> {
    let world = &run.host().sim().world;
    world
        .iter_entities()
        .find(|e| world.get::<SceneId>(*e).is_some_and(|s| s.0 == id))
}

/// The place of `id` rounded to millimetres.
fn place(run: &mut ProjectRun, id: &str) -> [f64; 3] {
    let places = run.places().unwrap();
    let at = places
        .iter()
        .find(|(name, _)| name == id)
        .unwrap_or_else(|| panic!("no entity `{id}` in {places:?}"))
        .1;
    at.map(|v| (v * 1000.0).round() / 1000.0)
}

fn spawns<'a>(ctx: &'a mut atlas_sim::SimContext<'_>) -> &'a mut Spawns {
    ctx.resources
        .get_mut::<Spawns>()
        .expect("the run has prefabs")
}

fn run(folder: &Folder, setup: impl FnOnce(&mut Project)) -> ProjectRun {
    run_project(folder.path(), |p| {
        p.register::<Made>();
        setup(p);
    })
    .unwrap()
}

#[test]
fn a_spawn_appears_in_the_tick_that_asked() {
    let folder = Folder::new(SCENE, &[("prefabs/lamp.atl", LAMP)]);
    let mut run = run(&folder, |p| {
        p.add(System::new("asker", |ctx| {
            if ctx.tick == 3 {
                let at = Place {
                    position: Vec3::new(4.0, 0.0, 0.0),
                    rotation: atlas_math::Quat::from_rotation_y(std::f64::consts::FRAC_PI_2),
                };
                spawns(ctx).spawn("lamp", at)?;
            }
            Ok(())
        }));
    });
    let stand = spawned("lamp", 0, "ent_stand");
    let globe = spawned("lamp", 0, "ent_globe");
    for _ in 0..3 {
        run.step().unwrap();
        assert!(
            find(&run, &stand).is_none(),
            "nothing before the tick that asked"
        );
    }
    run.step().unwrap();
    let made = find(&run, &stand).expect("the stand, in the tick that asked");
    let child = find(&run, &globe).expect("the globe");
    assert_eq!(
        run.host().sim().world.get::<Parent>(child),
        Some(&Parent(made))
    );
    assert_eq!(
        place(&mut run, &stand),
        [4.0, 0.5, 0.0],
        "at the place asked"
    );
    assert_eq!(
        place(&mut run, &globe),
        [4.0, 1.5, 0.0],
        "its child under it"
    );
    let spawns = run.host().sim().resources.get::<Spawns>().unwrap();
    assert_eq!(spawns.counter(), 1);
    assert_eq!(spawns.made(), [made]);
    // It is drawn and lit after the tick that made it.
    assert_eq!(run.extract().draw_items().len(), 1);
    assert_eq!(run.lights().len(), 1);
}

#[test]
fn an_unknown_prefab_is_refused_when_asked() {
    let folder = Folder::new(SCENE, &[("prefabs/lamp.atl", LAMP)]);
    let mut run = run(&folder, |p| {
        p.add(System::new("asker", |ctx| {
            if ctx.tick == 0 {
                let error = spawns(ctx)
                    .spawn("lamp2", Place::at(Vec3::ZERO))
                    .unwrap_err();
                assert!(error.to_string().contains("ATL-SCENE-0026"), "{error}");
                assert!(error.to_string().contains("lamp2"), "{error}");
                assert!(spawns(ctx).has("lamp") && !spawns(ctx).has("lamp2"));
            }
            Ok(())
        }));
    });
    run.step().unwrap();
    assert_eq!(
        run.host()
            .sim()
            .resources
            .get::<Spawns>()
            .unwrap()
            .counter(),
        0
    );
}

#[test]
fn despawn_removes_the_children() {
    let folder = Folder::new(SCENE, &[("prefabs/lamp.atl", LAMP)]);
    let mut run = run(&folder, |p| {
        p.add(System::new("asker", |ctx| {
            match ctx.tick {
                0 => spawns(ctx).spawn("lamp", Place::at(Vec3::ZERO))?,
                1 => {
                    let made = spawns(ctx).made().to_vec();
                    spawns(ctx).despawn(made[0]);
                }
                _ => {}
            }
            Ok(())
        }));
    });
    run.step().unwrap();
    assert_eq!(run.host().sim().world.len(), 3);
    run.step().unwrap();
    assert_eq!(
        run.host().sim().world.len(),
        1,
        "the stand and its globe are gone"
    );
    assert!(find(&run, "ent_floor").is_some());
    run.step().unwrap();
    assert!(run.extract().draw_items().is_empty());
    assert!(run.lights().is_empty());
}

fn parts() -> Folder {
    let prefabs = [("prefabs/parts.atl", PARTS), ("prefabs/upside.atl", UPSIDE)];
    Folder::new(SCENE, &prefabs)
}

/// A run after the tick that spawned `prefab`, and the entity that answers for the spawn.
fn with_one(folder: &Folder, prefab: &'static str) -> (ProjectRun, Entity) {
    let mut run = run(folder, |p| {
        #[cfg(feature = "saves")]
        p.saves_folder(folder.path().join("my-saves"));
        p.add(System::new("asker", move |ctx| {
            if ctx.tick == 0 {
                spawns(ctx).spawn(prefab, Place::at(Vec3::ZERO))?;
            }
            Ok(())
        }));
    });
    run.step().unwrap();
    let first = run.host().sim().resources.get::<Spawns>().unwrap().made()[0];
    (run, first)
}

fn world(run: &mut ProjectRun) -> &mut World {
    &mut run.host.sim_mut().world
}

/// Asks for `entity` to go and runs the tick that carries it out.
fn remove(run: &mut ProjectRun, entity: Entity) {
    let spawns = run.host.sim_mut().resources.get_mut::<Spawns>();
    spawns.unwrap().despawn(entity);
    run.step().unwrap();
}

/// What is left when only the scene is.
const FLOOR: usize = 1;

#[test]
fn despawn_removes_every_root_of_the_spawn() {
    for (prefab, size) in [("parts", 4), ("upside", 2)] {
        let folder = parts();
        let (mut run, first) = with_one(&folder, prefab);
        assert_eq!(world(&mut run).len(), FLOOR + size, "{prefab}");
        let link = world(&mut run).get::<super::SpawnedWith>(first);
        assert!(link.is_none(), "the first names no other");
        remove(&mut run, first);
        assert_eq!(world(&mut run).len(), FLOOR, "{prefab}");
        assert!(find(&run, "ent_floor").is_some());
    }
}

#[test]
fn despawn_of_a_first_entity_already_gone_removes_the_rest() {
    let folder = parts();
    let (mut run, first) = with_one(&folder, "parts");
    assert!(world(&mut run).despawn(first));
    run.step().unwrap();
    assert_eq!(world(&mut run).len(), FLOOR + 3, "the rest lives on");
    remove(&mut run, first);
    assert_eq!(world(&mut run).len(), FLOOR);
}

#[test]
fn despawn_finds_a_root_with_a_new_parent_and_skips_one_already_gone() {
    let folder = parts();
    let (mut run, first) = with_one(&folder, "parts");
    let floor = find(&run, "ent_floor").unwrap();
    let wheel = find(&run, &spawned("parts", 0, "ent_wheel")).unwrap();
    let glass = find(&run, &spawned("parts", 0, "ent_glass")).unwrap();
    assert!(world(&mut run).insert(wheel, Parent(floor)));
    assert!(world(&mut run).despawn(glass));
    remove(&mut run, first);
    assert_eq!(world(&mut run).len(), FLOOR, "the new parent stays");
    assert!(world(&mut run).is_alive(floor));
}

/// Nothing stops a system from making a loop of parents.
#[test]
fn despawn_ends_when_the_first_entity_hangs_under_another_root() {
    let folder = parts();
    let (mut run, first) = with_one(&folder, "parts");
    let wheel = find(&run, &spawned("parts", 0, "ent_wheel")).unwrap();
    let floor = find(&run, "ent_floor").unwrap();
    assert!(world(&mut run).insert(first, Parent(wheel)));
    super::despawn_tree(world(&mut run), first.index(), first.generation()).unwrap();
    assert_eq!(world(&mut run).len(), FLOOR);

    let mut one = || world(&mut run).spawn((Made::default(),)).unwrap();
    let pair = [one(), one()];
    assert!(world(&mut run).insert(pair[0], Parent(pair[1])));
    assert!(world(&mut run).insert(pair[1], Parent(pair[0])));
    super::despawn_tree(world(&mut run), pair[0].index(), pair[0].generation()).unwrap();
    assert_eq!(world(&mut run).len(), FLOOR);
    assert!(world(&mut run).is_alive(floor));
}

/// In a new process too, also when the first entity was gone before the save.
#[cfg(feature = "saves")]
#[test]
fn a_loaded_spawn_goes_whole() {
    for first_is_gone in [false, true] {
        let folder = parts();
        let (mut run, first) = with_one(&folder, "parts");
        if first_is_gone {
            assert!(world(&mut run).despawn(first));
        }
        run.save_slot("parts").unwrap();
        let (mut new, _) = with_one(&folder, "parts");
        new.load_slot("parts").unwrap();
        assert_eq!(new.state_hash().unwrap(), run.state_hash().unwrap());
        for run in [&mut run, &mut new] {
            remove(run, first);
            assert_eq!(world(run).len(), FLOOR, "first gone: {first_is_gone}");
        }
        assert_eq!(new.state_hash().unwrap(), run.state_hash().unwrap());
    }
}

#[cfg(feature = "saves")]
#[test]
fn spawns_with_several_roots_are_the_same_at_1_and_4_threads_and_in_a_replay() {
    let folder = parts();
    let turning = |threads: usize| {
        run(&folder, |p| {
            p.threads(threads);
            p.add(System::new("turner", |ctx| {
                let spawns = spawns(ctx);
                for entity in spawns.made().to_vec() {
                    spawns.despawn(entity);
                }
                spawns.spawn("parts", Place::at(Vec3::ZERO))
            }));
        })
    };
    let mut one = turning(1);
    one.record();
    let at_one = hashes(&mut one, 60);
    assert_eq!(world(&mut one).len(), FLOOR + 4, "one spawn at a time");
    let recording = one.take_recording().unwrap();
    assert_eq!(hashes(&mut turning(4), 60), at_one, "at 4 threads");
    let mut replayed = turning(1);
    replayed.replay(&recording).unwrap();
    assert_eq!(hashes(&mut replayed, 60), at_one, "in a replay");
}

#[test]
fn next_entities_tells_what_spawn_makes() {
    let folder = Folder::new(SCENE, &[("prefabs/lamp.atl", LAMP)]);
    let mut run = run(&folder, |p| {
        p.add(System::new("asker", |ctx| {
            match ctx.tick {
                0 => spawns(ctx).spawn("lamp", Place::at(Vec3::ZERO))?,
                // The lamp goes and a new one comes in the same tick: the freed slots are used.
                1 => {
                    let made = spawns(ctx).made().to_vec();
                    spawns(ctx).despawn(made[0]);
                    spawns(ctx).spawn("lamp", Place::at(Vec3::ONE))?;
                }
                _ => {}
            }
            Ok(())
        }));
    });
    let told = run.host().sim().world.next_entities(2);
    run.step().unwrap();
    let stand = find(&run, &spawned("lamp", 0, "ent_stand")).unwrap();
    let globe = find(&run, &spawned("lamp", 0, "ent_globe")).unwrap();
    assert_eq!(told, [stand, globe], "the next two entities");
    run.step().unwrap();
    let again = (
        find(&run, &spawned("lamp", 1, "ent_stand")).unwrap(),
        find(&run, &spawned("lamp", 1, "ent_globe")).unwrap(),
    );
    assert_eq!(
        again.0.index(),
        globe.index().max(stand.index()),
        "the slot freed last first"
    );
    assert_eq!(again.1.index(), globe.index().min(stand.index()));
}

#[test]
fn spawns_over_the_limit_are_refused() {
    let folder = Folder::new(SCENE, &[("prefabs/crate.atl", CRATE)]);
    let mut run = run(&folder, |p| {
        p.add(System::new("asker", |ctx| {
            if ctx.tick == 0 {
                for _ in 0..SPAWN_LIMIT {
                    spawns(ctx).spawn("crate", Place::at(Vec3::ZERO))?;
                }
                let error = spawns(ctx)
                    .spawn("crate", Place::at(Vec3::ZERO))
                    .unwrap_err();
                assert!(error.to_string().contains("ATL-SCENE-0027"), "{error}");
            }
            if ctx.tick == 1 {
                // A new tick has the whole limit again.
                spawns(ctx).spawn("crate", Place::at(Vec3::ZERO))?;
            }
            Ok(())
        }));
    });
    run.step().unwrap();
    assert_eq!(run.host().sim().world.len(), 1 + SPAWN_LIMIT);
    run.step().unwrap();
    assert_eq!(run.host().sim().world.len(), 2 + SPAWN_LIMIT);
}

/// Each tick: removes every crate made before, and makes 50 at places of the tick's generator.
#[cfg(feature = "saves")]
fn churn() -> System {
    System::new("churn", |ctx| {
        let mut old = Vec::new();
        ctx.world
            .for_each::<(&Made,)>(|entity, _| old.push(entity))?;
        old.sort_unstable();
        let mut places = Vec::with_capacity(50);
        for _ in 0..50 {
            let x = f64::from(ctx.rng.next_u32() % 1000) / 10.0;
            let z = f64::from(ctx.rng.next_u32() % 1000) / 10.0;
            places.push(Vec3::new(x, 0.0, z));
        }
        let spawns = spawns(ctx);
        for entity in old {
            spawns.despawn(entity);
        }
        for at in places {
            spawns.spawn("lamp", Place::at(at))?;
        }
        Ok(())
    })
}

#[cfg(feature = "saves")]
fn churning(folder: &Folder, threads: usize, saves: Option<&Path>) -> ProjectRun {
    run(folder, |p| {
        p.threads(threads);
        if let Some(saves) = saves {
            p.saves_folder(saves);
        }
        p.add(churn());
    })
}

/// The state hash after each of `ticks` ticks.
#[cfg(feature = "saves")]
fn hashes(run: &mut ProjectRun, ticks: u32) -> Vec<u64> {
    (0..ticks)
        .map(|_| {
            run.step().unwrap();
            run.state_hash().unwrap()
        })
        .collect()
}

#[cfg(feature = "saves")]
#[test]
fn spawned_ids_are_the_same_at_1_and_4_threads_and_in_a_replay() {
    let folder = Folder::new(SCENE, &[("prefabs/lamp.atl", LAMP)]);
    let mut one = churning(&folder, 1, None);
    one.record();
    let at_one = hashes(&mut one, 600);
    let recording = one.take_recording().unwrap();
    assert_eq!(
        one.host()
            .sim()
            .resources
            .get::<Spawns>()
            .unwrap()
            .counter(),
        600 * 50
    );
    let mut four = churning(&folder, 4, None);
    assert_eq!(hashes(&mut four, 600), at_one, "at 4 threads");
    let mut replayed = churning(&folder, 1, None);
    replayed.replay(&recording).unwrap();
    assert_eq!(hashes(&mut replayed, 600), at_one, "in a replay");
}

#[cfg(feature = "saves")]
#[test]
fn the_spawn_counter_comes_back_after_a_load() {
    let folder = Folder::new(SCENE, &[("prefabs/lamp.atl", LAMP)]);
    let saves = folder.path().join("my-saves");
    let mut run = churning(&folder, 1, Some(&saves));
    let _ = hashes(&mut run, 300);
    run.save_slot("middle").unwrap();
    let rest = hashes(&mut run, 300);
    run.load_slot("middle").unwrap();
    assert_eq!(
        run.host()
            .sim()
            .resources
            .get::<Spawns>()
            .unwrap()
            .counter(),
        300 * 50,
        "the counter of the save"
    );
    assert_eq!(hashes(&mut run, 300), rest, "the run in progress");
    let mut new = churning(&folder, 4, Some(&saves));
    new.load_slot("middle").unwrap();
    assert_eq!(hashes(&mut new, 300), rest, "a new process, at 4 threads");
}

#[cfg(feature = "physics")]
#[test]
fn the_first_body_of_a_run_may_come_from_a_spawn() {
    const BALL: &str = "//! atlas prefab 1
{ entities: [ { id: \"ent_balls\", Made: { tick: 0 },
    RigidBody: { kind: \"dynamic\", ccd: false }, Collider: { shape: \"box\",
    half_extents: { x: 0.5, y: 0.5, z: 0.5 }, radius: 0.0, half_height: 0.0, boxes: [],
    friction: 0.5, restitution: 0.0, density: 1000.0 } } ] }
";
    let folder = Folder::new(SCENE, &[("prefabs/ball.atl", BALL)]);
    let mut run = run(&folder, |p| {
        p.add(System::new("asker", |ctx| {
            if ctx.tick == 0 {
                spawns(ctx).spawn("ball", Place::at(Vec3::new(0.0, 10.0, 0.0)))?;
            }
            Ok(())
        }));
    });
    assert!(
        run.physics().is_some(),
        "a body in a prefab turns physics on"
    );
    for _ in 0..30 {
        run.step().unwrap();
    }
    let ball = spawned("ball", 0, "ent_balls");
    let y = place(&mut run, &ball)[1];
    assert!(y < 9.0, "it falls: {y}");
}

#[cfg(feature = "saves")]
#[test]
fn a_run_that_never_spawns_keeps_its_hash() {
    let with = Folder::new(SCENE, &[("prefabs/lamp.atl", LAMP)]);
    let without = Folder::new(SCENE, &[]);
    let mut a = run(&with, |_| {});
    let mut b = run(&without, |_| {});
    assert!(
        b.host().sim().resources.get::<Spawns>().is_none(),
        "no prefabs, no spawns"
    );
    for _ in 0..20 {
        a.step().unwrap();
        b.step().unwrap();
        assert_eq!(a.world_hash().unwrap(), b.world_hash().unwrap());
    }
    let state = a.capture_state().unwrap();
    assert!(
        !state
            .into_sections()
            .iter()
            .any(|(name, _)| *name == "spawns"),
        "a counter at zero writes no section"
    );
}
