//! Tests of `backend` and `null`: one scenario, two implementations.

use atlas_core::Result;
use atlas_math::{Transform, Vec3};
use atlas_rhi::{Gpu, TextureFormat};

use crate::{
    Camera, DrawItem, FrameStats, GpuBackend, Light, MeshData, NullRenderer, RenderBackend,
};

const CLEAR: [f64; 4] = [0.0, 0.0, 0.0, 1.0];

fn light() -> Light {
    Light {
        direction: Vec3::new(0.0, 0.0, -1.0),
        ambient: 0.2,
    }
}

fn camera() -> Camera {
    Camera::looking_at(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, Vec3::Y)
}

fn item(mesh: usize, texture: Option<usize>, x: f64) -> DrawItem {
    DrawItem {
        mesh,
        matrix: Transform {
            translation: Vec3::new(x, 0.0, 0.0),
            ..Transform::default()
        }
        .matrix(),
        color: [1.0, 1.0, 1.0, 1.0],
        texture,
        material: None,
    }
}

/// What the scenario saw: the stats of every frame and the graph of the last one.
#[derive(Debug, PartialEq, Eq)]
struct Outcome {
    frames: Vec<FrameStats>,
    graph: String,
}

/// A small game loop written against the trait only: two meshes, one texture, five frames in
/// which the draw list and the debug lines change.
fn scenario(backend: &mut impl RenderBackend) -> Result<Outcome> {
    let cube = backend.add_mesh(&MeshData::cuboid([0.5, 0.5, 0.5]))?;
    let ball = backend.add_mesh(&MeshData::uv_sphere(0.5, 8))?;
    let texture = backend.add_texture(2, 2, &[255; 16], true)?;
    let mut frames = Vec::new();
    for frame in 0..5_u32 {
        let mut items = vec![item(cube, None, 0.0), item(ball, Some(texture), 1.0)];
        for i in 0..frame {
            items.push(item(cube, None, -f64::from(i)));
        }
        if frame % 2 == 1 {
            backend.debug_line(Vec3::ZERO, Vec3::X, [1.0, 0.0, 0.0, 1.0]);
            backend.debug_line(Vec3::ZERO, Vec3::Y, [0.0, 1.0, 0.0, 1.0]);
        }
        frames.push(backend.render(&camera(), &light(), &items, CLEAR)?);
    }
    Ok(Outcome {
        frames,
        graph: backend.frame_graph_json().to_owned(),
    })
}

fn gpu() -> Option<Gpu> {
    match Gpu::shared_headless_software() {
        Ok(gpu) => Some(gpu),
        Err(e) => {
            eprintln!("skipping GPU test: {e}");
            None
        }
    }
}

#[test]
fn the_null_renderer_runs_the_scenario_without_a_device() {
    let mut null = NullRenderer::new(TextureFormat::Rgba8Unorm);
    let outcome = scenario(&mut null).unwrap();
    // Frame 0 draws a cube and a textured ball (2 runs); each later frame adds cubes to the
    // untextured cube run; the odd frames carry two lines (4 vertices).
    let seen: Vec<(usize, usize, u32)> = outcome
        .frames
        .iter()
        .map(|f| (f.draw_calls, f.instances, f.line_vertices))
        .collect();
    assert_eq!(
        seen,
        [(2, 2, 0), (2, 3, 4), (2, 4, 0), (2, 5, 4), (2, 6, 0)]
    );
    assert!(outcome.graph.contains("scene"));
    assert!(
        !outcome.graph.contains("debug-lines"),
        "the last frame has no lines"
    );
}

#[test]
fn the_gpu_and_the_null_renderer_agree_on_the_scenario() {
    let Some(gpu) = gpu() else { return };
    let mut on_gpu = GpuBackend::new(&gpu, 64, 64, TextureFormat::Rgba8Unorm).unwrap();
    let mut on_null = NullRenderer::new(TextureFormat::Rgba8Unorm);
    let drawn = scenario(&mut on_gpu).unwrap();
    let counted = scenario(&mut on_null).unwrap();
    assert_eq!(drawn, counted);
    assert!(gpu.take_errors().is_empty(), "GPU validation must be clean");
    let pixels = on_gpu.pixels().unwrap();
    assert!(
        pixels.chunks(4).any(|p| p[..3] != [0, 0, 0]),
        "the GPU really drew something"
    );
}

#[test]
fn both_reject_the_same_input_with_the_same_code() {
    fn failures(backend: &mut impl RenderBackend) -> Vec<String> {
        let cube = backend.add_mesh(&MeshData::cuboid([0.5; 3])).unwrap();
        let mut broken = MeshData::cuboid([0.5; 3]);
        broken.indices.push(0);
        let mut codes = vec![
            backend.add_mesh(&broken).unwrap_err().to_string(),
            backend
                .add_texture(0, 4, &[], true)
                .unwrap_err()
                .to_string(),
            backend
                .add_texture(2, 2, &[0; 15], true)
                .unwrap_err()
                .to_string(),
        ];
        for bad in [item(cube + 1, None, 0.0), item(cube, Some(0), 0.0)] {
            codes.push(
                backend
                    .render(&camera(), &light(), &[bad], CLEAR)
                    .unwrap_err()
                    .to_string(),
            );
        }
        codes
    }
    let mut on_null = NullRenderer::new(TextureFormat::Rgba8Unorm);
    let counted = failures(&mut on_null);
    for (code, text) in [
        "RENDER-0001",
        "RENDER-0012",
        "RENDER-0012",
        "RENDER-0003",
        "RENDER-0011",
    ]
    .iter()
    .zip(&counted)
    {
        assert!(text.contains(code), "{text} should be {code}");
    }
    let Some(gpu) = gpu() else { return };
    let mut on_gpu = GpuBackend::new(&gpu, 16, 16, TextureFormat::Rgba8Unorm).unwrap();
    assert_eq!(failures(&mut on_gpu), counted);
}

#[test]
fn a_failed_frame_leaves_the_null_renderer_usable_and_keeps_its_lines() {
    let mut null = NullRenderer::new(TextureFormat::Rgba8Unorm);
    let cube = null.add_mesh(&MeshData::cuboid([0.5; 3])).unwrap();
    null.debug_line(Vec3::ZERO, Vec3::X, [1.0; 4]);
    assert!(null
        .render(&camera(), &light(), &[item(cube + 1, None, 0.0)], CLEAR)
        .is_err());
    let stats = null
        .render(&camera(), &light(), &[item(cube, None, 0.0)], CLEAR)
        .unwrap();
    assert_eq!(stats.line_vertices, 2, "the queued line was not lost");
}

#[test]
fn the_frame_graph_has_the_line_pass_only_in_frames_with_lines() {
    let mut null = NullRenderer::new(TextureFormat::Rgba8Unorm);
    let cube = null.add_mesh(&MeshData::cuboid([0.5; 3])).unwrap();
    let items = [item(cube, None, 0.0)];
    null.render(&camera(), &light(), &items, CLEAR).unwrap();
    assert!(!null.frame_graph_json().contains("debug-lines"));
    null.debug_line(Vec3::ZERO, Vec3::X, [1.0; 4]);
    null.render(&camera(), &light(), &items, CLEAR).unwrap();
    assert!(null.frame_graph_json().contains("debug-lines"));
    null.render(&camera(), &light(), &items, CLEAR).unwrap();
    assert!(
        !null.frame_graph_json().contains("debug-lines"),
        "the lines were drawn once and forgotten"
    );
}
