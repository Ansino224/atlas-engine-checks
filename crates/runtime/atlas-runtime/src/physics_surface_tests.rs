//! One-way colliders and surfaces that move in scenes (PH-14): the fields of `Collider` and of a
//! part of `Colliders` reach the body, bodies and characters obey them, and they are saved.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::collections::BTreeMap;

use atlas_input::{ActionSample, TickInput};
use atlas_math::{Real, Vec3};
use atlas_physics::{ColliderDesc, OneWay, QueryFilter, Shape};
use atlas_scene::LocalTransform;

use crate::physics::{one_way_of, Collider, ColliderPart, CollisionLayers};
use crate::project::{run_project, InputFeed, ProjectRun};
use crate::run_state_tests::{entity, hashes, lines_with, Folder};

const SHELF: &str = "one_way: true";

/// A body with a box; `collider` is more of its `Collider` and `more` its other components.
fn body(id: &str, kind: &str, place: &str, half: [f64; 3], collider: &str, more: &str) -> String {
    format!(
        "    {{ id: \"{id}\", transform: {{ {place} }}, RigidBody: {{ kind: \"{kind}\", ccd: false }}, \
         Collider: {{ shape: \"box\", half_extents: {{ x: {:?}, y: {:?}, z: {:?} }}, {collider} }}{more} }},\n",
        half[0], half[1], half[2]
    )
}

fn at(x: f64, y: f64, z: f64) -> String {
    format!("position: [{x:?}, {y:?}, {z:?}]")
}

fn open(folder: &Folder, threads: usize) -> ProjectRun {
    run_project(folder.path(), |p| {
        p.threads(threads);
    })
    .unwrap()
}

fn place(run: &ProjectRun, id: &str) -> Vec3 {
    let world = &run.host().sim().world;
    let found = world.get::<LocalTransform>(entity(run, id)).unwrap();
    found.0.translation
}

/// Gives `id` a velocity change of `by` m/s.
fn throw(run: &mut ProjectRun, id: &str, by: Vec3) {
    let entity = entity(run, id);
    let resources = &mut run.host.sim_mut().resources;
    let physics = resources.get_mut::<crate::physics::Physics>().unwrap();
    let body = physics.body_of(entity).unwrap();
    let mass = physics.backend().body(body).unwrap().mass;
    let backend = physics.backend_mut();
    backend.apply_impulse(body, by * mass).unwrap();
}

/// A floor, a shelf 2 m over it, and a crate under the shelf.
fn shelf(collider: &str, place: &str) -> String {
    body(
        "ent_floor1",
        "static",
        &at(0.0, -0.5, 0.0),
        [9.0, 0.5, 9.0],
        "",
        "",
    ) + &body("ent_shelf1", "static", place, [2.0, 0.1, 2.0], collider, "")
        + &body(
            "ent_crate1",
            "dynamic",
            &at(0.0, 0.25, 0.0),
            [0.25; 3],
            "",
            "",
        )
}

#[test]
fn the_defaults_are_a_plain_collider() {
    let plain = ColliderDesc::new(Shape::Sphere { radius: 1.0 });
    let (one, part) = (Collider::default(), ColliderPart::default());
    for (on, way, angle, velocity) in [
        (
            one.one_way,
            one.one_way_direction,
            one.one_way_angle,
            one.surface_velocity,
        ),
        (
            part.one_way,
            part.one_way_direction,
            part.one_way_angle,
            part.surface_velocity,
        ),
    ] {
        assert_eq!(one_way_of(on, way, angle), plain.one_way);
        assert_eq!(velocity, plain.surface_velocity);
        // Switched on alone, it is the default of the physics: held from above, to 45 degrees.
        let on = one_way_of(true, way, angle).unwrap();
        let wanted = OneWay::default();
        assert_eq!(on.direction, wanted.direction);
        assert!((on.angle - wanted.angle).abs() < 1e-6, "{on:?}");
    }
}

#[test]
fn a_crate_goes_up_through_a_shelf_of_the_scene_and_lands() {
    let parts = "    { id: \"ent_shelf1\", transform: { position: [0.0, 2.0, 0.0] }, \
                 RigidBody: { kind: \"static\", ccd: false }, Colliders: { parts: [ \
                 { shape: \"box\", half_extents: { x: 1.0, y: 0.1, z: 2.0 }, position: { x: -1.0, y: 0.0, z: 0.0 }, one_way: true }, \
                 { shape: \"box\", half_extents: { x: 1.0, y: 0.1, z: 2.0 }, position: { x: 1.0, y: 0.0, z: 0.0 }, one_way: true } ] } },\n";
    let whole = shelf(SHELF, &at(0.0, 2.0, 0.0));
    let floor = whole.lines().next().unwrap().to_owned() + "\n";
    let crate_ = whole.lines().last().unwrap().to_owned() + "\n";
    for (scene, what) in [
        (whole.clone(), "a Collider"),
        (floor + parts + &crate_, "parts of Colliders"),
    ] {
        let folder = Folder::new(&scene, &[]);
        let mut run = open(&folder, 1);
        hashes(&mut run, 10);
        throw(&mut run, "ent_crate1", Vec3::new(0.0, 8.0, 0.0));
        hashes(&mut run, 40);
        assert!(place(&run, "ent_crate1").y > 2.5, "{what}");
        hashes(&mut run, 200);
        let end = place(&run, "ent_crate1");
        assert!((end.y - 2.35).abs() < 0.01, "{what}: {end:?}");
        assert_eq!(run.diagnostic_lines().unwrap(), Vec::<String>::new());
    }
    // The same shelf without the field stops it.
    let folder = Folder::new(&shelf("", &at(0.0, 2.0, 0.0)), &[]);
    let mut run = open(&folder, 1);
    hashes(&mut run, 10);
    throw(&mut run, "ent_crate1", Vec3::new(0.0, 8.0, 0.0));
    hashes(&mut run, 240);
    assert!(place(&run, "ent_crate1").y < 0.3);
}

#[test]
fn the_side_follows_the_mirror_and_the_scale_of_the_entity() {
    // Upside down by a negative scale: what was up is down, so it holds from below.
    let up = Vec3::new(0.0, 8.0, 0.0);
    for (scale, passes) in [("1.5, 2.0, 0.5", true), ("1.0, -1.0, 1.0", false)] {
        let place_ = format!("position: [0.0, 2.0, 0.0], scale: [{scale}]");
        let folder = Folder::new(&shelf(SHELF, &place_), &[]);
        let mut run = open(&folder, 1);
        hashes(&mut run, 10);
        throw(&mut run, "ent_crate1", up);
        hashes(&mut run, 240);
        let end = place(&run, "ent_crate1").y;
        assert_eq!(end > 2.0, passes, "{scale}: {end}");
    }
    // A belt scaled to three times its length, or mirrored, keeps its speed.
    for (scale, speed) in [("3.0, 1.0, 1.0", 1.0), ("-1.0, 1.0, 1.0", -1.0)] {
        let belt = "surface_velocity: { x: 1.0, y: 0.0, z: 0.0 }";
        let place_ = format!("position: [0.0, 2.0, 0.0], scale: [{scale}]");
        let scene = body("ent_belt1", "static", &place_, [3.0, 0.1, 2.0], belt, "")
            + &body(
                "ent_crate1",
                "dynamic",
                &at(0.0, 2.35, 0.0),
                [0.25; 3],
                "",
                "",
            );
        let folder = Folder::new(&scene, &[]);
        let mut run = open(&folder, 1);
        hashes(&mut run, 60);
        let start = place(&run, "ent_crate1").x;
        hashes(&mut run, 60);
        let moved = place(&run, "ent_crate1").x - start;
        assert!((moved - speed).abs() < 0.01, "{scale}: {moved}");
    }
}

#[test]
fn a_part_of_colliders_carries_what_lies_on_it() {
    let belt = "    { id: \"ent_belt1\", transform: { position: [0.0, 2.0, 0.0] }, \
                RigidBody: { kind: \"static\", ccd: false }, Colliders: { parts: [ \
                { shape: \"box\", half_extents: { x: 5.0, y: 0.1, z: 2.0 }, \
                surface_velocity: { x: 1.0, y: 0.0, z: 0.0 } } ] } },\n";
    let load = body(
        "ent_crate1",
        "dynamic",
        &at(0.0, 2.35, 0.0),
        [0.25; 3],
        "",
        "",
    );
    let folder = Folder::new(&(belt.to_owned() + &load), &[]);
    let mut run = open(&folder, 1);
    hashes(&mut run, 60);
    let start = place(&run, "ent_crate1").x;
    hashes(&mut run, 60);
    let moved = place(&run, "ent_crate1").x - start;
    assert!((moved - 1.0).abs() < 0.01, "{moved}");
}

#[test]
fn a_crate_drops_through_when_its_mask_leaves_the_shelf_out() {
    let layer = ", CollisionLayers: { layers: \"3\", mask: \"\", contact_events: false }";
    let scene = body(
        "ent_floor1",
        "static",
        &at(0.0, -0.5, 0.0),
        [9.0, 0.5, 9.0],
        "",
        "",
    ) + &body(
        "ent_shelf1",
        "static",
        &at(0.0, 2.0, 0.0),
        [2.0, 0.1, 2.0],
        SHELF,
        layer,
    ) + &body(
        "ent_crate1",
        "dynamic",
        &at(0.0, 2.35, 0.0),
        [0.25; 3],
        "",
        "",
    );
    let folder = Folder::new(&scene, &[]);
    let mut run = open(&folder, 1);
    hashes(&mut run, 60);
    assert!((place(&run, "ent_crate1").y - 2.35).abs() < 0.01);
    let crate_ = entity(&run, "ent_crate1");
    let without = CollisionLayers {
        mask: "0".to_owned(),
        ..CollisionLayers::default()
    };
    run.host.sim_mut().world.insert(crate_, without);
    hashes(&mut run, 6);
    // Let go while it is still inside: it falls on.
    let inside = place(&run, "ent_crate1").y;
    assert!(inside < 2.32 && inside > 1.8, "{inside}");
    assert!(run.host.sim_mut().world.remove::<CollisionLayers>(crate_));
    hashes(&mut run, 120);
    let end = place(&run, "ent_crate1").y;
    assert!((end - 0.25).abs() < 0.01, "{end}");
}

#[test]
fn a_belt_switched_on_in_the_run_wakes_its_crates() {
    let scene = body(
        "ent_belt1",
        "static",
        &at(0.0, -0.5, 0.0),
        [9.0, 0.5, 2.0],
        "",
        "",
    ) + &body(
        "ent_crate1",
        "dynamic",
        &at(0.0, 0.25, 0.0),
        [0.25; 3],
        "",
        "",
    );
    let folder = Folder::new(&scene, &[]);
    let mut run = open(&folder, 1);
    hashes(&mut run, 300);
    let crate_ = entity(&run, "ent_crate1");
    let sleeping = |run: &ProjectRun| {
        let physics = run.physics().unwrap();
        let body = physics.body_of(crate_).unwrap();
        physics.backend().body(body).unwrap().sleeping
    };
    assert!(sleeping(&run));
    let belt = entity(&run, "ent_belt1");
    let set = |run: &mut ProjectRun, speed: Real| {
        let world = &mut run.host.sim_mut().world;
        let collider = world.get_mut::<Collider>(belt).unwrap();
        collider.surface_velocity = Vec3::new(speed, 0.0, 0.0);
    };
    set(&mut run, 1.0);
    hashes(&mut run, 60);
    let start = place(&run, "ent_crate1").x;
    hashes(&mut run, 60);
    let moved = place(&run, "ent_crate1").x - start;
    assert!((moved - 1.0).abs() < 0.01, "{moved}");
    set(&mut run, 0.0);
    hashes(&mut run, 60);
    let start = place(&run, "ent_crate1").x;
    hashes(&mut run, 240);
    assert!((place(&run, "ent_crate1").x - start).abs() < 0.01);
    assert!(sleeping(&run), "a belt that stands still lets them sleep");
}

/// What a person presses from now on: `jump` in tick `jump` (none past the end) and `drop` while
/// in `drop`, both counted from the next tick.
fn press(run: &mut ProjectRun, jump: u64, drop: std::ops::Range<u64>) {
    let held = |pressed: bool| ActionSample {
        value: 1.0,
        down: true,
        pressed,
        released: false,
    };
    let mut ticks = BTreeMap::new();
    let next = run.ticks();
    for tick in 0..600 {
        let mut input = TickInput::new(next + tick);
        if tick == jump {
            input.actions.insert("jump".to_owned(), held(true));
        }
        if drop.contains(&tick) {
            let pressed = tick == drop.start;
            input.actions.insert("drop".to_owned(), held(pressed));
        }
        ticks.insert(next + tick, input);
    }
    run.input = InputFeed::Replay(ticks);
}

/// A floor, two shelves over it, a belt beside them, and a character under the shelves.
fn course() -> String {
    let belt = "surface_velocity: { x: 0.0, y: 0.0, z: 1.0 }";
    body(
        "ent_floor1",
        "static",
        &at(0.0, -0.5, 0.0),
        [9.0, 0.5, 9.0],
        "",
        "",
    ) + &body(
        "ent_shelf1",
        "static",
        &at(0.0, 2.0, 0.0),
        [2.0, 0.1, 2.0],
        SHELF,
        "",
    ) + &body(
        "ent_shelf2",
        "static",
        &at(0.0, 4.5, 0.0),
        [2.0, 0.1, 2.0],
        SHELF,
        "",
    ) + &body(
        "ent_belt1",
        "static",
        &at(5.0, 0.2, 0.0),
        [1.0, 0.2, 6.0],
        belt,
        "",
    ) + "    { id: \"ent_walker1\", transform: { position: [0.0, 0.95, 0.0] }, \
           CharacterController: { radius: 0.3, half_height: 0.6, jump_speed: 8.0 } },\n"
        + "    { id: \"ent_rider01\", transform: { position: [5.0, 1.35, -4.0] }, \
           CharacterController: { radius: 0.3, half_height: 0.6, jump_speed: 0.0 } },\n"
}

#[test]
fn a_character_jumps_up_and_drops_down_with_its_actions_and_rides_a_belt() {
    let folder = Folder::new(&course(), &[]);
    let mut run = open(&folder, 1);
    press(&mut run, 20, 200..201);
    hashes(&mut run, 20);
    let floor = place(&run, "ent_walker1").y;
    let start = place(&run, "ent_rider01").z;
    hashes(&mut run, 160);
    let shelf = place(&run, "ent_walker1").y;
    assert!((shelf - floor - 2.1).abs() < 0.005, "{floor} {shelf}");
    let moved = place(&run, "ent_rider01").z - start;
    assert!((moved - 160.0 / 60.0).abs() < 0.02, "{moved}");
    hashes(&mut run, 100);
    let end = place(&run, "ent_walker1").y;
    assert!((end - floor).abs() < 0.005, "{floor} {end}");
    assert_eq!(run.diagnostic_lines().unwrap(), Vec::<String>::new());
}

/// Crates on their way up, on and under the shelves, on the belt, and the characters.
fn everything() -> String {
    let mut out = course();
    for i in 1..=6_u8 {
        let x = f64::from(i % 3) * 0.7 - 0.7;
        let start = at(x, 0.3 + 0.6 * f64::from(i / 3), 1.2);
        out += &body(
            &format!("ent_crate{i}"),
            "dynamic",
            &start,
            [0.25; 3],
            "",
            "",
        );
        let start = at(5.0, 0.7 + 0.6 * f64::from(i), -3.0);
        out += &body(
            &format!("ent_parcel{i}"),
            "dynamic",
            &start,
            [0.25; 3],
            "",
            "",
        );
    }
    out
}

fn started(folder: &Folder, threads: usize) -> ProjectRun {
    let mut run = open(folder, threads);
    press(&mut run, 20, 200..201);
    hashes(&mut run, 10);
    for i in 1..=6_u8 {
        let up = Vec3::new(0.1, 6.0 + 0.4 * Real::from(i), 0.0);
        throw(&mut run, &format!("ent_crate{i}"), up);
    }
    run
}

#[test]
fn surfaces_of_a_scene_hash_the_same_at_1_and_4_threads() {
    let folder = Folder::new(&everything(), &[]);
    let run_at = |threads: usize| {
        let mut run = started(&folder, threads);
        let mut out = Vec::new();
        for _ in 0..300 {
            run.step().unwrap();
            out.push((run.state_hash().unwrap(), run.physics_hash().unwrap()));
        }
        out
    };
    assert_eq!(run_at(1), run_at(4));
}

#[test]
fn a_save_in_the_middle_of_a_platform_goes_on_the_same() {
    let folder = Folder::new(&everything(), &[]);
    for threads in [1, 4] {
        // Crates are inside the lower shelf, the character too.
        let mut run = started(&folder, threads);
        hashes(&mut run, 20);
        let inside = (1..=6).filter(|i| {
            let y = place(&run, &format!("ent_crate{i}")).y;
            (1.65..2.35).contains(&y)
        });
        assert!(inside.count() > 0, "some crate is in the shelf");
        run.save_slot("held").unwrap();
        let whole = hashes(&mut run, 240);
        run.load_slot("held").unwrap();
        press(&mut run, u64::MAX, 170..171);
        assert_eq!(hashes(&mut run, 240), whole, "{threads} threads, loaded");
        let mut new = open(&folder, threads);
        new.load_slot("held").unwrap();
        press(&mut new, u64::MAX, 170..171);
        assert_eq!(hashes(&mut new, 240), whole, "{threads} threads, a new run");
        assert_eq!(new.diagnostic_lines().unwrap(), Vec::<String>::new());
    }
}

#[test]
fn a_side_that_is_no_way_is_a_coded_error() {
    let bad = "one_way: true, one_way_direction: { x: 0.0, y: 0.0, z: 0.0 }";
    let folder = Folder::new(&shelf(bad, &at(0.0, 2.0, 0.0)), &[]);
    let mut run = open(&folder, 1);
    hashes(&mut run, 10);
    let lines = lines_with(&mut run, "ATL-PHYS-0002");
    assert_eq!(lines.len(), 1, "named once: {lines:?}");
    assert!(
        lines[0].contains("ent_shelf1") && lines[0].contains("one-way direction"),
        "{lines:?}"
    );
    let physics = run.physics().unwrap();
    let up = physics
        .backend()
        .cast_ray(Vec3::Y, Vec3::Y, 9.0, QueryFilter::default());
    assert_eq!(up.unwrap(), None, "no shelf was made");
}
