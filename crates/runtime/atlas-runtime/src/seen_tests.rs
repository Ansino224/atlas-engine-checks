//! A frame drawn from the seen items alone has the bytes of the frame drawn from all of them,
//! with every kind of view a frame has: the main camera with the sun's cascades, a camera over
//! it and a camera drawn into a texture. It needs a GPU adapter and skips with a message
//! without one.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use atlas_math::{Quat, Transform, Vec3};
use atlas_render::{
    Camera, CameraClear, DrawItem, Light, MeshData, Renderer, StackCamera, SunShadow, VertexSkin,
    ViewRect, ViewSize,
};
use atlas_rhi::{Gpu, TextureFormat, TextureUsage};
use atlas_scene_render::{GpuObjects, Uploads};

use crate::frames::draw_mapped;
use crate::seen::SeenItems;
use crate::snapshot::{SnapshotStack, SnapshotView};
use crate::Snapshot;

const SIZE: (u32, u32) = (96, 64);

fn gpu() -> Option<Gpu> {
    match Gpu::shared_headless_software() {
        Ok(gpu) => Some(gpu),
        Err(e) => {
            eprintln!("skipping the GPU test: {e}"); // api-style: allow(print) a skipped test says so
            None
        }
    }
}

/// A floor, a grid of boxes far wider than the view, tall ones among them behind the camera, all
/// moving and turning but one in three.
fn picture(tick: u64) -> Snapshot {
    let camera = Camera::looking_at(Vec3::new(0.0, 6.0, 9.0), Vec3::ZERO, Vec3::Y);
    let light = Light {
        direction: Vec3::new(0.6, -1.0, -0.7),
        ambient: 0.2,
    };
    let mut s = Snapshot::new(tick, camera, light, [0.1, 0.2, 0.3, 1.0]);
    let t = tick as f64;
    let item = |mesh, place: Transform, color| DrawItem {
        mesh,
        matrix: place.matrix(),
        color,
        texture: None,
        material: None,
    };
    let floor = Transform {
        translation: Vec3::new(0.0, -0.6, 0.0),
        scale: Vec3::new(100.0, 0.1, 100.0),
        ..Transform::default()
    };
    s.push(0, item(0, floor, [0.8, 0.8, 0.8, 1.0]));
    for i in 0..900_u32 {
        let (x, z) = (f64::from(i % 30) - 15.0, f64::from(i / 30) - 15.0);
        let moved = if i % 3 == 0 { 0.0 } else { t };
        let place = Transform {
            translation: Vec3::new(x * 3.0 + moved * 1.5, 0.0, z * 3.0 - moved),
            rotation: Quat::from_rotation_y(moved * 0.7 + x),
            scale: Vec3::new(1.0, if i % 7 == 0 { 9.0 } else { 1.0 }, 1.0),
        };
        let part = (i % 5) as f32 / 5.0;
        s.push(
            1 + u64::from(i),
            item((i % 2) as usize, place, [part, 1.0 - part, 0.4, 1.0]),
        );
    }
    let over = Camera::looking_at(
        Vec3::new(30.0, 4.0, 30.0),
        Vec3::new(35.0, 0.0, 20.0),
        Vec3::Y,
    );
    let top = Camera {
        ortho_height: Some(12.0),
        ..Camera::looking_at(
            Vec3::new(-30.0, 30.0, -30.0),
            Vec3::new(-30.0, 0.0, -30.1),
            Vec3::Y,
        )
    };
    s.stack = SnapshotStack {
        base_layers: 0b01,
        cameras: vec![StackCamera {
            camera: over,
            layers: 0b10,
            clear: CameraClear::Depth,
        }],
        keys: vec![7],
        item_layers: (0..901_u32)
            .map(|i| if i % 4 == 1 { 0b10 } else { 0b01 })
            .collect(),
        views: vec![SnapshotView {
            name: "map".to_owned(),
            texture: None,
            size: ViewSize::Fixed(32, 32),
            camera: top,
            key: 8,
            stack: SnapshotStack::default(),
        }],
        ..SnapshotStack::default()
    };
    s
}

/// The pixels of `s` drawn from the seen items, or from all, and how many items those were.
fn drawn(gpu: &Gpu, renderer: &mut Renderer, s: &Snapshot, whole: bool) -> (Vec<u8>, usize) {
    let usage = TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC;
    let format = TextureFormat::Rgba8UnormSrgb;
    let target = gpu
        .create_texture("seen", SIZE.0, SIZE.1, format, usage)
        .unwrap();
    let objects = GpuObjects::default();
    let mut items = SeenItems::default();
    if whole {
        items = SeenItems::of(&s.draw_items(), &s.stack.item_layers);
    } else {
        items.fill(gpu, (renderer, &objects), s, SIZE);
    }
    let shown = [ViewRect {
        name: "map".to_owned(),
        rect: [0, 0, 32, 32],
        clip: [0, 0, 32, 32],
    }];
    draw_mapped(gpu, (renderer, &objects), &target, (s, &items), &shown).unwrap();
    assert!(gpu.take_errors().is_empty(), "GPU validation must be clean");
    (gpu.read_texture(&target).unwrap(), items.len())
}

#[test]
fn a_frame_of_the_seen_items_has_the_bytes_of_the_whole_one() {
    let Some(gpu) = gpu() else { return };
    let mut renderer = Renderer::new(&gpu, TextureFormat::Rgba8UnormSrgb).unwrap();
    for half in [[0.5; 3], [0.3, 0.5, 0.7]] {
        renderer.add_mesh(&gpu, &MeshData::cuboid(half)).unwrap();
    }
    let (earlier, later) = (picture(1), picture(2));
    for shadow in [None, Some(20.0), Some(60.0)] {
        renderer.set_sun_shadow(shadow.map(|distance| SunShadow {
            resolution: 512,
            distance,
            ..SunShadow::default()
        }));
        for alpha in [0.0, 0.3, 1.0] {
            for stacked in [true, false] {
                let mut between = Snapshot::interpolate(&earlier, &later, alpha);
                if !stacked {
                    between.stack = SnapshotStack::default();
                }
                let (few, some) = drawn(&gpu, &mut renderer, &between, false);
                let (all, count) = drawn(&gpu, &mut renderer, &between, true);
                assert_eq!(count, 901);
                // A shadow of 60 metres needs nearly all of this floor.
                let most = if shadow == Some(60.0) { count } else { 700 };
                assert!(some < most, "shadow {shadow:?}: {some} of {count} kept");
                assert!(
                    few == all,
                    "shadow {shadow:?} alpha {alpha} stacked {stacked}"
                );
            }
        }
    }
}

#[test]
fn a_skinned_mesh_is_never_dropped() {
    let Some(gpu) = gpu() else { return };
    let mut renderer = Renderer::new(&gpu, TextureFormat::Rgba8UnormSrgb).unwrap();
    let still = MeshData::cuboid([0.5; 3]);
    let corners = still.positions.len();
    let skinned = MeshData {
        skin: Some(VertexSkin {
            joints: vec![[0; 4]; corners],
            weights: vec![[1.0, 0.0, 0.0, 0.0]; corners],
        }),
        ..still.clone()
    };
    renderer.add_mesh(&gpu, &still).unwrap();
    renderer.add_mesh(&gpu, &skinned).unwrap();
    assert!(renderer.mesh_bounds(0).is_some());
    assert!(renderer.mesh_bounds(1).is_none() && renderer.mesh_bounds(9).is_none());
    let mut s = picture(1);
    s.stack = SnapshotStack::default();
    let mut items = SeenItems::default();
    items.fill(&gpu, (&mut renderer, &GpuObjects::default()), &s, SIZE);
    let odd = |items: &[DrawItem]| items.iter().filter(|i| i.mesh == 1).count();
    assert_eq!(odd(items.items()), 450);
    assert!(items.len() < 700);
}

#[test]
fn an_item_that_is_gone_takes_its_layers_with_it() {
    let Some(gpu) = gpu() else { return };
    let mut renderer = Renderer::new(&gpu, TextureFormat::Rgba8UnormSrgb).unwrap();
    let mut objects = GpuObjects::default();
    let mesh = |id| (id, MeshData::cuboid([0.5; 3]));
    let all = Uploads {
        meshes: vec![mesh(0), mesh(1)],
        ..Uploads::default()
    };
    objects.apply(&gpu, &mut renderer, &all).unwrap();
    let mut gone = Uploads::default();
    gone.gone.meshes.insert(0);
    objects.apply(&gpu, &mut renderer, &gone).unwrap();
    let mut s = picture(1);
    s.stack.views.clear();
    let mut items = SeenItems::default();
    items.fill(&gpu, (&mut renderer, &objects), &s, SIZE);
    assert_eq!(items.items().len(), items.layers().len());
    let of_mesh_1 = s.items().iter().zip(&s.stack.item_layers);
    let of_mesh_1: Vec<_> = of_mesh_1.filter(|(i, _)| i.item.mesh == 1).collect();
    assert!(items.len() > 10);
    for (item, layers) in items.items().iter().zip(items.layers()) {
        let named = of_mesh_1.iter().find(|(i, _)| i.item.matrix == item.matrix);
        assert_eq!(named.unwrap().1, layers);
    }
}
