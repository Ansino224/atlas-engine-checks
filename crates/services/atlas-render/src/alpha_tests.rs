//! Alpha modes of a mesh: `Mask` cuts the pixels whose alpha is below the cutoff, `Blend` draws
//! after the opaque meshes, farthest first, tested against the depth and never writing it; and
//! reverse-Z keeps far surfaces apart. Rendering tests need a GPU adapter and skip with a message
//! without one.

#![expect(
    clippy::float_cmp,
    reason = "colours copied into the instance data are compared exactly"
)]

use atlas_math::{Transform, Vec3};
use atlas_rhi::{Gpu, TextureFormat, TextureUsage};

use crate::instances::{runs_of, MeshInfo};
use crate::{AlphaMode, Camera, DrawItem, Light, MeshData, Renderer};

const SIZE: u32 = 128;

fn gpu() -> Option<Gpu> {
    let software = std::env::var("ATLAS_TEST_GPU").is_ok_and(|v| v == "software");
    let device = if software {
        Gpu::shared_headless_software()
    } else {
        Gpu::shared_headless()
    };
    match device {
        Ok(gpu) => Some(gpu),
        Err(e) => {
            eprintln!("skipping GPU test: {e}");
            None
        }
    }
}

/// Full ambient: every surface shows its colour unlit.
fn flat() -> Light {
    Light {
        direction: Vec3::NEG_Z,
        ambient: 1.0,
    }
}

/// A square of side `2 * half` in the plane z = 0 facing `+Z`, the texture upright on it.
pub(crate) fn square(half: f32, alpha: AlphaMode) -> MeshData {
    MeshData {
        positions: vec![
            [-half, -half, 0.0],
            [half, -half, 0.0],
            [half, half, 0.0],
            [-half, half, 0.0],
        ],
        normals: vec![[0.0, 0.0, 1.0]; 4],
        indices: vec![0, 1, 2, 0, 2, 3],
        uvs: vec![[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]],
        double_sided: false,
        alpha,
        tangents: Vec::new(),
        skin: None,
    }
}

pub(crate) fn at(mesh: usize, z: f64, color: [f32; 4], texture: Option<usize>) -> DrawItem {
    DrawItem {
        mesh,
        matrix: Transform {
            translation: Vec3::new(0.0, 0.0, z),
            ..Transform::default()
        }
        .matrix(),
        color,
        texture,
        material: None,
    }
}

fn front_camera() -> Camera {
    Camera::looking_at(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, Vec3::Y)
}

fn target(gpu: &Gpu, format: TextureFormat) -> atlas_rhi::Texture {
    gpu.create_texture(
        "target",
        SIZE,
        SIZE,
        format,
        TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC,
    )
    .unwrap()
}

fn draw(gpu: &Gpu, renderer: &mut Renderer, camera: &Camera, items: &[DrawItem]) -> Vec<u8> {
    let target = target(gpu, TextureFormat::Rgba8Unorm);
    renderer
        .render(gpu, &target, camera, &flat(), items, [0.0, 0.0, 0.0, 1.0])
        .unwrap();
    assert!(gpu.take_errors().is_empty(), "GPU validation must be clean");
    gpu.read_texture(&target).unwrap()
}

fn pixel(data: &[u8], x: u32, y: u32) -> [u8; 4] {
    let at = ((y * SIZE + x) * 4) as usize;
    [data[at], data[at + 1], data[at + 2], data[at + 3]]
}

/// A red texture whose left half is opaque and whose right half has alpha 40 of 255.
fn half_transparent(gpu: &Gpu, renderer: &mut Renderer) -> usize {
    let texels: Vec<u8> = (0..8 * 8)
        .flat_map(|i| [255, 0, 0, if i % 8 < 4 { 255 } else { 40 }])
        .collect();
    renderer.add_texture(gpu, 8, 8, &texels, false).unwrap()
}

/// The left and right pixels of a red half-transparent square over a blue one behind it.
fn masked(gpu: &Gpu, alpha: AlphaMode) -> ([u8; 4], [u8; 4]) {
    let mut renderer = Renderer::new(gpu, TextureFormat::Rgba8Unorm).unwrap();
    renderer.add_mesh(gpu, &square(1.5, alpha)).unwrap();
    renderer
        .add_mesh(gpu, &square(3.0, AlphaMode::Opaque))
        .unwrap();
    let texture = half_transparent(gpu, &mut renderer);
    let items = [
        at(1, -1.0, [0.0, 0.0, 1.0, 1.0], None),
        at(0, 0.0, [1.0; 4], Some(texture)),
    ];
    let data = draw(gpu, &mut renderer, &front_camera(), &items);
    (pixel(&data, 52, 64), pixel(&data, 76, 64))
}

#[test]
fn alpha_mask_cuts_below_cutoff() {
    let Some(gpu) = gpu() else { return };
    let (left, right) = masked(&gpu, AlphaMode::Mask { cutoff: 0.5 });
    assert_eq!(&left[..3], &[255, 0, 0], "opaque texels stay");
    assert_eq!(
        &right[..3],
        &[0, 0, 255],
        "texels under the cutoff are cut: {right:?}"
    );
    // A lower cutoff keeps them; opaque ignores alpha altogether.
    let (_, kept) = masked(&gpu, AlphaMode::Mask { cutoff: 0.1 });
    assert_eq!(&kept[..3], &[255, 0, 0]);
    let (_, opaque) = masked(&gpu, AlphaMode::Opaque);
    assert_eq!(&opaque[..3], &[255, 0, 0]);
    // A cutoff outside 0..=1 is refused as an invalid mesh.
    let mut renderer = Renderer::new(&gpu, TextureFormat::Rgba8Unorm).unwrap();
    let bad = renderer.add_mesh(&gpu, &square(1.0, AlphaMode::Mask { cutoff: 1.5 }));
    assert!(bad
        .err()
        .is_some_and(|e| e.to_string().contains("ATL-RENDER-0001")));
}

#[test]
fn alpha_blend_sorted_back_to_front_without_depth_write() {
    // On the CPU: opaque runs first, then each blended item on its own, farthest first, ties in
    // input order.
    let info = |mesh: usize| MeshInfo {
        double_sided: false,
        alpha: if mesh == 0 {
            AlphaMode::Opaque
        } else {
            AlphaMode::Blend
        },
        centre: Vec3::ZERO,
        radius: 0.0,
    };
    let items = [
        at(1, 2.0, [0.0, 1.0, 0.0, 0.5], None),
        at(0, -1.0, [0.0, 0.0, 1.0, 1.0], None),
        at(1, 0.0, [1.0, 0.0, 0.0, 0.5], None),
        at(1, 2.0, [1.0, 1.0, 0.0, 0.5], None),
    ];
    let runs = runs_of(&items, Vec3::new(0.0, 0.0, 5.0), &info);
    let order: Vec<(bool, f32)> = runs.iter().map(|r| (r.0.blend, r.1[16])).collect();
    assert_eq!(
        order,
        vec![(false, 0.0), (true, 1.0), (true, 0.0), (true, 1.0)],
        "opaque, then the far red, then the two near ones in input order"
    );
    assert_eq!(runs[2].1[17], 1.0, "the green one before the yellow one");
    let Some(gpu) = gpu() else { return };
    let mut renderer = Renderer::new(&gpu, TextureFormat::Rgba8Unorm).unwrap();
    renderer
        .add_mesh(&gpu, &square(3.0, AlphaMode::Opaque))
        .unwrap();
    renderer
        .add_mesh(&gpu, &square(1.5, AlphaMode::Blend))
        .unwrap();
    // Given near first: drawn far first, so green half over (red half over blue).
    let glass = [
        at(1, 1.0, [0.0, 1.0, 0.0, 0.5], None),
        at(1, 0.0, [1.0, 0.0, 0.0, 0.5], None),
        at(0, -1.0, [0.0, 0.0, 1.0, 1.0], None),
    ];
    // A white line behind the glass, drawn after it: it shows only if the glass left the depth.
    renderer.debug_line(
        Vec3::new(-1.0, 0.5, -0.5),
        Vec3::new(1.0, 0.5, -0.5),
        [1.0; 4],
    );
    let data = draw(&gpu, &mut renderer, &front_camera(), &glass);
    let p = pixel(&data, 64, 80);
    let expect = [64, 128, 64];
    for (c, e) in p.iter().zip(expect) {
        assert!(c.abs_diff(e) <= 2, "sorted blend {p:?} against {expect:?}");
    }
    let line_seen = (0..SIZE).any(|y| pixel(&data, 64, y)[..3].iter().all(|c| *c > 200));
    assert!(line_seen, "the glass writes no depth");
    // Glass behind an opaque surface stays hidden: it is tested against the depth.
    let hidden = [
        at(0, 1.0, [0.0, 0.0, 1.0, 1.0], None),
        at(1, 0.0, [1.0, 0.0, 0.0, 0.5], None),
    ];
    let data = draw(&gpu, &mut renderer, &front_camera(), &hidden);
    assert_eq!(&pixel(&data, 64, 64)[..3], &[0, 0, 255]);
    assert_eq!(renderer.last_stats().draw_calls, 2);
}

#[test]
fn reverse_z_far_geometry_does_not_zfight_at_10km() {
    // Two large squares 10 km away and 1 m apart. With the conventional depth and a near plane
    // of 0.1 m, depth steps there are tens of metres wide and the two fight.
    let mut camera = Camera::looking_at(Vec3::ZERO, Vec3::NEG_Z, Vec3::Y);
    camera.near = 0.1;
    camera.far = 20_000.0;
    let a = camera.view_projection(1.0);
    let depth = |z: f32| {
        let clip = [0, 1, 2, 3].map(|r| a[8 + r] * z + a[12 + r]);
        clip[2] / clip[3]
    };
    assert!(
        depth(-0.1) > 0.999 && depth(-0.1) <= 1.0,
        "the near plane is 1"
    );
    assert!(depth(-1.0e4) > depth(-1.0001e4), "nearer is larger");
    assert!(depth(-1.0e4) > 0.0 && depth(-1.0e9) >= 0.0, "infinity is 0");
    assert!(
        depth(-1.0e4) - depth(-1.0e4 - 1.0) > 0.0,
        "a metre apart at 10 km"
    );
    let Some(gpu) = gpu() else { return };
    let mut renderer = Renderer::new(&gpu, TextureFormat::Rgba8Unorm).unwrap();
    renderer
        .add_mesh(&gpu, &square(8_000.0, AlphaMode::Opaque))
        .unwrap();
    let far = at(0, -10_000.0, [1.0, 0.0, 0.0, 1.0], None);
    let near = at(0, -9_999.0, [0.0, 1.0, 0.0, 1.0], None);
    for items in [[far, near], [near, far]] {
        let data = draw(&gpu, &mut renderer, &camera, &items);
        let red = data.chunks_exact(4).filter(|p| p[0] > 0).count();
        assert_eq!(red, 0, "{red} pixels of the far square show through");
        assert_eq!(&pixel(&data, 64, 64)[..3], &[0, 255, 0]);
    }
}
