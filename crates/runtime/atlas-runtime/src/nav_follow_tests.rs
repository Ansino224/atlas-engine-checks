//! The path follower in a project run (NAV-3), as data alone: it walks to its goal round the
//! walls through its character controller, plans again when the static bodies change, stops with
//! a state a script can read when it gains nothing, and is the same at any thread count and
//! after a load.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use atlas_ecs::{Entity, World};
use atlas_math::{Quat, Vec3};
use atlas_nav::NavGrid;
use atlas_physics::TeleportVelocity;
use atlas_platform::{ButtonState, InputState, Key, PlatformEvent};
use atlas_scene::{Collider, LocalTransform, PathFollower, RigidBody};

use crate::nav::Navigation;
use crate::project::{run_project, ProjectRun, SceneId};
use crate::Physics;

/// A temporary project of the entities of one scene and one script, removed on drop.
struct Folder(PathBuf);

impl Folder {
    fn new(entities: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("atlas-runtime-nav-follow-{}-{n}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("scenes")).unwrap();
        std::fs::create_dir_all(dir.join("scripts")).unwrap();
        let project = "//! atlas project 1\n{ name: \"level\", engine_api: \"0.1..0.2\", \
                       trust: \"full\", entry_scene: \"scenes/main.atl\", \
                       settings: \"settings.atl\" }\n";
        std::fs::write(dir.join("project.atl"), project).unwrap();
        std::fs::write(dir.join("settings.atl"), "//! atlas settings 1\n{}\n").unwrap();
        let scene = format!("//! atlas scene 1\n{{ entities: [\n{entities}] }}\n");
        std::fs::write(dir.join("scenes/main.atl"), scene).unwrap();
        Self(dir)
    }

    fn script(self, file: &str, text: &str) -> Self {
        std::fs::write(self.0.join("scripts").join(file), text).unwrap();
        self
    }

    fn path(&self) -> &Path {
        &self.0
    }

    /// The project as data alone, on `threads` threads.
    fn run(&self, threads: usize) -> ProjectRun {
        run_project(self.path(), |p| {
            p.threads(threads);
        })
        .unwrap()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn block(id: &str, kind: &str, at: [f64; 3], half: [f64; 3]) -> String {
    format!(
        "{{ id: \"{id}\", transform: {{ position: {at:?} }}, \
         RigidBody: {{ kind: \"{kind}\", ccd: false }}, \
         Collider: {{ shape: \"box\", half_extents: {{ x: {:?}, y: {:?}, z: {:?} }} }} }},\n",
        half[0], half[1], half[2]
    )
}

/// A floor at height 0 with an area of 16 by 16 m over it.
fn ground() -> String {
    let area = "{ id: \"ent_area1\", transform: { position: [0.0, 1.0, 0.0] }, \
                NavArea: { size: { x: 16.0, y: 6.0, z: 16.0 }, cell_size: 0.5 } },\n";
    block("ent_floor", "static", [0.0, -0.5, 0.0], [20.0, 0.5, 20.0]) + area
}

/// A character at (x, z) whose follower has the fields `follow`.
fn walker(id: &str, x: f64, z: f64, follow: &str) -> String {
    format!(
        "{{ id: \"{id}\", transform: {{ position: [{x:?}, 0.92, {z:?}] }}, \
         CharacterController: {{}}, PathFollower: {{ {follow} }} }},\n"
    )
}

/// A wall across the way from (-5, 0) to (5, 0), open past z 4.
fn wall() -> String {
    block("ent_wall1", "static", [0.0, 1.0, -2.0], [0.2, 1.0, 6.0])
}

const ACROSS: &str = "goal: { x: 5.0, y: 0.0, z: 0.0 }";

fn find(run: &mut ProjectRun, id: &str) -> Entity {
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

fn at(run: &mut ProjectRun, id: &str) -> Vec3 {
    let entity = find(run, id);
    let world = &run.host.sim().world;
    world.get::<LocalTransform>(entity).unwrap().0.translation
}

fn follower<'a>(run: &'a mut ProjectRun, id: &str) -> &'a mut PathFollower {
    let entity = find(run, id);
    run.host.sim_mut().world.get_mut(entity).unwrap()
}

/// `(arrived, blocked)` of the follower `id`.
fn state(run: &mut ProjectRun, id: &str) -> (bool, bool) {
    let follower = follower(run, id);
    (follower.arrived, follower.blocked)
}

fn away(a: Vec3, b: Vec3) -> f64 {
    Vec3::new(a.x - b.x, 0.0, a.z - b.z).length()
}

/// Steps until `done`, at most `ticks` times; how many it took.
fn until(run: &mut ProjectRun, ticks: u32, mut done: impl FnMut(&mut ProjectRun) -> bool) -> u32 {
    for tick in 0..ticks {
        if done(run) {
            return tick;
        }
        run.step().unwrap();
    }
    assert!(done(run), "not in {ticks} ticks");
    ticks
}

fn arrived(run: &mut ProjectRun) -> bool {
    state(run, "ent_agent1").0
}

#[test]
fn follower_reaches_the_goal_within_the_radius() {
    let goal = Vec3::new(5.0, 0.0, 0.0);
    for radius in [0.0_f64, 0.3, 1.5] {
        let follow = format!("{ACROSS}, speed: 3.0, arrive_radius: {radius:?}");
        let scene = ground() + &wall() + &walker("ent_agent1", -5.0, 0.0, &follow);
        let mut run = Folder::new(&scene).run(1);
        let mut round = f64::NEG_INFINITY;
        let ticks = until(&mut run, 600, |run| {
            round = round.max(at(run, "ent_agent1").z);
            arrived(run)
        });
        let end = at(&mut run, "ent_agent1");
        assert!(away(end, goal) <= radius.max(0.002), "{radius}: {end:?}");
        assert!(round > 4.0, "{radius}: it went round the wall, z {round}");
        // About 13 m at 3 m/s: no detour and no stops.
        assert!(ticks < 290, "{radius}: {ticks} ticks");
        // It stands there.
        for _ in 0..60 {
            run.step().unwrap();
        }
        assert!(away(at(&mut run, "ent_agent1"), end) < 1e-9);
        assert_eq!(state(&mut run, "ent_agent1"), (true, false));
        assert!(run.diagnostic_lines().unwrap().is_empty());
    }
}

#[test]
fn follower_climbs_stairs_to_a_goal_above() {
    let stairs: String = (0..5)
        .map(|k| {
            let (x, top) = (f64::from(k), 0.2 * f64::from(k + 1));
            let id = format!("ent_stair{k}");
            block(&id, "static", [x, top / 2.0, 0.0], [0.5, top / 2.0, 3.0])
        })
        .collect();
    let scene =
        ground() + &stairs + &walker("ent_agent1", -5.0, 1.0, "goal: { x: 4.0, y: 1.0, z: 0.0 }");
    let mut run = Folder::new(&scene).run(1);
    until(&mut run, 400, arrived);
    let end = at(&mut run, "ent_agent1");
    assert!((end.y - 1.92).abs() < 0.05, "on the last step: {end:?}");
}

#[test]
fn follower_replans_after_a_grid_epoch() {
    // The wall becomes a door in the middle of the way: the way is shorter at once.
    let scene = ground() + &wall() + &walker("ent_agent1", -5.0, 0.0, ACROSS);
    let folder = Folder::new(&scene);
    let mut closed = folder.run(1);
    let whole = until(&mut closed, 600, arrived);
    let mut run = folder.run(1);
    for _ in 0..20 {
        run.step().unwrap();
    }
    let wall = find(&mut run, "ent_wall1");
    run.host.sim_mut().world.despawn(wall);
    let mut round = f64::NEG_INFINITY;
    let opened = 20
        + until(&mut run, 600, |run| {
            round = round.max(at(run, "ent_agent1").z);
            arrived(run)
        });
    assert!(
        round < 2.5 && opened + 20 < whole,
        "{round}, {opened} of {whole}"
    );

    // And the other way round: a wall put in the way is gone round, not walked into.
    let far = block("ent_wall1", "static", [0.0, 1.0, -30.0], [0.2, 1.0, 6.0]);
    let scene = ground() + &far + &walker("ent_agent1", -5.0, 0.0, ACROSS);
    let mut run = Folder::new(&scene).run(1);
    for _ in 0..20 {
        run.step().unwrap();
    }
    let wall = find(&mut run, "ent_wall1");
    let sim = run.host.sim_mut();
    let physics = sim.resources.get_mut::<Physics>().unwrap();
    let place = Vec3::new(0.0, 1.0, -2.0);
    physics
        .teleport(
            &mut sim.world,
            wall,
            place,
            Quat::IDENTITY,
            TeleportVelocity::Clear,
        )
        .unwrap();
    let ticks = until(&mut run, 600, arrived);
    assert!(ticks < 250, "it planned at once: {ticks}");
}

#[test]
fn follower_goes_to_a_new_goal_and_pauses() {
    let scene = ground() + &walker("ent_agent1", -5.0, 0.0, ACROSS);
    let mut run = Folder::new(&scene).run(1);
    for _ in 0..30 {
        run.step().unwrap();
    }
    follower(&mut run, "ent_agent1").paused = true;
    run.step().unwrap();
    let stop = at(&mut run, "ent_agent1");
    for _ in 0..30 {
        run.step().unwrap();
    }
    assert!(away(at(&mut run, "ent_agent1"), stop) < 1e-9);
    assert_eq!(state(&mut run, "ent_agent1"), (false, false));
    follower(&mut run, "ent_agent1").paused = false;
    until(&mut run, 300, arrived);
    let back = Vec3::new(-3.0, 0.0, 4.0);
    follower(&mut run, "ent_agent1").goal = back;
    run.step().unwrap();
    assert!(!arrived(&mut run), "a new goal is a new walk");
    until(&mut run, 300, arrived);
    assert!(away(at(&mut run, "ent_agent1"), back) <= 0.3);
}

#[test]
fn a_goal_without_a_way_is_blocked_at_once() {
    // A goal in a closed room, one outside the area, one that is no place at all.
    let ring = [
        ([4.0, 1.0, 2.0], [2.0, 1.0, 0.2]),
        ([4.0, 1.0, -2.0], [2.0, 1.0, 0.2]),
        ([2.0, 1.0, 0.0], [0.2, 1.0, 2.2]),
        ([6.0, 1.0, 0.0], [0.2, 1.0, 2.2]),
    ];
    let ring: String = (0..4)
        .map(|k| block(&format!("ent_ring{k}"), "static", ring[k].0, ring[k].1))
        .collect();
    let scene =
        ground() + &ring + &walker("ent_agent1", -5.0, 0.0, "goal: { x: 4.0, y: 0.0, z: 0.0 }");
    let mut run = Folder::new(&scene).run(1);
    run.step().unwrap();
    assert_eq!(state(&mut run, "ent_agent1"), (false, true));
    let start = at(&mut run, "ent_agent1");
    for goal in [Vec3::new(50.0, 0.0, 0.0), Vec3::splat(f64::NAN)] {
        follower(&mut run, "ent_agent1").goal = goal;
        run.step().unwrap();
        assert_eq!(state(&mut run, "ent_agent1"), (false, true), "{goal:?}");
    }
    assert!(away(at(&mut run, "ent_agent1"), start) < 1e-9);
    // The room opens: the same goal has a way now.
    follower(&mut run, "ent_agent1").goal = Vec3::new(4.0, 0.0, 0.0);
    run.step().unwrap();
    assert_eq!(state(&mut run, "ent_agent1"), (false, true));
    let side = find(&mut run, "ent_ring2");
    run.host.sim_mut().world.despawn(side);
    run.step().unwrap();
    assert_eq!(state(&mut run, "ent_agent1"), (false, false));
    until(&mut run, 300, arrived);
}

#[test]
fn a_goal_against_a_wall_ends_beside_it() {
    // The cell of the goal is blocked, the one next to it is not.
    let scene =
        ground() + &wall() + &walker("ent_agent1", -5.0, 0.0, "goal: { x: -0.3, y: 0.0, z: 0.0 }");
    let mut run = Folder::new(&scene).run(1);
    until(&mut run, 300, arrived);
    let end = at(&mut run, "ent_agent1");
    assert!(end.x > -1.4 && end.x < -0.5, "{end:?}");
    // And from there it starts again.
    follower(&mut run, "ent_agent1").goal = Vec3::new(-5.0, 0.0, 3.0);
    run.step().unwrap();
    until(&mut run, 300, arrived);
}

#[test]
fn a_follower_that_gains_nothing_plans_again_and_stops() {
    // A kinematic wall closes the only way and is in no grid: the path goes through it.
    let gate = block("ent_gate1", "kinematic", [0.0, 1.0, 0.0], [0.2, 1.0, 10.0]);
    let scene = ground() + &gate + &walker("ent_agent1", -5.0, 0.0, ACROSS);
    let folder = Folder::new(&scene);
    let mut run = folder.run(1);
    let ticks = until(&mut run, 1200, |run| state(run, "ent_agent1").1);
    assert!(ticks > 120, "it tries more than once: {ticks}");
    let stop = at(&mut run, "ent_agent1");
    assert!(stop.x < -0.4 && stop.x > -1.5, "before the gate: {stop:?}");
    for _ in 0..120 {
        run.step().unwrap();
        assert_eq!(state(&mut run, "ent_agent1"), (false, true));
    }
    assert!(away(at(&mut run, "ent_agent1"), stop) < 1e-9, "it stands");
    // The gate leaves; asked again (paused and on), it walks.
    let gate = find(&mut run, "ent_gate1");
    run.host.sim_mut().world.despawn(gate);
    follower(&mut run, "ent_agent1").paused = true;
    run.step().unwrap();
    follower(&mut run, "ent_agent1").paused = false;
    until(&mut run, 300, arrived);

    // A gate that leaves in time does not stop it.
    let mut run = folder.run(1);
    for _ in 0..110 {
        run.step().unwrap();
    }
    let gate = find(&mut run, "ent_gate1");
    run.host.sim_mut().world.despawn(gate);
    until(&mut run, 400, arrived);
}

#[test]
fn a_follower_pushed_far_off_still_arrives() {
    let scene = ground() + &wall() + &walker("ent_agent1", 4.0, 5.0, ACROSS);
    let mut run = Folder::new(&scene).run(1);
    for _ in 0..40 {
        run.step().unwrap();
    }
    let agent = find(&mut run, "ent_agent1");
    let sim = run.host.sim_mut();
    let physics = sim.resources.get_mut::<Physics>().unwrap();
    let (far, turn) = (Vec3::new(-7.0, 0.92, -7.0), Quat::IDENTITY);
    physics
        .teleport(&mut sim.world, agent, far, turn, TeleportVelocity::Clear)
        .unwrap();
    until(&mut run, 900, arrived);
}

#[test]
fn a_follower_does_not_hear_the_input() {
    let plain = "{ id: \"ent_hero1\", transform: { position: [-5.0, 0.92, 5.0] }, \
                 CharacterController: {} },\n";
    let stays = walker("ent_agent1", -5.0, 0.0, "paused: true");
    let folder = Folder::new(&(ground() + plain + &stays));
    let mut run = folder.run(1);
    let start = (at(&mut run, "ent_hero1"), at(&mut run, "ent_agent1"));
    for _ in 0..5 {
        run.step().unwrap();
    }
    let mut raw = InputState::default();
    for key in [Key::Char('W'), Key::Space] {
        raw.apply(&PlatformEvent::Key {
            key,
            state: ButtonState::Pressed,
            repeat: false,
        });
    }
    let mut highest = [0.0_f64; 2];
    for _ in 0..30 {
        run.feed(&raw);
        run.step().unwrap();
        for (top, id) in highest.iter_mut().zip(["ent_hero1", "ent_agent1"]) {
            *top = top.max(at(&mut run, id).y);
        }
    }
    assert!(highest[0] > 1.2 && highest[1] < 0.95, "{highest:?}");
    assert!(
        away(at(&mut run, "ent_hero1"), start.0) > 1.0,
        "input works"
    );
    assert!(away(at(&mut run, "ent_agent1"), start.1) < 1e-9);
}

/// Twelve followers of two sizes that go round the same wall, those from `back` on the other way.
fn crowd(back: u32) -> Folder {
    let mut scene = ground() + &wall();
    for k in 0..12 {
        let z = f64::from(k) - 7.0;
        let side = if k < back { -5.0 } else { 5.0 };
        let follow = format!(
            "goal: {{ x: {:?}, y: 0.0, z: {:?} }}, speed: 3.0",
            -side,
            -z / 2.0
        );
        let id = format!("ent_agent{k}");
        let mut one = walker(&id, side, z, &follow);
        if k % 3 == 0 {
            let wide = "CharacterController: { radius: 0.45 }";
            one = one.replace("CharacterController: {}", wide);
        }
        scene += &one;
    }
    Folder::new(&scene)
}

#[test]
fn follower_world_hash_same_at_1_and_n_threads() {
    // All one way they arrive; half of them against the others jam, plan again and stop.
    for (back, least) in [(12, 9), (6, 0)] {
        let folder = crowd(back);
        let hashes = |threads| {
            let mut run = folder.run(threads);
            let mut hashes = Vec::new();
            for _ in 0..15 {
                for _ in 0..40 {
                    run.step().unwrap();
                }
                hashes.push((run.world_hash().unwrap(), run.physics_hash()));
            }
            let mut ended = [0, 0];
            for k in 0..12 {
                let (arrived, blocked) = state(&mut run, &format!("ent_agent{k}"));
                ended[0] += u32::from(arrived);
                ended[1] += u32::from(blocked);
            }
            assert!(ended[0] >= least && ended[0] + ended[1] == 12, "{ended:?}");
            hashes
        };
        let one = hashes(1);
        assert_eq!(hashes(4), one);
        assert_eq!(hashes(6), one);
    }
}

#[test]
fn a_loaded_follower_goes_on_as_if_it_never_stopped() {
    let folder = crowd(6);
    let mut run = folder.run(2);
    for _ in 0..70 {
        run.step().unwrap();
    }
    let walked = away(at(&mut run, "ent_agent2"), Vec3::new(-5.0, 0.0, -5.0));
    assert!(walked > 2.0, "on its way: {walked}");
    run.save_slot("way").unwrap();
    let mut again = folder.run(2);
    again.load_slot("way").unwrap();
    for tick in 0..120 {
        run.step().unwrap();
        again.step().unwrap();
        assert_eq!(
            again.world_hash().unwrap(),
            run.world_hash().unwrap(),
            "tick {tick}"
        );
    }
}

#[test]
fn each_size_of_agent_has_its_own_grid() {
    // A gap of 0.7 m in the wall: the thin one takes it, the wide one goes round.
    let gap = block("ent_wall1", "static", [0.0, 1.0, -4.25], [0.2, 1.0, 4.15])
        + &block("ent_wall2", "static", [0.0, 1.0, 2.5], [0.2, 1.0, 1.9]);
    let wide = walker("ent_agent2", -5.0, 0.0, ACROSS).replace(
        "CharacterController: {}",
        "CharacterController: { radius: 0.45 }",
    );
    for (id, agent) in [
        ("ent_agent1", walker("ent_agent1", -5.0, 0.0, ACROSS)),
        ("ent_agent2", wide),
    ] {
        let mut run = Folder::new(&(ground() + &gap + &agent)).run(1);
        let mut round = f64::NEG_INFINITY;
        until(&mut run, 600, |run| {
            round = round.max(at(run, id).z);
            state(run, id).0
        });
        assert_eq!(round > 4.0, id == "ent_agent2", "{id}: {round}");
    }
}

#[test]
fn a_wall_the_agent_does_not_meet_is_not_gone_round() {
    let ghost = wall().replace(
        "Collider: {",
        "CollisionLayers: { layers: \"3\", mask: \"\", contact_events: false }, Collider: {",
    );
    let agent = walker("ent_agent1", -5.0, 0.0, ACROSS).replace(
        "CharacterController",
        "CollisionLayers: { layers: \"\", mask: \"0\", contact_events: false }, \
         CharacterController",
    );
    let mut run = Folder::new(&(ground() + &ghost + &agent)).run(1);
    let mut round = f64::NEG_INFINITY;
    until(&mut run, 300, |run| {
        round = round.max(at(run, "ent_agent1").z);
        arrived(run)
    });
    assert!(round < 0.5, "through it: {round}");
}

#[test]
fn one_that_arrived_stays_when_the_ground_changes() {
    let far = block("ent_wall1", "static", [0.0, 1.0, -6.0], [1.0, 1.0, 1.0]);
    let scene = ground() + &far + &walker("ent_agent1", -5.0, 0.0, ACROSS);
    let mut run = Folder::new(&scene).run(1);
    until(&mut run, 600, arrived);
    // Pushed away after that it does not come back, and a wall that goes does not wake it.
    let agent = find(&mut run, "ent_agent1");
    let sim = run.host.sim_mut();
    let physics = sim.resources.get_mut::<Physics>().unwrap();
    let (aside, turn) = (Vec3::new(2.0, 0.92, 3.0), Quat::IDENTITY);
    physics
        .teleport(&mut sim.world, agent, aside, turn, TeleportVelocity::Clear)
        .unwrap();
    let wall = find(&mut run, "ent_wall1");
    run.host.sim_mut().world.despawn(wall);
    for _ in 0..30 {
        run.step().unwrap();
        assert!(arrived(&mut run));
    }
    assert!(away(at(&mut run, "ent_agent1"), aside) < 0.01);
}

type Change = fn(&mut World, Entity);

#[test]
fn every_change_of_a_static_body_is_counted() {
    let gate = block("ent_gate1", "kinematic", [5.0, 1.0, 5.0], [0.5, 1.0, 0.5]);
    let mut run = Folder::new(&(ground() + &wall() + &gate)).run(1);
    run.step().unwrap();
    let wall = find(&mut run, "ent_wall1");
    let gate = find(&mut run, "ent_gate1");
    let count = |run: &ProjectRun| {
        let physics = run.host.sim().resources.get::<Physics>().unwrap();
        physics.static_changes()
    };
    let changes: [(&str, Change); 7] = [
        ("moved", |w, e| {
            w.get_mut::<LocalTransform>(e).unwrap().0.translation.x += 0.1;
        }),
        ("size", |w, e| {
            w.get_mut::<Collider>(e).unwrap().half_extents.x = 0.4;
        }),
        ("off", |w, e| {
            w.set_enabled::<RigidBody>(e, false);
        }),
        ("on", |w, e| {
            w.set_enabled::<RigidBody>(e, true);
        }),
        ("no longer static", |w, e| {
            w.get_mut::<RigidBody>(e).unwrap().kind = "kinematic".to_owned();
        }),
        ("static again", |w, e| {
            w.get_mut::<RigidBody>(e).unwrap().kind = "static".to_owned();
        }),
        ("gone", |w, e| {
            w.despawn(e);
        }),
    ];
    for (name, change) in changes {
        let before = count(&run);
        run.step().unwrap();
        assert_eq!(count(&run), before, "nothing changed before {name}");
        change(&mut run.host.sim_mut().world, wall);
        run.step().unwrap();
        assert!(count(&run) > before, "{name}");
    }
    // A moving body is in no grid.
    let before = count(&run);
    run.host.sim_mut().world.despawn(gate);
    run.step().unwrap();
    assert_eq!(count(&run), before);
}

#[test]
fn one_that_walked_again_is_named_again() {
    let mut run = Folder::new(&(ground() + &walker("ent_agent1", 0.0, 0.0, ACROSS))).run(1);
    run.step().unwrap();
    let agent = find(&mut run, "ent_agent1");
    let mut place = |x: f64| {
        let sim = run.host.sim_mut();
        let physics = sim.resources.get_mut::<Physics>().unwrap();
        let (to, turn) = (Vec3::new(x, 0.92, 0.0), Quat::IDENTITY);
        physics
            .teleport(&mut sim.world, agent, to, turn, TeleportVelocity::Clear)
            .unwrap();
        for _ in 0..3 {
            run.step().unwrap();
        }
        run.diagnostic_lines().unwrap().len()
    };
    assert_eq!([12.0, 0.0, 12.0].map(&mut place), [1, 0, 1]);
}

#[test]
fn a_follower_that_cannot_walk_is_named_once() {
    let floor = block("ent_floor", "static", [0.0, -0.5, 0.0], [20.0, 0.5, 20.0]);
    let legless = "{ id: \"ent_agent1\", transform: { position: [0.0, 0.92, 0.0] }, \
                   PathFollower: { goal: { x: 5.0, y: 0.0, z: 0.0 } } },\n";
    let bad = ground().replace("cell_size: 0.5", "cell_size: 0.0");
    let cases = [
        (ground() + legless, "CharacterController"),
        (floor + &walker("ent_agent1", 0.0, 0.0, ACROSS), "NavArea"),
        (bad + &walker("ent_agent1", 0.0, 0.0, ACROSS), "cell size"),
    ];
    for (scene, said) in cases {
        let mut run = Folder::new(&scene).run(1);
        for _ in 0..5 {
            run.step().unwrap();
        }
        let lines = run.diagnostic_lines().unwrap();
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(lines[0].contains("ATL-NAV-0005"), "{lines:?}");
        assert!(
            lines[0].contains("ent_agent1") && lines[0].contains(said),
            "{lines:?}"
        );
        assert_eq!(state(&mut run, "ent_agent1"), (false, true));
        for _ in 0..5 {
            run.step().unwrap();
        }
        assert!(run.diagnostic_lines().unwrap().is_empty(), "named once");
    }
}

#[test]
fn a_grid_made_in_code_takes_the_place_of_the_areas() {
    // No area: the grid comes from tile data, its middle column blocked but for the last row.
    let scene = block("ent_floor", "static", [0.0, -0.5, 0.0], [20.0, 0.5, 20.0])
        + &walker("ent_agent1", -5.0, 0.0, ACROSS);
    let mut run = Folder::new(&scene).run(1);
    let costs = (0..256)
        .map(|i| u8::from(i % 16 != 8 || i / 16 == 15))
        .collect();
    let grid = NavGrid::from_cells(Vec3::new(-8.0, 0.0, -8.0), 1.0, 16, 16, costs).unwrap();
    let navigation = run
        .host
        .sim_mut()
        .resources
        .get_mut::<Navigation>()
        .unwrap();
    navigation.set_grid(Some(grid));
    let mut round = f64::NEG_INFINITY;
    until(&mut run, 600, |run| {
        round = round.max(at(run, "ent_agent1").z);
        arrived(run)
    });
    assert!(round > 6.5, "through the open row: {round}");
}

#[test]
fn a_script_of_either_language_sets_the_goal_and_reads_the_state() {
    // The goal and the state are fields of the component, so no call is needed.
    let angel = "void tick(PathFollower& f) {
    if (f.arrived) { f.goal.x = -5.0; f.goal.z = 3.0; }
}
";
    let lua = "access = { writes = { \"PathFollower\" } }
function tick(e)
    if e.PathFollower.arrived then
        e.PathFollower.goal.x = -5.0
        e.PathFollower.goal.z = 3.0
    end
end
";
    for (file, text) in [("patrol.as", angel), ("patrol.lua", lua)] {
        let scene = ground() + &wall() + &walker("ent_agent1", -5.0, 0.0, ACROSS);
        let mut run = Folder::new(&scene).script(file, text).run(1);
        until(&mut run, 600, arrived);
        run.step().unwrap();
        assert!(!arrived(&mut run), "{file}: on its way back");
        until(&mut run, 600, arrived);
        let end = at(&mut run, "ent_agent1");
        assert!(
            away(end, Vec3::new(-5.0, 0.0, 3.0)) <= 0.3,
            "{file}: {end:?}"
        );
    }
}

#[test]
fn a_run_without_a_follower_has_no_navigation() {
    let mut run = Folder::new(&ground()).run(1);
    run.step().unwrap();
    assert!(run.host.sim().resources.get::<Navigation>().is_none());
    let order = run.system_order().unwrap();
    assert!(
        !order.iter().any(|s| s == crate::nav::NAV_SYSTEM),
        "{order:?}"
    );
}
