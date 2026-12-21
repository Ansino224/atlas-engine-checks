//! Depth modes of a pipeline: write, test only and off. GPU tests skip with a message without an
//! adapter.

use crate::{
    BlendMode, CullMode, DepthBias, DepthMode, Gpu, PassDesc, PipelineDesc, PipelineState,
    PrimitiveTopology, TextureFormat, TextureUsage,
};

fn gpu() -> Option<Gpu> {
    match Gpu::shared_headless() {
        Ok(gpu) => Some(gpu),
        Err(e) => {
            eprintln!("skipping GPU test: {e}");
            None
        }
    }
}

const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

/// Source of a full-screen triangle at depth `z` in `colour`.
fn source(z: &str, colour: &str) -> String {
    format!(
        "@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {{
    var p = array<vec2<f32>, 3>(vec2(-1.0, -1.0), vec2(3.0, -1.0), vec2(-1.0, 3.0));
    return vec4<f32>(p[i], {z}, 1.0);
}}
@fragment fn fs() -> @location(0) vec4<f32> {{ return vec4<f32>({colour}, 1.0); }}"
    )
}

/// Draws a red triangle at depth 0.5 with `first`, then a blue one at depth 0.9 with `second`,
/// and returns the centre pixel.
fn centre(gpu: &Gpu, first: DepthMode, second: DepthMode) -> [u8; 4] {
    let make = |z: &str, colour: &str, mode| {
        let shader = gpu.create_shader("depth", &source(z, colour)).unwrap();
        gpu.create_pipeline_depth(
            &PipelineDesc {
                label: "depth",
                shader: &shader,
                vertex_entry: "vs",
                fragment_entry: "fs",
                vertex_buffers: &[],
                color_format: TextureFormat::Rgba8Unorm,
                depth_format: Some(TextureFormat::Depth32Float),
                topology: PrimitiveTopology::TriangleList,
                cull: CullMode::None,
                uniform_buffers: 0,
                bind_layout: None,
                blend: BlendMode::Opaque,
                samples: 1,
            },
            mode,
        )
        .unwrap()
    };
    let (a, b) = (
        make("0.5", "1.0, 0.0, 0.0", first),
        make("0.9", "0.0, 0.0, 1.0", second),
    );
    let colour = gpu
        .create_texture(
            "colour",
            4,
            4,
            TextureFormat::Rgba8Unorm,
            TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC,
        )
        .unwrap();
    let depth = gpu
        .create_texture(
            "depth",
            4,
            4,
            TextureFormat::Depth32Float,
            TextureUsage::RENDER_TARGET,
        )
        .unwrap();
    let mut frame = gpu.begin_frame();
    {
        let mut pass = frame.render_pass(&PassDesc {
            color: &colour,
            clear: [0.0; 4],
            depth: Some(&depth),
            resolve: None,
        });
        for pipeline in [&a, &b] {
            pass.set_pipeline(pipeline);
            pass.draw(3, 0..1);
        }
    }
    gpu.submit(frame);
    let data = gpu.read_texture(&colour).unwrap();
    let at = (2 * 4 + 2) * 4;
    [data[at], data[at + 1], data[at + 2], data[at + 3]]
}

#[test]
fn write_mode_hides_what_is_behind() {
    let Some(gpu) = gpu() else { return };
    assert_eq!(centre(&gpu, DepthMode::Write, DepthMode::Write), RED);
    assert!(gpu.take_errors().is_empty());
}

#[test]
fn read_mode_tests_but_does_not_write_depth() {
    let Some(gpu) = gpu() else { return };
    // The first triangle left the depth alone, so the farther second one still shows.
    assert_eq!(centre(&gpu, DepthMode::Read, DepthMode::Write), BLUE);
    // A read-only second triangle behind a written one is still hidden.
    assert_eq!(centre(&gpu, DepthMode::Write, DepthMode::Read), RED);
}

#[test]
fn off_mode_draws_over_what_is_in_front() {
    let Some(gpu) = gpu() else { return };
    assert_eq!(centre(&gpu, DepthMode::Write, DepthMode::Off), BLUE);
    assert!(gpu.take_errors().is_empty());
}

/// Draws the same sloped triangle twice, red with `bias` and then blue without one, both tested
/// with `Less`, and returns the centre pixel.
fn sloped_twice(gpu: &Gpu, bias: DepthBias) -> [u8; 4] {
    let sloped = |colour: &str| {
        format!(
            "@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {{
    var p = array<vec3<f32>, 3>(vec3(-1.0, -1.0, 0.2), vec3(3.0, -1.0, 0.8), vec3(-1.0, 3.0, 0.5));
    return vec4<f32>(p[i], 1.0);
}}
@fragment fn fs() -> @location(0) vec4<f32> {{ return vec4<f32>({colour}, 1.0); }}"
        )
    };
    let make = |colour: &str, bias: DepthBias| {
        let shader = gpu.create_shader("bias", &sloped(colour)).unwrap();
        gpu.create_pipeline_with(
            &PipelineDesc {
                label: "bias",
                shader: &shader,
                vertex_entry: "vs",
                fragment_entry: "fs",
                vertex_buffers: &[],
                color_format: TextureFormat::Rgba8Unorm,
                depth_format: Some(TextureFormat::Depth32Float),
                topology: PrimitiveTopology::TriangleList,
                cull: CullMode::None,
                uniform_buffers: 0,
                bind_layout: None,
                blend: BlendMode::Opaque,
                samples: 1,
            },
            &PipelineState {
                depth: DepthMode::Write.forward().with_bias(bias),
                targets: None,
            },
        )
        .unwrap()
    };
    let (a, b) = (
        make("1.0, 0.0, 0.0", bias),
        make("0.0, 0.0, 1.0", DepthBias::default()),
    );
    let colour = gpu
        .create_texture(
            "colour",
            4,
            4,
            TextureFormat::Rgba8Unorm,
            TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC,
        )
        .unwrap();
    let depth = gpu
        .create_texture(
            "depth",
            4,
            4,
            TextureFormat::Depth32Float,
            TextureUsage::RENDER_TARGET,
        )
        .unwrap();
    let mut frame = gpu.begin_frame();
    {
        let mut pass = frame.render_pass(&PassDesc {
            color: &colour,
            clear: [0.0; 4],
            depth: Some(&depth),
            resolve: None,
        });
        for pipeline in [&a, &b] {
            pass.set_pipeline(pipeline);
            pass.draw(3, 0..1);
        }
    }
    gpu.submit(frame);
    let data = gpu.read_texture(&colour).unwrap();
    let at = (2 * 4 + 2) * 4;
    [data[at], data[at + 1], data[at + 2], data[at + 3]]
}

#[test]
fn a_slope_scaled_bias_moves_a_sloped_surface_back() {
    let Some(gpu) = gpu() else { return };
    // Equal depths fail `Less`: the second copy is hidden.
    assert_eq!(sloped_twice(&gpu, DepthBias::default()), RED);
    // Pushed back by its slope, the first copy lets the second one through.
    let back = DepthBias {
        slope_scale: 2.0,
        ..DepthBias::default()
    };
    assert_eq!(sloped_twice(&gpu, back), BLUE);
    assert!(gpu.take_errors().is_empty());
    assert_eq!(
        DepthMode::Write.reversed().bias,
        DepthBias::default(),
        "no bias unless asked"
    );
}
