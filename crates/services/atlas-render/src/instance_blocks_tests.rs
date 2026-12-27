//! Things that stay where they are (SCL-2): sent once and never again for a camera that moves,
//! drawn as the frame's own items are, and culled as they are. The place the vertex stage finds is
//! computed here in `f32` as it does. The pictures need a GPU adapter and skip with a message
//! without one.

use atlas_math::{Mat4, Quat, Real, Transform, Vec3};
use atlas_rhi::{Gpu, TextureFormat, TextureUsage};
use proptest::prelude::*;

use crate::instance_blocks::{InstanceBlocks, BLOCK};
use crate::instances::{Facing, MeshInfo};
use crate::{
    AlphaMode, Camera, CameraStack, ContactShadow, DrawItem, FrameStats, Light, Material, MeshData,
    NullRenderer, RenderBackend, Renderer, SunShadow,
};

const CLEAR: [f64; 4] = [0.05, 0.1, 0.2, 1.0];
/// More than a million kilometres, in metres, and a power of two: a place on a grid of
/// thousandths moved by it has no rounding.
const FAR: Real = 1_073_741_824.0;

fn light() -> Light {
    Light {
        direction: Vec3::new(-0.4, -1.0, -0.3),
        ambient: 0.2,
    }
}

fn item(mesh: usize, translation: Vec3) -> DrawItem {
    DrawItem {
        mesh,
        matrix: Mat4::from_translation(translation),
        color: [1.0; 4],
        texture: None,
        material: None,
    }
}

/// `side * side` things of the meshes 0 and 1 on a floor, two metres apart, the middle at the
/// origin.
fn field(side: u32) -> Vec<DrawItem> {
    let half = Real::from(side) - 1.0;
    let at = |i: u32| {
        let (x, z) = (Real::from(i % side), Real::from(i / side));
        item(
            (i % 2) as usize,
            Vec3::new(x * 2.0 - half, 0.0, z * 2.0 - half),
        )
    };
    (0..side * side).map(at).collect()
}

fn null() -> NullRenderer {
    let mut null = NullRenderer::new(TextureFormat::Rgba8Unorm);
    let mut glass = MeshData::cuboid([0.5; 3]);
    glass.alpha = AlphaMode::Blend;
    for mesh in [
        MeshData::cuboid([0.5; 3]),
        MeshData::uv_sphere(0.5, 8),
        glass,
    ] {
        null.add_mesh(&mesh).unwrap();
    }
    null
}

/// A camera over the field that sees all of it.
fn above(side: u32) -> Camera {
    let height = Real::from(side) * 3.0;
    Camera::looking_at(Vec3::new(0.0, height, 1.0), Vec3::ZERO, Vec3::Y)
}

fn frame(null: &mut NullRenderer, camera: &Camera, items: &[DrawItem]) -> FrameStats {
    null.render(camera, &light(), items, CLEAR).unwrap()
}

fn info(mesh: usize) -> Option<MeshInfo> {
    (mesh < 3).then_some(MeshInfo {
        double_sided: false,
        alpha: if mesh == 2 {
            AlphaMode::Blend
        } else {
            AlphaMode::Opaque
        },
        centre: Vec3::ZERO,
        radius: 0.9,
    })
}

fn blocks_of(items: &[DrawItem]) -> InstanceBlocks {
    let mut blocks = InstanceBlocks::default();
    blocks.set(1, items, &[], &info);
    blocks
}

#[test]
fn a_moving_camera_rewrites_no_instance() {
    let mut null = null();
    // The other half is outside a cell of 256 metres.
    let mut items = field(64);
    let away = Vec3::new(5000.0, 0.0, 0.0);
    items.extend(field(64).iter().map(|i| DrawItem {
        matrix: Mat4::from_translation(away) * i.matrix,
        ..*i
    }));
    null.set_still(1, &items, &[]).unwrap();
    let mut camera = above(64);
    frame(&mut null, &camera, &[]);
    assert!(null.last_writes().instances >= items.len());
    for step in 0..20 {
        camera.position += Vec3::new(0.37, 0.11, -0.23) * Real::from(step);
        let drawn = frame(&mut null, &camera, &[]);
        let sent = null.last_writes();
        assert_eq!(sent.instances, 0, "frame {step}");
        assert!(sent.bytes <= 16 * (items.len() / BLOCK + 40), "{sent:?}");
        assert!(drawn.instances > 2000);
    }
    // One thing that moves is all that is sent for it.
    frame(&mut null, &camera, &[item(0, Vec3::Y)]);
    assert_eq!(null.last_writes().instances, 1);
}

#[test]
fn a_still_scene_uploads_no_instance_bytes() {
    let mut null = null();
    let items = field(32);
    null.set_still(1, &items, &[]).unwrap();
    let camera = above(32);
    let first = frame(&mut null, &camera, &[]);
    assert_eq!(first.instances, items.len());
    for _ in 0..3 {
        assert_eq!(frame(&mut null, &camera, &[]), first);
        assert_eq!(null.last_writes().instances, 0);
    }
    // The same things given again are what is there.
    null.set_still(1, &items, &[]).unwrap();
    frame(&mut null, &camera, &[]);
    assert_eq!(null.last_writes().instances, 0);
}

#[test]
fn a_moved_item_rewrites_only_its_block() {
    let mut null = null();
    let mut items = field(32);
    null.set_still(1, &items, &[]).unwrap();
    let camera = above(32);
    frame(&mut null, &camera, &[]);
    items[100].matrix = Mat4::from_translation(Vec3::new(0.0, 3.0, 0.0)) * items[100].matrix;
    null.set_still(1, &items, &[]).unwrap();
    assert_eq!(frame(&mut null, &camera, &[]).instances, items.len());
    let sent = null.last_writes();
    assert!((1..=BLOCK).contains(&sent.instances), "{sent:?}");
    // Its colour too; one drawn another way, or gone, is no longer in the block.
    items[7].color = [0.5; 4];
    null.set_still(1, &items, &[]).unwrap();
    frame(&mut null, &camera, &[]);
    assert!((1..=BLOCK).contains(&null.last_writes().instances));
    items[9].mesh = 0;
    items.pop();
    null.set_still(1, &items, &[]).unwrap();
    assert_eq!(frame(&mut null, &camera, &[]).instances, items.len());
}

#[test]
fn an_item_moves_in_its_block_until_it_is_far_from_it() {
    let mut items = field(32);
    items.push(item(2, Vec3::Y));
    let mut blocks = blocks_of(&items);
    blocks.send(|_, _| {});
    let sent = |blocks: &mut InstanceBlocks, items: &[DrawItem]| {
        blocks.set(1, items, &[], &info);
        let count = blocks.waiting().instances;
        blocks.send(|_, _| {});
        count
    };
    // Across the field: cut again, the blocks between would shift too.
    items[100].matrix.w_axis.x += 40.0;
    items[100].matrix.w_axis.z += 40.0;
    items[1024].matrix.w_axis.y += 1.0;
    assert_eq!(sent(&mut blocks, &items), BLOCK, "its block alone");
    assert_eq!(blocks.loose().0[0].matrix, items[1024].matrix);
    // Farther than a block may reach the step of a place would grow: it leaves its block.
    items[100].matrix.w_axis.x += 300.0;
    assert!(sent(&mut blocks, &items) > 0);
    assert_eq!(blocks.loose().0.len(), 2, "alone in its cell");
    // Something drawn otherwise leaves it too, however near.
    items[101].mesh = 0;
    sent(&mut blocks, &items);
    let of = |mesh: usize| {
        let kept = blocks.kept();
        let mine = kept.iter().filter(|(_, bucket, _)| bucket.1 == mesh);
        mine.map(|(_, _, bytes)| bytes.len() / 128).sum::<usize>()
    };
    assert_eq!((of(0), of(1)), (512, 511));
}

#[test]
fn a_block_out_of_the_view_or_the_layers_is_asked_once_or_never() {
    let items: Vec<DrawItem> = (0..20).map(|i| item(0, Vec3::X * Real::from(i))).collect();
    let mut blocks = InstanceBlocks::default();
    assert!(!blocks.any(u32::MAX));
    blocks.set(1, &items, &[0b10; 20], &info);
    assert!(blocks.any(0b10) && blocks.any(u32::MAX) && !blocks.any(0b01));
    let asked = |mask: u32, sees: bool, holds: bool| {
        let (count, mut drawn) = (std::cell::Cell::new(0), 0);
        let asks = |_, _| {
            count.set(count.get() + 1);
            sees
        };
        blocks.walk(mask, &asks, &|_, _| holds, &mut |piece| {
            drawn += piece.count;
        });
        (count.get(), drawn)
    };
    assert_eq!(asked(0b01, true, true), (0, 0));
    assert_eq!(asked(0b10, false, false), (1, 0));
    assert_eq!(asked(0b10, true, true), (1, 20));
    assert_eq!(asked(0b10, true, false), (21, 20));
}

#[test]
fn only_the_blocks_that_changed_are_sent_neighbours_together() {
    let row = |z: Real| (0..BLOCK as u32).map(move |i| item(0, Vec3::new(Real::from(i), 0.0, z)));
    let mut blocks = InstanceBlocks::default();
    for key in 0..4_u32 {
        let items: Vec<DrawItem> = row(Real::from(key)).collect();
        blocks.set(u64::from(key), &items, &[], &info);
    }
    blocks.send(|_, _| {});
    let size = BLOCK * 128;
    for (keys, expected) in [
        (vec![0_u32, 1, 3], vec![(0, 2 * size), (3 * size, size)]),
        (vec![2], vec![(2 * size, size)]),
        (vec![], vec![]),
    ] {
        for key in keys {
            let items: Vec<DrawItem> = row(Real::from(key))
                .map(|i| DrawItem {
                    color: [0.5; 4],
                    ..i
                })
                .collect();
            blocks.set(u64::from(key), &items, &[], &info);
        }
        let mut calls = Vec::new();
        blocks.send(|at, bytes| calls.push((at, bytes.len())));
        assert_eq!(calls, expected);
    }
}

#[test]
fn a_shadow_map_covers_what_crosses_none_of_its_sides() {
    let camera = above(16);
    let shadow = SunShadow {
        cascades: 1,
        distance: 60.0,
        ..SunShadow::default()
    };
    let down = Vec3::NEG_Y;
    let cascades = crate::shadow::fit_cascades(&camera, 1.0, down, &shadow, 1024, &[]).unwrap();
    let view = cascades.views()[0];
    let covers = |at: Vec3| crate::shadow::covers(&view, view.centre + at, 1.0);
    let touches = |at: Vec3| crate::shadow::touches(&view, view.centre + at, 1.0);
    let side = view.radius;
    assert!(covers(Vec3::ZERO));
    assert!(covers(Vec3::Y * side * 9.0), "towards the sun");
    for axis in [Vec3::X, Vec3::NEG_X, Vec3::Z, Vec3::NEG_Z, down] {
        let at = axis * side;
        assert!(touches(at) && !covers(at), "across the side at {axis}");
        assert!(covers(axis * (side - 1.5)));
        assert!(!covers(at * 2.0) && !touches(at * 2.0));
    }
}

#[test]
fn the_view_holds_what_crosses_none_of_its_planes() {
    let camera = |ortho_height| Camera {
        near: 1.0,
        far: 20.0,
        ortho_height,
        ..Camera::looking_at(Vec3::ZERO, Vec3::NEG_Z, Vec3::Y)
    };
    for ortho in [None, Some(10.0)] {
        let view = crate::cull::Frustum::new(&camera(ortho), 1.5).unwrap();
        let ahead = Vec3::NEG_Z * 10.0;
        assert!(view.holds(ahead, 1.0));
        let half = if ortho.is_some() {
            5.0
        } else {
            10.0 * (camera(None).fov_y * 0.5).tan()
        };
        let mut edges = vec![
            Vec3::NEG_Z * 1.5,
            ahead + Vec3::X * half * 1.5,
            ahead - Vec3::X * half * 1.5,
            ahead + Vec3::Y * half,
            ahead - Vec3::Y * half,
        ];
        edges.extend(ortho.map(|_| Vec3::NEG_Z * 19.5));
        for edge in edges {
            assert!(view.sees(edge, 1.0) && !view.holds(edge, 1.0), "{edge}");
        }
        assert!(!view.holds(Vec3::NAN, 1.0) && !view.holds(-ahead, 1.0));
    }
}

#[test]
fn a_block_that_comes_back_before_it_was_sent_is_sent() {
    let mut null = null();
    let items = field(8);
    null.set_still(1, &items, &[]).unwrap();
    assert!(null.remove_still(1) && !null.remove_still(1));
    null.set_still(1, &items, &[]).unwrap();
    frame(&mut null, &above(8), &[]);
    assert_eq!(null.last_writes().instances, items.len());
}

#[test]
fn what_cannot_stay_in_a_block_is_drawn_with_the_moving_things() {
    let mut null = null();
    let camera = above(8);
    // Seven alike, a blended one and one of no place.
    let mut items: Vec<DrawItem> = (0..7).map(|i| item(0, Vec3::X * Real::from(i))).collect();
    items.push(item(2, Vec3::Y));
    items.push(item(1, Vec3::new(Real::NAN, 0.0, 0.0)));
    null.set_still(1, &items, &[]).unwrap();
    let still = frame(&mut null, &camera, &[]);
    assert_eq!(null.last_writes().instances, 9);
    null.remove_still(1);
    assert_eq!(still, frame(&mut null, &camera, &items));
    assert!(blocks_of(&items).kept().is_empty());
    // The eighth makes a block of them.
    items.push(item(0, Vec3::Z));
    let blocks = blocks_of(&items);
    assert_eq!(blocks.kept().len(), 1);
    assert_eq!(blocks.loose().0.len(), 2);
}

#[test]
fn a_block_is_drawn_alike_and_does_not_cross_a_cell() {
    let mut items = field(40);
    for (i, item) in items.iter_mut().enumerate() {
        item.matrix.w_axis.x += 250.0;
        item.texture = (i % 5 == 0).then_some(1);
        if i % 7 == 0 {
            item.matrix *= Mat4::from_scale(Vec3::new(-1.0, 1.0, 1.0));
        }
    }
    let blocks = blocks_of(&items);
    let (mut count, mut mirrored) = (blocks.loose().0.len(), 0);
    for (anchor, bucket, bytes) in blocks.kept() {
        let instances = bytes.len() / 128;
        assert!((8..=BLOCK).contains(&instances));
        count += instances;
        mirrored += usize::from(bucket.0 == Facing::Mirrored);
        assert_eq!(anchor, anchor.round());
        let xs = bytes.chunks_exact(128).map(|i| number(i, 12));
        let xs: Vec<Real> = xs.map(|x| Real::from(x) + anchor.x).collect();
        assert!(xs
            .iter()
            .all(|x| (x / 256.0).floor() as i64 == (xs[0] / 256.0).floor() as i64));
    }
    assert_eq!(count, items.len());
    assert!(mirrored > 0);
}

/// The float at `at` of the bytes of an instance.
fn number(instance: &[u8], at: usize) -> f32 {
    let b = &instance[at * 4..at * 4 + 4];
    f32::from_ne_bytes([b[0], b[1], b[2], b[3]])
}

/// Where the vertex stage puts each instance of `blocks`, relative to `camera`, with its colour.
fn placed(blocks: &InstanceBlocks, camera: Vec3) -> Vec<([f32; 3], f32)> {
    let mut offsets = Vec::new();
    blocks.offsets(camera, &mut offsets);
    assert!(offsets[..16].iter().all(|b| *b == 0), "the first is zero");
    let mut out = Vec::new();
    for (_, _, bytes) in blocks.kept() {
        for instance in bytes.chunks_exact(128) {
            let offset = &offsets[number(instance, 31) as usize * 16..];
            let at = [0, 1, 2].map(|i| number(instance, 12 + i) + number(offset, i));
            out.push((at, number(instance, 16)));
        }
    }
    out
}

fn step_at(size: Real) -> Real {
    size * Real::from(f32::EPSILON)
}

fn within_one_step(origin: Vec3) {
    let mut items = field(24);
    for (i, item) in items.iter_mut().enumerate() {
        let i = i as Real;
        item.matrix.w_axis += (origin + Vec3::new(i * 0.0137, i * 0.0071, i * 0.0093)).extend(0.0);
        item.color[0] = i as f32;
    }
    let blocks = blocks_of(&items);
    for step in 0..50 {
        // A millimetre a frame, close to one of the things.
        let camera = origin + Vec3::new(0.001 * Real::from(step), 0.4, 1.0);
        let all = placed(&blocks, camera);
        assert!(all.len() > 500);
        assert_eq!(all.len() + blocks.loose().0.len(), items.len());
        for (at, colour) in all {
            let exact = items[colour as usize].matrix.w_axis.truncate() - camera;
            for (got, want) in at.iter().zip(exact.to_array()) {
                let error = (Real::from(*got) - want).abs();
                // The step at that distance, or at that of the block's far side from its anchor.
                let step = step_at(want.abs().max(32.0));
                assert!(error <= step, "{error} over {step} at {want}");
            }
        }
    }
}

#[test]
fn the_picture_is_within_one_step_at_ten_million_metres() {
    within_one_step(Vec3::ZERO);
    within_one_step(Vec3::new(1.0e7, -1.0e7, 1.0e7));
}

#[test]
fn a_million_kilometres_away_nothing_trembles() {
    within_one_step(Vec3::new(1.0e9, 1.0e9, -1.0e9));
    // Moved with its camera, the scene sends the same bytes: no picture can differ.
    let near = field(24);
    let far: Vec<DrawItem> = near
        .iter()
        .map(|i| {
            let mut i = *i;
            i.matrix.w_axis += Vec3::splat(FAR).extend(0.0);
            i
        })
        .collect();
    let (near, far) = (blocks_of(&near), blocks_of(&far));
    let bytes = |b: &InstanceBlocks| -> Vec<Vec<u8>> {
        b.kept()
            .iter()
            .map(|(_, _, bytes)| bytes.to_vec())
            .collect()
    };
    assert_eq!(bytes(&near), bytes(&far));
    for step in 0..50 {
        let camera = Vec3::new(Real::from(step) / 1024.0, 1.5, 3.0);
        assert_eq!(
            placed(&near, camera),
            placed(&far, camera + Vec3::splat(FAR)),
            "step {step}"
        );
    }
}

fn arb_items() -> impl Strategy<Value = Vec<DrawItem>> {
    let one = (
        0..3_usize,
        prop::array::uniform3(-60.0..60.0_f64),
        prop::sample::select(vec![-1.5, 0.5, 1.0, 4.0]),
        prop::option::of(Just(0_usize)),
        0.0..3.0_f64,
    )
        .prop_map(|(mesh, at, scale, texture, turn)| DrawItem {
            matrix: Mat4::from_translation(Vec3::from_array(at))
                * Mat4::from_quat(Quat::from_rotation_y(turn))
                * Mat4::from_scale(Vec3::new(scale, 1.0, 1.0)),
            texture,
            ..item(mesh, Vec3::ZERO)
        });
    prop::collection::vec(one, 0..300)
}

fn arb_camera() -> impl Strategy<Value = Camera> {
    (
        prop::array::uniform3(-70.0..70.0_f64),
        prop::array::uniform3(-1.0..1.0_f64),
        0.3..2.5_f64,
        prop::option::of(2.0..80.0_f64),
    )
        .prop_map(|(at, to, fov_y, ortho_height)| {
            let at = Vec3::from_array(at);
            let to = Vec3::from_array(to) + Vec3::new(0.0, 0.0, 1.5);
            Camera {
                fov_y,
                ortho_height,
                ..Camera::looking_at(at, at + to, Vec3::Y)
            }
        })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(200))]

    /// A block is left out whole, goes whole or is tested instance by instance: either way what
    /// is drawn is what the frame's own items give, whatever groups came and went before.
    #[test]
    fn a_block_is_culled_whole_or_item_by_item(
        groups in prop::collection::vec((0..4_u64, arb_items()), 1..6),
        gone in 0..4_u64,
        camera in arb_camera(),
    ) {
        let mut null = null();
        null.add_texture(1, 1, &[255; 4], false).unwrap();
        let mut alive = std::collections::BTreeMap::new();
        for (key, items) in &groups {
            null.set_still(*key, items, &[]).unwrap();
            alive.insert(*key, items.clone());
        }
        prop_assert_eq!(null.remove_still(gone), alive.remove(&gone).is_some());
        let still = frame(&mut null, &camera, &[]);
        for key in alive.keys() {
            null.remove_still(*key);
        }
        let all: Vec<DrawItem> = alive.into_values().flatten().collect();
        let own = frame(&mut null, &camera, &all);
        prop_assert_eq!((still.instances, still.triangles), (own.instances, own.triangles));
    }
}

#[test]
fn a_block_in_the_view_is_one_call_and_one_across_its_edge_is_drawn_in_part() {
    let mut null = null();
    let items: Vec<DrawItem> = (0..BLOCK as u32)
        .map(|i| item(0, Vec3::new(Real::from(i % 8), 0.0, Real::from(i / 8))))
        .collect();
    null.set_still(1, &items, &[]).unwrap();
    let mut camera = above(8);
    let whole = frame(&mut null, &camera, &[]);
    assert_eq!((whole.draw_calls, whole.instances), (1, BLOCK));
    camera.position = Vec3::new(4.0, 2.0, 4.0);
    let part = frame(&mut null, &camera, &[]);
    assert!((1..BLOCK).contains(&part.instances), "{part:?}");
    camera.position.x = 1000.0;
    assert_eq!(frame(&mut null, &camera, &[]).draw_calls, 0);
}

#[test]
fn an_object_that_goes_takes_out_what_draws_with_it() {
    let mut null = null();
    let texture = null.add_texture(1, 1, &[255; 4], false).unwrap();
    let material = null.add_material(&Material::default()).unwrap();
    let with = |change: &dyn Fn(&mut DrawItem)| {
        let mut items: Vec<DrawItem> = (0..9).map(|i| item(0, Vec3::X * Real::from(i))).collect();
        items.iter_mut().for_each(change);
        items
    };
    null.set_still(1, &with(&|i| i.texture = Some(texture)), &[])
        .unwrap();
    null.set_still(2, &with(&|i| i.material = Some(material)), &[])
        .unwrap();
    null.set_still(3, &with(&|i| i.mesh = 1), &[]).unwrap();
    null.set_still(4, &with(&|i| i.mesh = 2)[..1], &[]).unwrap();
    let camera = above(16);
    let left = |null: &mut NullRenderer| frame(null, &camera, &[]).instances;
    assert_eq!(left(&mut null), 28);
    null.remove_texture(texture).unwrap();
    assert_eq!(left(&mut null), 19);
    null.remove_material(material).unwrap();
    assert_eq!(left(&mut null), 10);
    null.remove_mesh(1).unwrap();
    assert_eq!(left(&mut null), 1);
    null.remove_mesh(2).unwrap();
    assert_eq!(left(&mut null), 0);
    // An unknown object is refused and the group stays as it was.
    null.set_still(5, &with(&|_| {}), &[]).unwrap();
    let error = null.set_still(5, &with(&|i| i.mesh = 1), &[]);
    assert!(error.unwrap_err().to_string().contains("ATL-RENDER-0003"));
    assert_eq!(left(&mut null), 9);
}

fn gpu() -> Option<Gpu> {
    let software = std::env::var("ATLAS_TEST_GPU").is_ok_and(|v| v == "software");
    let device = if software {
        Gpu::shared_headless_software()
    } else {
        Gpu::shared_headless()
    };
    device.map_err(|e| eprintln!("skipping GPU test: {e}")).ok()
}

/// A scene with everything the instances pass through: the plain model and a material, mirrored
/// things, the sun's cascades with contact shadows, a floor, and a thing that moves.
struct Scene {
    renderer: Renderer,
    still: Vec<DrawItem>,
    moving: DrawItem,
}

fn scene(gpu: &Gpu, origin: Vec3) -> Scene {
    let mut renderer = Renderer::new(gpu, TextureFormat::Rgba8Unorm).unwrap();
    for mesh in [
        MeshData::cuboid([0.5; 3]),
        MeshData::uv_sphere(0.6, 16),
        MeshData::cuboid([60.0, 0.1, 60.0]),
    ] {
        renderer.add_mesh(gpu, &mesh).unwrap();
    }
    let material = renderer.add_material(gpu, &Material::default()).unwrap();
    renderer.set_sun_shadow(Some(SunShadow {
        resolution: 512,
        distance: 40.0,
        ..SunShadow::default()
    }));
    renderer.set_contact_shadow(Some(ContactShadow::default()));
    let mut still = field(20);
    for (i, item) in still.iter_mut().enumerate() {
        let turned = Transform {
            translation: item.matrix.w_axis.truncate() + origin,
            rotation: Quat::from_rotation_y(i as Real),
            scale: Vec3::new(if i % 3 == 0 { -1.0 } else { 1.0 }, 1.0, 1.0),
        };
        item.matrix = turned.matrix();
        item.color = [(i % 4) as f32 / 4.0, 0.6, 0.3, 1.0];
        item.material = (i % 5 < 2).then_some(material);
    }
    still.push(item(2, origin - Vec3::Y * 0.7));
    Scene {
        renderer,
        still,
        moving: item(1, origin + Vec3::new(1.0, 1.5, 1.0)),
    }
}

impl Scene {
    fn picture(&mut self, gpu: &Gpu, camera: &Camera, items: &[DrawItem]) -> Vec<u8> {
        let usage = TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC;
        let target = gpu
            .create_texture("target", 160, 96, TextureFormat::Rgba8Unorm, usage)
            .unwrap();
        self.renderer
            .render(gpu, &target, camera, &light(), items, CLEAR)
            .unwrap();
        assert!(gpu.take_errors().is_empty(), "GPU validation must be clean");
        gpu.read_texture(&target).unwrap()
    }

    /// The picture with the still things handed over, and with all of them in the frame.
    fn both(&mut self, gpu: &Gpu, camera: &Camera) -> (Vec<u8>, Vec<u8>) {
        let mut all = self.still.clone();
        all.push(self.moving);
        self.renderer.set_still(gpu, 1, &self.still, &[]).unwrap();
        let still = self.picture(gpu, camera, &[self.moving]);
        assert!(self.renderer.remove_still(1));
        (still, self.picture(gpu, camera, &all))
    }
}

fn eye(origin: Vec3) -> Camera {
    Camera::looking_at(
        origin + Vec3::new(3.0, 5.0, 9.0),
        origin + Vec3::new(0.0, 0.0, -2.0),
        Vec3::Y,
    )
}

/// The pixels that differ at all, and by how much at most.
fn difference(a: &[u8], b: &[u8]) -> (usize, u8) {
    let pixels = a.chunks(4).zip(b.chunks(4)).filter(|(a, b)| a != b).count();
    let most = a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).max();
    (pixels, most.unwrap_or(0))
}

/// The two pictures are one but for the pixels an edge or a shadow's edge passes a step beside.
fn assert_same(what: &str, (still, own): &(Vec<u8>, Vec<u8>)) {
    let lit = own.chunks(4).filter(|p| p[1] > 40).count();
    assert!(lit > 1000, "{what}: the scene is in the picture");
    let (pixels, most) = difference(still, own);
    assert!(
        pixels <= 160 * 96 / 200,
        "{what}: {pixels} pixels by {most}"
    );
}

#[test]
fn still_things_are_drawn_as_the_items_of_the_frame() {
    let Some(gpu) = gpu() else { return };
    for origin in [Vec3::ZERO, Vec3::new(1.0e7, 0.0, 1.0e7)] {
        let mut scene = scene(&gpu, origin);
        let pictures = scene.both(&gpu, &eye(origin));
        assert_same(&format!("at {origin}"), &pictures);
    }
}

#[test]
fn the_picture_a_million_kilometres_away_is_the_one_at_the_origin() {
    let Some(gpu) = gpu() else { return };
    let far = Vec3::new(FAR, 0.0, -FAR);
    let mut pictures = [Vec3::ZERO, far].map(|origin| {
        let mut scene = scene(&gpu, origin);
        // No shadow: its texels are a grid of the world, which another place is not on.
        scene.renderer.set_sun_shadow(None);
        let still = scene.still.clone();
        scene.renderer.set_still(&gpu, 1, &still, &[]).unwrap();
        let moving = [scene.moving];
        [0.0, 0.25, 0.5].map(|step| {
            let mut camera = eye(Vec3::ZERO);
            camera.position += origin + Vec3::X * step;
            scene.picture(&gpu, &camera, &moving)
        })
    });
    let [near, far] = &mut pictures;
    for (step, (a, b)) in near.iter().zip(far.iter()).enumerate() {
        assert_eq!(difference(a, b), (0, 0), "step {step}");
    }
    assert!(near[0] != near[1], "the camera moved");
}

#[test]
fn the_shadow_of_a_still_thing_out_of_the_view_is_drawn() {
    let Some(gpu) = gpu() else { return };
    let mut scene = scene(&gpu, Vec3::ZERO);
    // High over the scene, towards the sun and out of the picture.
    let up = -light().direction * 14.0;
    let high = (0..16).map(|i| {
        item(
            0,
            up + Vec3::X * Real::from(i % 4) + Vec3::Z * Real::from(i / 4),
        )
    });
    scene.still = scene.still[400..].to_vec();
    let without = scene.both(&gpu, &eye(Vec3::ZERO));
    scene.still.extend(high);
    let with = scene.both(&gpu, &eye(Vec3::ZERO));
    assert_same("the shadow of what is not seen", &with);
    assert!(difference(&with.0, &without.0).0 > 100, "it is there");
    let stats = scene.renderer.last_stats();
    assert_eq!(stats.instances, 2, "the floor and the moving one");
}

#[test]
fn still_things_follow_the_layers_of_the_camera() {
    let Some(gpu) = gpu() else { return };
    let mut scene = scene(&gpu, Vec3::ZERO);
    scene.renderer.set_sun_shadow(None);
    let layers: Vec<u32> = (0..401)
        .map(|i| if i % 4 == 1 { 0b10 } else { 0b01 })
        .collect();
    let camera = eye(Vec3::ZERO);
    let usage = TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC;
    let target = gpu
        .create_texture("target", 160, 96, TextureFormat::Rgba8Unorm, usage)
        .unwrap();
    let drawn = |scene: &mut Scene, items: &[DrawItem], item_layers: &[u32], mask: u32| {
        let stack = CameraStack {
            item_layers,
            base_layers: mask,
            ..CameraStack::default()
        };
        let of = (&camera, &stack);
        let r = &mut scene.renderer;
        r.render_stack(&gpu, &target, of, &light(), items, CLEAR)
            .unwrap();
        (gpu.read_texture(&target).unwrap(), r.last_stats().instances)
    };
    let still = scene.still.clone();
    for mask in [0b01, 0b10, 0b11, 0b100] {
        let own = drawn(&mut scene, &still, &layers, mask);
        scene.renderer.set_still(&gpu, 1, &still, &layers).unwrap();
        let kept = drawn(&mut scene, &[], &[], mask);
        scene.renderer.remove_still(1);
        assert_eq!(kept.1, own.1, "mask {mask}");
        assert!(difference(&kept.0, &own.0).0 <= 80, "mask {mask}");
        assert_eq!(own.1 == 0, mask == 0b100);
    }
}

/// The device of a test that changes what it says it can do: one of its own, since the shaders of
/// a device are shared.
fn own_gpu() -> Option<Gpu> {
    Gpu::headless_software()
        .map_err(|e| eprintln!("skipping GPU test: {e}"))
        .ok()
}

#[test]
fn no_vertex_storage_takes_the_old_path() {
    let Some(mut gpu) = own_gpu() else { return };
    let camera = eye(Vec3::ZERO);
    let reads = {
        assert!(gpu.capabilities().features.vertex_storage);
        let mut scene = scene(&gpu, Vec3::ZERO);
        scene.both(&gpu, &camera)
    };
    let Some(mut old) = own_gpu() else { return };
    old.inject_no_vertex_storage();
    let mut scene = scene(&old, Vec3::ZERO);
    let without = scene.both(&old, &camera);
    assert_same("without storage", &without);
    assert_eq!(difference(&without.1, &reads.1), (0, 0), "that of today");
    let pictures = (reads.0, without.0);
    assert_same("a device with and one without", &pictures);
    let still = scene.still.clone();
    scene.renderer.set_still(&old, 1, &still, &[]).unwrap();
    let count = |s: &mut Scene| {
        s.picture(&old, &camera, &[]);
        s.renderer.last_writes()
    };
    count(&mut scene);
    assert!(count(&mut scene).instances > 100, "written every frame");
    gpu.inject_no_vertex_storage();
    assert!(!gpu.capabilities().features.vertex_storage);
}

#[test]
fn a_shader_that_knows_no_block_still_draws_the_still_things() {
    let Some(gpu) = gpu() else { return };
    let mut scene = scene(&gpu, Vec3::new(500.0, 0.0, 0.0));
    let camera = eye(Vec3::new(500.0, 0.0, 0.0));
    let before = include_str!("../tests/fixtures/lit_before_pp4a.wgsl");
    scene.renderer.set_shader_source(&gpu, before).unwrap();
    let pictures = scene.both(&gpu, &camera);
    assert_same("an older shader", &pictures);
    let still = scene.still.clone();
    scene.renderer.set_still(&gpu, 1, &still, &[]).unwrap();
    scene.picture(&gpu, &camera, &[]);
    scene.picture(&gpu, &camera, &[]);
    assert!(scene.renderer.last_writes().instances > 400);
    // The built-in one again: from the blocks, which kept what they had.
    let built_in = Renderer::default_shader_source();
    scene.renderer.set_shader_source(&gpu, built_in).unwrap();
    scene.picture(&gpu, &camera, &[]);
    let sent = scene.renderer.last_writes();
    assert!(
        (1..100).contains(&sent.instances),
        "the lonely ones: {sent:?}"
    );
}
