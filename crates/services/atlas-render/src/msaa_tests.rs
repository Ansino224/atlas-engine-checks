//! Multisampled rendering.

use atlas_math::{Quat, Transform, Vec3};
use atlas_rhi::{Gpu, TextureFormat, TextureUsage};

use crate::tests::{camera_at, front_light, gpu, item, CLEAR, SIZE};
use crate::{DrawItem, MeshData, Renderer};

/// Renders a rotated cube and some debug lines with `samples` samples per pixel into a target of
/// `size` pixels and returns the RGBA bytes.
fn render_multisampled(gpu: &Gpu, samples: u32, size: u32) -> Vec<u8> {
    let mut renderer = Renderer::with_samples(gpu, TextureFormat::Rgba8Unorm, samples).unwrap();
    renderer
        .add_mesh(gpu, &MeshData::cuboid([1.0, 1.0, 1.0]))
        .unwrap();
    let target = gpu
        .create_texture(
            "target",
            size,
            size,
            TextureFormat::Rgba8Unorm,
            TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC,
        )
        .unwrap();
    let cube = DrawItem {
        mesh: 0,
        matrix: Transform {
            rotation: Quat::from_rotation_y(0.6) * Quat::from_rotation_x(0.4),
            ..Transform::default()
        }
        .matrix(),
        color: [1.0, 0.5, 0.2, 1.0],
        texture: None,
        material: None,
    };
    renderer.debug_line(
        Vec3::new(-2.0, -1.5, 0.0),
        Vec3::new(2.0, 1.2, 0.0),
        [0.0, 1.0, 0.0, 1.0],
    );
    renderer
        .render(
            gpu,
            &target,
            &camera_at(Vec3::new(0.0, 0.0, 6.0), Vec3::ZERO),
            &front_light(),
            &[cube],
            CLEAR,
        )
        .unwrap();
    assert!(gpu.take_errors().is_empty(), "GPU validation must be clean");
    gpu.read_texture(&target).unwrap()
}

fn distinct_colours(data: &[u8]) -> usize {
    let mut seen: Vec<[u8; 4]> = data.chunks(4).map(|p| [p[0], p[1], p[2], p[3]]).collect();
    seen.sort_unstable();
    seen.dedup();
    seen.len()
}

#[test]
fn multisampling_smooths_the_edges_of_meshes_and_lines_and_keeps_the_interior() {
    let Some(gpu) = gpu() else { return };
    let single = render_multisampled(&gpu, 1, SIZE);
    let four = render_multisampled(&gpu, 4, SIZE);
    let (a, b) = (distinct_colours(&single), distinct_colours(&four));
    assert!(
        b >= a + 8,
        "four samples must add intermediate colours along the edges: {a} colours against {b}"
    );
    // The middle of a face and the corner are the same with and without multisampling.
    for (x, y) in [(64, 64), (2, 2), (125, 125)] {
        let at = ((y * SIZE + x) * 4) as usize;
        assert_eq!(single[at..at + 4], four[at..at + 4], "pixel ({x}, {y})");
    }
}

#[test]
fn a_multisampled_renderer_follows_the_size_of_its_target() {
    let Some(gpu) = gpu() else { return };
    let small = render_multisampled(&gpu, 4, 32);
    let large = render_multisampled(&gpu, 4, 96);
    assert_eq!(small.len(), 32 * 32 * 4);
    assert_eq!(large.len(), 96 * 96 * 4);
    // Reusing one renderer for two sizes must not trip validation either.
    let mut renderer = Renderer::with_samples(&gpu, TextureFormat::Rgba8Unorm, 4).unwrap();
    renderer
        .add_mesh(&gpu, &MeshData::cuboid([1.0, 1.0, 1.0]))
        .unwrap();
    for size in [40, 72, 40] {
        let target = gpu
            .create_texture(
                "t",
                size,
                size,
                TextureFormat::Rgba8Unorm,
                TextureUsage::RENDER_TARGET,
            )
            .unwrap();
        renderer
            .render(
                &gpu,
                &target,
                &camera_at(Vec3::new(0.0, 0.0, 6.0), Vec3::ZERO),
                &front_light(),
                &[item(0, Vec3::ZERO, [1.0; 4])],
                CLEAR,
            )
            .unwrap();
    }
    assert!(gpu.take_errors().is_empty());
}

#[test]
fn sample_counts_the_device_lacks_are_refused() {
    let Some(gpu) = gpu() else { return };
    for samples in [0, 3, 16] {
        let error = Renderer::with_samples(&gpu, TextureFormat::Rgba8Unorm, samples)
            .map(|_| ())
            .unwrap_err()
            .to_string();
        assert!(error.contains("ATL-RHI-0009"), "{samples}: {error}");
    }
    // 2 and 8 are drawn where every format of the frame has them, refused elsewhere.
    let caps = gpu.capabilities();
    for samples in [2, 8] {
        let offered = [
            TextureFormat::Rgba8Unorm,
            TextureFormat::Rgba16Float,
            TextureFormat::Depth32Float,
        ]
        .iter()
        .all(|f| caps.format(*f).supports_samples(samples));
        let made = Renderer::with_samples(&gpu, TextureFormat::Rgba8Unorm, samples);
        assert_eq!(made.is_ok(), offered, "{samples} samples");
    }
}
