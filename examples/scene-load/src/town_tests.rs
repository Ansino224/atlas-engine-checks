//! Tests of the town: its layout, its motion, its camera and what it draws.

use std::f64::consts::FRAC_PI_2;
use std::fmt::Write as _;

use atlas_ecs::{Entity, World};
use atlas_math::{Quat, Vec3};
use atlas_runtime::Simulation as _;
use atlas_scene::{propagate, LocalTransform, Parent, WorldMatrix};
use proptest::prelude::*;

use super::TownSim;
use crate::load::{advance, build, Look, Spin, CELL, HOUSE, TOWN};

/// Smallest distance between two house roots, metres: a house, turned any way, stays within
/// 4.5 m of its root, so two of them keep 9 m apart.
const CLEARANCE: f64 = 9.0; // fixed: twice the radius of a house about its root
/// Half the width of the town along x and z, metres (the grid and its ground), and its height.
const HALF_X: f64 = 48.0; // fixed: the grid of 8 by 6 houses at CELL plus the ground margin
const HALF_Z: f64 = 36.0; // fixed: the grid of 8 by 6 houses at CELL plus the ground margin
const TOP: f64 = 4.0; // fixed: above the roofs of the houses
/// Ticks of ten minutes at 60 ticks a second.
const TEN_MINUTES: u32 = 10 * 60 * 60;
/// Ticks per second of the example (its step rate).
const RATE_HZ: f64 = 60.0;

/// The houses (entities with a spin), in a fixed order.
fn roots(world: &World) -> Vec<Entity> {
    let mut out: Vec<Entity> = world
        .iter_entities()
        .filter(|&e| world.get::<Spin>(e).is_some())
        .collect();
    out.sort_by_key(|e| (e.index(), e.generation()));
    out
}

/// The entities whose parent is `root`.
fn children_of(world: &World, root: Entity) -> Vec<Entity> {
    world
        .iter_entities()
        .filter(|&e| world.get::<Parent>(e).is_some_and(|p| p.0 == root))
        .collect()
}

/// The position of an entity in the world, from its world matrix.
fn place(world: &World, entity: Entity) -> Vec3 {
    world
        .get::<WorldMatrix>(entity)
        .unwrap()
        .0
        .to_scale_rotation_translation()
        .2
}

/// The town of `scene` with its world matrices placed. Propagation is a system of the
/// simulation and no tick has run, so the layout tests place the hierarchy once by hand.
fn built(scene: &str) -> atlas_sim::Simulation {
    let mut sim = build(scene, HOUSE, 1).unwrap();
    propagate(&mut sim.world).unwrap();
    sim
}

/// The row of `slot` in a grid of `cols` by `rows` houses, centred on the origin.
fn slot(index: usize, cols: usize, rows: usize) -> (f64, f64) {
    let (col, row) = (index % cols, index / cols);
    (
        (col as f64 - (cols as f64 - 1.0) / 2.0) * CELL,
        (row as f64 - (rows as f64 - 1.0) / 2.0) * CELL,
    )
}

/// A scene of `cols` by `rows` houses, written the way `scenes/town.scene.atl` writes them.
fn grid_scene(cols: usize, rows: usize) -> String {
    let mut text = String::from("//! atlas prefab 1\n{\n  entities: [],\n  instances: [\n");
    for index in 0..cols * rows {
        let (x, z) = slot(index, cols, rows);
        let _ = writeln!(
            text,
            "    {{ id: \"ins_house{index:02}\", prefab: \"house\", overrides: [\n      {{ target: \"ent_house\", op: \"set\", path: \"transform.position\", value: [{x:.1}, 0.0, {z:.1}] }},\n    ] }},"
        );
    }
    text.push_str("  ],\n}\n");
    text
}

#[test]
fn the_town_has_48_houses_and_none_overlap() {
    let sim = built(TOWN);
    let houses = roots(&sim.world);
    assert_eq!(houses.len(), 48);
    let at: Vec<Vec3> = houses.iter().map(|&e| place(&sim.world, e)).collect();
    for (i, a) in at.iter().enumerate() {
        for b in &at[i + 1..] {
            assert!((*a - *b).length() > CLEARANCE, "{a:?} and {b:?} overlap");
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    #[test]
    fn for_random_grid_sizes_the_roots_never_overlap(cols in 1usize..=10, rows in 1usize..=8) {
        let sim = built(&grid_scene(cols, rows));
        let at: Vec<Vec3> = roots(&sim.world).iter().map(|&e| place(&sim.world, e)).collect();
        prop_assert_eq!(at.len(), cols * rows);
        for (i, a) in at.iter().enumerate() {
            for b in &at[i + 1..] {
                prop_assert!((*a - *b).length() > CLEARANCE);
            }
        }
    }
}

#[test]
fn every_piece_has_a_look_and_kinds_differ() {
    let sim = built(TOWN);
    let world = &sim.world;
    let mut kinds: Vec<Look> = Vec::new();
    let mut pieces = 0;
    for entity in world.iter_entities() {
        let look = world.get::<Look>(entity);
        if world.get::<Parent>(entity).is_some() || look.is_some() {
            let look = look.expect("every child and the ground have a look");
            pieces += 1;
            if !kinds.contains(look) {
                kinds.push(look.clone());
            }
        }
        if world.get::<Spin>(entity).is_some() {
            assert!(look.is_none(), "a house root is not drawn itself");
        }
    }
    assert_eq!(pieces, 48 * 7 + 1, "seven pieces per house and the ground");
    assert_eq!(kinds.len(), 5, "walls, roof, door, lamp and ground differ");
}

#[test]
fn world_matrices_follow_the_parent_rotation() {
    let mut sim = built(TOWN);
    let root = roots(&sim.world)[0];
    let child = children_of(&sim.world, root)[0];
    let offset = sim
        .world
        .get::<LocalTransform>(child)
        .unwrap()
        .0
        .translation;
    assert!(
        offset.length() > 0.5,
        "the child has an offset from its root"
    );
    let before = place(&sim.world, root);
    sim.world
        .get_mut::<LocalTransform>(root)
        .unwrap()
        .0
        .rotation = Quat::from_rotation_y(FRAC_PI_2);
    propagate(&mut sim.world).unwrap();
    let expected = before + Quat::from_rotation_y(FRAC_PI_2) * offset;
    assert!((place(&sim.world, child) - expected).length() < 1e-9);
}

#[test]
fn the_motion_keeps_everything_inside_the_view_bounds_for_ten_minutes_of_steps() {
    let mut sim = built(TOWN);
    let root = roots(&sim.world)[0];
    let child = children_of(&sim.world, root)[0];
    let (start_angle, rate) = {
        let spin = sim.world.get::<Spin>(root).unwrap();
        (spin.angle, spin.rate)
    };
    let child_start = place(&sim.world, child);
    let pieces = sim
        .world
        .iter_entities()
        .filter(|e| sim.world.get::<WorldMatrix>(*e).is_some())
        .count();
    assert!(pieces > 48, "{pieces} placed pieces");
    for _ in 0..TEN_MINUTES {
        advance(&mut sim).unwrap();
        // Every placed piece, through one query instead of a lookup per entity (L-ci-30).
        let mut seen = 0;
        sim.world
            .for_each::<(&WorldMatrix,)>(|_, (matrix,)| {
                seen += 1;
                let p = matrix.0.to_scale_rotation_translation().2;
                assert!(
                    p.x.abs() <= HALF_X && p.z.abs() <= HALF_Z && p.y <= TOP && p.y >= -0.5,
                    "{p:?} is outside the view"
                );
            })
            .unwrap();
        assert_eq!(seen, pieces);
    }
    let angle = sim.world.get::<Spin>(root).unwrap().angle;
    let steps = f64::from(TEN_MINUTES);
    assert!((angle - (start_angle + rate * steps / RATE_HZ)).abs() < 1e-6);
    assert!(
        (place(&sim.world, child) - child_start).length() > 0.5,
        "the child moved with its parent"
    );
}

#[test]
fn the_camera_keeps_the_grid_in_view_and_orbits() {
    let mut town = TownSim::new(1).unwrap();
    let mut positions = Vec::new();
    for _ in 0..600 {
        town.step(1.0 / RATE_HZ).unwrap();
        positions.push(town.extract().camera.position);
    }
    // The grid is a sphere of this radius about the origin; the vertical field of view must
    // hold it: distance * sin(fov / 2) >= radius.
    let radius = (HALF_X * HALF_X + HALF_Z * HALF_Z + TOP * TOP).sqrt();
    for p in &positions {
        let distance = p.length();
        assert!(
            distance * (60.0_f64.to_radians() / 2.0).sin() >= radius,
            "{p:?} loses the grid"
        );
    }
    assert!(
        (positions[0] - positions[599]).length() > 1.0,
        "the camera orbits"
    );
}

#[test]
fn the_town_draws_every_piece_at_its_world_place_and_no_root() {
    let mut town = TownSim::new(1).unwrap();
    for _ in 0..30 {
        town.step(1.0 / RATE_HZ).unwrap();
    }
    let snap = town.extract();
    assert_eq!(snap.items().len(), 48 * 7 + 1);
    assert_eq!(town.mesh_sizes().len(), 5, "one mesh per kind of piece");
    let world = &town.sim().world;
    for item in snap.items() {
        let t = item.item.matrix.w_axis.truncate();
        assert!(
            world
                .iter_entities()
                .any(|e| world.get::<WorldMatrix>(e).is_some_and(|m| (m
                    .0
                    .to_scale_rotation_translation()
                    .2
                    - t)
                    .length()
                    < 1e-9)),
            "{t:?} is the place of an entity"
        );
    }
}
