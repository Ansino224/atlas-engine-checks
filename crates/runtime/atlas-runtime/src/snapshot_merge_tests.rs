//! The interpolation walks two sorted snapshots side by side; its output is the same as the
//! lookup of every later item in a map of the earlier ones (the path it replaced, kept here as
//! the reference), on random snapshots, sorted or not.

use std::collections::BTreeMap;

use atlas_math::{Mat4, Quat, Vec3};
use atlas_render::{Camera, DrawItem, Light};
use proptest::prelude::*;

use crate::snapshot::{blend_parts, decompose};
use crate::{Snapshot, SnapshotItem};

fn light() -> Light {
    Light {
        direction: Vec3::new(0.0, 0.0, -1.0),
        ambient: 0.2,
    }
}

fn camera() -> Camera {
    Camera::looking_at(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, Vec3::Y)
}

/// The map version of the interpolation of the items.
fn by_map(earlier: &Snapshot, later: &Snapshot, t: f64) -> Vec<SnapshotItem> {
    let before: BTreeMap<(u64, u32), &DrawItem> = earlier
        .items()
        .iter()
        .map(|i| ((i.key, i.part), &i.item))
        .collect();
    later
        .items()
        .iter()
        .map(|new| {
            let item = match before.get(&(new.key, new.part)) {
                Some(old) if old.mesh == new.item.mesh && old.texture == new.item.texture => {
                    blend_parts(
                        old,
                        decompose(&old.matrix),
                        &new.item,
                        decompose(&new.item.matrix),
                        t,
                    )
                    .0
                }
                _ => new.item,
            };
            SnapshotItem { item, ..*new }
        })
        .collect()
}

/// One random item: a key and part from a small range (so the two snapshots share many), a
/// mesh of two, a pose, and sometimes a shear.
fn arb_item() -> impl Strategy<Value = (u64, u32, DrawItem)> {
    (
        0_u64..30,
        0_u32..3,
        0_usize..2,
        prop::array::uniform3(-50.0_f64..50.0),
        -3.0_f64..3.0,
        prop::array::uniform3(0.2_f64..4.0),
        prop::bool::weighted(0.1),
        prop::array::uniform4(0.0_f32..1.0),
    )
        .prop_map(|(key, part, mesh, p, angle, s, shear, color)| {
            let mut matrix = Mat4::from_scale_rotation_translation(
                Vec3::from_array(s),
                Quat::from_axis_angle(Vec3::new(1.0, 2.0, 3.0).normalize(), angle),
                Vec3::from_array(p),
            );
            if shear {
                matrix.y_axis.x += 0.5;
            }
            let item = DrawItem {
                mesh,
                matrix,
                color,
                texture: None,
                material: None,
            };
            (key, part, item)
        })
}

fn snapshot(tick: u64, mut items: Vec<(u64, u32, DrawItem)>, sorted: bool) -> Snapshot {
    if sorted {
        items.sort_by_key(|(key, part, _)| (*key, *part));
        items.dedup_by_key(|(key, part, _)| (*key, *part));
    }
    let mut s = Snapshot::new(tick, camera(), light(), [0.0; 4]);
    for (key, part, item) in items {
        s.push_part(key, part, item);
    }
    s
}

proptest! {
    #[test]
    fn interpolate_merge_matches_map_version(
        a in prop::collection::vec(arb_item(), 0..60),
        b in prop::collection::vec(arb_item(), 0..60),
        sorted_a in prop::bool::weighted(0.8),
        sorted_b in prop::bool::weighted(0.8),
        alpha in -0.5_f64..1.5,
    ) {
        let earlier = snapshot(1, a, sorted_a);
        let later = snapshot(2, b, sorted_b);
        let mid = Snapshot::interpolate(&earlier, &later, alpha);
        let expected = by_map(&earlier, &later, alpha.clamp(0.0, 1.0));
        prop_assert_eq!(mid.items(), expected.as_slice());
    }
}

#[test]
fn a_repeated_key_is_matched_as_the_map_matches_it() {
    let item = |x: f64| DrawItem {
        mesh: 0,
        matrix: Mat4::from_translation(Vec3::new(x, 0.0, 0.0)),
        color: [1.0; 4],
        texture: None,
        material: None,
    };
    let mut earlier = Snapshot::new(1, camera(), light(), [0.0; 4]);
    earlier.push(1, item(0.0));
    earlier.push(1, item(10.0));
    earlier.push(2, item(0.0));
    let mut later = Snapshot::new(2, camera(), light(), [0.0; 4]);
    later.push(1, item(20.0));
    later.push(1, item(30.0));
    later.push(2, item(4.0));
    let mid = Snapshot::interpolate(&earlier, &later, 0.5);
    assert_eq!(mid.items(), by_map(&earlier, &later, 0.5).as_slice());
    let x: Vec<f64> = mid.items().iter().map(|i| i.item.matrix.w_axis.x).collect();
    let near = x
        .iter()
        .zip([15.0, 20.0, 2.0])
        .all(|(a, b)| (a - b).abs() < 1e-12);
    assert!(
        near,
        "the last earlier item of a key is the one blended: {x:?}"
    );
}
