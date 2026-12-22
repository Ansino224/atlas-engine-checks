//! Facing and normals: non-uniform scale is lit with the inverse transpose, mirrored instances
//! draw their outside, double-sided meshes show their back with a flipped normal. Rendering
//! tests need a GPU adapter and skip with a message without one.

use atlas_math::{Transform, Vec3};
use atlas_rhi::{Gpu, TextureFormat, TextureUsage};

use crate::instances::{runs_of, Facing, MeshInfo, INSTANCE_FLOATS};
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

fn draw(
    gpu: &Gpu,
    meshes: &[MeshData],
    camera: &Camera,
    light: &Light,
    items: &[DrawItem],
) -> Vec<u8> {
    let mut renderer = Renderer::new(gpu, TextureFormat::Rgba8Unorm).unwrap();
    for mesh in meshes {
        renderer.add_mesh(gpu, mesh).unwrap();
    }
    let target = gpu
        .create_texture(
            "target",
            SIZE,
            SIZE,
            TextureFormat::Rgba8Unorm,
            TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC,
        )
        .unwrap();
    renderer
        .render(gpu, &target, camera, light, items, [0.0, 0.0, 0.0, 1.0])
        .unwrap();
    assert!(gpu.take_errors().is_empty(), "GPU validation must be clean");
    gpu.read_texture(&target).unwrap()
}

fn pixel(data: &[u8], x: u32, y: u32) -> [u8; 4] {
    let at = ((y * SIZE + x) * 4) as usize;
    [data[at], data[at + 1], data[at + 2], data[at + 3]]
}

fn scaled(mesh: usize, scale: Vec3) -> DrawItem {
    DrawItem {
        mesh,
        matrix: Transform {
            scale,
            ..Transform::default()
        }
        .matrix(),
        color: [1.0; 4],
        texture: None,
        material: None,
    }
}

/// A 2 by 2 square in the xy plane facing `+Z`, with glTF texture coordinates.
fn square(double_sided: bool) -> MeshData {
    MeshData {
        positions: vec![
            [-1.0, -1.0, 0.0],
            [1.0, -1.0, 0.0],
            [1.0, 1.0, 0.0],
            [-1.0, 1.0, 0.0],
        ],
        normals: vec![[0.0, 0.0, 1.0]; 4],
        indices: vec![0, 1, 2, 0, 2, 3],
        uvs: vec![[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]],
        double_sided,
        alpha: AlphaMode::Opaque,
        tangents: Vec::new(),
        skin: None,
    }
}

#[test]
fn normal_uses_inverse_transpose_under_nonuniform_scale() {
    let Some(gpu) = gpu() else { return };
    // A unit sphere stretched to (2, 1, 2): flattened top and bottom. Lit from straight above,
    // seen from the front. The point of the unit sphere with normal (0, 0.6, 0.8) lands at
    // (0, 0.6, 1.6); its true normal is the inverse transpose, along (0, 0.6, 0.4), whose y is
    // 0.832; the model matrix would give (0, 0.6, 1.6), whose y is 0.351.
    let camera = Camera::looking_at(Vec3::new(0.0, 0.0, 6.0), Vec3::ZERO, Vec3::Y);
    let light = Light {
        direction: Vec3::new(0.0, -1.0, 0.0),
        ambient: 0.0,
    };
    let data = draw(
        &gpu,
        &[MeshData::uv_sphere(1.0, 48)],
        &camera,
        &light,
        &[scaled(0, Vec3::new(2.0, 1.0, 2.0))],
    );
    // (0, 0.6, 1.6) is 4.4 in front of the camera: 0.6 / (4.4 * tan 30 degrees) of the half
    // height above the centre, row 64 - 64 * 0.236 = 49.
    let lit = pixel(&data, 64, 49)[0];
    assert!(
        lit.abs_diff(212) <= 12,
        "0.832 of full light expected (212), got {lit}"
    );
}

#[test]
fn mirrored_instance_draws_outside_not_inside_out() {
    let Some(gpu) = gpu() else { return };
    // A cube is its own mirror image, so a box with scale (-1, 1, 1) must look exactly like
    // the plain box; drawn inside out it shows its far faces lit from behind.
    let camera = Camera::looking_at(Vec3::new(3.0, 2.5, 4.0), Vec3::ZERO, Vec3::Y);
    let light = Light {
        direction: Vec3::new(-0.3, -0.6, -1.0),
        ambient: 0.2,
    };
    let cube = [MeshData::cuboid([1.0; 3])];
    let plain = draw(&gpu, &cube, &camera, &light, &[scaled(0, Vec3::ONE)]);
    let mirrored = draw(
        &gpu,
        &cube,
        &camera,
        &light,
        &[scaled(0, Vec3::new(-1.0, 1.0, 1.0))],
    );
    let differing = plain
        .chunks_exact(4)
        .zip(mirrored.chunks_exact(4))
        .filter(|(a, b)| a.iter().zip(b.iter()).any(|(x, y)| x.abs_diff(*y) > 8))
        .count();
    let covered = plain.chunks_exact(4).filter(|p| p[0] > 0).count();
    assert!(covered > 2000, "the box covers the middle: {covered}");
    assert!(
        differing * 100 <= covered,
        "{differing} of {covered} pixels differ from the plain box"
    );
}

#[test]
#[expect(clippy::float_cmp, reason = "the signs are exact")]
fn instance_runs_group_by_determinant_sign() {
    let items = [
        scaled(0, Vec3::ONE),
        scaled(0, Vec3::new(-1.0, 1.0, 1.0)),
        scaled(0, Vec3::new(-1.0, -1.0, 1.0)),
        scaled(0, Vec3::new(2.0, 1.0, -0.5)),
        scaled(1, Vec3::new(-1.0, 1.0, 1.0)),
    ];
    let info = |mesh: usize| MeshInfo {
        double_sided: mesh == 1,
        alpha: AlphaMode::Opaque,
        centre: Vec3::ZERO,
        radius: 0.0,
    };
    let runs = runs_of(&items, Vec3::ZERO, &info);
    let shape: Vec<(Facing, usize, usize)> = runs
        .iter()
        .map(|r| (r.0.facing, r.0.mesh, r.0.count as usize))
        .collect();
    assert_eq!(
        shape,
        [
            (Facing::Front, 0, 2),
            (Facing::Mirrored, 0, 2),
            (Facing::Both, 1, 1)
        ],
        "two even, two odd mirrors, one double-sided"
    );
    // The normal matrix keeps the outside out: the sign slot (w of its first column) is the
    // sign of the determinant, and the matrix itself is |det| times the inverse transpose.
    let sign = |data: &[f32], i: usize| data[i * INSTANCE_FLOATS + 23];
    assert_eq!(sign(&runs[0].1, 0), 1.0);
    assert_eq!(sign(&runs[1].1, 0), -1.0);
    assert_eq!(sign(&runs[2].1, 0), -1.0, "double-sided keeps the sign");
    // Scale (2, 1, -0.5): |det| times the inverse transpose is diag(0.5, 1, -2): x maps to a
    // shorter and z to a longer column than the model matrix gives, and the local +z face,
    // now on the -z side, keeps a normal pointing out of it.
    let n = &runs[1].1[INSTANCE_FLOATS..];
    let column = |c: usize| [n[20 + 4 * c], n[21 + 4 * c], n[22 + 4 * c]];
    let (x, z) = (column(0)[0], column(2)[2]);
    assert!(x > 0.0 && z < 0.0, "outward: {x} {z}");
    assert!((z / x + 4.0).abs() < 1e-5, "z over x is -4: {}", z / x);
}

#[test]
fn double_sided_part_visible_from_behind_with_flipped_normal() {
    let Some(gpu) = gpu() else { return };
    // Seen from behind (-Z); the light travels towards +Z, so it lights the back of the square.
    let behind = Camera::looking_at(Vec3::new(0.0, 0.0, -6.0), Vec3::ZERO, Vec3::Y);
    let light = Light {
        direction: Vec3::new(0.0, 0.0, 1.0),
        ambient: 0.2,
    };
    let data = draw(
        &gpu,
        &[square(true)],
        &behind,
        &light,
        &[scaled(0, Vec3::ONE)],
    );
    let back = pixel(&data, 64, 64);
    assert!(
        back[0] >= 250,
        "the back is lit by its flipped normal: {back:?}"
    );
    // From the front the same light hits the back, so the front shows the ambient term only.
    let front = Camera::looking_at(Vec3::new(0.0, 0.0, 6.0), Vec3::ZERO, Vec3::Y);
    let data = draw(
        &gpu,
        &[square(true)],
        &front,
        &light,
        &[scaled(0, Vec3::ONE)],
    );
    let shade = pixel(&data, 64, 64)[0];
    assert!(
        shade.abs_diff(51) <= 3,
        "ambient only from the front: {shade}"
    );
    // Mirrored, the same holds.
    let data = draw(
        &gpu,
        &[square(true)],
        &behind,
        &light,
        &[scaled(0, Vec3::new(-1.0, 1.0, 1.0))],
    );
    let mirrored = pixel(&data, 64, 64);
    assert!(mirrored[0] >= 250, "mirrored back lit: {mirrored:?}");
}

#[test]
fn single_sided_part_still_culled_from_behind() {
    let Some(gpu) = gpu() else { return };
    let behind = Camera::looking_at(Vec3::new(0.0, 0.0, -6.0), Vec3::ZERO, Vec3::Y);
    let light = Light {
        direction: Vec3::new(0.0, 0.0, 1.0),
        ambient: 0.2,
    };
    let data = draw(
        &gpu,
        &[square(false)],
        &behind,
        &light,
        &[scaled(0, Vec3::ONE)],
    );
    assert_eq!(
        pixel(&data, 64, 64),
        [0, 0, 0, 255],
        "culled: the clear colour"
    );
    // A mirrored single-sided square is culled from its other side.
    let front = Camera::looking_at(Vec3::new(0.0, 0.0, 6.0), Vec3::ZERO, Vec3::Y);
    let data = draw(
        &gpu,
        &[square(false)],
        &front,
        &light,
        &[scaled(0, Vec3::new(-1.0, 1.0, 1.0))],
    );
    assert_ne!(
        pixel(&data, 64, 64),
        [0, 0, 0, 255],
        "mirrored front still drawn"
    );
}
