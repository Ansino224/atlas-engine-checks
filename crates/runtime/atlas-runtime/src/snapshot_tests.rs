//! Tests of snapshots and of the interpolation between two of them.

use atlas_math::{Mat4, Quat, Real, Transform, Vec3};
use atlas_render::{Camera, DrawItem, Light, MeshData, NullRenderer, PictureCull, RenderBackend};
use proptest::prelude::*;

use crate::Snapshot;

fn light() -> Light {
    Light {
        direction: Vec3::new(0.0, 0.0, -1.0),
        ambient: 0.2,
    }
}

fn camera(x: f64) -> Camera {
    Camera::looking_at(Vec3::new(x, 0.0, 5.0), Vec3::new(x, 0.0, 0.0), Vec3::Y)
}

fn item(mesh: usize, x: f64) -> DrawItem {
    DrawItem {
        mesh,
        matrix: Mat4::from_translation(Vec3::new(x, 0.0, 0.0)),
        color: [1.0, 0.0, 0.0, 1.0],
        texture: None,
        material: None,
    }
}

fn snapshot(tick: u64, items: &[(u64, DrawItem)]) -> Snapshot {
    let mut s = Snapshot::new(tick, camera(0.0), light(), [0.0; 4]);
    for (key, item) in items {
        s.push(*key, *item);
    }
    s
}

fn x_of(s: &Snapshot, key: u64) -> f64 {
    s.items()
        .iter()
        .find(|i| i.key == key)
        .unwrap()
        .item
        .matrix
        .w_axis
        .x
}

#[test]
fn the_ends_of_the_interval_give_the_two_snapshots() {
    let a = snapshot(1, &[(1, item(0, 0.0))]);
    let b = snapshot(2, &[(1, item(0, 10.0))]);
    assert!((x_of(&Snapshot::interpolate(&a, &b, 0.0), 1)).abs() < 1e-12);
    assert!((x_of(&Snapshot::interpolate(&a, &b, 1.0), 1) - 10.0).abs() < 1e-12);
    assert!((x_of(&Snapshot::interpolate(&a, &b, 0.25), 1) - 2.5).abs() < 1e-12);
    assert_eq!(
        Snapshot::interpolate(&a, &b, 0.5).tick,
        2,
        "it is the picture of the newer tick"
    );
}

#[test]
fn alpha_outside_zero_to_one_or_not_a_number_is_made_safe() {
    let a = snapshot(1, &[(1, item(0, 0.0))]);
    let b = snapshot(2, &[(1, item(0, 10.0))]);
    assert!((x_of(&Snapshot::interpolate(&a, &b, -3.0), 1)).abs() < 1e-12);
    assert!((x_of(&Snapshot::interpolate(&a, &b, 9.0), 1) - 10.0).abs() < 1e-12);
    assert!(
        (x_of(&Snapshot::interpolate(&a, &b, f64::NAN), 1) - 10.0).abs() < 1e-12,
        "no information: the newest"
    );
    assert!((x_of(&Snapshot::interpolate(&a, &b, f64::INFINITY), 1) - 10.0).abs() < 1e-12);
}

#[test]
fn items_are_matched_by_key_not_by_position_and_keep_the_order_of_the_newer_snapshot() {
    let a = snapshot(1, &[(7, item(0, 0.0)), (3, item(0, 100.0))]);
    let b = snapshot(2, &[(3, item(0, 110.0)), (7, item(0, 20.0))]);
    let mid = Snapshot::interpolate(&a, &b, 0.5);
    assert!((x_of(&mid, 7) - 10.0).abs() < 1e-12);
    assert!((x_of(&mid, 3) - 105.0).abs() < 1e-12);
    let keys: Vec<u64> = mid.items().iter().map(|i| i.key).collect();
    assert_eq!(keys, [3, 7], "the order of the newer snapshot");
}

#[test]
fn an_item_that_just_appeared_is_drawn_where_it_is_and_one_that_vanished_is_dropped() {
    let a = snapshot(1, &[(1, item(0, 0.0)), (2, item(0, 50.0))]);
    let b = snapshot(2, &[(1, item(0, 10.0)), (3, item(0, 70.0))]);
    let mid = Snapshot::interpolate(&a, &b, 0.5);
    let keys: Vec<u64> = mid.items().iter().map(|i| i.key).collect();
    assert_eq!(keys, [1, 3], "2 is gone");
    assert!(
        (x_of(&mid, 3) - 70.0).abs() < 1e-12,
        "3 is new: no earlier place to blend from"
    );
}

#[test]
fn an_item_whose_mesh_or_texture_changed_is_not_blended() {
    let a = snapshot(1, &[(1, item(0, 0.0)), (2, item(0, 0.0))]);
    let changed = item(1, 10.0);
    let mut other_texture = item(0, 10.0);
    other_texture.texture = Some(4);
    let b = snapshot(2, &[(1, changed), (2, other_texture)]);
    let mid = Snapshot::interpolate(&a, &b, 0.5);
    assert!(
        (x_of(&mid, 1) - 10.0).abs() < 1e-12,
        "another mesh is another thing"
    );
    assert!((x_of(&mid, 2) - 10.0).abs() < 1e-12, "another texture too");
    assert_eq!(mid.items().len(), 2);
    assert_eq!(mid.item_count(), 2);
}

#[test]
fn rotation_takes_the_short_way_and_scale_and_colour_blend() {
    let turn = |angle: f64| Transform {
        rotation: Quat::from_rotation_y(angle),
        scale: Vec3::splat(1.0 + angle),
        ..Transform::default()
    };
    let make = |angle: f64, red: f32| DrawItem {
        mesh: 0,
        matrix: turn(angle).matrix(),
        color: [red, 0.0, 0.0, 1.0],
        texture: None,
        material: None,
    };
    let a = snapshot(1, &[(1, make(0.0, 0.0))]);
    let b = snapshot(2, &[(1, make(1.0, 1.0))]);
    let mid = Snapshot::interpolate(&a, &b, 0.5);
    let it = mid.items()[0].item;
    let (scale, rotation, _) = it.matrix.to_scale_rotation_translation();
    let expected = Quat::from_rotation_y(0.5);
    // Read back from the matrix: `angle_between` (an arc cosine) resolves about 1e-8 near zero.
    assert!(rotation.angle_between(expected) < 1e-6, "half way round");
    assert!((scale.x - 1.5).abs() < 1e-12);
    assert!((it.color[0] - 0.5).abs() < 1e-6);
    // The opposite quaternion is the same rotation: the blend must not go the long way round.
    let flipped = Transform {
        rotation: -Quat::from_rotation_y(0.2),
        ..turn(0.2)
    };
    let c = snapshot(
        3,
        &[(
            1,
            DrawItem {
                matrix: flipped.matrix(),
                ..make(0.2, 0.0)
            },
        )],
    );
    let d = snapshot(4, &[(1, make(0.2, 0.0))]);
    let (_, blend, _) = Snapshot::interpolate(&c, &d, 0.5).items()[0]
        .item
        .matrix
        .to_scale_rotation_translation();
    assert!(
        blend.angle_between(Quat::from_rotation_y(0.2)) < 1e-6,
        "short way"
    );
}

#[test]
#[expect(clippy::float_cmp, reason = "the clear colour is copied, not computed")]
fn the_camera_is_blended_and_the_light_clear_and_tick_are_the_newer_ones() {
    let mut a = Snapshot::new(1, camera(0.0), light(), [0.0, 0.0, 0.0, 1.0]);
    let mut b = Snapshot::new(
        2,
        camera(10.0),
        Light {
            direction: Vec3::X,
            ambient: 0.9,
        },
        [1.0, 1.0, 1.0, 1.0],
    );
    a.push(1, item(0, 0.0));
    b.push(1, item(0, 0.0));
    let mid = Snapshot::interpolate(&a, &b, 0.5);
    assert!((mid.camera.position.x - 5.0).abs() < 1e-9);
    assert!((mid.light.ambient - 0.9).abs() < 1e-6);
    assert_eq!(mid.clear, [1.0, 1.0, 1.0, 1.0]);
    assert_eq!(mid.tick, 2);
}

#[test]
fn the_draw_items_are_in_snapshot_order() {
    let s = snapshot(1, &[(5, item(2, 1.0)), (4, item(3, 2.0))]);
    let items = s.draw_items();
    assert_eq!(items.iter().map(|i| i.mesh).collect::<Vec<_>>(), [2, 3]);
}

proptest! {
    #[test]
    fn an_interpolated_item_lies_between_its_two_positions_and_the_ends_are_exact(
        from in -1000.0..1000.0_f64,
        to in -1000.0..1000.0_f64,
        alpha in 0.0..=1.0_f64,
    ) {
        let a = snapshot(1, &[(1, item(0, from))]);
        let b = snapshot(2, &[(1, item(0, to))]);
        let x = x_of(&Snapshot::interpolate(&a, &b, alpha), 1);
        let (low, high) = (from.min(to), from.max(to));
        prop_assert!(x >= low - 1e-9 && x <= high + 1e-9);
        prop_assert!((x_of(&Snapshot::interpolate(&a, &b, 0.0), 1) - from).abs() < 1e-9);
        prop_assert!((x_of(&Snapshot::interpolate(&a, &b, 1.0), 1) - to).abs() < 1e-9);
    }
}

#[test]
fn colour_blends_all_four_channels_towards_the_newer_value() {
    let make = |c: [f32; 4]| DrawItem {
        mesh: 0,
        matrix: Mat4::IDENTITY,
        color: c,
        texture: None,
        material: None,
    };
    let a = snapshot(1, &[(1, make([0.0, 0.0, 0.0, 0.0]))]);
    let b = snapshot(2, &[(1, make([1.0, 0.8, 0.4, 1.0]))]);
    let c = Snapshot::interpolate(&a, &b, 0.25).items()[0].item.color;
    for (got, want) in c.iter().zip([0.25, 0.2, 0.1, 0.25]) {
        assert!((got - want).abs() < 1e-6, "{c:?}");
    }
}

#[test]
fn the_camera_turns_along_the_short_way_between_the_two_orientations() {
    let mut a = Snapshot::new(1, camera(0.0), light(), [0.0; 4]);
    let mut b = Snapshot::new(2, camera(0.0), light(), [0.0; 4]);
    a.camera.rotation = Quat::from_rotation_y(0.0);
    b.camera.rotation = Quat::from_rotation_y(1.0);
    let mid = Snapshot::interpolate(&a, &b, 0.5);
    assert!(
        mid.camera
            .rotation
            .angle_between(Quat::from_rotation_y(0.5))
            < 1e-9
    );
}

#[test]
fn interpolation_takes_later_matrix_when_shear() {
    let plain = |x: f64| Mat4::from_translation(Vec3::new(x, 0.0, 0.0));
    let shear = Mat4::from_scale(Vec3::new(3.0, 1.0, 1.0)) * Mat4::from_rotation_z(0.7);
    let with = |m: Mat4| DrawItem {
        matrix: m,
        ..item(0, 0.0)
    };
    // Both without shear: blended.
    let a = snapshot(1, &[(1, with(plain(0.0)))]);
    let b = snapshot(2, &[(1, with(plain(10.0)))]);
    assert!((x_of(&Snapshot::interpolate(&a, &b, 0.5), 1) - 5.0).abs() < 1e-12);
    // The later one sheared, or the earlier one: the later matrix as it is.
    let sheared = snapshot(2, &[(1, with(shear))]);
    let mid = Snapshot::interpolate(&a, &sheared, 0.5);
    assert_eq!(mid.items()[0].item.matrix, shear);
    let mid = Snapshot::interpolate(&sheared, &b, 0.5);
    assert_eq!(mid.items()[0].item.matrix, plain(10.0));
    // The colour still blends.
    let mut red = with(shear);
    red.color = [0.0, 0.0, 0.0, 1.0];
    let mid = Snapshot::interpolate(&snapshot(1, &[(1, red)]), &sheared, 0.5);
    assert!((mid.items()[0].item.color[0] - 0.5).abs() < 1e-6);
}

#[test]
fn parts_of_one_key_blend_with_their_own_part() {
    let mut a = Snapshot::new(1, camera(0.0), light(), [0.0; 4]);
    let mut b = Snapshot::new(2, camera(0.0), light(), [0.0; 4]);
    a.push_part(1, 0, item(0, 0.0));
    a.push_part(1, 1, item(0, 100.0));
    b.push_part(1, 0, item(0, 10.0));
    b.push_part(1, 1, item(0, 110.0));
    let mid = Snapshot::interpolate(&a, &b, 0.5);
    let xs: Vec<f64> = mid.items().iter().map(|i| i.item.matrix.w_axis.x).collect();
    assert!(
        (xs[0] - 5.0).abs() < 1e-12 && (xs[1] - 105.0).abs() < 1e-12,
        "{xs:?}"
    );
    assert_eq!((mid.items()[0].part, mid.items()[1].part), (0, 1));
}

#[test]
fn interpolation_takes_the_point_and_spot_lights_of_the_newer_snapshot() {
    let lamp = |x: f64| atlas_render::LocalLight {
        kind: atlas_render::LightKind::Point,
        position: Vec3::new(x, 2.0, 0.0),
        direction: Vec3::NEG_Z,
        color: [1.0, 1.0, 1.0],
        intensity: 100.0,
        range: 5.0,
    };
    let mut earlier = snapshot(1, &[]);
    earlier.lights = vec![lamp(0.0)];
    let mut later = snapshot(2, &[]);
    later.lights = vec![lamp(1.0), lamp(3.0)];
    assert!(
        snapshot(0, &[]).lights.is_empty(),
        "a new snapshot has none"
    );
    for alpha in [0.0, 0.5, 1.0] {
        let between = Snapshot::interpolate(&earlier, &later, alpha);
        assert_eq!(between.lights, later.lights, "alpha {alpha}");
    }
}

#[test]
fn a_teleported_entity_is_not_blended_for_one_tick() {
    let earlier = snapshot(1, &[(1, item(0, 0.0)), (2, item(0, 0.0))]);
    let mut later = snapshot(2, &[(1, item(0, 10.0)), (2, item(0, 10.0))]);
    later.cut(1);
    assert!(later.is_cut(1) && !later.is_cut(2));
    for alpha in [0.0, 0.25, 0.5, 0.99] {
        let between = Snapshot::interpolate(&earlier, &later, alpha);
        assert!(
            (x_of(&between, 1) - 10.0).abs() < 1e-12,
            "the cut item is only at its new place at {alpha}"
        );
        assert!(
            (x_of(&between, 2) - 10.0 * alpha).abs() < 1e-12,
            "the other item blends at {alpha}"
        );
    }
    let mut unsorted = snapshot(2, &[(2, item(0, 10.0)), (1, item(0, 10.0))]);
    unsorted.cut(1);
    let between = Snapshot::interpolate(&earlier, &unsorted, 0.5);
    assert!((x_of(&between, 1) - 10.0).abs() < 1e-12, "the map path too");
    assert!((x_of(&between, 2) - 5.0).abs() < 1e-12);
    let next = snapshot(3, &[(1, item(0, 12.0)), (2, item(0, 12.0))]);
    let after = Snapshot::interpolate(&later, &next, 0.5);
    assert!(
        (x_of(&after, 1) - 11.0).abs() < 1e-12,
        "the tick after the cut blends again"
    );
    assert_ne!(
        later,
        snapshot(2, &[(1, item(0, 10.0)), (2, item(0, 10.0))])
    );
}

/// The bounds of mesh 0, the unit cube: its centre and its farthest corner. No other is known.
fn cube(mesh: usize) -> Option<(Vec3, Real)> {
    (mesh == 0).then_some((Vec3::ZERO, (0.75 as Real).sqrt()))
}

/// What the camera of `s` alone sees on a square target.
fn view_of(s: &Snapshot) -> PictureCull {
    let mut cull = PictureCull::default();
    cull.add_view(&s.camera, 1.0, u32::MAX);
    cull
}

fn seen(s: &Snapshot, cull: &PictureCull) -> Vec<DrawItem> {
    let (mut items, mut layers) = (Vec::new(), Vec::new());
    s.fill_seen(cull, &cube, &mut items, &mut layers);
    assert!(layers.is_empty(), "no item names its layers");
    items
}

#[test]
fn an_entity_that_enters_the_view_between_two_ticks_is_drawn() {
    // The camera is at z 5 and sees about 3 metres to each side of the origin.
    let a = snapshot(
        1,
        &[(1, item(0, -40.0)), (2, item(0, 30.0)), (3, item(0, 30.0))],
    );
    let b = snapshot(
        2,
        &[(1, item(0, 40.0)), (2, item(0, 40.0)), (3, item(0, 30.0))],
    );
    let cull = view_of(&a);
    assert!(seen(&a, &cull).is_empty() && seen(&b, &cull).is_empty());
    let between = Snapshot::interpolate(&a, &b, 0.5);
    let drawn = seen(&between, &cull);
    assert_eq!(drawn.len(), 1, "only the one that crosses");
    assert!(drawn[0].matrix.w_axis.x.abs() < 1e-9, "{}", drawn[0].matrix);
    assert!(seen(&Snapshot::interpolate(&a, &b, 0.1), &cull).is_empty());
}

#[test]
fn a_mesh_of_unknown_bounds_is_seen() {
    let a = snapshot(1, &[(1, item(0, 500.0)), (2, item(1, 500.0))]);
    let b = snapshot(2, &[(1, item(0, 510.0)), (2, item(1, 510.0))]);
    let between = Snapshot::interpolate(&a, &b, 0.5);
    let mut items = Vec::new();
    between.fill_seen(&view_of(&a), &cube, &mut items, &mut Vec::new());
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].mesh, 1);
}

#[test]
fn the_layers_stay_with_the_items_that_are_seen() {
    let mut s = snapshot(
        1,
        &[(1, item(0, 0.0)), (2, item(0, 90.0)), (3, item(0, 1.0))],
    );
    s.stack.item_layers = vec![1, 2, 4];
    let (mut items, mut layers) = (Vec::new(), vec![9]);
    s.fill_seen(&view_of(&s), &cube, &mut items, &mut layers);
    assert_eq!(items.len(), 2);
    assert_eq!(layers, [1, 4]);
}

proptest! {
    /// Every item the renderer draws of the whole picture it draws of the seen ones too, the
    /// same and in the same order.
    #[test]
    fn the_seen_items_are_those_of_the_whole_picture(
        from in prop::collection::vec(prop::array::uniform3(-30.0..30.0_f64), 1..40),
        by in prop::array::uniform3(-20.0..20.0_f64),
        turn in -3.0..3.0_f64,
        size in 0.1..4.0_f64,
        alpha in 0.0..=1.0_f64,
    ) {
        let place = |p: [f64; 3], t: f64| DrawItem {
            matrix: Transform {
                translation: Vec3::from_array(p) + Vec3::from_array(by) * t,
                rotation: Quat::from_axis_angle(Vec3::new(1.0, 2.0, 3.0).normalize(), turn * t),
                scale: Vec3::new(1.0, size, 1.0 + t),
            }
            .matrix(),
            ..item(0, 0.0)
        };
        let items = |t: f64| -> Vec<(u64, DrawItem)> {
            let placed = from.iter().enumerate();
            // One in three stands still.
            placed.map(|(i, p)| (i as u64, place(*p, if i % 3 == 0 { 0.0 } else { t }))).collect()
        };
        let between = Snapshot::interpolate(&snapshot(1, &items(0.0)), &snapshot(2, &items(1.0)), alpha);
        let few = seen(&between, &view_of(&between));
        let all = between.draw_items();
        let mut rest = all.iter();
        prop_assert!(few.iter().all(|f| rest.any(|a| a == f)), "the same items in order");
        let mut null = NullRenderer::new(atlas_rhi::TextureFormat::Rgba8UnormSrgb);
        null.add_mesh(&MeshData::cuboid([0.5; 3])).unwrap();
        let mut drawn = |items: &[DrawItem]| {
            null.render(&between.camera, &between.light, items, [0.0; 4]).unwrap().instances
        };
        prop_assert_eq!(drawn(&few), drawn(&all));
    }
}
