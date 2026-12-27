//! The camera stack (SCP-5): what each camera draws, clears and shares with the one below.
//! Rendering tests need a GPU adapter and skip with a message without one.

use atlas_math::Vec3;
use atlas_rhi::{Gpu, TextureFormat, TextureUsage};

use crate::tests::{camera_at, front_light, gpu, item, pixel, CLEAR, SIZE};
use crate::{
    Camera, CameraClear, CameraStack, DrawItem, Light, MeshData, Renderer, ResolvedAa, StackCamera,
};

/// A picture of unit cubes by `render_stack`, without anti-aliasing or with MSAA and its post
/// chain, and the draw calls of the frame. A debug line is queued behind the origin
/// and one above it.
fn stacked(
    gpu: &Gpu,
    samples: u32,
    camera: &Camera,
    items: &[DrawItem],
    stack: &CameraStack<'_>,
) -> (Vec<u8>, usize) {
    let format = TextureFormat::Rgba8Unorm;
    let aa = ResolvedAa {
        samples,
        ..ResolvedAa::OFF
    };
    let mut renderer = Renderer::with_aa(gpu, format, aa).unwrap();
    renderer
        .add_mesh(gpu, &MeshData::cuboid([1.0, 1.0, 1.0]))
        .unwrap();
    let usage = TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC;
    let target = gpu
        .create_texture("target", SIZE, SIZE, format, usage)
        .unwrap();
    // Two frames: the second finds every buffer, texture and plan of the first.
    for _ in 0..2 {
        renderer.debug_line(
            Vec3::new(-0.5, 0.0, -2.0),
            Vec3::new(0.5, 0.0, -2.0),
            [1.0, 1.0, 1.0, 1.0],
        );
        renderer.debug_line(
            Vec3::new(-3.0, 1.7, 0.0),
            Vec3::new(3.0, 1.7, 0.0),
            [1.0, 1.0, 1.0, 1.0],
        );
        renderer
            .render_stack(gpu, &target, (camera, stack), &front_light(), items, CLEAR)
            .unwrap();
    }
    assert!(gpu.take_errors().is_empty(), "GPU validation must be clean");
    (
        gpu.read_texture(&target).unwrap(),
        renderer.last_stats().draw_calls,
    )
}

const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
const GREEN: [f32; 4] = [0.0, 1.0, 0.0, 1.0];
const BLUE: [f32; 4] = [0.0, 0.0, 1.0, 1.0];

/// A parallel camera ten metres tall in front of `(x, 0, 0)`.
fn flat_camera(x: f64) -> Camera {
    Camera {
        ortho_height: Some(10.0),
        ..camera_at(Vec3::new(x, 0.0, 10.0), Vec3::new(x, 0.0, 0.0))
    }
}

#[test]
fn camera_draws_only_its_layers() {
    let Some(gpu) = gpu() else { return };
    let items = [
        item(0, Vec3::ZERO, RED),
        item(0, Vec3::new(103.0, 3.0, 0.0), GREEN),
        item(0, Vec3::new(97.0, 3.0, 0.0), BLUE),
    ];
    let cameras = [StackCamera {
        camera: flat_camera(100.0),
        layers: 0b10,
        clear: CameraClear::Depth,
    }];
    // The third item has no entry: it is on layer 0.
    let stack = CameraStack {
        item_layers: &[0b1, 0b10],
        cameras: &cameras,
        ..CameraStack::default()
    };
    let main = camera_at(Vec3::new(0.0, 0.0, 6.0), Vec3::ZERO);
    for samples in [1, 4] {
        let (data, calls) = stacked(&gpu, samples, &main, &items, &stack);
        assert_eq!(pixel(&data, 102, 26), [0, 255, 0, 255], "its layer");
        assert_eq!(pixel(&data, 26, 26), [0, 0, 0, 255], "not another layer");
        assert_eq!(
            pixel(&data, 64, 64),
            [255, 0, 0, 255],
            "the world stays, and hides the line behind it"
        );
        assert!(
            (28..38).any(|y| pixel(&data, 64, y)[2] > 200),
            "the line above the cube, seen by the main camera"
        );
        assert_eq!(calls, 2, "one for the world, one for the second camera");
    }
    // The mask of the main camera: without layer 0 it draws nothing of the world.
    let masked = CameraStack {
        base_layers: 0b10,
        ..stack
    };
    let (data, _) = stacked(&gpu, 1, &main, &items, &masked);
    assert_eq!(pixel(&data, 64, 40), [0, 0, 0, 255]);
}

#[test]
fn clear_none_keeps_the_picture_below() {
    let Some(gpu) = gpu() else { return };
    let main = camera_at(Vec3::new(0.0, 0.0, 6.0), Vec3::ZERO);
    // A red cube of the world; behind it, wider on screen, a green one of layer 1.
    let mut wide = item(0, Vec3::new(0.0, 0.0, -4.0), GREEN);
    wide.matrix *= atlas_math::Mat4::from_scale(Vec3::new(3.0, 1.0, 1.0));
    let items = [item(0, Vec3::ZERO, RED), wide];
    let draw = |samples, clear| {
        let cameras = [StackCamera {
            camera: main,
            layers: 0b10,
            clear,
        }];
        let stack = CameraStack {
            base_layers: 0b1,
            item_layers: &[0b1, 0b10],
            cameras: &cameras,
            ..CameraStack::default()
        };
        stacked(&gpu, samples, &main, &items, &stack).0
    };
    for samples in [1, 4] {
        let none = draw(samples, CameraClear::None);
        assert_eq!(pixel(&none, 64, 60), [255, 0, 0, 255], "behind the world");
        assert_eq!(pixel(&none, 100, 60), [0, 255, 0, 255], "beside it");
        let depth = draw(samples, CameraClear::Depth);
        assert_eq!(pixel(&depth, 64, 60), [0, 255, 0, 255], "over the world");
        assert_eq!(pixel(&depth, 64, 44), [255, 0, 0, 255], "the world stays");
        let colour = draw(samples, CameraClear::Colour);
        assert_eq!(pixel(&colour, 64, 60), [0, 255, 0, 255]);
        assert_eq!(pixel(&colour, 64, 44), [0, 0, 0, 255], "the world is gone");
    }
}

#[test]
fn a_later_camera_of_the_stack_is_on_top() {
    let Some(gpu) = gpu() else { return };
    let main = camera_at(Vec3::new(0.0, 0.0, 6.0), Vec3::ZERO);
    let items = [
        item(0, Vec3::ZERO, RED),
        item(0, Vec3::new(100.0, 0.0, 0.0), GREEN),
        item(0, Vec3::new(200.0, 0.0, 0.0), BLUE),
    ];
    let flat = |x, layers, clear| StackCamera {
        camera: flat_camera(x),
        layers,
        clear,
    };
    let green = flat(100.0, 0b10, CameraClear::Depth);
    let blue = flat(200.0, 0b100, CameraClear::Depth);
    let top = |cameras: &[StackCamera]| {
        let stack = CameraStack {
            item_layers: &[0b1, 0b10, 0b100],
            cameras,
            ..CameraStack::default()
        };
        let (data, _) = stacked(&gpu, 4, &main, &items, &stack);
        pixel(&data, 64, 60)
    };
    assert_eq!(top(&[green, blue]), [0, 0, 255, 255]);
    assert_eq!(top(&[blue, green]), [0, 255, 0, 255]);
    // The two cubes lie on the same plane of the two cameras: without a clear the second is
    // tested against the depth of the first, equal, and still drawn; one depth buffer serves both.
    let kept = StackCamera {
        clear: CameraClear::None,
        ..blue
    };
    assert_eq!(top(&[green, kept]), [0, 0, 255, 255]);
}

#[test]
fn a_stacked_camera_draws_without_the_sun_and_contact_shadows() {
    let Some(gpu) = gpu() else { return };
    let format = TextureFormat::Rgba8Unorm;
    let main = camera_at(Vec3::new(0.0, 6.0, 6.0), Vec3::ZERO);
    // The main camera sees a lit floor and a block; the second one draws the same floor alone.
    let mut floor = item(0, Vec3::new(0.0, -1.0, 0.0), GREEN);
    floor.matrix *= atlas_math::Mat4::from_scale(Vec3::new(20.0, 0.1, 20.0));
    let items = [item(0, Vec3::new(0.0, 1.0, 0.0), RED), floor];
    let cameras = [StackCamera {
        camera: main,
        layers: 0b10,
        clear: CameraClear::Depth,
    }];
    let stack = CameraStack {
        item_layers: &[0b1, 0b11],
        cameras: &cameras,
        ..CameraStack::default()
    };
    let light = Light {
        direction: Vec3::new(0.5, -1.0, 0.3),
        ambient: 0.2,
    };
    let draw = |shadows: bool, stack: &CameraStack<'_>| {
        let mut renderer = Renderer::new(&gpu, format).unwrap();
        renderer
            .add_mesh(&gpu, &MeshData::cuboid([1.0, 1.0, 1.0]))
            .unwrap();
        renderer.set_sun_shadow(shadows.then(crate::SunShadow::default));
        renderer.set_contact_shadow(shadows.then(crate::ContactShadow::default));
        let usage = TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC;
        let target = gpu
            .create_texture("target", SIZE, SIZE, format, usage)
            .unwrap();
        renderer
            .render_stack(&gpu, &target, (&main, stack), &light, &items, CLEAR)
            .unwrap();
        assert!(gpu.take_errors().is_empty(), "GPU validation must be clean");
        gpu.read_texture(&target).unwrap()
    };
    let alone = CameraStack::default();
    assert!(draw(true, &alone) != draw(false, &alone), "a shadow falls");
    assert!(
        draw(true, &stack) == draw(false, &stack),
        "none in the layer"
    );
}

#[test]
fn an_item_without_layers_is_on_layer_0() {
    let stack = CameraStack {
        item_layers: &[0b100],
        ..CameraStack::default()
    };
    assert_eq!([stack.layers_of(0), stack.layers_of(1)], [0b100, 0b1]);
}

#[test]
fn the_first_camera_meets_the_world_under_one_that_clears() {
    let Some(gpu) = gpu() else { return };
    let main = camera_at(Vec3::new(0.0, 0.0, 6.0), Vec3::ZERO);
    let items = [
        item(0, Vec3::ZERO, RED),
        item(0, Vec3::new(0.0, 0.0, -4.0), GREEN),
        item(0, Vec3::new(3.0, 0.0, 0.0), BLUE),
    ];
    let cameras =
        [(0b10, CameraClear::None), (0b100, CameraClear::Depth)].map(|(layers, clear)| {
            StackCamera {
                camera: main,
                layers,
                clear,
            }
        });
    let stack = CameraStack {
        item_layers: &[0b1, 0b10, 0b100],
        base_layers: 0b1,
        cameras: &cameras,
        ..CameraStack::default()
    };
    let (data, _) = stacked(&gpu, 1, &main, &items, &stack);
    assert_eq!(
        pixel(&data, 64, 60),
        [255, 0, 0, 255],
        "hidden by the world"
    );
    assert_eq!(
        pixel(&data, 120, 60),
        [0, 0, 255, 255],
        "the second one draws"
    );
}

#[test]
fn the_main_camera_can_leave_the_sky_out() {
    let Some(gpu) = gpu() else { return };
    let format = TextureFormat::Rgba8Unorm;
    let main = camera_at(Vec3::ZERO, Vec3::new(0.0, 1.0, -1.0));
    let draw = |sky| {
        let mut renderer = Renderer::new(&gpu, format).unwrap();
        renderer.set_lighting(Some(crate::SceneLighting {
            zenith: [0.2, 0.4, 0.8],
            horizon: [0.7, 0.75, 0.8],
            sky: true,
            ..crate::SceneLighting::default()
        }));
        let usage = TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC;
        let target = gpu
            .create_texture("target", SIZE, SIZE, format, usage)
            .unwrap();
        let stack = CameraStack {
            sky,
            ..CameraStack::default()
        };
        renderer
            .render_stack(&gpu, &target, (&main, &stack), &front_light(), &[], CLEAR)
            .unwrap();
        pixel(&gpu.read_texture(&target).unwrap(), 64, 64)
    };
    assert_ne!(draw(true), [0, 0, 0, 255]);
    assert_eq!(draw(false), [0, 0, 0, 255]);
}
