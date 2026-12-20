//! GPU tests. They need an adapter; without one they skip with a visible message.

use crate::{
    BlendMode, BufferUsage, CullMode, DeviceKind, Gpu, PassDesc, PipelineDesc, PrimitiveTopology,
    StepMode, TextureFormat, TextureUsage, VertexAttribute, VertexFormat, VertexLayout,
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

const FULLSCREEN: &str = "
@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    var p = array<vec2<f32>, 3>(vec2(-1.0, -1.0), vec2(3.0, -1.0), vec2(-1.0, 3.0));
    return vec4<f32>(p[i], 0.0, 1.0);
}
@fragment fn fs() -> @location(0) vec4<f32> { return vec4<f32>(1.0, 0.2, 0.0, 1.0); }
";

const COLORED: &str = "
struct U { color: vec4<f32> };
@group(0) @binding(0) var<uniform> u: U;
@vertex fn vs(@location(0) pos: vec3<f32>) -> @builtin(position) vec4<f32> {
    return vec4<f32>(pos, 1.0);
}
@fragment fn fs() -> @location(0) vec4<f32> { return u.color; }
";

fn floats(values: &[f32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_ne_bytes()).collect()
}

fn pixel(data: &[u8], width: u32, x: u32, y: u32) -> [u8; 4] {
    let at = ((y * width + x) * 4) as usize;
    [data[at], data[at + 1], data[at + 2], data[at + 3]]
}

fn position_layout() -> VertexLayout {
    VertexLayout {
        stride: 12,
        step: StepMode::Vertex,
        attributes: vec![VertexAttribute {
            location: 0,
            offset: 0,
            format: VertexFormat::Float32x3,
        }],
    }
}

#[test]
fn the_adapter_is_described() {
    let Some(gpu) = gpu() else { return };
    let info = gpu.adapter_info();
    assert!(!info.name.is_empty() && !info.backend.is_empty());
}

#[test]
fn buffers_round_trip_through_the_gpu() {
    let Some(gpu) = gpu() else { return };
    let data: Vec<u8> = (0..1024_u32).map(|i| (i * 7 % 251) as u8).collect();
    let buffer =
        gpu.create_buffer_with("test", BufferUsage::STORAGE | BufferUsage::COPY_SRC, &data);
    assert_eq!(buffer.size(), 1024);
    assert_eq!(gpu.read_buffer(&buffer).unwrap(), data);
    gpu.write_buffer(&buffer, 4, &[9, 9, 9, 9]);
    let again = gpu.read_buffer(&buffer).unwrap();
    assert_eq!(&again[4..8], &[9, 9, 9, 9]);
    assert_eq!(again[0], data[0]);
    assert!(gpu.take_errors().is_empty());
}

#[test]
fn a_full_screen_triangle_fills_the_target_with_unpadded_rows() {
    let Some(gpu) = gpu() else { return };
    // 33 pixels wide: 132 bytes per row, so the GPU row padding must be removed on readback.
    let (w, h) = (33, 17);
    let target = gpu
        .create_texture(
            "target",
            w,
            h,
            TextureFormat::Rgba8Unorm,
            TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC,
        )
        .unwrap();
    let shader = gpu.create_shader("fullscreen", FULLSCREEN).unwrap();
    let pipeline = gpu
        .create_pipeline(&PipelineDesc {
            label: "fullscreen",
            shader: &shader,
            vertex_entry: "vs",
            fragment_entry: "fs",
            vertex_buffers: &[],
            color_format: TextureFormat::Rgba8Unorm,
            depth_format: None,
            topology: PrimitiveTopology::TriangleList,
            cull: CullMode::None,
            uniform_buffers: 0,
            bind_layout: None,
            blend: BlendMode::Opaque,
            samples: 1,
        })
        .unwrap();
    let mut frame = gpu.begin_frame();
    {
        let mut pass = frame.render_pass(&PassDesc {
            color: &target,
            clear: [0.0, 0.0, 0.0, 1.0],
            depth: None,
            resolve: None,
        });
        pass.set_pipeline(&pipeline);
        pass.draw(3, 0..1);
    }
    gpu.submit(frame);
    let data = gpu.read_texture(&target).unwrap();
    assert_eq!(data.len(), (w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            assert_eq!(pixel(&data, w, x, y), [255, 51, 0, 255], "pixel {x},{y}");
        }
    }
    assert!(gpu.take_errors().is_empty());
}

fn quad_pipeline(gpu: &Gpu, shader: &crate::Shader, depth: bool) -> crate::RenderPipeline {
    gpu.create_pipeline(&PipelineDesc {
        label: "colored",
        shader,
        vertex_entry: "vs",
        fragment_entry: "fs",
        vertex_buffers: &[position_layout()],
        color_format: TextureFormat::Rgba8Unorm,
        depth_format: depth.then_some(TextureFormat::Depth32Float),
        topology: PrimitiveTopology::TriangleList,
        cull: CullMode::None,
        uniform_buffers: 1,
        bind_layout: None,
        blend: BlendMode::Opaque,
        samples: 1,
    })
    .unwrap()
}

#[test]
fn an_indexed_quad_uses_its_vertex_index_and_uniform_buffers() {
    let Some(gpu) = gpu() else { return };
    let size = 64;
    let target = gpu
        .create_texture(
            "target",
            size,
            size,
            TextureFormat::Rgba8Unorm,
            TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC,
        )
        .unwrap();
    let shader = gpu.create_shader("colored", COLORED).unwrap();
    let pipeline = quad_pipeline(&gpu, &shader, false);
    let vertices = gpu.create_buffer_with(
        "quad",
        BufferUsage::VERTEX,
        &floats(&[
            -0.5, -0.5, 0.0, 0.5, -0.5, 0.0, 0.5, 0.5, 0.0, -0.5, 0.5, 0.0,
        ]),
    );
    let indices: Vec<u8> = [0_u32, 1, 2, 0, 2, 3]
        .iter()
        .flat_map(|v| v.to_ne_bytes())
        .collect();
    let index_buffer = gpu.create_buffer_with("indices", BufferUsage::INDEX, &indices);
    let color = gpu.create_buffer_with(
        "color",
        BufferUsage::UNIFORM,
        &floats(&[0.0, 1.0, 0.0, 1.0]),
    );
    let group = gpu.create_bind_group(&pipeline, &[&color]);
    let mut frame = gpu.begin_frame();
    {
        let mut pass = frame.render_pass(&PassDesc {
            color: &target,
            clear: [0.0, 0.0, 0.0, 1.0],
            depth: None,
            resolve: None,
        });
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(&group);
        pass.set_vertex_buffer(0, &vertices);
        pass.set_index_buffer(&index_buffer);
        pass.draw_indexed(6, 0..1);
    }
    gpu.submit(frame);
    let data = gpu.read_texture(&target).unwrap();
    assert_eq!(
        pixel(&data, size, 32, 32),
        [0, 255, 0, 255],
        "inside the quad"
    );
    assert_eq!(
        pixel(&data, size, 2, 2),
        [0, 0, 0, 255],
        "outside is the clear colour"
    );
    assert_eq!(pixel(&data, size, 61, 61), [0, 0, 0, 255]);
    assert!(gpu.take_errors().is_empty());
}

#[test]
fn the_depth_test_decides_visibility_whatever_the_draw_order() {
    let Some(gpu) = gpu() else { return };
    let size = 16;
    let shader = gpu.create_shader("colored", COLORED).unwrap();
    let pipeline = quad_pipeline(&gpu, &shader, true);
    let triangle = |z: f32| {
        gpu.create_buffer_with(
            "tri",
            BufferUsage::VERTEX,
            &floats(&[-1.0, -1.0, z, 3.0, -1.0, z, -1.0, 3.0, z]),
        )
    };
    let (near, far) = (triangle(0.2), triangle(0.8));
    let red = gpu.create_buffer_with("red", BufferUsage::UNIFORM, &floats(&[1.0, 0.0, 0.0, 1.0]));
    let green = gpu.create_buffer_with(
        "green",
        BufferUsage::UNIFORM,
        &floats(&[0.0, 1.0, 0.0, 1.0]),
    );
    let red_group = gpu.create_bind_group(&pipeline, &[&red]);
    let green_group = gpu.create_bind_group(&pipeline, &[&green]);
    for near_first in [true, false] {
        let target = gpu
            .create_texture(
                "target",
                size,
                size,
                TextureFormat::Rgba8Unorm,
                TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC,
            )
            .unwrap();
        let depth = gpu
            .create_texture(
                "depth",
                size,
                size,
                TextureFormat::Depth32Float,
                TextureUsage::RENDER_TARGET,
            )
            .unwrap();
        let mut frame = gpu.begin_frame();
        {
            let mut pass = frame.render_pass(&PassDesc {
                color: &target,
                clear: [0.0, 0.0, 0.0, 1.0],
                depth: Some(&depth),
                resolve: None,
            });
            pass.set_pipeline(&pipeline);
            let order = if near_first {
                [(&near, &red_group), (&far, &green_group)]
            } else {
                [(&far, &green_group), (&near, &red_group)]
            };
            for (vertices, group) in order {
                pass.set_bind_group(group);
                pass.set_vertex_buffer(0, vertices);
                pass.draw(3, 0..1);
            }
        }
        gpu.submit(frame);
        let data = gpu.read_texture(&target).unwrap();
        assert_eq!(
            pixel(&data, size, 8, 8),
            [255, 0, 0, 255],
            "near_first = {near_first}"
        );
    }
    assert!(gpu.take_errors().is_empty());
}

#[test]
fn an_invalid_shader_is_a_coded_error_with_its_message() {
    let Some(gpu) = gpu() else { return };
    let error = gpu
        .create_shader(
            "broken",
            "@vertex fn vs() -> @builtin(position) vec4<f32> { return nothing; }",
        )
        .map(|_| ())
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("ATL-RHI-0003") && error.contains("broken"),
        "{error}"
    );
}

#[test]
fn zero_sized_textures_are_refused() {
    let Some(gpu) = gpu() else { return };
    let error = gpu
        .create_texture(
            "empty",
            0,
            4,
            TextureFormat::Rgba8Unorm,
            TextureUsage::RENDER_TARGET,
        )
        .map(|_| ())
        .unwrap_err()
        .to_string();
    assert!(error.contains("ATL-RHI-0007"), "{error}");
}

#[test]
fn a_software_device_is_a_different_adapter_and_draws_the_same_clear_colour() {
    let software = match Gpu::shared_headless_software() {
        Ok(gpu) => gpu,
        Err(error) => {
            eprintln!("skipping: no software adapter on this machine: {error}");
            return;
        }
    };
    assert_eq!(
        software.adapter_info().kind,
        DeviceKind::Software,
        "{:?}",
        software.adapter_info()
    );
    let target = software
        .create_texture(
            "target",
            8,
            8,
            TextureFormat::Rgba8Unorm,
            TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC,
        )
        .unwrap();
    let mut frame = software.begin_frame();
    drop(frame.render_pass(&PassDesc {
        color: &target,
        clear: [1.0, 0.5, 0.0, 1.0],
        depth: None,
        resolve: None,
    }));
    software.submit(frame);
    let data = software.read_texture(&target).unwrap();
    assert!(data
        .chunks(4)
        .all(|p| p[0] == 255 && (p[1] == 127 || p[1] == 128) && p[2] == 0 && p[3] == 255));
    assert!(software.take_errors().is_empty());
}

#[test]
fn device_requests_adapter_texture_limit_up_to_documented_cap() {
    let Some(gpu) = gpu() else { return };
    let adapter = gpu.adapter_max_texture_side();
    let expected = adapter.min(crate::TEXTURE_SIDE_CAP);
    assert_eq!(
        gpu.max_texture_side(),
        expected,
        "adapter {adapter}, cap {}",
        crate::TEXTURE_SIDE_CAP
    );
    // A texture of exactly the device limit is made; one texel more is the coded size error.
    let side = gpu.max_texture_side();
    assert!(gpu
        .create_texture(
            "edge",
            side,
            1,
            TextureFormat::Rgba8Unorm,
            TextureUsage::SAMPLED
        )
        .is_ok());
    let message = gpu
        .create_texture(
            "over",
            side + 1,
            1,
            TextureFormat::Rgba8Unorm,
            TextureUsage::SAMPLED,
        )
        .err()
        .map(|e| e.to_string())
        .unwrap_or_default();
    assert!(message.contains("ATL-RHI-0007"), "{message}");
    assert!(gpu.take_errors().is_empty());
}
