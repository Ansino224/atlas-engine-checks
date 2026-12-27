//! Picking: exact hits on known boxes and triangles, the nearest wins, misses, the click rules,
//! and a seeded property test (own generator): a hit is always inside a box the ray meets.

use atlas_math::{Aabb, Quat, Ray, Transform, Vec3};
use atlas_ui::input::Modifiers;

use super::bridge::{Shape, ViewItem};
use super::meshes::MeshLibrary;
use super::pick::{bounds_of, click, pick, pick_counted, ray_triangle, world_bounds};
use crate::selection::Selection;

fn item(entity: &str, shape: Shape, at: Vec3, scale: Vec3) -> ViewItem {
    ViewItem {
        entity: entity.to_owned(),
        shape,
        matrix: Transform {
            translation: at,
            rotation: Quat::IDENTITY,
            scale,
        }
        .matrix(),
        color: [1.0; 4],
        texture: None,
        material: None,
    }
}

fn unit() -> Aabb {
    Aabb::new(Vec3::splat(-0.5), Vec3::splat(0.5))
}

#[test]
fn a_ray_meets_a_triangle_at_its_exact_distance_from_either_side() {
    let (a, b, c) = (Vec3::ZERO, Vec3::X, Vec3::Y);
    let down = Ray::new(Vec3::new(0.25, 0.25, 5.0), Vec3::NEG_Z);
    assert_eq!(ray_triangle(&down, a, b, c), Some(5.0));
    let up = Ray::new(Vec3::new(0.25, 0.25, -2.0), Vec3::Z);
    assert_eq!(
        ray_triangle(&up, a, b, c),
        Some(2.0),
        "the back side counts"
    );
    let outside = Ray::new(Vec3::new(0.75, 0.75, 5.0), Vec3::NEG_Z);
    assert_eq!(ray_triangle(&outside, a, b, c), None);
    let parallel = Ray::new(Vec3::new(0.25, 0.25, 1.0), Vec3::X);
    assert_eq!(ray_triangle(&parallel, a, b, c), None);
    let behind = Ray::new(Vec3::new(0.25, 0.25, 5.0), Vec3::Z);
    assert_eq!(ray_triangle(&behind, a, b, c), None);
}

#[test]
fn world_bounds_follow_scale_translation_and_rotation() {
    let it = item(
        "ent_aaaaa",
        Shape::Cuboid,
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(2.0, 1.0, 4.0),
    );
    let b = world_bounds(&it, &unit());
    assert_eq!(b.min, Vec3::new(0.0, -0.5, -2.0));
    assert_eq!(b.max, Vec3::new(2.0, 0.5, 2.0));
    let mut turned = it.clone();
    turned.matrix = Transform {
        translation: Vec3::new(1.0, 0.0, 0.0),
        rotation: Quat::from_rotation_y(std::f64::consts::FRAC_PI_2),
        scale: Vec3::new(2.0, 1.0, 4.0),
    }
    .matrix();
    let b = world_bounds(&turned, &unit());
    assert!((b.min - Vec3::new(-1.0, -0.5, -1.0)).abs().max_element() < 1e-12);
    assert!((b.max - Vec3::new(3.0, 0.5, 1.0)).abs().max_element() < 1e-12);
}

#[test]
fn the_nearest_item_wins_whatever_the_order() {
    let meshes = MeshLibrary::default();
    let near = item("ent_nearr", Shape::Cuboid, Vec3::ZERO, Vec3::ONE);
    let far = item(
        "ent_farrr",
        Shape::Cuboid,
        Vec3::new(0.0, 0.0, -5.0),
        Vec3::ONE,
    );
    let ray = Ray::new(Vec3::new(0.1, 0.2, 10.0), Vec3::NEG_Z);
    for items in [[&near, &far], [&far, &near]] {
        let hit = pick(&ray, items, &meshes).unwrap();
        assert_eq!(hit.entity, "ent_nearr");
        assert!((hit.distance - 9.5).abs() < 1e-12, "{}", hit.distance);
    }
}

#[test]
fn a_ray_through_the_box_corner_but_beside_the_sphere_misses() {
    let meshes = MeshLibrary::default();
    let ball = item("ent_balls", Shape::Sphere, Vec3::ZERO, Vec3::ONE);
    let corner = Ray::new(Vec3::new(0.45, 0.45, 10.0), Vec3::NEG_Z);
    assert!(corner.hit_aabb(&unit()).is_some());
    assert_eq!(pick(&corner, [&ball], &meshes), None);
    let centre = Ray::new(Vec3::new(0.0, 0.0, 10.0), Vec3::NEG_Z);
    let hit = pick(&centre, [&ball], &meshes).unwrap();
    assert!((hit.distance - 9.5).abs() < 1e-6);
}

#[test]
fn nothing_under_the_ray_is_no_hit() {
    let meshes = MeshLibrary::default();
    let it = item("ent_aaaaa", Shape::Cuboid, Vec3::ZERO, Vec3::ONE);
    let ray = Ray::new(Vec3::new(3.0, 0.0, 10.0), Vec3::NEG_Z);
    assert_eq!(pick(&ray, [&it], &meshes), None);
    assert_eq!(pick(&ray, [], &meshes), None);
    // The box is tested first: a ray beside it tests no triangle.
    let mut tested = 0;
    assert_eq!(pick_counted(&ray, [&it], &meshes, &mut tested), None);
    assert_eq!(tested, 0);
    let through = Ray::new(Vec3::new(0.0, 0.0, 10.0), Vec3::NEG_Z);
    assert!(pick_counted(&through, [&it], &meshes, &mut tested).is_some());
    assert_eq!(tested, 12, "the twelve triangles of the cuboid");
}

#[test]
fn the_bounds_of_items_are_their_union() {
    let meshes = MeshLibrary::default();
    let a = item("ent_aaaaa", Shape::Cuboid, Vec3::ZERO, Vec3::ONE);
    let b = item(
        "ent_bbbbb",
        Shape::Sphere,
        Vec3::new(4.0, 0.0, 0.0),
        Vec3::splat(2.0),
    );
    let all = bounds_of([&a, &b], &meshes).unwrap();
    assert_eq!(all.min, Vec3::new(-0.5, -1.0, -1.0));
    assert_eq!(all.max, Vec3::new(5.0, 1.0, 1.0));
    assert_eq!(bounds_of([], &meshes), None);
}

#[test]
fn clicks_replace_toggle_add_and_clear() {
    let mut s = Selection::default();
    click(&mut s, Some("ent_aaaaa"), Modifiers::NONE);
    assert_eq!(s.ids(), ["ent_aaaaa"]);
    click(&mut s, Some("ent_bbbbb"), Modifiers::SHIFT);
    assert_eq!(s.ids(), ["ent_aaaaa", "ent_bbbbb"]);
    assert_eq!(s.primary(), Some("ent_bbbbb"));
    click(&mut s, Some("ent_bbbbb"), Modifiers::SHIFT);
    assert_eq!(s.ids(), ["ent_aaaaa", "ent_bbbbb"], "shift only adds");
    click(&mut s, Some("ent_aaaaa"), Modifiers::CTRL);
    assert_eq!(s.ids(), ["ent_bbbbb"]);
    click(&mut s, None, Modifiers::CTRL);
    assert_eq!(s.ids(), ["ent_bbbbb"], "a modifier keeps the selection");
    click(&mut s, Some("ent_ccccc"), Modifiers::NONE);
    assert_eq!(s.ids(), ["ent_ccccc"]);
    click(&mut s, None, Modifiers::NONE);
    assert!(s.ids().is_empty());
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    #[expect(clippy::cast_precision_loss, reason = "test values")]
    fn signed(&mut self, scale: f64) -> f64 {
        ((self.next() % 2_000_001) as f64 / 1_000_000.0 - 1.0) * scale
    }
    fn vec(&mut self, scale: f64) -> Vec3 {
        Vec3::new(self.signed(scale), self.signed(scale), self.signed(scale))
    }
}

#[test]
fn a_pick_is_always_inside_a_box_the_ray_meets() {
    let meshes = MeshLibrary::default();
    let mut hits = 0;
    for seed in 1..=8_u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let items: Vec<ViewItem> = (0..30)
            .map(|i| {
                let shape = if i % 2 == 0 {
                    Shape::Cuboid
                } else {
                    Shape::Sphere
                };
                let mut it = item(
                    &format!("ent_{i:05}"),
                    shape,
                    rng.vec(20.0),
                    rng.vec(3.0).abs() + Vec3::splat(0.1),
                );
                let turn =
                    Quat::from_rotation_y(rng.signed(3.0)) * Quat::from_rotation_x(rng.signed(3.0));
                it.matrix *= atlas_math::Mat4::from_quat(turn);
                it
            })
            .collect();
        for k in 0..200 {
            // Aimed near an item, so most rays meet something.
            let aim = items[k % items.len()].matrix.w_axis.truncate() + rng.vec(2.0);
            let from = rng.vec(40.0);
            let ray = Ray::new(from, aim - from);
            let Some(hit) = pick(&ray, &items, &meshes) else {
                continue;
            };
            hits += 1;
            let it = items.iter().find(|i| i.entity == hit.entity).unwrap();
            let b = world_bounds(it, &meshes.bounds(&it.shape).unwrap());
            let entry = ray.hit_aabb(&b);
            assert!(entry.is_some(), "the ray misses the box of {}", hit.entity);
            assert!(hit.distance + 1e-9 >= entry.unwrap_or(0.0));
            // Nothing else is nearer.
            for other in &items {
                if let Some(alone) = pick(&ray, [other], &meshes) {
                    assert!(alone.distance >= hit.distance, "{} is nearer", other.entity);
                }
            }
        }
    }
    assert!(hits > 50, "the test should hit something: {hits}");
}
