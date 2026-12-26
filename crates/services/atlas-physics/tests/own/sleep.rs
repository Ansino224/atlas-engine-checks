//! Islands and sleep: what rests costs nothing, and what changes wakes it.

use atlas_jobs::JobSystem;
use atlas_math::{Quat, Real, Vec3};
use atlas_physics::own::{OwnBackend, SleepReport};
use atlas_physics::{
    BodyDesc, BodyId, BodyKind, BodyLoad, BodyState, PhysicsBackend, Shape, TeleportVelocity,
};

use crate::common::{ball, boxed, ground, place, run, weightless, world, GRID};
use crate::pile_scene;

const CLEAR: TeleportVelocity = TeleportVelocity::Clear;

fn cube() -> Shape {
    boxed(0.5, 0.5, 0.5)
}

/// A body that may sleep.
fn put(world: &mut OwnBackend, kind: BodyKind, shape: Shape, at: Vec3) -> BodyId {
    world.add_body(&BodyDesc::new(kind, shape, at)).unwrap()
}

fn drop_in(world: &mut OwnBackend, shape: Shape, at: Vec3) -> BodyId {
    put(world, BodyKind::Dynamic, shape, at)
}

/// A dynamic body that starts asleep.
fn put_asleep(world: &mut OwnBackend, shape: Shape, at: Vec3) -> BodyId {
    let mut desc = BodyDesc::new(BodyKind::Dynamic, shape, at);
    desc.sleeping = true;
    world.add_body(&desc).unwrap()
}

fn state(world: &OwnBackend, body: BodyId) -> BodyState {
    world.body(body).unwrap()
}

fn sleeps(world: &OwnBackend, body: BodyId) -> bool {
    state(world, body).sleeping
}

fn told(world: &mut OwnBackend) -> Vec<BodyId> {
    let mut out = Vec::new();
    world.take_moved(&mut out);
    out
}

/// Steps until every body sleeps.
fn settle(world: &mut OwnBackend) {
    for _ in 0..1_200 {
        if world.sleep().awake == 0 {
            break;
        }
        world.step().unwrap();
    }
    assert_eq!(world.sleep().awake, 0, "awake after twenty seconds");
}

/// A stack of `count` cubes on each other, the lowest at `at`.
fn stack(world: &mut OwnBackend, count: u8, at: Vec3) -> Vec<BodyId> {
    (0..count)
        .map(|i| drop_in(world, cube(), at + Real::from(i) * Vec3::Y))
        .collect()
}

/// A floor and `count` cubes on it, three metres apart, all asleep and all told.
fn resting(count: u8) -> (OwnBackend, BodyId, Vec<BodyId>) {
    let mut world = world();
    let floor = ground(&mut world);
    let bodies = (0..count)
        .map(|i| {
            let at = Vec3::new(3.0 * Real::from(i), 0.5, 0.0);
            drop_in(&mut world, cube(), at)
        })
        .collect();
    settle(&mut world);
    told(&mut world);
    (world, floor, bodies)
}

/// The pile of the bench with 3 x 3 columns.
fn pile() -> OwnBackend {
    let mut world = world();
    for desc in pile_scene::descs(3, 3, true) {
        world.add_body(&desc).unwrap();
    }
    world
}

#[test]
fn a_pile_at_rest_sleeps_and_steps_no_body() {
    let mut world = pile();
    let cubes = 9 * usize::from(pile_scene::LAYERS);
    assert_eq!(world.sleep().awake, cubes);
    let mut steps = 0;
    let mut last = world.step().unwrap();
    while world.sleep().awake > 0 {
        last = world.step().unwrap();
        steps += 1;
        assert!(steps < 900, "{:?}", world.sleep());
    }
    assert!(last.contact_pairs >= cubes, "{last:?}");
    assert!(steps >= 30, "asleep before half a second");
    let ids: Vec<BodyId> = told(&mut world);
    assert_eq!(ids.len(), cubes + 1);
    let states = |world: &OwnBackend| ids.iter().map(|b| state(world, *b)).collect::<Vec<_>>();
    let before = states(&world);
    let touching = world.contacts().count();
    for step in 0..120 {
        let report = world.step().unwrap();
        assert_eq!(report.bodies, cubes + 1);
        assert_eq!(report.contact_pairs, last.contact_pairs, "step {step}");
    }
    assert_eq!(world.contacts().count(), touching);
    assert_eq!(states(&world), before);
    assert!(told(&mut world).is_empty());
    let report = world.sleep();
    assert_eq!((report.awake, report.asleep), (0, cubes));
    assert!(report.islands >= 1, "{report:?}");
    let resting = before.iter().filter(|state| state.sleeping);
    assert_eq!(resting.clone().count(), cubes);
    let still = |state: &BodyState| state.linear_velocity + state.angular_velocity == Vec3::ZERO;
    assert!(resting.clone().all(still));
    assert_eq!(world.colours().colours, 0, "a contact was solved");
}

/// A pile falls asleep where it would come to rest, not on its way there.
#[test]
fn a_pile_sleeps_where_it_would_rest() {
    let places = |can_sleep: bool| -> Vec<Vec3> {
        let mut world = world();
        let descs = pile_scene::descs(3, 3, can_sleep);
        let ids: Vec<_> = descs.iter().map(|d| world.add_body(d).unwrap()).collect();
        run(&mut world, 600);
        assert_eq!(world.sleep().awake == 0, can_sleep);
        ids.into_iter().map(|body| place(&world, body)).collect()
    };
    let pairs = places(true).into_iter().zip(places(false));
    let far = pairs.fold(0.0, |far: Real, (a, b)| far.max(a.distance(b)));
    assert!(far < 5e-3, "a cube sleeps {far} m from where it would rest");
}

#[test]
fn a_box_whose_floor_is_removed_wakes_and_falls() {
    for kind in [BodyKind::Static, BodyKind::Kinematic] {
        for away in 0..3 {
            let mut world = world();
            let slab = boxed(5.0, 0.5, 5.0);
            let floor = put(&mut world, kind, slab.clone(), -0.5 * Vec3::Y);
            let other = put(&mut world, kind, slab, Vec3::new(30.0, -0.5, 0.0));
            let tower = stack(&mut world, 3, 0.5 * Vec3::Y);
            let far = drop_in(&mut world, cube(), Vec3::new(30.0, 0.5, 0.0));
            settle(&mut world);
            let down = -9.0 * Vec3::Y;
            match (away, kind) {
                (0, _) => world.remove_body(floor).unwrap(),
                (1, BodyKind::Kinematic) => world
                    .set_kinematic_target(floor, down, Quat::IDENTITY)
                    .unwrap(),
                _ => world.set_pose(floor, down, Quat::IDENTITY, CLEAR).unwrap(),
            }
            world.step().unwrap();
            for body in &tower {
                assert!(!sleeps(&world, *body), "{kind:?}, {away}");
            }
            run(&mut world, 5);
            for body in tower {
                let speed = state(&world, body).linear_velocity.y;
                assert!(speed < -0.5, "{kind:?}, {away}: {speed}");
            }
            assert!(sleeps(&world, far), "{other:?} did not move");
        }
    }
}

#[test]
fn an_island_split_in_two_sleeps_in_two() {
    let mut world = world();
    ground(&mut world);
    let row = [0.0, 1.0, 2.0].map(|x| drop_in(&mut world, cube(), Vec3::new(x, 0.5, 0.0)));
    settle(&mut world);
    let islands = |world: &OwnBackend| (world.sleep().asleep, world.sleep().islands);
    assert_eq!(islands(&world), (3, 1));
    world.remove_body(row[1]).unwrap();
    assert_eq!(world.sleep().awake, 2, "its neighbours wake");
    settle(&mut world);
    assert_eq!(islands(&world), (2, 2));
    // Each is woken alone.
    world.apply_impulse(row[0], Vec3::Y).unwrap();
    assert!(!sleeps(&world, row[0]) && sleeps(&world, row[2]));
}

#[test]
fn a_body_that_cannot_sleep_keeps_its_island_awake() {
    let mut world = world();
    ground(&mut world);
    let under = drop_in(&mut world, cube(), 0.5 * Vec3::Y);
    let mut desc = BodyDesc::new(BodyKind::Dynamic, cube(), 1.5 * Vec3::Y);
    desc.can_sleep = false;
    // Without the right to sleep it does not start asleep either.
    desc.sleeping = true;
    let restless = world.add_body(&desc).unwrap();
    assert!(!sleeps(&world, restless));
    let alone = drop_in(&mut world, cube(), Vec3::new(5.0, 0.5, 0.0));
    run(&mut world, 300);
    assert!(!sleeps(&world, under) && !sleeps(&world, restless));
    assert!(sleeps(&world, alone));
    world.remove_body(restless).unwrap();
    settle(&mut world);
}

/// The hashes of a pile that sleeps, is hit by a ball, sleeps, loses a cube of its lowest layer
/// and sleeps again; and what woke.
fn slept(jobs: Option<&JobSystem>) -> (Vec<u64>, Vec<SleepReport>) {
    let mut world = world();
    let descs = pile_scene::descs(4, 4, true);
    let ids: Vec<_> = descs.iter().map(|d| world.add_body(d).unwrap()).collect();
    let far = Vec3::new(-20.0, 0.5, -20.0);
    drop_in(&mut world, cube(), far);
    let mut seen = Vec::new();
    let hashes = (0..900)
        .map(|tick| {
            match tick {
                400 => {
                    let at = Vec3::new(2.0, 12.0, 2.0);
                    let thrown = drop_in(&mut world, ball(0.4), at);
                    let down = -8.0 * Vec3::Y;
                    world.set_velocity(thrown, down, Vec3::ZERO).unwrap();
                }
                650 => world.remove_body(ids[8]).unwrap(),
                _ => {}
            }
            let mut stages = match jobs {
                Some(jobs) => world.stages_on(jobs),
                None => world.stages(),
            };
            while stages.run().unwrap().is_some() {}
            let hash = stages.hash();
            drop(stages);
            if matches!(tick, 399 | 420 | 649 | 651 | 899) {
                seen.push(world.sleep());
            }
            hash
        })
        .collect();
    (hashes, seen)
}

#[test]
fn the_hash_is_the_same_through_sleep_at_one_and_n_threads() {
    let one = slept(None);
    let awake: Vec<bool> = one.1.iter().map(|report| report.awake > 100).collect();
    assert_eq!(awake, [false, true, false, true, false], "{:?}", one.1);
    assert!(one.1.iter().all(|r| r.asleep > 0), "the far cube sleeps on");
    for threads in [1, 2, 4, 8, 12] {
        let jobs = JobSystem::new(threads).unwrap();
        assert!(one == slept(Some(&jobs)), "{threads} threads");
    }
}

/// A pile that sleeps and is woken by a touch only.
#[test]
fn a_pile_woken_by_a_touch_has_one_hash_at_any_number_of_threads() {
    let hashes = |threads: usize| {
        let jobs = JobSystem::new(threads).unwrap();
        let mut world = pile();
        let mut hashes = Vec::new();
        let mut step = |world: &mut OwnBackend| {
            world.step_on(&jobs).unwrap();
            hashes.push(world.state_hash());
        };
        for _ in 0..900 {
            if world.sleep().awake > 0 {
                step(&mut world);
            }
        }
        drop_in(&mut world, ball(0.3), Vec3::new(2.0, 11.0, 2.0));
        let mut most = 0;
        for _ in 0..120 {
            step(&mut world);
            most = most.max(world.sleep().awake);
        }
        assert_eq!(most, 91, "the touch woke the pile");
        hashes
    };
    let one = hashes(1);
    for threads in [2, 4, 8, 12] {
        assert_eq!(one, hashes(threads), "{threads} threads");
    }
}

#[test]
fn a_touch_wakes_what_it_reaches_and_no_more() {
    let (mut world, _, boxes) = resting(3);
    let falls = drop_in(&mut world, ball(0.3), Vec3::new(3.0, 2.0, 0.0));
    let mut woke = None;
    for step in 0..60 {
        world.step().unwrap();
        if !sleeps(&world, boxes[1]) {
            woke = Some(step);
            break;
        }
    }
    let woke = woke.unwrap();
    assert!(woke > 10, "awake at step {woke}, before the ball is there");
    let gap = place(&world, falls).y - 0.3 - 1.0;
    assert!(gap < 0.15, "{gap} m away");
    assert!(sleeps(&world, boxes[0]) && sleeps(&world, boxes[2]));
    let list = told(&mut world);
    assert!(list.contains(&boxes[1]) && !list.contains(&boxes[0]));
    // What it hits feels the blow.
    let hit = world.body(boxes[1]).unwrap().mass;
    assert!(hit > 0.0);
    settle(&mut world);
    assert!((place(&world, boxes[1]).y - 0.5).abs() < 2e-3);
}

/// A blow passes its momentum on, also in the step that wakes the body.
#[test]
fn a_sleeper_takes_the_whole_blow() {
    let hit = |sleeping: bool| {
        let mut world = weightless();
        let struck = if sleeping {
            put_asleep(&mut world, ball(0.5), Vec3::ZERO)
        } else {
            drop_in(&mut world, ball(0.5), Vec3::ZERO)
        };
        let thrown = drop_in(&mut world, ball(0.5), -1.5 * Vec3::X);
        world
            .set_velocity(thrown, 6.0 * Vec3::X, Vec3::ZERO)
            .unwrap();
        run(&mut world, 25);
        [struck, thrown].map(|b| state(&world, b).linear_velocity)
    };
    let [struck, thrown] = hit(true);
    assert!(struck.x > 2.9, "{struck}");
    assert_eq!([struck, thrown], hit(false));
}

fn push(x: Real) -> BodyLoad {
    BodyLoad::default().with_force(x * Vec3::X)
}

/// A cube asleep under a steady push that friction holds.
fn pushed() -> (OwnBackend, BodyId) {
    let mut world = world();
    ground(&mut world);
    let body = drop_in(&mut world, cube(), 0.5 * Vec3::Y);
    for step in 0..600 {
        if sleeps(&world, body) {
            for _ in 0..60 {
                world.add_loads(&[(body, push(900.0))]).unwrap();
                world.step().unwrap();
                assert!(sleeps(&world, body), "awake under the same load");
            }
            return (world, body);
        }
        assert!(step < 599, "awake under a steady load");
        world.add_loads(&[(body, push(900.0))]).unwrap();
        world.step().unwrap();
    }
    unreachable!()
}

#[test]
fn a_sleeper_under_a_steady_load_wakes_when_the_load_ends() {
    let (mut world, body) = pushed();
    world.step().unwrap();
    assert!(!sleeps(&world, body), "the load ended");
    settle(&mut world);
    // Nor does it wake for the load it no longer has.
    run(&mut world, 10);
    assert!(sleeps(&world, body));
}

/// Whether the load is given before the step or between its stages.
#[test]
fn a_changed_load_wakes_in_its_step() {
    let turned = BodyLoad::default().with_force(900.0 * Vec3::Z);
    let spun = push(900.0).with_torque(5.0 * Vec3::Y);
    let windy = push(900.0).with_drag(2.0, Vec3::X);
    for load in [push(901.0), push(-900.0), turned, spun, windy] {
        let mut hashes = Vec::new();
        for gap in 0..3 {
            let (mut world, body) = pushed();
            let mut stages = world.stages();
            for _ in 0..gap {
                stages.run().unwrap();
            }
            stages.add_loads(&[(body, load)]).unwrap();
            stages.finish().unwrap();
            assert!(!sleeps(&world, body), "{load:?} after {gap} stages");
            assert_ne!(state(&world, body).linear_velocity, Vec3::ZERO);
            hashes.push(world.state_hash());
        }
        assert!(hashes.iter().all(|h| *h == hashes[0]), "{load:?}");
    }
    // One given after the solve is for the next step.
    let (mut world, body) = pushed();
    let mut stages = world.stages();
    stages.add_loads(&[(body, push(900.0))]).unwrap();
    for _ in 0..3 {
        stages.run().unwrap();
    }
    stages.add_loads(&[(body, push(3_000.0))]).unwrap();
    stages.finish().unwrap();
    assert!(sleeps(&world, body));
    world.step().unwrap();
    assert!(!sleeps(&world, body));
}

/// A field asked at the place of the body changes in its last digits when the body stops for
/// good; that is no change.
#[test]
fn a_load_that_differs_by_a_rounding_lets_it_sleep() {
    let mut world = weightless();
    ground(&mut world);
    let body = drop_in(&mut world, cube(), 0.5 * Vec3::Y);
    let centre = -20.0 * Vec3::Y;
    let mut asleep = 0;
    for _ in 0..600 {
        let away = place(&world, body) - centre;
        let pull = -4_000.0 * away / away.length().powi(3);
        let load = BodyLoad::default().with_acceleration(pull);
        world.add_loads(&[(body, load)]).unwrap();
        world.step().unwrap();
        asleep += u32::from(sleeps(&world, body));
    }
    assert!(asleep > 450, "asleep in {asleep} of 600 steps");
}

#[test]
fn a_kinematic_body_wakes_what_it_touches_only_when_it_moves() {
    let mut world = world();
    let slab = boxed(3.0, 0.5, 3.0);
    let lift = put(&mut world, BodyKind::Kinematic, slab, -0.5 * Vec3::Y);
    let body = drop_in(&mut world, cube(), 0.5 * Vec3::Y);
    settle(&mut world);
    let aim = |world: &mut OwnBackend, y: Real| {
        let to = Vec3::new(0.0, y - 0.5, 0.0);
        world
            .set_kinematic_target(lift, to, Quat::IDENTITY)
            .unwrap();
        world.step().unwrap();
    };
    aim(&mut world, 0.0);
    assert!(sleeps(&world, body), "it is where it was");
    // Slower than what counts as rest, for longer than a body needs to sleep.
    for step in 1..=90_u8 {
        aim(&mut world, 0.0005 * Real::from(step));
        assert!(!sleeps(&world, body), "step {step}");
    }
    let up = place(&world, body).y;
    assert!((up - 0.545).abs() < 2e-3, "carried to {up}");
    settle(&mut world);
}

/// A kinematic body that is beside a sleeper only once it has arrived.
#[test]
fn what_arrives_in_a_sleeper_pushes_it_out() {
    for kind in [BodyKind::Static, BodyKind::Kinematic] {
        for way in 0..3 {
            let (mut world, _, boxes) = resting(2);
            let to = Vec3::new(-0.9, 0.5, 0.0);
            let from = if way == 0 { to } else { 40.0 * Vec3::Y };
            let wall = put(&mut world, kind, cube(), from);
            match (way, kind) {
                (0, _) => {}
                (1, BodyKind::Kinematic) => world
                    .set_kinematic_target(wall, to, Quat::IDENTITY)
                    .unwrap(),
                _ => {
                    run(&mut world, 3);
                    world.set_pose(wall, to, Quat::IDENTITY, CLEAR).unwrap();
                }
            }
            run(&mut world, 60);
            let x = place(&world, boxes[0]).x;
            assert!(x > 0.05, "{kind:?}, {way}: left at {x}");
            assert!(sleeps(&world, boxes[1]));
        }
    }
}

#[test]
fn every_call_that_touches_a_body_wakes_it() {
    type Touch = fn(&mut OwnBackend, BodyId);
    let touches: [(&str, Touch); 5] = [
        ("velocity", |w, b| {
            w.set_velocity(b, Vec3::X, Vec3::ZERO).unwrap();
        }),
        ("place", |w, b| {
            let to = Vec3::new(1.0, 9.0, 0.0);
            w.set_pose(b, to, Quat::IDENTITY, CLEAR).unwrap();
        }),
        ("force", |w, b| w.apply_force(b, 1e4 * Vec3::Y).unwrap()),
        ("impulse", |w, b| w.apply_impulse(b, Vec3::Y).unwrap()),
        ("impulse at a point", |w, b| {
            w.apply_impulse_at_point(b, Vec3::Y, Vec3::ZERO).unwrap();
        }),
    ];
    for (name, touch) in touches {
        let (mut world, _, boxes) = resting(3);
        touch(&mut world, boxes[2]);
        assert!(!sleeps(&world, boxes[2]), "{name}");
        assert_eq!(told(&mut world), [boxes[2]], "{name}, before the step");
        world.step().unwrap();
        assert_eq!(told(&mut world), [boxes[2]], "{name}, after it");
        assert!(sleeps(&world, boxes[1]), "{name}");
    }
}

/// A call starts the time of rest again, also for a body that is awake.
#[test]
fn a_body_that_is_touched_again_and_again_does_not_sleep() {
    let mut world = weightless();
    let body = drop_in(&mut world, ball(0.5), Vec3::ZERO);
    for step in 0..200 {
        if step % 20 == 0 {
            world.set_velocity(body, Vec3::ZERO, Vec3::ZERO).unwrap();
        }
        world.step().unwrap();
        assert!(!sleeps(&world, body), "step {step}");
    }
    run(&mut world, 30);
    assert!(sleeps(&world, body));
}

/// A load too great to calculate with wakes a sleeper and harms nobody beside it.
#[test]
fn a_load_that_overflows_harms_no_sleeper_beside_it() {
    let most = BodyLoad::default().with_force(Real::MAX * Vec3::X);
    let mut world = world();
    ground(&mut world);
    let tower = stack(&mut world, 2, 0.5 * Vec3::Y);
    settle(&mut world);
    world.add_loads(&[(tower[0], most)]).unwrap();
    run(&mut world, 120);
    let calm = state(&world, tower[1]);
    assert!((calm.position.y - 0.5).abs() < 0.05, "{calm:?}");
}

/// A body moved by hand off the lowest of a stack, or that lowest one, lets the others fall.
#[test]
fn what_stood_on_a_moved_or_removed_sleeper_falls() {
    for remove in [false, true] {
        let mut world = world();
        ground(&mut world);
        let tower = stack(&mut world, 3, 0.5 * Vec3::Y);
        settle(&mut world);
        if remove {
            world.remove_body(tower[0]).unwrap();
        } else {
            let to = Vec3::new(9.0, 0.5, 0.0);
            world.set_pose(tower[0], to, Quat::IDENTITY, CLEAR).unwrap();
        }
        settle(&mut world);
        let heights = [tower[1], tower[2]].map(|b| place(&world, b).y);
        assert!((heights[0] - 0.5).abs() < 5e-3, "{heights:?}");
        assert!((heights[1] - 1.5).abs() < 5e-3, "{heights:?}");
    }
}

#[test]
fn a_body_that_starts_asleep_stays_as_it_is_until_something_wakes_it() {
    let mut world = world();
    ground(&mut world);
    // One in the air, and a stack whose places are a little too deep, as a save may have them.
    let hung = put_asleep(&mut world, cube(), 30.0 * Vec3::Y);
    let heights = [0.4999, 1.4998, 2.4997];
    let tower = heights.map(|y| put_asleep(&mut world, cube(), Vec3::new(4.0, y, 0.0)));
    let before = [hung, tower[0], tower[1], tower[2]].map(|b| state(&world, b));
    assert!(before.iter().all(|state| state.sleeping));
    run(&mut world, 30);
    let after = [hung, tower[0], tower[1], tower[2]].map(|b| state(&world, b));
    assert_eq!(before, after);
    // The first step has found who stands on whom.
    let report = world.sleep();
    assert_eq!((report.asleep, report.islands), (4, 2));
    assert_eq!(world.step().unwrap().contact_pairs, 3);
    world.remove_body(tower[0]).unwrap();
    run(&mut world, 10);
    assert!(state(&world, tower[2]).linear_velocity.y < -1.0);
    assert!(sleeps(&world, hung));
}

/// What holds a sleeper may go before any step has found that it does.
#[test]
fn a_support_removed_before_the_first_step_is_missed() {
    for lowest in [false, true] {
        let mut world = world();
        let floor = ground(&mut world);
        let tower = [0.4999, 1.4998].map(|y| put_asleep(&mut world, cube(), y * Vec3::Y));
        let gone = if lowest { tower[0] } else { floor };
        world.remove_body(gone).unwrap();
        run(&mut world, 10);
        let speed = state(&world, tower[1]).linear_velocity.y;
        assert!(speed < -1.0, "lowest: {lowest}, {speed} m/s");
    }
}

/// Bodies put back asleep beside a pile that sleeps already join it, and one put into a body
/// that is awake wakes.
#[test]
fn a_sleeper_put_beside_others_joins_them_and_one_beside_an_awake_body_wakes() {
    let (mut world, _, boxes) = resting(1);
    let over = put_asleep(&mut world, cube(), 1.4999 * Vec3::Y);
    world.step().unwrap();
    assert!(sleeps(&world, over) && sleeps(&world, boxes[0]));
    assert_eq!(world.sleep().islands, 1);
    world.apply_impulse(boxes[0], Vec3::Y).unwrap();
    assert!(!sleeps(&world, over), "one island");
    settle(&mut world);

    let awake = drop_in(&mut world, cube(), Vec3::new(9.0, 0.6, 0.0));
    let beside = put_asleep(&mut world, cube(), Vec3::new(9.99, 0.6, 0.0));
    world.step().unwrap();
    assert!(!sleeps(&world, awake) && !sleeps(&world, beside));
}

#[test]
fn a_sleeper_that_was_removed_before_a_step_leaves_nothing() {
    let mut world = world();
    ground(&mut world);
    let gone = put_asleep(&mut world, cube(), 0.4999 * Vec3::Y);
    world.remove_body(gone).unwrap();
    let new = drop_in(&mut world, cube(), 3.0 * Vec3::Y);
    assert!(!sleeps(&world, new));
    let report = world.step().unwrap();
    assert_eq!((report.bodies, report.contact_pairs), (2, 0));
    settle(&mut world);
    assert_eq!(world.step().unwrap().contact_pairs, 1);
}

/// Slow is not at rest: a body that nothing holds and that gains speed falls on, however weak
/// the gravity.
#[test]
fn a_body_that_falls_slowly_does_not_stop_in_the_air() {
    let mut world = world();
    let mut desc = BodyDesc::new(BodyKind::Dynamic, ball(0.5), Vec3::ZERO);
    desc.gravity_scale = 0.002;
    let feather = world.add_body(&desc).unwrap();
    desc.position = 5.0 * Vec3::X;
    desc.gravity_scale = 0.0;
    let floats = world.add_body(&desc).unwrap();
    run(&mut world, 600);
    let wanted = -0.002 * 9.81 * 10.0;
    let speed = state(&world, feather).linear_velocity.y;
    assert!((speed / wanted - 1.0).abs() < 1e-3, "{speed}, not {wanted}");
    assert!(sleeps(&world, floats));
}

/// A long thin body that turns slowly moves fast at its ends.
#[test]
fn a_slow_turn_of_a_long_body_is_no_rest() {
    for (half, rests) in [(0.5, true), (6.0, false)] {
        let mut world = weightless();
        let plank = drop_in(&mut world, boxed(half, 0.1, 0.1), Vec3::ZERO);
        world
            .set_velocity(plank, Vec3::ZERO, 0.03 * Vec3::Y)
            .unwrap();
        run(&mut world, 120);
        assert_eq!(sleeps(&world, plank), rests, "{half}");
    }
}

/// An overlap that is pushed apart moves its bodies although their speeds end at nothing.
#[test]
fn a_body_that_is_pushed_out_does_not_sleep_half_way() {
    let mut world = world();
    ground(&mut world);
    let deep = drop_in(&mut world, cube(), 0.1 * Vec3::Y);
    settle(&mut world);
    let up = place(&world, deep).y;
    assert!((up - 0.5).abs() < 5e-3, "asleep at {up}");
}

/// Waking a stack leaves it as it was: its contacts still carry it.
#[test]
fn a_stack_that_wakes_does_not_jump() {
    let mut world = world();
    ground(&mut world);
    let tower = stack(&mut world, 5, 0.5 * Vec3::Y);
    settle(&mut world);
    let before: Vec<_> = tower.iter().map(|b| place(&world, *b)).collect();
    world
        .set_velocity(tower[2], Vec3::ZERO, Vec3::ZERO)
        .unwrap();
    assert_eq!(world.sleep().awake, 5);
    let mut most: Real = 0.0;
    for _ in 0..20 {
        world.step().unwrap();
        for body in &tower {
            most = most.max(state(&world, *body).linear_velocity.length());
        }
    }
    assert!(most < 2e-3, "{most} m/s");
    for (body, was) in tower.iter().zip(before) {
        let off = place(&world, *body).distance(was);
        assert!(off < 1e-4, "{off} m");
    }
}

/// What a sleeper stands on, and how hard, can still be asked.
#[test]
fn the_contacts_of_a_sleeper_carry_its_weight() {
    let (world, floor, boxes) = resting(2);
    let areas: Vec<_> = world.contacts().collect();
    assert_eq!(areas.len(), 2);
    for (area, body) in areas.iter().zip(boxes) {
        assert_eq!(area.bodies, [floor, body]);
        let held: Real = area.points().map(|point| point.force).sum();
        let weight = state(&world, body).mass * 9.81;
        assert!((held / weight - 1.0).abs() < 1e-2, "{held} of {weight}");
    }
}

/// Everything a step gives of the bodies, with their places told from `origin`.
fn seen(world: &OwnBackend, bodies: &[BodyId], origin: Vec3) -> Vec<(bool, Vec<Real>)> {
    let of = |body: &BodyId| {
        let state = state(world, *body);
        let mut all = (state.position - origin).to_array().to_vec();
        all.extend(state.rotation.to_array());
        all.extend(state.linear_velocity.to_array());
        all.extend(state.angular_velocity.to_array());
        (state.sleeping, all)
    };
    bodies.iter().map(of).collect()
}

/// A stack and a ball a million kilometres away fall asleep in the same step as here, keep their
/// bits while they sleep, and wake to the same bits. `f32` has no such grid (`far.rs`).
#[test]
fn an_island_far_away_sleeps_and_wakes_with_the_same_bits() {
    if Real::MANTISSA_DIGITS == f32::MANTISSA_DIGITS {
        return;
    }
    let step = GRID as Real;
    let away = Vec3::new(1.0e9 + step, -1.0e9, 7.0e8 - 3.0 * step);
    let run = |origin: Vec3| {
        let mut world = world();
        let slab = boxed(9.0, 0.5, 9.0);
        put(&mut world, BodyKind::Static, slab, origin - 0.5 * Vec3::Y);
        let mut bodies = stack(&mut world, 4, origin + Vec3::new(0.25, 0.5, 0.0));
        let other = origin + Vec3::new(1.3125, 0.5, 0.125);
        bodies.push(drop_in(&mut world, cube(), other));
        let mut steps = Vec::new();
        for tick in 0..700 {
            if tick == 400 {
                let at = origin + Vec3::new(0.375, 6.0, 0.0);
                bodies.push(drop_in(&mut world, boxed(0.25, 0.25, 0.25), at));
            }
            world.step().unwrap();
            steps.push(seen(&world, &bodies, origin));
        }
        steps
    };
    let near = run(Vec3::ZERO);
    let asleep = |tick: usize| near[tick].iter().filter(|(asleep, _)| *asleep).count();
    assert_eq!((asleep(0), asleep(399), asleep(440)), (0, 5, 1));
    assert_eq!(near[380], near[399], "asleep, it keeps its bits");
    for (tick, (near, far)) in near.iter().zip(run(away)).enumerate() {
        assert_eq!(*near, far, "step {tick}");
    }
}

/// The hash knows who sleeps: two worlds alike but for that go different ways.
#[test]
fn the_state_hash_sees_who_sleeps() {
    let hash = |asleep: bool| {
        let mut world = weightless();
        if asleep {
            put_asleep(&mut world, ball(0.5), Vec3::ZERO);
        } else {
            drop_in(&mut world, ball(0.5), Vec3::ZERO);
        }
        world.state_hash()
    };
    assert_ne!(hash(true), hash(false));
}
