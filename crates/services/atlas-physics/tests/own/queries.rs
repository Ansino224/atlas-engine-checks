//! Rays, sweeps and overlaps of our own backend: against Rapier, against what the trait promises,
//! and through all that changes a world between two of them.

use atlas_core::AtlasError;
use atlas_jobs::JobSystem;
use atlas_math::{Quat, Real, Vec3};
use atlas_physics::own::OwnBackend;
use atlas_physics::{
    BodyDesc, BodyId, BodyKind, BoxPart, CharacterController, CharacterMove, CharacterSettings,
    CharacterState, PhysicsBackend, QueryFilter, RayHit, Shape, ShapeHit, TeleportVelocity,
};

use crate::common::{self, ball, boxed, dynamic, ground, pile, run, tol, weightless, world};

const WIDE: bool = Real::MANTISSA_DIGITS > f32::MANTISSA_DIGITS;

const ALL: fn() -> QueryFilter = QueryFilter::default;

/// Numbers that look random and are the same in every run.
struct Dice(u64);

impl Dice {
    /// From `lo` to `hi`, a whole number of parts of 1 / 4096 so that it is exact anywhere.
    fn roll(&mut self, lo: f64, hi: f64) -> Real {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut x = self.0;
        x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        let part = f64::from((x >> 32) as u32) / f64::from(u32::MAX);
        (((lo + (hi - lo) * part) * 4096.0).round() / 4096.0) as Real
    }

    fn place(&mut self, reach: f64) -> Vec3 {
        let [x, y, z] = [0; 3].map(|_| self.roll(-reach, reach));
        Vec3::new(x, y, z)
    }

    fn turn(&mut self) -> Quat {
        let axis = self.place(1.0) + Vec3::new(0.0, 0.0, 1.001);
        Quat::from_axis_angle(axis.normalize(), self.roll(-3.0, 3.0))
    }

    fn shape(&mut self, lo: f64, hi: f64) -> Shape {
        let mut size = || self.roll(lo, hi);
        let [x, y, z] = [size(), size(), size()];
        match self.roll(0.0, 3.0) as u8 {
            0 => ball(x),
            1 => Shape::Capsule {
                half_height: x,
                radius: y,
            },
            _ => boxed(x, y, z),
        }
    }
}

fn fixed(world: &mut dyn PhysicsBackend, shape: Shape, at: Vec3, turn: Quat) -> BodyId {
    let mut desc = BodyDesc::new(BodyKind::Static, shape, at);
    desc.rotation = turn;
    world.add_body(&desc).unwrap()
}

/// Bodies of every kind and shape, some in each other, around `origin`.
fn scatter(world: &mut dyn PhysicsBackend, origin: Vec3) -> Vec<BodyId> {
    let mut dice = Dice(3);
    (0..240)
        .map(|i| {
            let kind = match i % 4 {
                0 => BodyKind::Dynamic,
                1 => BodyKind::Kinematic,
                _ => BodyKind::Static,
            };
            // Those that may move are alone, so no contact moves them.
            let (shape, spread) = if kind == BodyKind::Static {
                (dice.shape(0.1, 1.6), 0.0)
            } else {
                (dice.shape(0.1, 0.4), 30.0)
            };
            let mut at = dice.place(9.0);
            at.x += spread + Real::from(i as u8) * if spread > 0.0 { 1.0 } else { 0.0 };
            let mut desc = BodyDesc::new(kind, shape, origin + at);
            desc.rotation = dice.turn();
            world.add_body(&desc).unwrap()
        })
        .collect()
}

/// A place beside the scatter and a way through it.
fn aim(dice: &mut Dice) -> (Vec3, Vec3) {
    let mut from = dice.place(14.0);
    let mut to = dice.place(8.0);
    if dice.roll(0.0, 1.0) > 0.7 {
        // Among those that may move.
        let along = dice.roll(30.0, 250.0);
        to.x += along;
        from.x += along;
    }
    (from, to - from)
}

fn ray(world: &dyn PhysicsBackend, from: Vec3, way: Vec3) -> Option<RayHit> {
    world.cast_ray(from, way, 100.0, ALL()).unwrap()
}

fn cast(
    world: &dyn PhysicsBackend,
    shape: &Shape,
    from: Vec3,
    way: Vec3,
    max: Real,
) -> Option<ShapeHit> {
    world
        .cast_shape(shape, from, Quat::IDENTITY, way, max, ALL())
        .unwrap()
}

#[cfg(any(feature = "rapier", feature = "rapier-f32"))]
mod against_rapier {
    use super::*;
    use atlas_physics::rapier::RapierBackend;

    fn both() -> (OwnBackend, RapierBackend) {
        let (mut own, settings) = (weightless(), weightless().settings());
        let mut other = RapierBackend::new(settings).unwrap();
        let (a, b) = (
            scatter(&mut own, Vec3::ZERO),
            scatter(&mut other, Vec3::ZERO),
        );
        assert_eq!(a, b, "the ids name the same bodies");
        run(&mut own, 1);
        run(&mut other, 1);
        (own, other)
    }

    #[test]
    fn a_ray_and_rapier_agree_on_random_scenes() {
        let (own, other) = both();
        let mut dice = Dice(41);
        let (mut hits, mut inside, mut off) = (0, 0, [0.0 as Real; 3]);
        for i in 0..10_000 {
            let (from, way) = aim(&mut dice);
            let max = dice.roll(1.0, 40.0);
            let cast = |world: &dyn PhysicsBackend| world.cast_ray(from, way, max, ALL()).unwrap();
            let (ours, theirs) = (cast(&own), cast(&other));
            assert_eq!(ours.is_some(), theirs.is_some(), "{i}: {ours:?} {theirs:?}");
            let (Some(ours), Some(theirs)) = (ours, theirs) else {
                continue;
            };
            hits += 1;
            let far = (ours.distance - theirs.distance).abs();
            off[0] = off[0].max(far);
            assert!(far < tol(1e-9, 2e-3), "{i}: {ours:?} {theirs:?}");
            if ours.distance == 0.0 {
                // Any of the bodies it starts in is an answer, and none has a surface there.
                inside += 1;
                assert_eq!((ours.point, ours.normal), (from, Vec3::ZERO));
                continue;
            }
            assert_eq!(ours.body, theirs.body, "{i}: {ours:?} {theirs:?}");
            off[1] = off[1].max((ours.point - theirs.point).length());
            off[2] = off[2].max((ours.normal - theirs.normal).length());
            assert!(ours.normal.dot(way) <= 0.0, "{i}: {ours:?}");
        }
        println!("{hits} hits, {inside} inside; distance, point, normal: {off:?}");
        assert!(hits > 4_000 && inside > 100, "{hits} {inside}");
        assert!(
            off[1] < tol(1e-9, 2e-3) && off[2] < tol(1e-7, 2e-2),
            "{off:?}"
        );
    }

    #[test]
    fn a_sweep_and_rapier_agree_on_random_scenes() {
        let (own, other) = both();
        let mut dice = Dice(43);
        let (mut hits, mut inside, mut far, mut near) = (0, 0, 0.0 as Real, 0);
        for i in 0..10_000 {
            let (from, way) = aim(&mut dice);
            let (shape, turn, max) = (dice.shape(0.1, 0.8), dice.turn(), dice.roll(1.0, 40.0));
            let cast = |world: &dyn PhysicsBackend| {
                let hit = world.cast_shape(&shape, from, turn, way, max, ALL());
                hit.unwrap()
            };
            let touched = |world: &dyn PhysicsBackend| {
                let found = world.overlap(&shape, from, turn, ALL());
                found.unwrap()
            };
            let (ours, theirs) = (cast(&own), cast(&other));
            assert_eq!(touched(&own), touched(&other), "{i}");
            assert_eq!(ours.is_some(), theirs.is_some(), "{i}: {ours:?} {theirs:?}");
            let (Some(ours), Some(theirs)) = (ours, theirs) else {
                continue;
            };
            hits += 1;
            let off = (ours.distance - theirs.distance).abs();
            far = far.max(off);
            assert!(off < tol(1e-4, 2e-2), "{i}: {ours:?} {theirs:?} {shape:?}");
            if ours.distance == 0.0 {
                inside += 1;
                assert!(touched(&own).contains(&ours.body));
            } else {
                near += u32::from(ours.body != theirs.body);
                assert!(ours.normal.dot(way) < 0.0, "{i}: {ours:?}");
            }
        }
        println!("{hits} hits, {inside} inside, {near} of another body; distance {far:e}");
        assert!(hits > 5_000 && inside > 300, "{hits} {inside}");
        assert!(near < 5, "{near}");
    }
}

/// A box in the top of a floor, whichever way it is swept.
#[test]
fn a_sweep_that_starts_inside_gives_the_shortest_way_out() {
    let mut world = weightless();
    let floor = ground(&mut world);
    let side = fixed(
        &mut world,
        boxed(1.0, 9.0, 9.0),
        Vec3::new(70.0, 5.0, 0.0),
        Quat::IDENTITY,
    );
    let capsule = Shape::Capsule {
        half_height: 0.5,
        radius: 0.25,
    };
    for (shape, low) in [
        (boxed(0.5, 0.5, 0.5), 0.5),
        (ball(0.5), 0.5),
        (capsule, 0.75),
    ] {
        let at = Vec3::new(1.0, low as Real - 0.125, 2.0);
        for way in [Vec3::X, Vec3::Y, -Vec3::Y, Vec3::new(1.0, 2.0, 3.0)] {
            let hit = cast(&world, &shape, at, way, 90.0).unwrap();
            assert_eq!((hit.body, hit.distance), (floor, 0.0), "{shape:?} {way}");
            assert!(
                (hit.normal - Vec3::Y).length() < tol(1e-12, 1e-6),
                "{hit:?}"
            );
            assert!(hit.point.y.abs() < tol(1e-12, 1e-5), "{hit:?}");
        }
        // On the floor and not in it, it goes along until the wall.
        let at = Vec3::new(1.0, low as Real, 2.0);
        let hit = cast(&world, &shape, at, Vec3::X, 90.0).unwrap();
        assert_eq!(hit.body, side, "{hit:?}");
        assert!(
            (hit.normal + Vec3::X).length() < tol(1e-12, 1e-6),
            "{hit:?}"
        );
        assert!((hit.point.x - 69.0).abs() < tol(1e-9, 1e-3), "{hit:?}");
        assert!(cast(&world, &shape, at, Vec3::Y, 90.0).is_none());
    }
}

#[test]
fn the_excluded_body_and_the_layers_are_kept() {
    let mut world = weightless();
    // One of each kind of body: the filter is the same for all.
    let kinds = [BodyKind::Static, BodyKind::Dynamic, BodyKind::Kinematic];
    let bodies: Vec<BodyId> = (0_u8..)
        .zip(kinds)
        .map(|(i, kind)| {
            let at = Vec3::new(5.0 + 5.0 * Real::from(i), 0.0, 0.0);
            let mut desc = BodyDesc::new(kind, boxed(0.5, 0.5, 0.5), at);
            desc.colliders[0].layers = 1 << i;
            world.add_body(&desc).unwrap()
        })
        .collect();
    let probe = boxed(20.0, 0.1, 0.1);
    for stepped in [false, true] {
        if stepped {
            run(&mut world, 1);
        }
        let first = |filter: QueryFilter| {
            let hit = world.cast_ray(Vec3::ZERO, 2.0 * Vec3::X, 100.0, filter);
            let hit = hit.unwrap();
            let swept = world.cast_shape(
                &ball(0.25),
                Vec3::ZERO,
                Quat::IDENTITY,
                Vec3::X,
                100.0,
                filter,
            );
            let swept = swept.unwrap();
            assert_eq!(hit.map(|h| h.body), swept.map(|h| h.body));
            let touched = world.overlap(&probe, Vec3::ZERO, Quat::IDENTITY, filter);
            let touched = touched.unwrap();
            assert_eq!(hit.map(|h| h.body), touched.first().copied());
            (hit.map(|h| h.body), touched)
        };
        let (near, all) = first(ALL());
        assert_eq!((near, &all), (Some(bodies[0]), &bodies));
        for (i, body) in bodies.iter().enumerate() {
            let mask = 1 << i;
            assert_eq!(first(QueryFilter { mask, ..ALL() }).1, [*body]);
            let exclude = Some(*body);
            let rest: Vec<_> = bodies.iter().copied().filter(|b| b != body).collect();
            assert_eq!(first(QueryFilter { exclude, ..ALL() }).1, rest);
            let neither = QueryFilter {
                exclude,
                mask,
                ..ALL()
            };
            assert_eq!(first(neither), (None, vec![]));
        }
    }
    // The name of a removed body leaves nobody out, also when another has its place.
    let gone = bodies[0];
    world.remove_body(gone).unwrap();
    let new = fixed(&mut world, ball(0.5), Vec3::X, Quat::IDENTITY);
    let exclude = Some(gone);
    let hit = world.cast_ray(-Vec3::X, Vec3::X, 9.0, QueryFilter { exclude, ..ALL() });
    assert_eq!(hit.unwrap().unwrap().body, new);
}

/// What a query says is where it says it is.
#[test]
fn a_hit_is_told_in_metres_on_the_surface() {
    let mut world = weightless();
    let wall = fixed(
        &mut world,
        boxed(0.5, 0.5, 0.5),
        Vec3::new(5.0, 0.0, 0.0),
        Quat::IDENTITY,
    );
    let hit = ray(&world, Vec3::new(0.0, 0.25, 0.0), 4.0 * Vec3::X).unwrap();
    assert_eq!((hit.body, hit.distance), (wall, 4.5));
    assert_eq!(hit.point, Vec3::new(4.5, 0.25, 0.0));
    assert_eq!((hit.normal, hit.surface_velocity), (-Vec3::X, Vec3::ZERO));
    let from = Vec3::new(0.0, 0.25, 0.0);
    let hit = cast(&world, &ball(0.5), from, 4.0 * Vec3::X, 100.0).unwrap();
    assert_eq!((hit.body, hit.distance), (wall, 4.0));
    assert_eq!(hit.point, Vec3::new(4.5, 0.25, 0.0));
    assert_eq!((hit.normal, hit.surface_velocity), (-Vec3::X, Vec3::ZERO));
    let short = |max| {
        let ray = world.cast_ray(Vec3::ZERO, Vec3::X, max, ALL()).unwrap();
        let cast = cast(&world, &ball(0.5), 0.5 * Vec3::X, Vec3::X, max - 1.0);
        assert_eq!(ray.is_some(), cast.is_some());
        ray.is_some()
    };
    assert!(short(4.5) && !short(4.4999));
    // Two at the same distance: the lower name.
    let twin = fixed(
        &mut world,
        boxed(0.5, 0.5, 0.5),
        Vec3::new(5.0, 0.0, 0.0),
        Quat::IDENTITY,
    );
    assert!(twin > wall);
    assert_eq!(ray(&world, Vec3::ZERO, Vec3::X).unwrap().body, wall);
    let hit = cast(&world, &ball(0.5), Vec3::ZERO, Vec3::X, 100.0);
    assert_eq!(hit.unwrap().body, wall);
}

/// A probe of several boxes meets with the first of them, and overlaps with any.
#[test]
fn a_probe_of_several_boxes_is_all_of_them() {
    let mut world = weightless();
    let wall = fixed(
        &mut world,
        boxed(0.5, 9.0, 9.0),
        5.0 * Vec3::X,
        Quat::IDENTITY,
    );
    let part = |center| BoxPart {
        center,
        half_extents: Vec3::splat(0.25),
    };
    let probe = Shape::Boxes(vec![part(Vec3::ZERO), part(2.0 * Vec3::Y), part(-Vec3::X)]);
    // Turned a quarter, the part that was above is in front.
    let quarter = Quat::from_rotation_z(-std::f64::consts::FRAC_PI_2 as Real);
    let cast = |turn| {
        let hit = world.cast_shape(&probe, Vec3::ZERO, turn, Vec3::X, 100.0, ALL());
        hit.unwrap().unwrap()
    };
    let hit = cast(Quat::IDENTITY);
    assert!((hit.distance - 4.25).abs() < tol(1e-12, 1e-5), "{hit:?}");
    let hit = cast(quarter);
    assert!((hit.distance - 2.25).abs() < tol(1e-12, 1e-5), "{hit:?}");
    assert!((hit.point.x - 4.5).abs() < tol(1e-9, 1e-5), "{hit:?}");
    let at = |x: Real| {
        let found = world.overlap(&probe, x * Vec3::X, quarter, ALL());
        found.unwrap()
    };
    assert_eq!(at(3.0), [wall]);
    assert!(at(1.0).is_empty());
}

/// Bodies that sleep are out of the arrays of a step. A query finds them, also right after they
/// woke or fell asleep, and wakes nobody.
#[test]
fn a_body_that_sleeps_is_found_and_sleeps_on() {
    let mut world = world();
    ground(&mut world);
    let bodies: Vec<BodyId> = (0..40_u8)
        .map(|i| {
            let at = Vec3::new(3.0 * Real::from(i % 8), 0.5, -3.0 * Real::from(i / 8));
            let desc = BodyDesc::new(BodyKind::Dynamic, boxed(0.5, 0.5, 0.5), at);
            world.add_body(&desc).unwrap()
        })
        .collect();
    let mut slept = 0;
    for step in 0..90 {
        for (i, body) in bodies.iter().enumerate() {
            let at = world.body(*body).unwrap().position;
            let above = at + 9.0 * Vec3::Y;
            assert_eq!(ray(&world, above, -Vec3::Y).unwrap().body, *body, "{step}");
            let hit = cast(&world, &ball(0.25), above, -Vec3::Y, 20.0).unwrap();
            assert_eq!(hit.body, *body, "{step} {i}");
            let touched = world.overlap(&ball(0.1), at, Quat::IDENTITY, ALL());
            assert_eq!(touched.unwrap(), [*body], "{step} {i}");
        }
        let asleep = world.sleep().asleep;
        slept += u32::from(asleep == 40);
        if asleep == 40 && step > 60 {
            // One wakes between two queries of the same step, by a blow.
            let up = world.body(bodies[7]).unwrap().mass * Vec3::Y;
            world.apply_impulse(bodies[7], up).unwrap();
            assert_eq!(world.sleep().asleep, 39);
        }
        run(&mut world, 1);
    }
    assert!(slept > 1, "{slept}");
    run(&mut world, 240);
    assert_eq!(world.sleep().awake, 0);
    let (hash, sleep) = (world.state_hash(), world.sleep());
    ray(&world, 9.0 * Vec3::Y, -Vec3::Y).unwrap();
    assert_eq!((world.state_hash(), world.sleep()), (hash, sleep));
}

/// Each change is seen by the next query, whether or not others were asked before.
#[test]
fn a_query_sees_the_world_as_it_is_now() {
    for warm in [false, true] {
        let mut world = weightless();
        let look = |world: &OwnBackend, x: Real| {
            let from = Vec3::new(x, 50.0, 0.0);
            let down = ray(world, from, -Vec3::Y).map(|hit| (hit.body, hit.distance));
            let swept = cast(world, &ball(0.25), from, -Vec3::Y, 100.0);
            assert_eq!(down.map(|d| d.0), swept.map(|h| h.body));
            down
        };
        let asked = |world: &OwnBackend| {
            if warm {
                look(world, 0.0);
            }
        };
        asked(&world);
        assert_eq!(look(&world, 0.0), None);
        // Of each kind: added, moved at once, moved by a step, removed.
        for kind in [BodyKind::Static, BodyKind::Kinematic, BodyKind::Dynamic] {
            let body = world
                .add_body(&BodyDesc::new(kind, ball(0.5), Vec3::ZERO))
                .unwrap();
            assert_eq!(look(&world, 0.0), Some((body, 49.5)), "{kind:?}");
            let turn = Quat::IDENTITY;
            let clear = TeleportVelocity::Clear;
            world.set_pose(body, 3.0 * Vec3::X, turn, clear).unwrap();
            assert_eq!(look(&world, 0.0), None, "{kind:?}");
            assert_eq!(look(&world, 3.0), Some((body, 49.5)), "{kind:?}");
            run(&mut world, 1);
            asked(&world);
            assert_eq!(look(&world, 3.0), Some((body, 49.5)), "{kind:?}");
            let there = 6.0 * Vec3::X;
            match kind {
                BodyKind::Static => world.set_pose(body, there, turn, clear).unwrap(),
                BodyKind::Kinematic => world.set_kinematic_target(body, there, turn).unwrap(),
                BodyKind::Dynamic => world
                    .set_velocity(body, 180.0 * Vec3::X, Vec3::ZERO)
                    .unwrap(),
            }
            run(&mut world, 1);
            assert_eq!(look(&world, 3.0), None, "{kind:?}");
            let (found, far) = look(&world, 6.0).unwrap();
            assert_eq!(found, body, "{kind:?}");
            assert!((far - 49.5).abs() < tol(1e-9, 1e-4), "{far}");
            world.remove_body(body).unwrap();
            assert_eq!(look(&world, 6.0), None, "{kind:?}");
            // Another takes its place, and more come than are kept aside.
            let others: Vec<BodyId> = (0..200_u8)
                .map(|i| {
                    let x = 2.0 * Real::from(i);
                    let desc = BodyDesc::new(kind, ball(0.5), Vec3::new(x, 0.0, 0.0));
                    let new = world.add_body(&desc).unwrap();
                    assert_eq!(look(&world, x), Some((new, 49.5)), "{kind:?} {i}");
                    new
                })
                .collect();
            for (i, other) in (0_u8..).zip(others) {
                world.remove_body(other).unwrap();
                assert_eq!(look(&world, 2.0 * Real::from(i)), None, "{kind:?} {i}");
            }
        }
    }
}

/// A sleeper that another wakes, that is moved and falls asleep again somewhere else.
#[test]
fn a_body_that_slept_elsewhere_is_found_where_it_sleeps_now() {
    let mut world = weightless();
    let desc = BodyDesc::new(BodyKind::Dynamic, ball(0.5), Vec3::ZERO);
    let body = world.add_body(&desc).unwrap();
    for place in 1..4_u8 {
        run(&mut world, 60);
        assert_eq!(world.sleep().asleep, 1);
        let old = world.body(body).unwrap().position;
        assert!(ray(&world, old + 9.0 * Vec3::Y, -Vec3::Y).is_some());
        let at = 5.0 * Real::from(place) * Vec3::X;
        world
            .set_pose(body, at, Quat::IDENTITY, TeleportVelocity::Clear)
            .unwrap();
        run(&mut world, 60);
        assert_eq!(world.sleep().asleep, 1);
        assert!(ray(&world, old + 9.0 * Vec3::Y, -Vec3::Y).is_none());
        assert!(ray(&world, at + 9.0 * Vec3::Y, -Vec3::Y).is_some());
    }
}

/// Every answer to many questions in the scatter, as numbers told from `origin`.
fn answers(world: &OwnBackend, origin: Vec3, seed: u64) -> Vec<(u64, Vec<Real>)> {
    let mut dice = Dice(seed);
    let mut out = Vec::new();
    for _ in 0..400 {
        let (from, way) = aim(&mut dice);
        let (shape, turn) = (dice.shape(0.1, 0.8), dice.turn());
        let from = origin + from;
        if let Some(hit) = ray(world, from, way) {
            let mut all = vec![hit.distance];
            all.extend((hit.point - origin).to_array());
            all.extend(hit.normal.to_array());
            out.push((hit.body.raw(), all));
        }
        let hit = world.cast_shape(&shape, from, turn, way, 100.0, ALL());
        if let Some(hit) = hit.unwrap() {
            let mut all = vec![hit.distance];
            all.extend((hit.point - origin).to_array());
            all.extend(hit.normal.to_array());
            out.push((hit.body.raw(), all));
        }
        let touched = world.overlap(&shape, from, turn, ALL()).unwrap();
        out.extend(touched.iter().map(|body| (body.raw(), Vec::new())));
    }
    out
}

/// A million kilometres from the origin a scene answers with the same bits but for the point,
/// which is a place in the world and so has the digits a place has there.
#[test]
fn far_from_the_origin_the_answers_have_the_same_bits() {
    if !WIDE {
        return;
    }
    let scene = |origin| {
        let mut world = weightless();
        scatter(&mut world, origin);
        run(&mut world, 1);
        answers(&world, origin, 7)
    };
    let near = scene(Vec3::ZERO);
    assert!(near.len() > 400, "{}", near.len());
    let grid = common::GRID as Real;
    for origin in [
        Vec3::new(1.0e6, 0.0, 0.0),
        Vec3::new(1.0e9, -1.0e9, 1.0e9),
        Vec3::new(-7.0e8 - 3.0 * grid, 1.5e9 + grid, 11.0 * grid),
    ] {
        let far = scene(origin);
        assert_eq!(near.len(), far.len(), "{origin}");
        for (a, b) in near.iter().zip(&far) {
            assert_eq!(a.0, b.0, "{origin}");
            for (i, (x, y)) in a.1.iter().zip(&b.1).enumerate() {
                if (1..4).contains(&i) {
                    assert!((x - y).abs() < 1e-6, "{origin}: {a:?} {b:?}");
                } else {
                    assert_eq!((x + 0.0).to_bits(), (y + 0.0).to_bits(), "{a:?} {b:?}");
                }
            }
        }
    }
}

/// The answers are the same however many threads step the world and ask it, and however long it
/// has been asked: they change nothing a step works out.
#[test]
fn the_answers_do_not_depend_on_the_threads() {
    let mut plain = world();
    pile(&mut plain);
    let mut hashes = Vec::new();
    let mut wanted = Vec::new();
    for step in 0..120 {
        run(&mut plain, 1);
        hashes.push(plain.state_hash());
        if step % 40 == 39 {
            wanted.push(answers(&plain, Vec3::ZERO, step));
        }
    }
    assert!(wanted.iter().all(|all| all.len() > 100));
    for threads in [1, 2, 4, 8] {
        let jobs = JobSystem::new(threads).unwrap();
        let mut world = world();
        pile(&mut world);
        for step in 0..120 {
            world.step_on(&jobs).unwrap();
            assert_eq!(
                world.state_hash(),
                hashes[step as usize],
                "{threads} {step}"
            );
            // Every thread asks at once, and one of them is the first to ask.
            let asks = if step % 40 == 39 { 8 } else { 0 };
            let all = jobs.parallel_map(&vec![(); asks], 1, |_, ()| {
                answers(&world, Vec3::ZERO, step)
            });
            for one in all {
                assert_eq!(one, wanted[step as usize / 40], "{threads} threads");
            }
            ray(&world, 9.0 * Vec3::Y, -Vec3::Y);
        }
    }
}

/// Between two stages a query sees what the last one left, and so does one after the step.
#[test]
fn a_query_between_the_stages_of_a_step_is_not_kept() {
    let mut world = weightless();
    let mover = BodyDesc::new(BodyKind::Kinematic, ball(0.5), Vec3::ZERO);
    let mover = world.add_body(&mover).unwrap();
    let flies = dynamic(&mut world, ball(0.5), 10.0 * Vec3::X);
    world
        .set_velocity(flies, 60.0 * Vec3::X, Vec3::ZERO)
        .unwrap();
    for step in 0..3_u8 {
        let x = Real::from(step);
        let target = (x + 1.0) * Vec3::X;
        world
            .set_kinematic_target(mover, target, Quat::IDENTITY)
            .unwrap();
        let at = |world: &OwnBackend, x: Real| {
            let hit = ray(world, Vec3::new(x, 9.0, 0.0), -Vec3::Y);
            hit.map(|hit| (hit.body, (hit.distance * 1e3).round() / 1e3))
        };
        let mut stages = world.stages();
        while stages.run().unwrap().is_some() {
            for body in [mover, flies] {
                let x = stages.world().body(body).unwrap().position.x;
                assert_eq!(at(stages.world(), x), Some((body, 8.5)));
            }
        }
        drop(stages);
        assert_eq!(at(&world, x + 1.0), Some((mover, 8.5)), "{step}");
        let x = world.body(flies).unwrap().position.x;
        assert_eq!(at(&world, x), Some((flies, 8.5)), "{step}");
    }
}

fn refused(error: &AtlasError) {
    assert_eq!(error.code().to_string(), "ATL-PHYS-0002", "{error}");
}

#[test]
fn a_bad_question_is_a_coded_error() {
    let world = weightless();
    let ray = |from, way, max| refused(&world.cast_ray(from, way, max, ALL()).unwrap_err());
    let nan = Real::NAN;
    ray(nan * Vec3::X, Vec3::X, 1.0);
    ray(Vec3::ZERO, Vec3::ZERO, 1.0);
    ray(Vec3::ZERO, nan * Vec3::X, 1.0);
    ray(Vec3::ZERO, Vec3::X, -1.0);
    ray(Vec3::ZERO, Vec3::X, nan);
    let probe = |shape: Shape, from, turn| {
        let cast = world.cast_shape(&shape, from, turn, Vec3::X, 1.0, ALL());
        refused(&cast.unwrap_err());
        refused(&world.overlap(&shape, from, turn, ALL()).unwrap_err());
    };
    let turn = Quat::IDENTITY;
    probe(ball(-1.0), Vec3::ZERO, turn);
    probe(ball(nan), Vec3::ZERO, turn);
    probe(Shape::Boxes(vec![]), Vec3::ZERO, turn);
    probe(ball(1.0), nan * Vec3::X, turn);
    probe(ball(1.0), Vec3::ZERO, turn * 2.0);
    let cast = |way, max| {
        let cast = world.cast_shape(&ball(1.0), Vec3::ZERO, turn, way, max, ALL());
        refused(&cast.unwrap_err());
    };
    cast(Vec3::ZERO, 1.0);
    cast(Vec3::X, -1.0);
}

/// Past the number range a question is refused; up to it every answer is finite.
#[test]
fn a_query_past_the_number_range_is_refused_and_a_big_one_is_finite() {
    let sized = |f64_value: f64, f32_value: f64| (if WIDE { f64_value } else { f32_value }) as Real;
    let mut world = weightless();
    for at in [
        5.0 * Vec3::X,
        sized(1e300, 1e37) * Vec3::X,
        sized(1e100, 1e15) * Vec3::Y,
    ] {
        fixed(&mut world, boxed(0.5, 0.5, 0.5), at, Quat::IDENTITY);
    }
    let far = sized(1e200, 1e30);
    refused(
        &world
            .cast_ray(far * Vec3::X, Vec3::X, 9.0, ALL())
            .unwrap_err(),
    );
    refused(
        &world
            .cast_ray(Vec3::ZERO, far * Vec3::X, 9.0, ALL())
            .unwrap_err(),
    );
    let turn = Quat::from_rotation_z(0.3);
    for (shape, at) in [(ball(far), Vec3::ZERO), (ball(1.0), far * Vec3::Y)] {
        refused(&world.overlap(&shape, at, turn, ALL()).unwrap_err());
        let cast = world.cast_shape(&shape, at, turn, Vec3::X, 9.0, ALL());
        refused(&cast.unwrap_err());
    }
    let big = sized(1e50, 1e8);
    for size in [0.01, 1.0, 0.01 * big, 0.5 * big] {
        for x in [0.0, 1.0, 12.3, -7.0, 0.1 * big, -big] {
            for at in [Vec3::new(x, 0.0, 0.0), Vec3::new(0.0, x, 0.5 * x)] {
                let capsule = Shape::Capsule {
                    half_height: size,
                    radius: 0.5 * size,
                };
                for probe in [ball(size), capsule, boxed(size, 0.3 * size, size)] {
                    for way in [Vec3::X, Vec3::Y, Vec3::new(-0.3, 0.2, 0.9)] {
                        for max in [Real::MAX, Real::INFINITY] {
                            let hit = world.cast_shape(&probe, at, turn, way, max, ALL());
                            let finite = |h: ShapeHit| {
                                let all = h.point + h.normal + h.distance * Vec3::X;
                                all.is_finite()
                            };
                            let hit = hit.unwrap();
                            assert!(hit.is_none_or(finite), "{probe:?} {at} {way}: {hit:?}");
                            let hit = world.cast_ray(at, way, max, ALL()).unwrap();
                            let finite = |h: RayHit| (h.point + h.normal).is_finite();
                            assert!(hit.is_none_or(finite), "{at} {way}: {hit:?}");
                        }
                    }
                    world.overlap(&probe, at, turn, ALL()).unwrap();
                }
            }
        }
    }
}

/// Walks a character for so many steps of a sixtieth of a second.
fn walk(world: &mut dyn PhysicsBackend, from: Vec3, velocity: Vec3, ticks: u32) -> CharacterState {
    let controller = CharacterController::new(CharacterSettings::default()).unwrap();
    let mut state = CharacterState::new(from);
    for _ in 0..ticks {
        world.step().unwrap();
        let wish = CharacterMove {
            velocity,
            ..CharacterMove::default()
        };
        let pushes = controller
            .step(world, &mut state, wish, 1.0 / 60.0, ALL())
            .unwrap();
        for push in &pushes {
            push.apply(world).unwrap();
        }
    }
    state
}

/// Up four steps, against a riser too high for it, and from wherever in a step it starts.
#[test]
fn the_character_controller_walks_the_stairs_on_the_own_backend() {
    let settings = CharacterSettings::default();
    let stands = settings.half_height + settings.radius + settings.skin;
    for start in 0..8_u8 {
        let mut world = world();
        ground(&mut world);
        for i in 0..4_u8 {
            let top = 0.25 * Real::from(i + 1);
            let depth = if i == 3 { 2.0 } else { 0.2 };
            let z = -1.0 - 0.4 * Real::from(i) - depth;
            let at = Vec3::new(0.0, 0.5 * top, z);
            fixed(&mut world, boxed(1.0, 0.5 * top, depth), at, Quat::IDENTITY);
        }
        let riser = Vec3::new(5.0, 0.25, -3.0);
        fixed(&mut world, boxed(1.0, 0.25, 2.0), riser, Quat::IDENTITY);
        let late = 2.0 / 60.0 / 8.0 * Real::from(start);
        let way = -2.0 * Vec3::Z;
        let climber = walk(&mut world, Vec3::new(0.0, stands, late), way, 120);
        assert!(climber.grounded(), "{climber:?}");
        assert!(climber.position.z < -2.6, "{climber:?}");
        let height = climber.position.y - (1.0 + stands);
        assert!(height.abs() < 0.03, "{climber:?}");
        let blocked = walk(&mut world, Vec3::new(5.0, stands, late), way, 120);
        assert!((blocked.position.y - stands).abs() < 0.03, "{blocked:?}");
        let nearest = -1.0 + settings.radius - 0.01;
        assert!(blocked.position.z > nearest, "{blocked:?}");
    }
}

/// It pushes a light box ahead of it, and one it was put into lets it out.
#[test]
fn the_character_controller_pushes_and_leaves_what_it_is_in_on_the_own_backend() {
    let settings = CharacterSettings::default();
    let stands = settings.half_height + settings.radius + settings.skin;
    let mut world = world();
    ground(&mut world);
    let mut light = BodyDesc::new(
        BodyKind::Dynamic,
        boxed(0.25, 0.25, 0.25),
        Vec3::new(0.0, 0.25, -1.0),
    );
    light.colliders[0].material.density = 8.0;
    let light = world.add_body(&light).unwrap();
    let from = Vec3::new(0.0, stands, 0.0);
    let walked = walk(&mut world, from, -2.0 * Vec3::Z, 120);
    assert!(walked.position.z < -2.0, "{walked:?}");
    let pushed = world.body(light).unwrap().position;
    assert!(pushed.z < walked.position.z, "{pushed} {walked:?}");
    let block = Vec3::new(9.0, 1.0, 0.0);
    fixed(&mut world, boxed(1.0, 1.0, 1.0), block, Quat::IDENTITY);
    let inside = Vec3::new(8.0 - 0.5 * settings.radius, stands, 0.0);
    let out = walk(&mut world, inside, Vec3::ZERO, 60);
    assert!(out.position.x < 8.0 - settings.radius, "{out:?}");
    assert!(out.position.x > 7.5 - settings.radius, "{out:?}");
}
