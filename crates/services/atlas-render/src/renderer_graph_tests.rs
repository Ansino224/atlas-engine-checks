//! The renderer drives its frame from a compiled frame graph: what the dump says, and that the
//! pooled textures are reused from one frame to the next.

use atlas_math::Vec3;
use atlas_rhi::{Gpu, Texture, TextureFormat, TextureUsage};

use crate::{Camera, Light, MeshData, Renderer};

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

fn target(gpu: &Gpu, size: u32) -> Texture {
    gpu.create_texture(
        "target",
        size,
        size,
        TextureFormat::Rgba8Unorm,
        TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC,
    )
    .unwrap()
}

fn draw(renderer: &mut Renderer, gpu: &Gpu, target: &Texture) {
    let camera = Camera::looking_at(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, Vec3::Y);
    let light = Light {
        direction: Vec3::new(0.0, 0.0, -1.0),
        ambient: 0.2,
    };
    renderer
        .render(gpu, target, &camera, &light, &[], [0.0, 0.0, 0.0, 1.0])
        .unwrap();
}

fn renderer(gpu: &Gpu, samples: u32) -> Renderer {
    let mut renderer = Renderer::with_samples(gpu, TextureFormat::Rgba8Unorm, samples).unwrap();
    renderer.add_mesh(gpu, &MeshData::cuboid([1.0; 3])).unwrap();
    renderer
}

#[test]
fn the_dump_shows_one_scene_pass_and_adds_the_lines_pass_only_when_lines_are_queued() {
    let Some(gpu) = gpu() else { return };
    let mut r = renderer(&gpu, 1);
    let t = target(&gpu, 64);
    assert_eq!(r.frame_graph_json(), "", "nothing was rendered yet");
    draw(&mut r, &gpu, &t);
    let plain = r.frame_graph_json().to_owned();
    assert!(
        plain.contains("\"name\":\"scene\"") && !plain.contains("debug-lines"),
        "{plain}"
    );
    r.debug_line(Vec3::ZERO, Vec3::X, [1.0, 0.0, 0.0, 1.0]);
    draw(&mut r, &gpu, &t);
    let lined = r.frame_graph_json();
    assert!(lined.contains("\"name\":\"debug-lines\""), "{lined}");
    assert_eq!(
        lined.matches("\"group\":0").count(),
        2,
        "scene and lines share one render pass: {lined}"
    );
    assert!(gpu.take_errors().is_empty());
}

#[test]
fn multisampling_resolves_the_scene_before_the_tone_map_and_then_into_the_target() {
    let Some(gpu) = gpu() else { return };
    let mut r = renderer(&gpu, 4);
    let t = target(&gpu, 64);
    draw(&mut r, &gpu, &t);
    let dump = r.frame_graph_json();
    assert!(dump.contains("\"resolve\":\"scene-hdr\""), "{dump}");
    assert!(dump.contains("\"resolve\":\"target\""), "{dump}");
    assert!(
        dump.contains("\"name\":\"scene-msaa\"") && dump.contains("\"samples\":4"),
        "{dump}"
    );
    assert_eq!(
        r.pool_slots(),
        4,
        "the depth, the multisampled and the resolved scene, the multisampled picture"
    );
    assert!(gpu.take_errors().is_empty());
}

#[test]
fn with_multisampling_the_lines_share_the_render_pass_of_the_tone_map() {
    let Some(gpu) = gpu() else { return };
    let mut r = renderer(&gpu, 4);
    let t = target(&gpu, 64);
    r.debug_line(Vec3::ZERO, Vec3::X, [1.0, 0.0, 0.0, 1.0]);
    draw(&mut r, &gpu, &t);
    let dump = r.frame_graph_json();
    assert_eq!(dump.matches("\"group\":0").count(), 1, "{dump}");
    assert_eq!(dump.matches("\"group\":1").count(), 2, "{dump}");
    assert!(!dump.contains("\"group\":2"), "{dump}");
    assert!(gpu.take_errors().is_empty());
}

#[test]
fn pooled_textures_are_created_once_and_follow_the_size_of_the_target() {
    let Some(gpu) = gpu() else { return };
    let mut r = renderer(&gpu, 4);
    let small = target(&gpu, 64);
    draw(&mut r, &gpu, &small);
    let first = r.pool_creations();
    assert_eq!(first, 4, "the four textures of a multisampled frame");
    draw(&mut r, &gpu, &small);
    draw(&mut r, &gpu, &small);
    assert_eq!(
        r.pool_creations(),
        first,
        "the same size reuses the textures"
    );
    let big = target(&gpu, 96);
    draw(&mut r, &gpu, &big);
    assert_eq!(
        r.pool_creations(),
        first + 4,
        "a new size makes new textures"
    );
    draw(&mut r, &gpu, &small);
    assert_eq!(r.pool_creations(), first + 8, "and back again");
    assert!(gpu.take_errors().is_empty());
}

#[test]
fn the_dump_is_the_same_for_the_same_frame() {
    let Some(gpu) = gpu() else { return };
    let mut r = renderer(&gpu, 1);
    let t = target(&gpu, 64);
    draw(&mut r, &gpu, &t);
    let first = r.frame_graph_json().to_owned();
    draw(&mut r, &gpu, &t);
    assert_eq!(first, r.frame_graph_json());
}

#[test]
fn gpu_timing_gives_one_time_per_render_pass_group_when_the_adapter_can() {
    let Some(gpu) = gpu() else { return };
    let mut r = renderer(&gpu, 1);
    let t = target(&gpu, 64);
    assert!(r.gpu_timings().is_empty());
    if let Err(error) = r.set_gpu_timing(&gpu, true) {
        assert!(!gpu.supports_timestamps(), "{error}");
        assert!(error.to_string().contains("ATL-RHI-0009"));
    } else {
        r.debug_line(Vec3::ZERO, Vec3::X, [1.0, 0.0, 0.0, 1.0]);
        let started = std::time::Instant::now();
        draw(&mut r, &gpu, &t);
        let wall_ms = started.elapsed().as_secs_f64() * 1e3;
        let timings = r.gpu_timings();
        assert_eq!(timings.len(), 1, "scene and lines are one render pass");
        assert_eq!(timings[0].0, "scene+debug-lines");
        assert!(timings[0].1.is_finite() && timings[0].1 >= 0.0);
        assert!(
            timings[0].1 <= wall_ms + 1.0,
            "the GPU cannot have worked longer than the CPU waited: {} ms against {wall_ms} ms",
            timings[0].1
        );
        r.set_gpu_timing(&gpu, false).unwrap();
        draw(&mut r, &gpu, &t);
        assert!(
            r.gpu_timings().is_empty(),
            "switched off: nothing is measured"
        );
    }
    assert!(gpu.take_errors().is_empty());
}

#[test]
fn timing_does_not_change_the_picture() {
    let Some(gpu) = gpu() else { return };
    if !gpu.supports_timestamps() {
        return;
    }
    let pixels = |timed: bool| {
        let mut r = renderer(&gpu, 4);
        if timed {
            r.set_gpu_timing(&gpu, true).unwrap();
        }
        let t = target(&gpu, 64);
        r.debug_line(Vec3::ZERO, Vec3::X, [1.0, 0.0, 0.0, 1.0]);
        draw(&mut r, &gpu, &t);
        gpu.read_texture(&t).unwrap()
    };
    assert_eq!(pixels(true), pixels(false));
}
