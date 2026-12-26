//! View textures (SCP-6): a camera drawn into a named texture that the meshes of the next pass
//! sample and that is laid into a rectangle of the target; its size, its life and its refusal.
//! Rendering tests need a GPU adapter and skip with a message without one.

use atlas_math::{Mat4, Vec3};
use atlas_rhi::{Gpu, Texture, TextureFormat, TextureUsage};

use crate::tests::{camera_at, front_light, gpu, item, pixel, CLEAR, SIZE};
use crate::{
    Camera, CameraStack, DrawItem, Light, Material, MeshData, Renderer, ResolvedAa, ViewRect,
    ViewSize, ViewTexture, MAX_VIEW_SIDE,
};

const FORMAT: TextureFormat = TextureFormat::Rgba8Unorm;
const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
const GREEN: [f32; 4] = [0.0, 1.0, 0.0, 1.0];
const WHITE: [f32; 4] = [1.0, 1.0, 1.0, 1.0];

fn aa(samples: u32) -> ResolvedAa {
    ResolvedAa {
        samples,
        ..ResolvedAa::OFF
    }
}

/// A renderer with a unit cube and the texture 0, the place of a view.
fn renderer(gpu: &Gpu, samples: u32) -> Renderer {
    let mut r = Renderer::with_aa(gpu, FORMAT, aa(samples)).unwrap();
    r.add_mesh(gpu, &MeshData::cuboid([0.5; 3])).unwrap();
    r.add_texture(gpu, 1, 1, &[0, 0, 0, 255], true).unwrap();
    r
}

fn target(gpu: &Gpu, width: u32, height: u32) -> Texture {
    let usage = TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC;
    gpu.create_texture("target", width, height, FORMAT, usage)
        .unwrap()
}

/// A parallel camera two metres tall in front of `(x, 0, 0)`: it sees a unit cube there with
/// half a metre around it.
fn flat(x: f64) -> Camera {
    Camera {
        ortho_height: Some(2.0),
        ..camera_at(Vec3::new(x, 0.0, 10.0), Vec3::new(x, 0.0, 0.0))
    }
}

fn view(name: &str, x: f64, side: u32) -> ViewTexture<'_> {
    ViewTexture {
        name,
        texture: None,
        size: ViewSize::Fixed(side, side),
        camera: flat(x),
        stack: CameraStack::default(),
    }
}

/// A cube of two metres at `x` (it fills what [`flat`] sees) that shows the texture 0.
fn screen(x: f64) -> DrawItem {
    let mut screen = item(0, Vec3::new(x, 0.0, 0.0), WHITE);
    screen.matrix *= Mat4::from_scale(Vec3::new(2.0, 2.0, 1.0));
    screen.texture = Some(0);
    screen
}

fn rect(name: &str, rect: [i32; 4], clip: [i32; 4]) -> ViewRect {
    ViewRect {
        name: name.to_owned(),
        rect,
        clip,
    }
}

const WHOLE: [i32; 4] = [0, 0, SIZE.cast_signed(), SIZE.cast_signed()];

fn clean(gpu: &Gpu) {
    let errors = gpu.take_errors();
    assert!(
        errors.is_empty(),
        "GPU validation must be clean: {errors:?}"
    );
}

#[test]
fn view_texture_follows_the_window_fraction() {
    assert_eq!(
        ViewSize::Fixed(256, 64).resolve((1280, 720), 4096),
        (256, 64)
    );
    assert_eq!(
        ViewSize::Window(0.25).resolve((1280, 720), 4096),
        (320, 180)
    );
    assert_eq!(ViewSize::Window(0.001).resolve((10, 10), 4096), (1, 1));
    // Past the limit both sides shrink together.
    assert_eq!(
        ViewSize::Window(1.0).resolve((8192, 4096), 4096),
        (4096, 2048)
    );
    assert_eq!(
        ViewSize::Fixed(9000, 4500).resolve((1, 1), 4096),
        (4096, 2048)
    );
    assert_eq!(MAX_VIEW_SIDE, 4096);

    let Some(gpu) = gpu() else { return };
    let mut r = renderer(&gpu, 1);
    let items = [item(0, Vec3::ZERO, RED)];
    let of = |size| ViewTexture {
        size,
        ..view("map", 0.0, 1)
    };
    let draw = |r: &mut Renderer, window: &Texture, size| {
        r.render_views(&gpu, window, &[of(size)], &front_light(), &items, CLEAR)
            .unwrap();
        clean(&gpu);
        r.view_size("map")
    };
    let (wide, tall) = (target(&gpu, 128, 64), target(&gpu, 64, 128));
    assert_eq!(draw(&mut r, &wide, ViewSize::Window(0.5)), Some((64, 32)));
    assert_eq!(draw(&mut r, &tall, ViewSize::Window(0.5)), Some((32, 64)));
    assert_eq!(draw(&mut r, &wide, ViewSize::Fixed(20, 10)), Some((20, 10)));
    assert_eq!(r.view_size("other"), None);
}

/// The picture of `items` by `camera` after the view `map` of `x` was drawn into the texture 0.
fn shown(r: &mut Renderer, gpu: &Gpu, x: f64, camera: &Camera, items: &[DrawItem]) -> Vec<u8> {
    let t = target(gpu, SIZE, SIZE);
    let map = ViewTexture {
        texture: Some(0),
        ..view("map", x, 64)
    };
    r.render_views(gpu, &t, &[map], &front_light(), items, CLEAR)
        .unwrap();
    r.render(gpu, &t, camera, &front_light(), items, CLEAR)
        .unwrap();
    clean(gpu);
    gpu.read_texture(&t).unwrap()
}

#[test]
fn a_mesh_shows_the_view_of_the_same_frame() {
    let Some(gpu) = gpu() else { return };
    for samples in [1, 4] {
        for material in [None, Some(0)] {
            let mut r = renderer(&gpu, samples);
            r.add_material(&gpu, &Material::default()).unwrap();
            let mut far = screen(100.0);
            far.material = material;
            let items = [item(0, Vec3::ZERO, RED), far];
            let data = shown(&mut r, &gpu, 0.0, &flat(100.0), &items);
            let middle = pixel(&data, 64, 64);
            assert!(middle[0] > 100, "{samples} {material:?}: {middle:?}");
            assert!(middle[1] < 60 && middle[2] < 60, "{middle:?}");
            let edge = pixel(&data, 10, 64);
            assert!(edge[0] < 60, "beside the cube of the view: {edge:?}");
            // The next frame shows what moved, with nothing made again.
            let made = r.pool_creations();
            let items = [item(0, Vec3::ZERO, GREEN), far];
            let data = shown(&mut r, &gpu, 0.0, &flat(100.0), &items);
            assert!(pixel(&data, 64, 64)[1] > 100);
            assert_eq!(r.pool_creations(), made);
        }
    }
}

#[test]
fn a_view_is_freed_when_its_camera_or_its_size_goes() {
    let Some(gpu) = gpu() else { return };
    let mut r = renderer(&gpu, 1);
    let items = [item(0, Vec3::ZERO, RED), screen(100.0)];
    let data = shown(&mut r, &gpu, 0.0, &flat(100.0), &items);
    assert!(pixel(&data, 64, 64)[0] > 100);
    assert_eq!((r.view_count(), r.view_bytes()), (1, 64 * 64 * 4));
    assert_eq!(r.texture_size(0), Some((64, 64, 1)));
    let t = target(&gpu, SIZE, SIZE);
    let draw = |r: &mut Renderer, views: &[ViewTexture<'_>]| {
        r.render_views(&gpu, &t, views, &front_light(), &items, CLEAR)
            .unwrap();
        (r.view_count(), r.view_bytes(), r.texture_size(0))
    };
    let small = ViewTexture {
        texture: Some(0),
        ..view("map", 0.0, 16)
    };
    let kept = draw(&mut r, &[small]);
    assert_eq!(kept, (1, 16 * 16 * 4, Some((16, 16, 1))), "its size");
    // Another scene: the view goes and what reads its texture shows black, not its last picture.
    assert_eq!(draw(&mut r, &[]), (0, 0, Some((1, 1, 1))), "no view");
    r.render(&gpu, &t, &flat(100.0), &front_light(), &items, CLEAR)
        .unwrap();
    clean(&gpu);
    let data = gpu.read_texture(&t).unwrap();
    assert_eq!(pixel(&data, 64, 64), [0, 0, 0, 255]);
}

#[test]
fn a_view_that_reads_its_own_texture_is_refused() {
    let Some(gpu) = gpu() else { return };
    let mut r = renderer(&gpu, 1);
    let t = target(&gpu, SIZE, SIZE);
    let map = ViewTexture {
        texture: Some(0),
        ..view("map", 0.0, 64)
    };
    let error = r
        .render_views(&gpu, &t, &[map], &front_light(), &[screen(0.0)], CLEAR)
        .unwrap_err()
        .to_string();
    assert!(error.contains("ATL-RENDER-0018"), "{error}");
    assert!(error.contains("map"), "{error}");
    clean(&gpu);
    // Through a camera of its stack too; out of its sight it is no loop.
    let cameras = [crate::StackCamera {
        camera: flat(100.0),
        layers: u32::MAX,
        clear: crate::CameraClear::Depth,
    }];
    let stacked = ViewTexture {
        stack: CameraStack {
            cameras: &cameras,
            ..CameraStack::default()
        },
        ..map
    };
    for (view, refused) in [(stacked, true), (map, false)] {
        let done = r.render_views(&gpu, &t, &[view], &front_light(), &[screen(100.0)], CLEAR);
        assert_eq!(done.is_err(), refused);
        clean(&gpu);
    }
}

#[test]
fn a_view_is_laid_into_its_rectangle_and_clip() {
    let Some(gpu) = gpu() else { return };
    let mut r = renderer(&gpu, 1);
    let t = target(&gpu, SIZE, SIZE);
    let items = [item(0, Vec3::ZERO, RED)];
    let views = [view("map", 0.0, 32)];
    let mut draw = |rects: &[ViewRect]| {
        r.render_views(&gpu, &t, &views, &front_light(), &items, CLEAR)
            .unwrap();
        // The target is filled with blue first: the rectangle replaces it, the rest stays.
        let blue = [0.0, 0.0, 1.0, 1.0];
        r.render(&gpu, &t, &flat(500.0), &front_light(), &[], blue)
            .unwrap();
        r.lay_views(&gpu, &t, rects).unwrap();
        clean(&gpu);
        gpu.read_texture(&t).unwrap()
    };
    let (red, black, blue) = ([255, 0, 0, 255], [0, 0, 0, 255], [0, 0, 255, 255]);
    // The size of the view: a texel a pixel. The cube covers the middle half of the view.
    let data = draw(&[rect("map", [40, 20, 32, 32], WHOLE)]);
    for (x, y, want) in [
        (39, 36, blue),
        (40, 36, black),
        (47, 36, black),
        (48, 36, red),
        (63, 36, red),
        (64, 36, black),
        (71, 36, black),
        (72, 36, blue),
        (56, 19, blue),
        (56, 20, black),
        (56, 28, red),
        (56, 51, black),
        (56, 52, blue),
    ] {
        assert_eq!(pixel(&data, x, y), want, "{x} {y}");
    }
    // Cut by its clip and by the edge of the target, the part that shows stays in place.
    let data = draw(&[
        rect("map", [40, 20, 32, 32], [56, 0, 10, 40]),
        rect("map", [-16, 100, 32, 32], WHOLE),
    ]);
    for (x, y, want) in [
        (55, 36, blue),
        (56, 36, red),
        (63, 36, red),
        (64, 36, black),
        (66, 36, blue),
        (60, 39, red),
        (60, 40, blue),
        (0, 116, red),
        (7, 116, red),
        (8, 116, black),
        (15, 116, black),
        (16, 116, blue),
    ] {
        assert_eq!(pixel(&data, x, y), want, "{x} {y}");
    }
    // Nothing to see, or no such view: the target stays.
    let data = draw(&[
        rect("map", [40, 20, 32, 32], [0, 0, 8, 8]),
        rect("map", [40, 20, 0, 32], WHOLE),
        rect("gone", WHOLE, WHOLE),
    ]);
    assert!(data.chunks_exact(4).all(|p| p == blue));
}

#[test]
fn views_leave_the_main_picture_and_its_lines_alone() {
    let Some(gpu) = gpu() else { return };
    let items = [item(0, Vec3::ZERO, RED), screen(100.0)];
    let light = Light {
        direction: Vec3::new(0.5, -1.0, -0.3),
        ambient: 0.2,
    };
    for samples in [1, 4] {
        let picture = |views: bool| {
            let mut r = renderer(&gpu, samples);
            r.set_sun_shadow(Some(crate::SunShadow::default()));
            r.set_contact_shadow(Some(crate::ContactShadow::default()));
            let t = target(&gpu, SIZE, SIZE);
            let mut calls = 0;
            for _ in 0..2 {
                r.debug_line(Vec3::new(-1.0, 0.8, 0.6), Vec3::new(1.0, 0.8, 0.6), WHITE);
                let map = [view("map", 0.0, 48), view("second", 100.0, 24)];
                let drawn = if views { &map[..] } else { &[] };
                r.render_views(&gpu, &t, drawn, &light, &items, CLEAR)
                    .unwrap();
                r.render(&gpu, &t, &flat(0.0), &light, &items, CLEAR)
                    .unwrap();
                calls = r.last_stats().draw_calls;
            }
            clean(&gpu);
            (gpu.read_texture(&t).unwrap(), calls, r.pool_creations())
        };
        let (without, calls, made) = picture(false);
        let (with, more, _) = picture(true);
        assert!(without == with, "the main picture");
        assert_eq!(more, calls + 2, "one draw a view, counted");
        assert!(made < 8, "{made}");
    }
}

/// A view of another size and the layers of its camera reach a mesh whose material was drawn
/// with the texture before, and a view that takes another texture id gives the first back.
#[test]
fn a_material_follows_the_view_to_another_size_and_texture_id() {
    let Some(gpu) = gpu() else { return };
    let mut r = renderer(&gpu, 1);
    r.add_material(&gpu, &Material::default()).unwrap();
    r.add_texture(&gpu, 1, 1, &[0, 0, 0, 255], true).unwrap();
    let mut far = screen(100.0);
    far.material = Some(0);
    let mut beside = far;
    beside.matrix = Mat4::from_translation(Vec3::new(50.0, 0.0, 0.0)) * far.matrix;
    beside.texture = Some(1);
    // The red cube on layer 0 is in front of the green one on layer 1.
    let items = [
        item(0, Vec3::new(0.0, 0.0, 2.0), RED),
        item(0, Vec3::ZERO, GREEN),
        far,
        beside,
    ];
    let t = target(&gpu, SIZE, SIZE);
    let mut draw = |side: u32, texture: usize, layers: u32, x: f64| {
        let map = ViewTexture {
            texture: Some(texture),
            stack: CameraStack {
                item_layers: &[1, 2, 1, 1],
                base_layers: layers,
                ..CameraStack::default()
            },
            ..view("map", 0.0, side)
        };
        r.render_views(&gpu, &t, &[map], &front_light(), &items, CLEAR)
            .unwrap();
        r.render(&gpu, &t, &flat(x), &front_light(), &items, CLEAR)
            .unwrap();
        clean(&gpu);
        let middle = pixel(&gpu.read_texture(&t).unwrap(), 64, 64);
        (middle[0] > 100, middle[1] > 100)
    };
    assert_eq!(draw(64, 0, 1, 100.0), (true, false), "red");
    assert_eq!(draw(32, 0, 2, 100.0), (false, true), "green, another size");
    assert_eq!(draw(32, 1, 2, 150.0), (false, true), "another texture id");
    assert_eq!(draw(32, 1, 2, 100.0), (false, false), "the first is black");
}
