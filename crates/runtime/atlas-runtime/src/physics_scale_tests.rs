//! The scale and the moves of body entities in a run (L-runtime-19): a collider has the size its
//! entity is drawn with (its own scale and its parents', mirrored, turned or uneven, as far as the
//! shape can), what it cannot have is named once, a static body follows its entity and its
//! parents, and what rests on it wakes.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use atlas_ecs::{Entity, World};
use atlas_math::{Quat, Real, Vec3};
use atlas_physics::{BodyState, QueryFilter};
use atlas_scene::{LocalTransform, Parent, WorldMatrix};

use crate::project::{run_project, ProjectRun, SceneId};

/// A temporary project folder, removed on drop.
struct Folder(PathBuf);

impl Folder {
    fn new(scene: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("atlas-runtime-scale-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("scenes")).unwrap();
        std::fs::write(
            dir.join("project.atl"),
            "//! atlas project 1\n{ name: \"scale\", engine_api: \"0.1..0.2\", trust: \"full\", \
             entry_scene: \"scenes/main.atl\", settings: \"settings.atl\" }\n",
        )
        .unwrap();
        std::fs::write(dir.join("settings.atl"), "//! atlas settings 1\n{}\n").unwrap();
        std::fs::write(dir.join("scenes/main.atl"), scene).unwrap();
        Self(dir)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A run of a scene of `entities` (rows) and the parents `under` (child, parent).
fn run(entities: &str, under: &[(&str, &str)]) -> ProjectRun {
    let relations: Vec<String> = under
        .iter()
        .map(|(child, parent)| {
            format!("    {{ kind: \"parent\", from: \"{child}\", to: \"{parent}\" }},\n")
        })
        .collect();
    let relations = relations.concat();
    let folder = Folder::new(&format!(
        "//! atlas scene 1\n{{\n  entities: [\n{entities}  ],\n  relations: [\n{relations}  ],\n}}\n"
    ));
    run_project(&folder.0, |_| {}).unwrap()
}

/// A body entity; `transform` and `collider` are the text inside the braces.
fn body(id: &str, kind: &str, transform: &str, collider: &str) -> String {
    format!(
        "    {{ id: \"{id}\", transform: {{ {transform} }}, RigidBody: {{ kind: \"{kind}\", ccd: false }}, \
         Collider: {{ {collider} }} }},\n"
    )
}

fn holder(id: &str, transform: &str) -> String {
    format!("    {{ id: \"{id}\", transform: {{ {transform} }} }},\n")
}

const BOX: &str = "shape: \"box\"";

fn find(world: &mut World, id: &str) -> Entity {
    let mut found = None;
    world
        .for_each::<(&SceneId,)>(|entity, (scene_id,)| {
            if scene_id.0 == id {
                found = Some(entity);
            }
        })
        .unwrap();
    found.unwrap()
}

fn edit(run: &mut ProjectRun, id: &str, f: impl FnOnce(&mut LocalTransform)) {
    let world = &mut run.host.sim_mut().world;
    let entity = find(world, id);
    f(world.get_mut::<LocalTransform>(entity).unwrap());
}

fn state(run: &mut ProjectRun, id: &str) -> BodyState {
    let entity = find(&mut run.host.sim_mut().world, id);
    let physics = run.physics().unwrap();
    physics
        .backend()
        .body(physics.body_of(entity).unwrap())
        .unwrap()
}

fn steps(run: &mut ProjectRun, ticks: u32) {
    for _ in 0..ticks {
        run.step().unwrap();
    }
}

/// How far a ray from `from` goes along `way` before it meets a collider.
fn hit(run: &ProjectRun, from: Vec3, way: Vec3) -> Option<Real> {
    let backend = run.physics().unwrap().backend();
    backend
        .cast_ray(from, way, 1000.0, QueryFilter::default())
        .unwrap()
        .map(|hit| hit.distance)
}

/// The half sizes of what stands at the origin, as rays from 100 m away meet it.
fn reach(run: &ProjectRun) -> Vec3 {
    let along = |way: Vec3| hit(run, way * -100.0, way).map_or(Real::NAN, |far| 100.0 - far);
    Vec3::new(along(Vec3::X), along(Vec3::Y), along(Vec3::Z))
}

fn near(a: Vec3, b: Vec3) -> bool {
    (a - b).abs().max_element() < 1.0e-5
}

fn lines_of(run: &mut ProjectRun, code: &str) -> Vec<String> {
    let lines = run.diagnostic_lines().unwrap();
    lines.into_iter().filter(|l| l.contains(code)).collect()
}

/// One static body at the origin under `parents` (the outermost first), stepped once.
fn stood(parents: &[&str], transform: &str, collider: &str) -> ProjectRun {
    let names: Vec<String> = (0..parents.len())
        .map(|i| format!("ent_holder{i}"))
        .collect();
    let mut entities: String = names
        .iter()
        .zip(parents)
        .map(|(name, transform)| holder(name, transform))
        .collect();
    entities += &body("ent_thing", "static", transform, collider);
    let chain: Vec<&str> = names
        .iter()
        .map(String::as_str)
        .chain(["ent_thing"])
        .collect();
    let under: Vec<(&str, &str)> = chain.windows(2).map(|pair| (pair[1], pair[0])).collect();
    let mut run = run(&entities, &under);
    steps(&mut run, 1);
    run
}

#[test]
fn a_collider_is_as_big_as_its_entity_is_drawn() {
    // The owner's case: a box at scale 10.
    let mut ten = stood(&[], "scale: [10.0, 10.0, 10.0]", BOX);
    assert!(near(reach(&ten), Vec3::splat(5.0)), "{:?}", reach(&ten));
    assert!(ten.diagnostic_lines().unwrap().is_empty());
    // Another scale on each axis, and a mirror.
    for transform in ["scale: [2.0, 4.0, 6.0]", "scale: [-2.0, 4.0, -6.0]"] {
        let mut uneven = stood(&[], transform, BOX);
        let found = reach(&uneven);
        assert!(near(found, Vec3::new(1.0, 2.0, 3.0)), "{found:?}");
        assert!(uneven.diagnostic_lines().unwrap().is_empty());
    }
    let even = stood(&[], "scale: [-3.0, -3.0, -3.0]", BOX);
    assert!(near(reach(&even), Vec3::splat(1.5)));
    // The scale of the parents, one of them turned, and its own.
    let mut under = stood(
        &[
            "scale: [3.0, 3.0, 3.0]",
            "rotation: [0.0, 1.0, 0.0, 0.0], scale: [2.0, 2.0, 2.0]",
        ],
        "scale: [1.0, 2.0, 1.0]",
        BOX,
    );
    assert!(near(reach(&under), Vec3::new(3.0, 6.0, 3.0)));
    assert!(under.diagnostic_lines().unwrap().is_empty());
    // A quarter turn about z under a parent of another scale on each axis: the box's x is the
    // parent's y, which the box can be.
    let quarter = 0.5_f64.sqrt();
    let mut turned = stood(
        &["scale: [2.0, 6.0, 1.0]"],
        &format!("rotation: [0.0, 0.0, {quarter}, {quarter}], scale: [1.0, 3.0, 1.0]"),
        BOX,
    );
    let found = reach(&turned);
    assert!(near(found, Vec3::new(3.0, 3.0, 0.5)), "{found:?}");
    assert!(turned.diagnostic_lines().unwrap().is_empty());
}

/// Under a mirrored parent a turned box is drawn turned the other way.
#[test]
fn a_turned_box_under_a_mirror_is_where_it_is_drawn() {
    let (sin, cos) = (0.5_f64 * 0.5).sin_cos();
    let turn = format!("rotation: [0.0, 0.0, {sin}, {cos}], scale: [8.0, 2.0, 2.0]");
    let plain = stood(&[], &turn, BOX);
    let mut mirrored = stood(&["scale: [-1.0, 1.0, 1.0]"], &turn, BOX);
    // Where a ray down at x meets the plain box, one at -x meets the mirrored one.
    for x in [-3.0, -1.0, 0.0, 2.0, 3.4] {
        let down = |run: &ProjectRun, x: Real| hit(run, Vec3::new(x, 50.0, 0.0), Vec3::NEG_Y);
        let (a, b) = (down(&plain, x), down(&mirrored, -x));
        assert!((a.unwrap() - b.unwrap()).abs() < 1.0e-5, "{x}: {a:?} {b:?}");
    }
    assert!(mirrored.diagnostic_lines().unwrap().is_empty());
}

#[test]
fn the_parts_and_the_boxes_of_a_body_are_scaled_with_their_places() {
    let part = "{ shape: \"box\", half_extents: { x: 0.5, y: 0.5, z: 0.5 }, position: { x: 2.0, \
                y: 0.0, z: 0.0 }, sensor: false, layers: \"\", mask: \"\" }";
    let entities = format!(
        "    {{ id: \"ent_parts\", transform: {{ scale: [-2.0, 2.0, 2.0] }}, RigidBody: {{ \
         kind: \"static\", ccd: false }}, Colliders: {{ parts: [{part}] }} }},\n{}",
        body(
            "ent_boxes",
            "static",
            "position: [0.0, 20.0, 0.0], scale: [2.0, 1.0, 1.0]",
            "shape: \"boxes\", boxes: [{ center: { x: 3.0, y: 0.0, z: 0.0 }, half_extents: { x: \
             0.5, y: 0.5, z: 0.5 } }]",
        )
    );
    let mut run = run(&entities, &[]);
    steps(&mut run, 1);
    // The part at x = 2 of a body mirrored at scale 2 is at x = -4, one metre to each side.
    let from = Vec3::new(-100.0, 0.0, 0.0);
    assert!((hit(&run, from, Vec3::X).unwrap() - 95.0).abs() < 1.0e-6);
    // The box at x = 3 of a body twice as long is at x = 6, one metre to each side.
    let from = Vec3::new(100.0, 20.0, 0.0);
    assert!((hit(&run, from, Vec3::NEG_X).unwrap() - 93.0).abs() < 1.0e-6);
    let up = Vec3::new(6.0, 0.0, 0.0);
    assert!((hit(&run, up, Vec3::Y).unwrap() - 19.5).abs() < 1.0e-6);
    assert!(run.diagnostic_lines().unwrap().is_empty());
}

#[test]
fn a_round_collider_stays_round_and_says_so() {
    // The same scale everywhere: exact, and nothing to say.
    let ball = "shape: \"sphere\", radius: 0.5";
    let pill = "shape: \"capsule\", radius: 0.5, half_height: 1.0";
    let mut even = stood(&[], "scale: [4.0, 4.0, -4.0]", ball);
    assert!(near(reach(&even), Vec3::splat(2.0)));
    assert!(even.diagnostic_lines().unwrap().is_empty());
    let mut even = stood(&[], "scale: [2.0, 2.0, 2.0]", pill);
    assert!(near(reach(&even), Vec3::new(1.0, 3.0, 1.0)));
    assert!(even.diagnostic_lines().unwrap().is_empty());
    for (collider, scale, size) in [
        (ball, "[1.0, 6.0, 2.0]", Vec3::splat(3.0)),
        // As tall as it is drawn, as thick as its thickest side.
        (pill, "[1.0, 2.0, 2.0]", Vec3::new(1.0, 3.0, 1.0)),
        (pill, "[1.0, 2.0, 1.0]", Vec3::new(0.5, 3.0, 0.5)),
        // Flatter than its round ends: a ball.
        (pill, "[4.0, 1.0, 4.0]", Vec3::splat(2.0)),
    ] {
        let mut uneven = stood(&[], &format!("scale: {scale}"), collider);
        assert!(near(reach(&uneven), size), "{scale}: {:?}", reach(&uneven));
        steps(&mut uneven, 5);
        let lines = uneven.diagnostic_lines().unwrap();
        assert_eq!(lines.len(), 1, "named once: {lines:?}");
        for part in ["ATL-PHYS-0018", "entity ent_thing", "stays round"] {
            assert!(lines[0].contains(part), "{part}: {lines:?}");
        }
    }
}

#[test]
fn a_shear_keeps_right_angles_and_says_so() {
    let (sin, cos) = (0.4_f64 * 0.5).sin_cos();
    let turn = format!("rotation: [0.0, 0.0, {sin}, {cos}]");
    let mut sheared = stood(&["scale: [1.0, 5.0, 1.0]"], &turn, BOX);
    let lines = lines_of(&mut sheared, "ATL-PHYS-0018");
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains("right angles"), "{lines:?}");
    // 2.5 m times the cosine of the turn, and some of its width: the long side is upright.
    let tall = reach(&sheared).y;
    assert!(
        tall > 2.2 && tall < 2.5,
        "nearly as tall as it is drawn: {tall}"
    );
    // The same parent and no turn: exact.
    let mut plain = stood(&["scale: [1.0, 5.0, 1.0]"], "", BOX);
    assert!(near(reach(&plain), Vec3::new(0.5, 2.5, 0.5)));
    assert!(plain.diagnostic_lines().unwrap().is_empty());
    // A body that moves there keeps its size when it turns, and says so.
    let mut moving = run(
        &(holder("ent_holder0", "scale: [1.0, 5.0, 1.0]") + &body("ent_thing", "dynamic", "", BOX)),
        &[("ent_thing", "ent_holder0")],
    );
    steps(&mut moving, 30);
    let lines = lines_of(&mut moving, "ATL-PHYS-0018");
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains("moving body"), "{lines:?}");
}

#[test]
fn a_body_with_no_size_is_refused_until_it_has_one() {
    // A document cannot hold a scale of 0 (`ATL-SCENE-0014`); a system can write one.
    let mut flat = stood(&[], "", BOX);
    edit(&mut flat, "ent_thing", |t| t.0.scale.y = 0.0);
    steps(&mut flat, 3);
    assert_eq!(flat.physics().unwrap().bodies(), 0);
    let lines = lines_of(&mut flat, "ATL-PHYS-0002");
    assert_eq!(lines.len(), 1, "named once: {lines:?}");
    assert!(lines[0].contains("the scale of a collider"), "{lines:?}");
    edit(&mut flat, "ent_thing", |t| t.0.scale = Vec3::splat(2.0));
    steps(&mut flat, 1);
    assert!(near(reach(&flat), Vec3::ONE));
    // A part that is not a number counts as 1, as the repair of a transform writes it.
    edit(&mut flat, "ent_thing", |t| {
        t.0.scale = Vec3::new(Real::NAN, 4.0, 2.0);
    });
    steps(&mut flat, 1);
    let found = reach(&flat);
    assert!(near(found, Vec3::new(0.5, 2.0, 1.0)), "{found:?}");
}

/// Every body refused in a tick is named, not only the first.
#[test]
fn every_body_refused_in_one_tick_is_named() {
    let odd = "shape: \"cone\"";
    let mut run = run(
        &(body("ent_first", "static", "", odd)
            + &body("ent_second", "static", "", odd)
            + &body("ent_third", "static", "", odd)),
        &[],
    );
    steps(&mut run, 3);
    let lines = lines_of(&mut run, "cone");
    assert_eq!(lines.len(), 3, "{lines:?}");
}

/// A character's capsule is in metres of the world whatever its entity's scale is.
#[test]
fn the_capsule_of_a_character_is_not_scaled() {
    let character =
        "    { id: \"ent_walker\", transform: { scale: [2.0, 3.0, 1.0] }, RigidBody: { \
                     kind: \"kinematic\", ccd: false }, Collider: { shape: \"sphere\" }, \
                     CharacterController: { radius: 0.3, half_height: 0.6, gravity: 0.0 } },\n";
    let mut run = run(character, &[]);
    steps(&mut run, 1);
    let found = reach(&run);
    assert!(near(found, Vec3::new(0.3, 0.9, 0.3)), "{found:?}");
    assert!(run.diagnostic_lines().unwrap().is_empty());
}

#[test]
fn a_body_is_named_once_however_often_its_scale_changes_and_forgotten_when_it_goes() {
    let mut run = stood(
        &["scale: [1.0, 2.0, 1.0]"],
        "",
        "shape: \"sphere\", radius: 0.5",
    );
    assert_eq!(lines_of(&mut run, "ATL-PHYS-0018").len(), 1);
    edit(&mut run, "ent_thing", |t| t.0.scale.x = 5.0);
    steps(&mut run, 1);
    assert!(near(reach(&run), Vec3::splat(2.5)));
    assert!(run.diagnostic_lines().unwrap().is_empty());
    assert!(run.physics().unwrap().watches_any());
    let world = &mut run.host.sim_mut().world;
    let thing = find(world, "ent_thing");
    world.despawn(thing);
    steps(&mut run, 1);
    assert!(!run.physics().unwrap().watches_any());
}

/// A static box turned a quarter in a run under a parent of another scale on each axis is as
/// long as it is drawn there.
#[test]
fn a_static_body_turned_under_an_uneven_parent_changes_its_size() {
    let mut run = stood(&["scale: [2.0, 6.0, 1.0]"], "scale: [1.0, 3.0, 1.0]", BOX);
    assert!(near(reach(&run), Vec3::new(1.0, 9.0, 0.5)));
    // Past the ticks in which the components still count as just written.
    steps(&mut run, 5);
    let quarter = 0.5_f64.sqrt();
    edit(&mut run, "ent_thing", |t| {
        t.0.rotation = Quat::from_xyzw(0.0, 0.0, quarter, quarter);
    });
    steps(&mut run, 1);
    let found = reach(&run);
    assert!(near(found, Vec3::new(3.0, 3.0, 0.5)), "{found:?}");
}

/// A box of half a metre falls on a floor scaled to 20 m and on one that is not.
#[test]
fn a_box_lands_on_the_edge_of_a_scaled_floor() {
    let floor = |scale: &str| {
        body(
            "ent_floor",
            "static",
            &format!("position: [0.0, -5.0, 0.0], scale: {scale}"),
            BOX,
        ) + &body("ent_crate", "dynamic", "position: [4.0, 1.0, 4.0]", BOX)
    };
    let mut scaled = run(&floor("[10.0, 10.0, 10.0]"), &[]);
    steps(&mut scaled, 120);
    let rests = state(&mut scaled, "ent_crate").position;
    assert!((rests.y - 0.5).abs() < 0.01, "{rests:?}");
    let mut unit = run(&floor("[1.0, 1.0, 1.0]"), &[]);
    steps(&mut unit, 120);
    assert!(state(&mut unit, "ent_crate").position.y < -10.0);
}

#[test]
fn a_scale_changed_in_a_run_is_followed_and_the_body_keeps_its_speed() {
    let entities = holder("ent_holder0", "") + &body("ent_thing", "dynamic", "", BOX);
    let mut run = run(&entities, &[("ent_thing", "ent_holder0")]);
    steps(&mut run, 10);
    let fell = state(&mut run, "ent_thing");
    assert!(fell.linear_velocity.y < -1.0);
    edit(&mut run, "ent_thing", |t| t.0.scale = Vec3::splat(4.0));
    steps(&mut run, 1);
    let now = state(&mut run, "ent_thing");
    assert!(now.linear_velocity.y < fell.linear_velocity.y, "{now:?}");
    let side = |run: &ProjectRun, y: Real| {
        hit(run, Vec3::new(-50.0, y, 0.0), Vec3::X).map(|far| 50.0 - far)
    };
    assert!((side(&run, now.position.y).unwrap() - 2.0).abs() < 1.0e-5);
    edit(&mut run, "ent_thing", |t| t.0.scale = Vec3::ONE);
    steps(&mut run, 1);
    let y = state(&mut run, "ent_thing").position.y;
    assert!((side(&run, y).unwrap() - 0.5).abs() < 1.0e-5);
    edit(&mut run, "ent_thing", |t| t.0.scale = Vec3::splat(4.0));
    // A parent's scale too, and back to one.
    edit(&mut run, "ent_holder0", |t| t.0.scale = Vec3::splat(0.5));
    steps(&mut run, 1);
    let y = state(&mut run, "ent_thing").position.y;
    assert!((side(&run, y).unwrap() - 1.0).abs() < 1.0e-5);
    edit(&mut run, "ent_thing", |t| t.0.scale = Vec3::ONE);
    edit(&mut run, "ent_holder0", |t| t.0.scale = Vec3::ONE);
    steps(&mut run, 1);
    let y = state(&mut run, "ent_thing").position.y;
    assert!((side(&run, y).unwrap() - 0.5).abs() < 1.0e-5);
    assert!(run.diagnostic_lines().unwrap().is_empty());
}

/// A floor with a crate at rest (asleep) on it, the floor under `ent_holder1` under
/// `ent_holder0`, beside the pile chunk-mates a static box of its own.
fn rested() -> ProjectRun {
    let entities = holder("ent_holder0", "")
        + &holder("ent_holder1", "")
        + &body(
            "ent_floor",
            "static",
            "position: [0.0, -0.5, 0.0]",
            "shape: \"box\", half_extents: { x: 3.0, y: 0.5, z: 3.0 }",
        )
        + &body("ent_crate", "dynamic", "position: [0.0, 0.5, 0.0]", BOX);
    let mut run = run(
        &entities,
        &[("ent_floor", "ent_holder1"), ("ent_holder1", "ent_holder0")],
    );
    steps(&mut run, 300);
    let crate_ = state(&mut run, "ent_crate");
    assert!(crate_.sleeping, "{crate_:?}");
    run
}

#[test]
fn a_static_body_follows_its_entity_and_its_parents_and_wakes_what_rests_on_it() {
    for moved in ["ent_floor", "ent_holder1", "ent_holder0"] {
        // Taken away: the sleeping crate falls.
        let mut run = rested();
        edit(&mut run, moved, |t| t.0.translation.x += 50.0);
        steps(&mut run, 1);
        assert!((state(&mut run, "ent_floor").position.x - 50.0).abs() < 1.0e-9);
        steps(&mut run, 60);
        let fell = state(&mut run, "ent_crate");
        assert!(
            !fell.sleeping && fell.position.y < -2.0,
            "{moved}: {fell:?}"
        );
        // Lowered a little: the crate goes down with it.
        let mut run = rested();
        edit(&mut run, moved, |t| t.0.translation.y -= 0.3);
        steps(&mut run, 120);
        let down = state(&mut run, "ent_crate").position.y;
        assert!((down - 0.2).abs() < 0.01, "{moved}: {down}");
        // Raised into it: the crate wakes and is pushed up.
        let mut run = rested();
        edit(&mut run, moved, |t| t.0.translation.y += 0.2);
        steps(&mut run, 120);
        let up = state(&mut run, "ent_crate").position.y;
        assert!((up - 0.7).abs() < 0.02, "{moved}: {up}");
        // Turned a half about x, with its parent: the floor is over the crate's head.
        let mut run = rested();
        edit(&mut run, moved, |t| {
            t.0.rotation = Quat::from_xyzw(1.0, 0.0, 0.0, 0.0);
        });
        steps(&mut run, 1);
        let floor = state(&mut run, "ent_floor");
        assert!((floor.rotation.x.abs() - 1.0).abs() < 1.0e-9, "{floor:?}");
        // Scaled down to under the crate's feet only: it stays; then to nothing beside it.
        let mut run = rested();
        edit(&mut run, moved, |t| t.0.scale = Vec3::new(0.5, 1.0, 0.5));
        steps(&mut run, 1);
        let side = hit(&run, Vec3::new(-50.0, -0.5, 0.0), Vec3::X).unwrap();
        assert!((side - 48.5).abs() < 1.0e-5, "{moved}: {side}");
    }
}

/// A static body moved under what sleeps elsewhere pushes it: the sleeper wakes.
#[test]
fn a_static_body_moved_into_a_sleeping_one_wakes_it() {
    let entities = body(
        "ent_floor",
        "static",
        "position: [0.0, -0.5, 0.0]",
        "shape: \"box\", half_extents: { x: 9.0, y: 0.5, z: 9.0 }",
    ) + &body("ent_crate", "dynamic", "position: [0.0, 0.5, 0.0]", BOX)
        + &body("ent_walls", "static", "position: [5.0, 0.5, 0.0]", BOX);
    let mut run = run(&entities, &[]);
    steps(&mut run, 300);
    assert!(state(&mut run, "ent_crate").sleeping);
    edit(&mut run, "ent_walls", |t| t.0.translation.x = 0.8);
    steps(&mut run, 120);
    let pushed = state(&mut run, "ent_crate").position.x;
    assert!((pushed + 0.2).abs() < 0.02, "{pushed}");
}

#[test]
fn a_static_body_given_another_parent_goes_to_its_place() {
    let mut run = rested();
    let world = &mut run.host.sim_mut().world;
    let far = world
        .spawn((LocalTransform(atlas_math::Transform {
            translation: Vec3::new(0.0, 0.0, 30.0),
            scale: Vec3::splat(2.0),
            ..atlas_math::Transform::default()
        }),))
        .unwrap();
    let floor = find(world, "ent_floor");
    world.insert(floor, Parent(far));
    steps(&mut run, 1);
    let at = state(&mut run, "ent_floor").position;
    assert!(near(at, Vec3::new(0.0, -1.0, 30.0)), "{at:?}");
    let top = hit(&run, Vec3::new(5.9, 50.0, 30.0), Vec3::NEG_Y).unwrap();
    assert!((top - 50.0).abs() < 1.0e-5, "twice as big: {top}");
    // The new parent moves: the floor goes with it, and not with the old ones.
    let world = &mut run.host.sim_mut().world;
    world
        .get_mut::<LocalTransform>(far)
        .unwrap()
        .0
        .translation
        .z = 40.0;
    edit(&mut run, "ent_holder0", |t| t.0.translation.x = 9.0);
    steps(&mut run, 1);
    let at = state(&mut run, "ent_floor").position;
    assert!(near(at, Vec3::new(0.0, -1.0, 40.0)), "{at:?}");
    // Its parent is given another parent.
    let holder = find(&mut run.host.sim_mut().world, "ent_holder0");
    run.host.sim_mut().world.insert(far, Parent(holder));
    steps(&mut run, 1);
    let at = state(&mut run, "ent_floor").position;
    assert!(near(at, Vec3::new(9.0, -1.0, 40.0)), "{at:?}");
    // Without a parent it is at its own place.
    let world = &mut run.host.sim_mut().world;
    world.remove::<Parent>(floor);
    steps(&mut run, 1);
    let at = state(&mut run, "ent_floor").position;
    assert!(near(at, Vec3::new(0.0, -0.5, 0.0)), "{at:?}");
}

/// A change to the world and four of its entities.
type Change = fn(&mut World, [Entity; 4]);

/// Turning a parent, or the transform of one, off and on moves the body with its picture, also
/// when as many components are off as before.
#[test]
fn a_static_body_stands_where_it_is_drawn_when_a_parent_is_turned_off() {
    let entities = holder("ent_tower", "position: [0.0, 0.0, 5.0]")
        + &holder("ent_holder", "position: [10.0, 0.0, 0.0]")
        + &holder("ent_spare", "position: [0.0, 0.0, 0.0]")
        + &body("ent_crate", "static", "position: [2.0, 0.0, 0.0]", BOX);
    let under = [
        ("ent_crate", "ent_holder"),
        ("ent_holder", "ent_tower"),
        ("ent_spare", "ent_tower"),
    ];
    let mut run = run(&entities, &under);
    let world = &mut run.host.sim_mut().world;
    let ids = ["ent_tower", "ent_holder", "ent_crate", "ent_spare"].map(|id| find(world, id));
    let changes: [(Change, Vec3); 7] = [
        (|_, _| {}, Vec3::new(12.0, 0.0, 5.0)),
        (
            |w, [_, _, child, _]| assert!(w.set_enabled::<Parent>(child, false)),
            Vec3::new(2.0, 0.0, 0.0),
        ),
        (
            |w, [_, _, child, spare]| {
                assert!(w.set_enabled::<Parent>(child, true));
                assert!(w.set_enabled::<Parent>(spare, false));
            },
            Vec3::new(12.0, 0.0, 5.0),
        ),
        (
            |w, [_, holder, _, spare]| {
                assert!(w.set_enabled::<Parent>(spare, true));
                assert!(w.set_enabled::<Parent>(holder, false));
            },
            Vec3::new(12.0, 0.0, 0.0),
        ),
        (
            |w, [_, holder, _, _]| {
                assert!(w.set_enabled::<Parent>(holder, true));
                assert!(w.set_enabled::<LocalTransform>(holder, false));
            },
            Vec3::new(2.0, 0.0, 0.0),
        ),
        (
            |w, [top, holder, _, _]| {
                assert!(w.set_enabled::<LocalTransform>(holder, true));
                assert!(w.set_enabled::<LocalTransform>(top, false));
            },
            Vec3::new(12.0, 0.0, 0.0),
        ),
        (
            |w, [top, _, _, _]| assert!(w.set_enabled::<LocalTransform>(top, true)),
            Vec3::new(12.0, 0.0, 5.0),
        ),
    ];
    for (n, (change, expected)) in changes.into_iter().enumerate() {
        change(&mut run.host.sim_mut().world, ids);
        // The second tick leaves the marks of this change behind.
        steps(&mut run, 2);
        let drawn = run.host.sim().world.get::<WorldMatrix>(ids[2]).unwrap().0;
        let drawn = drawn.w_axis.truncate();
        assert!(near(drawn, expected), "change {n}: drawn at {drawn:?}");
        let at = state(&mut run, "ent_crate").position;
        assert!(near(at, expected), "change {n}: the body is at {at:?}");
    }
}

/// A run in which nothing is moved or scaled reads no body again: the sleeping crate sleeps on.
#[test]
fn a_tick_that_moves_nothing_wakes_nothing_and_keeps_the_hash() {
    let (mut left, mut written) = (rested(), rested());
    for _ in 0..30 {
        // Written with the same values: no move.
        edit(&mut written, "ent_floor", |t| t.0.translation.y = -0.5);
        edit(&mut written, "ent_holder0", |t| t.0.translation.x = 0.0);
        steps(&mut left, 1);
        steps(&mut written, 1);
        assert!(state(&mut written, "ent_crate").sleeping);
        assert_eq!(left.physics_hash(), written.physics_hash());
    }
}

/// What a scaled and moved scene plays is the same at 1 and 4 threads and after a restore.
#[test]
fn scaled_and_moved_bodies_are_the_same_on_every_thread_count() {
    let entities = holder("ent_holder0", "scale: [2.0, 1.0, 2.0]")
        + &body(
            "ent_floor",
            "static",
            "position: [0.0, -0.5, 0.0], scale: [5.0, 1.0, 5.0]",
            BOX,
        )
        + &body(
            "ent_crate",
            "dynamic",
            "position: [0.3, 2.0, 0.0], scale: [0.5, 1.5, 0.5]",
            BOX,
        )
        + &body(
            "ent_balls",
            "dynamic",
            "position: [0.0, 5.0, 0.1], scale: [2.0, 2.0, 2.0]",
            "shape: \"sphere\", radius: 0.3",
        );
    let play = |threads: usize| {
        let folder = Folder::new(&format!(
            "//! atlas scene 1\n{{ entities: [\n{entities}], relations: [ {{ kind: \"parent\", \
             from: \"ent_floor\", to: \"ent_holder0\" }} ] }}\n"
        ));
        let mut run = run_project(&folder.0, |p| {
            p.threads(threads);
        })
        .unwrap();
        let mut hashes = Vec::new();
        for tick in 0..90_u32 {
            edit(&mut run, "ent_holder0", |t| {
                t.0.translation.y = Real::from(tick) * 0.01;
            });
            steps(&mut run, 1);
            hashes.push(run.physics_hash());
        }
        hashes
    };
    assert_eq!(play(1), play(4));
}

/// How the longest edge of `id` points: as it is drawn, and turned back by the turn of its body.
fn long_edge(run: &mut ProjectRun, id: &str) -> (Vec3, Quat) {
    let world = &mut run.host.sim_mut().world;
    let entity = find(world, id);
    let drawn = world.get::<WorldMatrix>(entity).unwrap().0;
    let turn = state(run, id).rotation;
    (drawn.transform_vector3(Vec3::X).normalize(), turn)
}

/// A body that tips over under a mirror is drawn tipping the way it tips: what is drawn stays
/// where it was on the body, whatever axes the parents mirror and however they are turned.
#[test]
fn a_body_that_tips_over_under_a_mirror_is_drawn_as_it_lies() {
    let floor = body(
        "ent_floor",
        "static",
        "position: [0.0, -5.5, 0.0], scale: [40.0, 1.0, 40.0]",
        BOX,
    );
    let (sin, cos) = (0.35_f64 * 0.5).sin_cos();
    let turned = format!("rotation: [0.0, {sin}, 0.0, {cos}], scale: [2.0, 2.0, -2.0]");
    for parents in [
        &["scale: [-1.0, 1.0, 1.0]"][..],
        &["scale: [1.0, -1.0, 1.0]"],
        &["scale: [-1.0, -1.0, 1.0]"],
        &["scale: [-1.0, -1.0, -1.0]"],
        &[turned.as_str()],
        &["scale: [-1.0, 1.0, 1.0]", turned.as_str()],
    ] {
        let plank = body(
            "ent_plank",
            "dynamic",
            &format!("rotation: [0.0, 0.0, {sin}, {cos}], scale: [4.0, 0.4, 1.0]"),
            BOX,
        );
        let names = ["ent_first", "ent_second"];
        let mut entities = format!("{floor}{plank}");
        let mut under = Vec::new();
        let mut child = "ent_plank";
        for (name, transform) in names.iter().zip(parents) {
            entities += &holder(name, transform);
            under.push((child, *name));
            child = name;
        }
        let mut run = run(&entities, &under);
        steps(&mut run, 1);
        let (edge, turn) = long_edge(&mut run, "ent_plank");
        let on_body = turn.inverse() * edge;
        let mut most: Real = 0.0;
        for _ in 0..90 {
            steps(&mut run, 1);
            let (edge, now) = long_edge(&mut run, "ent_plank");
            most = most.max((now * on_body - turn * on_body).length());
            assert!(
                (now * on_body - edge).length() < 1.0e-6,
                "{parents:?}: drawn along {edge:?}, lies along {:?}",
                now * on_body
            );
        }
        assert!(most > 0.1, "{parents:?}: it tipped over ({most})");
        // A mirror takes nothing from the body as it turns, so there is nothing to say.
        assert_eq!(lines_of(&mut run, "ATL-PHYS-0018"), Vec::<String>::new());
    }
}
