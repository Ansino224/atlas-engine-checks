//! Renderer tests. Rendering tests need a GPU adapter and skip with a message without one.

use atlas_math::{Quat, ToGpu, Transform, Vec3};
use atlas_rhi::{Gpu, TextureFormat, TextureUsage};

use atlas_image::{Image, ReferenceSet, Tolerance};

use crate::{Camera, DrawItem, Light, MeshData, Renderer};

pub(super) const SIZE: u32 = 128;
pub(super) const CLEAR: [f64; 4] = [0.0, 0.0, 0.0, 1.0];

/// The device the tests draw on: the best adapter, or the software one when the environment
/// variable `ATLAS_TEST_GPU=software` is set (a second, independent implementation of the
/// graphics API; the reference images were made on a graphics card).
pub(super) fn gpu() -> Option<Gpu> {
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

pub(super) fn camera_at(position: Vec3, target: Vec3) -> Camera {
    Camera::looking_at(position, target, Vec3::Y)
}

pub(super) fn front_light() -> Light {
    // The light travels towards -Z, so it lights the faces that look towards +Z (the camera).
    Light {
        direction: Vec3::new(0.0, 0.0, -1.0),
        ambient: 0.2,
    }
}

/// Renders `items` (mesh ids refer to `meshes`, in order) and returns RGBA pixels.
pub(super) fn render(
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
        .render(gpu, &target, camera, light, items, CLEAR)
        .unwrap();
    assert!(gpu.take_errors().is_empty(), "GPU validation must be clean");
    gpu.read_texture(&target).unwrap()
}

pub(super) fn pixel(data: &[u8], x: u32, y: u32) -> [u8; 4] {
    let at = ((y * SIZE + x) * 4) as usize;
    [data[at], data[at + 1], data[at + 2], data[at + 3]]
}

pub(super) fn item(mesh: usize, translation: Vec3, color: [f32; 4]) -> DrawItem {
    DrawItem {
        mesh,
        matrix: Transform {
            translation,
            ..Transform::default()
        }
        .matrix(),
        color,
        texture: None,
        material: None,
    }
}

#[test]
fn a_cube_is_drawn_in_the_middle_and_the_corners_stay_clear() {
    let Some(gpu) = gpu() else { return };
    let cam = camera_at(Vec3::new(0.0, 0.0, 6.0), Vec3::ZERO);
    let data = render(
        &gpu,
        &[MeshData::cuboid([1.0, 1.0, 1.0])],
        &cam,
        &front_light(),
        &[item(0, Vec3::ZERO, [1.0, 0.0, 0.0, 1.0])],
    );
    assert_eq!(
        pixel(&data, 64, 64),
        [255, 0, 0, 255],
        "front face, fully lit"
    );
    for (x, y) in [(2, 2), (125, 2), (2, 125), (125, 125)] {
        assert_eq!(pixel(&data, x, y), [0, 0, 0, 255], "corner {x},{y}");
    }
}

#[test]
fn the_side_facing_the_light_is_brighter_than_the_side_facing_away() {
    let Some(gpu) = gpu() else { return };
    let cam = camera_at(Vec3::new(0.0, 0.0, 6.0), Vec3::ZERO);
    let sphere = MeshData::uv_sphere(1.5, 32);
    let items = [item(0, Vec3::ZERO, [1.0, 0.0, 0.0, 1.0])];
    let lit = render(
        &gpu,
        std::slice::from_ref(&sphere),
        &cam,
        &front_light(),
        &items,
    );
    let back = Light {
        direction: Vec3::new(0.0, 0.0, 1.0),
        ambient: 0.2,
    };
    let dark = render(&gpu, &[sphere], &cam, &back, &items);
    assert!(
        pixel(&lit, 64, 64)[0] >= 250,
        "lit centre {:?}",
        pixel(&lit, 64, 64)
    );
    let ambient = pixel(&dark, 64, 64)[0];
    assert!(
        (i32::from(ambient) - 51).abs() <= 3,
        "ambient only, got {ambient}"
    );
}

#[test]
fn camera_relative_rendering_is_exact_far_from_the_origin() {
    let Some(gpu) = gpu() else { return };
    let mesh = [MeshData::cuboid([1.0, 1.0, 1.0])];
    let near = render(
        &gpu,
        &mesh,
        &camera_at(Vec3::new(0.25, 0.2, 6.0), Vec3::new(0.25, 0.2, 0.0)),
        &front_light(),
        &[item(0, Vec3::ZERO, [0.2, 0.8, 0.4, 1.0])],
    );
    let far = 1.0e9;
    let shifted = render(
        &gpu,
        &mesh,
        &camera_at(
            Vec3::new(far + 0.25, 0.2, 6.0),
            Vec3::new(far + 0.25, 0.2, 0.0),
        ),
        &front_light(),
        &[item(0, Vec3::new(far, 0.0, 0.0), [0.2, 0.8, 0.4, 1.0])],
    );
    assert_eq!(
        near, shifted,
        "a billion units away the image must not change"
    );
}

#[test]
fn instances_of_one_mesh_keep_their_own_transform_and_colour() {
    let Some(gpu) = gpu() else { return };
    let cam = camera_at(Vec3::new(0.0, 0.0, 8.0), Vec3::ZERO);
    let items = [
        item(0, Vec3::new(-1.5, 0.0, 0.0), [1.0, 0.0, 0.0, 1.0]),
        item(0, Vec3::new(1.5, 0.0, 0.0), [0.0, 0.0, 1.0, 1.0]),
    ];
    let data = render(
        &gpu,
        &[MeshData::cuboid([0.5, 0.5, 0.5])],
        &cam,
        &front_light(),
        &items,
    );
    let (left, right) = (pixel(&data, 43, 64), pixel(&data, 85, 64));
    assert!(
        left[0] > 240 && left[1] < 10 && left[2] < 10,
        "left {left:?}"
    );
    assert!(
        right[2] > 240 && right[0] < 10 && right[1] < 10,
        "right {right:?}"
    );
    assert_eq!(pixel(&data, 64, 64), [0, 0, 0, 255], "nothing between them");
}

#[test]
fn nearer_objects_hide_farther_ones_whatever_the_draw_order() {
    let Some(gpu) = gpu() else { return };
    let cam = camera_at(Vec3::new(0.0, 0.0, 10.0), Vec3::ZERO);
    let mesh = [MeshData::cuboid([1.0, 1.0, 1.0])];
    let near = item(0, Vec3::new(0.0, 0.0, 2.0), [1.0, 0.0, 0.0, 1.0]);
    let far = item(0, Vec3::new(0.0, 0.0, -2.0), [0.0, 1.0, 0.0, 1.0]);
    let a = render(&gpu, &mesh, &cam, &front_light(), &[near, far]);
    let b = render(&gpu, &mesh, &cam, &front_light(), &[far, near]);
    assert_eq!(pixel(&a, 64, 64), [255, 0, 0, 255]);
    assert_eq!(a, b);
}

#[test]
fn rendering_twice_gives_identical_pixels() {
    let Some(gpu) = gpu() else { return };
    let cam = camera_at(Vec3::new(3.0, 2.0, 6.0), Vec3::ZERO);
    let items = [DrawItem {
        mesh: 0,
        matrix: Transform {
            rotation: Quat::from_rotation_y(0.7),
            ..Transform::default()
        }
        .matrix(),
        color: [0.9, 0.6, 0.1, 1.0],
        texture: None,
        material: None,
    }];
    let mesh = [MeshData::uv_sphere(1.0, 24)];
    assert_eq!(
        render(&gpu, &mesh, &cam, &front_light(), &items),
        render(&gpu, &mesh, &cam, &front_light(), &items)
    );
}

#[test]
fn ten_thousand_instances_render_without_validation_errors() {
    let Some(gpu) = gpu() else { return };
    let cam = camera_at(Vec3::new(0.0, 0.0, 60.0), Vec3::ZERO);
    let items: Vec<DrawItem> = (0..10_000_u32)
        .map(|i| {
            let (x, y) = (f64::from(i % 100) - 50.0, f64::from(i / 100) - 50.0);
            item(0, Vec3::new(x * 0.5, y * 0.5, 0.0), [1.0, 1.0, 1.0, 1.0])
        })
        .collect();
    let data = render(
        &gpu,
        &[MeshData::cuboid([0.2, 0.2, 0.2])],
        &cam,
        &front_light(),
        &items,
    );
    assert!(data.chunks(4).any(|p| p[0] > 0), "something was drawn");
}

#[test]
fn the_renderer_follows_the_size_of_its_target() {
    let Some(gpu) = gpu() else { return };
    let mut renderer = Renderer::new(&gpu, TextureFormat::Rgba8Unorm).unwrap();
    let mesh = renderer
        .add_mesh(&gpu, &MeshData::cuboid([1.0, 1.0, 1.0]))
        .unwrap();
    let cam = camera_at(Vec3::new(0.0, 0.0, 6.0), Vec3::ZERO);
    for size in [64_u32, 200, 96] {
        let target = gpu
            .create_texture(
                "t",
                size,
                size,
                TextureFormat::Rgba8Unorm,
                TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC,
            )
            .unwrap();
        renderer
            .render(
                &gpu,
                &target,
                &cam,
                &front_light(),
                &[item(mesh, Vec3::ZERO, [1.0; 4])],
                CLEAR,
            )
            .unwrap();
        assert_eq!(
            gpu.read_texture(&target).unwrap().len(),
            (size * size * 4) as usize
        );
    }
    assert!(gpu.take_errors().is_empty());
}

#[test]
fn built_in_meshes_are_valid() {
    let cube = MeshData::cuboid([1.0, 2.0, 3.0]);
    assert_eq!((cube.positions.len(), cube.indices.len()), (24, 36));
    for mesh in [
        cube,
        MeshData::uv_sphere(2.0, 16),
        MeshData::uv_sphere(1.0, 3),
    ] {
        mesh.validate().unwrap();
        for n in &mesh.normals {
            let length = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            assert!((length - 1.0).abs() < 1e-4, "normal length {length}");
        }
    }
    let sphere = MeshData::uv_sphere(2.0, 16);
    for p in &sphere.positions {
        let r = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
        assert!((r - 2.0).abs() < 1e-4, "radius {r}");
    }
}

#[test]
fn invalid_meshes_are_rejected() {
    let mut mesh = MeshData::cuboid([1.0; 3]);
    mesh.indices[0] = 9999;
    assert!(mesh
        .validate()
        .unwrap_err()
        .to_string()
        .contains("ATL-RENDER-0001"));
    let mut mesh = MeshData::cuboid([1.0; 3]);
    mesh.normals.pop();
    assert!(mesh
        .validate()
        .unwrap_err()
        .to_string()
        .contains("ATL-RENDER-0001"));
    let mut mesh = MeshData::cuboid([1.0; 3]);
    mesh.indices.pop();
    assert!(
        mesh.validate().is_err(),
        "indices must form whole triangles"
    );
    let mut mesh = MeshData::cuboid([1.0; 3]);
    mesh.positions[0][1] = f32::NAN;
    assert!(mesh.validate().is_err(), "non-finite vertex");
}

#[test]
fn an_oblique_camera_looks_at_its_target_and_projects_it_to_the_screen_centre() {
    let position = Vec3::new(4.0, 3.0, 6.0);
    let target = Vec3::new(0.0, -0.3, 0.0);
    let camera = Camera::looking_at(position, target, Vec3::Y);
    let forward = camera.rotation * Vec3::NEG_Z;
    let wanted = (target - position).normalize();
    assert!(
        forward.dot(wanted) > 1.0 - 1e-9,
        "forward {forward:?}, wanted {wanted:?}"
    );
    // Column-major view-projection applied to the target relative to the camera.
    let matrix = camera.view_projection(16.0 / 9.0);
    let rel = (target - position).to_gpu();
    let clip = |row: usize| {
        matrix[row] * rel.x + matrix[4 + row] * rel.y + matrix[8 + row] * rel.z + matrix[12 + row]
    };
    let (ndc_x, ndc_y, depth_w) = (clip(0) / clip(3), clip(1) / clip(3), clip(3));
    assert!(depth_w > 0.0, "the target is in front of the camera");
    assert!(
        ndc_x.abs() < 1e-4 && ndc_y.abs() < 1e-4,
        "ndc ({ndc_x}, {ndc_y}) should be the centre"
    );
}

#[test]
fn degenerate_look_at_input_never_produces_nan() {
    let at_itself = Camera::looking_at(Vec3::ONE, Vec3::ONE, Vec3::Y);
    assert!((at_itself.rotation * Vec3::NEG_Z).dot(Vec3::NEG_Z) > 1.0 - 1e-9);
    let straight_down = Camera::looking_at(Vec3::new(0.0, 5.0, 0.0), Vec3::ZERO, Vec3::Y);
    let forward = straight_down.rotation * Vec3::NEG_Z;
    assert!(
        forward.is_finite() && forward.dot(Vec3::NEG_Y) > 1.0 - 1e-9,
        "{forward:?}"
    );
    assert!(straight_down
        .view_projection(1.0)
        .iter()
        .all(|v| v.is_finite()));
}

/// Every triangle must wind counter-clockwise seen from outside, which means its geometric
/// normal agrees with the normals stored at its vertices.
fn assert_winding_matches_normals(mesh: &MeshData, name: &str) {
    let to_vec = |v: [f32; 3]| Vec3::new(f64::from(v[0]), f64::from(v[1]), f64::from(v[2]));
    for (index, tri) in mesh.indices.chunks_exact(3).enumerate() {
        let corner = |i: usize| to_vec(mesh.positions[tri[i] as usize]);
        let geometric = (corner(1) - corner(0)).cross(corner(2) - corner(0));
        // Triangles that collapse at a pole are slivers of rounding noise in f32 (sin of pi is
        // not exactly zero): they have no meaningful orientation.
        if geometric.length() < 1e-4 {
            continue;
        }
        let stored = tri
            .iter()
            .fold(Vec3::ZERO, |sum, &i| sum + to_vec(mesh.normals[i as usize]));
        assert!(
            geometric.dot(stored) > 0.0,
            "{name}: triangle {index} winds against its normals"
        );
    }
}

#[test]
fn built_in_meshes_wind_counter_clockwise_seen_from_outside() {
    assert_winding_matches_normals(&MeshData::cuboid([1.0, 2.0, 3.0]), "cuboid");
    assert_winding_matches_normals(&MeshData::uv_sphere(1.5, 12), "sphere");
    assert_winding_matches_normals(&MeshData::cone(0.5, 2.0, 8), "cone");
}

#[test]
fn a_cone_points_along_plus_z_and_is_a_valid_mesh() {
    let cone = MeshData::cone(0.5, 2.0, 8);
    cone.validate().unwrap();
    let z_max = cone.positions.iter().map(|p| p[2]).fold(f32::MIN, f32::max);
    let z_min = cone.positions.iter().map(|p| p[2]).fold(f32::MAX, f32::min);
    assert!(
        (z_max - 1.0).abs() < 1e-6 && (z_min + 1.0).abs() < 1e-6,
        "length 2 centred: {z_min}..{z_max}"
    );
    let radius = cone
        .positions
        .iter()
        .map(|p| (p[0] * p[0] + p[1] * p[1]).sqrt())
        .fold(0.0, f32::max);
    assert!((radius - 0.5).abs() < 1e-6, "base radius {radius}");
    for n in &cone.normals {
        let length = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        assert!((length - 1.0).abs() < 1e-4, "normal length {length}");
    }
    // Segment counts below 3 are raised to 3 (a cone needs a base).
    MeshData::cone(1.0, 1.0, 0).validate().unwrap();
}

/// Tolerance for scenes of triangles. Measured: the same scene on a graphics card and on the
/// software adapter differs by 74 to 76 dB (a few pixels, one level), or not at all, so 60 dB
/// leaves room for another driver and still notices a change of a couple of percent in the
/// lighting of a dark face (the earlier 40 dB did not).
pub(super) const MESH_TOLERANCE: Tolerance = Tolerance {
    min_psnr: 60.0,
    min_ssim: 0.999,
};

/// Tolerance for scenes with one-pixel lines. The rules for rasterising thin lines are left to
/// the implementation, and the card and the software adapter differ by about 32 dB on the
/// gizmo scene (SSIM 0.996): the lines sit a pixel apart, the surfaces do not change.
pub(super) const LINE_TOLERANCE: Tolerance = Tolerance {
    min_psnr: 30.0,
    min_ssim: 0.99,
};

/// Reference images live next to the tests; `ATLAS_UPDATE_REFERENCES=1` creates or replaces them.
fn references() -> ReferenceSet {
    ReferenceSet::from_env(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/reference"))
}

/// Checks a render against its reference image and prints how close it was (visible with
/// `--nocapture`), so the margin of every tolerance is known and not guessed.
pub(super) fn assert_reference(name: &str, pixels: Vec<u8>, tolerance: Tolerance) {
    let outcome = references()
        .check(name, &as_image(pixels), tolerance)
        .unwrap();
    if let atlas_image::Outcome::Matched(m) = outcome {
        println!(
            "reference {name}: PSNR {:.1} dB, SSIM {:.4}, {} of {} pixels differ (largest difference {})",
            m.psnr,
            m.ssim,
            m.differing_pixels,
            SIZE * SIZE,
            m.max_diff
        );
    }
}

fn as_image(pixels: Vec<u8>) -> Image {
    Image::new(SIZE, SIZE, pixels).unwrap()
}

#[test]
fn a_lit_rotated_cube_matches_its_reference_image() {
    let Some(gpu) = gpu() else { return };
    let cam = camera_at(Vec3::new(2.5, 2.0, 5.0), Vec3::ZERO);
    let light = Light {
        direction: Vec3::new(-0.4, -0.6, -0.7),
        ambient: 0.15,
    };
    let cube = DrawItem {
        mesh: 0,
        matrix: Transform {
            rotation: Quat::from_rotation_y(0.6) * Quat::from_rotation_x(0.35),
            ..Transform::default()
        }
        .matrix(),
        color: [0.9, 0.5, 0.2, 1.0],
        texture: None,
        material: None,
    };
    let data = render(
        &gpu,
        &[MeshData::cuboid([1.0, 1.0, 1.0])],
        &cam,
        &light,
        &[cube],
    );
    assert_reference("lit_rotated_cube", data, MESH_TOLERANCE);
}

#[test]
fn a_mixed_scene_of_instances_matches_its_reference_image() {
    let Some(gpu) = gpu() else { return };
    let cam = camera_at(Vec3::new(0.0, 3.0, 9.0), Vec3::new(0.0, 0.0, 0.0));
    let light = Light {
        direction: Vec3::new(0.3, -0.8, -0.5),
        ambient: 0.2,
    };
    let items = [
        item(0, Vec3::new(-2.5, 0.0, 0.0), [0.2, 0.7, 0.3, 1.0]),
        item(1, Vec3::new(0.0, 0.0, 0.0), [0.8, 0.8, 0.9, 1.0]),
        item(2, Vec3::new(2.5, 0.0, 0.0), [0.9, 0.2, 0.3, 1.0]),
        item(1, Vec3::new(1.0, 0.0, -3.0), [0.3, 0.4, 0.9, 1.0]),
    ];
    let meshes = [
        MeshData::cuboid([0.8, 0.8, 0.8]),
        MeshData::uv_sphere(1.0, 24),
        MeshData::cone(0.8, 1.8, 16),
    ];
    let data = render(&gpu, &meshes, &cam, &light, &items);
    assert_reference("mixed_scene", data, MESH_TOLERANCE);
}

#[test]
fn a_changed_render_is_reported_with_the_two_images_on_disk() {
    let Some(gpu) = gpu() else { return };
    let cam = camera_at(Vec3::new(0.0, 0.0, 6.0), Vec3::ZERO);
    let wrong = render(
        &gpu,
        &[MeshData::cuboid([1.0, 1.0, 1.0])],
        &cam,
        &front_light(),
        &[item(0, Vec3::ZERO, [0.0, 1.0, 0.0, 1.0])],
    );
    let failures =
        std::env::temp_dir().join(format!("atlas-render-failures-{}", std::process::id()));
    let set = ReferenceSet::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/reference"))
        .with_failure_directory(&failures);
    // The reference of the first test is an orange rotated cube; a green flat cube is another image.
    let error = set
        .check(
            "lit_rotated_cube",
            &as_image(wrong),
            Tolerance::ACROSS_DRIVERS,
        )
        .unwrap_err()
        .to_string();
    assert!(error.contains("IMAGE-0005"), "{error}");
    assert!(failures.join("lit_rotated_cube.actual.png").exists());
    assert!(failures.join("lit_rotated_cube.diff.png").exists());
    let _ = std::fs::remove_dir_all(&failures);
}
