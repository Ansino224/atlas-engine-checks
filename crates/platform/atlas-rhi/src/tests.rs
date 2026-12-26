//! GPU tests. They need an adapter; without one they skip with a visible message.

use crate::feature_tests::{self as common, BLUE, GREEN, RED, RGBA};
use crate::{
    AddressMode, Binding, BlendMode, BufferUsage, Capabilities, ColorAttachment, CullMode,
    DepthAttachment, DepthLoad, DeviceKind, FilterMode, Gpu, LoadOp, PassDesc, PipelineDesc,
    PrimitiveTopology, RenderPassDesc, Resource, SamplerDesc, StepMode, Texture, TextureFormat,
    TextureShape, TextureUsage, VertexAttribute, VertexFormat, VertexLayout,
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

/// The code of a refusal, `None` when nothing was refused.
fn refused<T>(result: atlas_core::Result<T>) -> Option<String> {
    result.err().map(|e| e.code().to_string())
}

/// A texture with `layers` layers and `levels` mip levels that can be drawn into, sampled and
/// read back.
fn layered(gpu: &Gpu, size: (u32, u32), layers: u32, levels: u32) -> Texture {
    let usage = TextureUsage::RENDER_TARGET | TextureUsage::SAMPLED | TextureUsage::COPY_SRC;
    gpu.create_texture_layers("layered", size, layers, RGBA, usage, levels)
        .unwrap()
}

/// Draws one colour over the whole of `target` with a full-screen triangle.
fn fill(gpu: &Gpu, target: &Texture, colour: [u8; 4]) {
    let [r, g, b, a] = colour.map(|c| f32::from(c) / 255.0);
    let fragment = format!(
        "@fragment fn fs() -> @location(0) vec4<f32> {{
            return vec4<f32>({r:?}, {g:?}, {b:?}, {a:?});
        }}"
    );
    let clear = [0.5; 4];
    common::draw(gpu, &fragment, None, None, target, clear, BlendMode::Opaque);
}

/// Draws a row of `count` pixels with `fragment`, which samples `texture` seen as `shape`, and
/// reads the row back.
fn sampled_row(
    gpu: &Gpu,
    texture: &Texture,
    shape: TextureShape,
    count: u32,
    fragment: &str,
) -> Vec<[u8; 4]> {
    let bindings = [Binding::texture(0).with_shape(shape), Binding::sampler(1)];
    let layout = gpu.create_bind_layout("shaped", &bindings).unwrap();
    let sampler = gpu.create_sampler(&SamplerDesc::new(FilterMode::Nearest, AddressMode::Clamp));
    let resources = [Resource::Texture(texture), Resource::Sampler(&sampler)];
    let group = gpu.create_bind_group_for(&layout, &resources).unwrap();
    let out = common::target(gpu, count, 1);
    common::draw(
        gpu,
        fragment,
        Some(&layout),
        Some(&group),
        &out,
        [0.0; 4],
        BlendMode::Opaque,
    );
    common::pixels(&gpu.read_texture(&out).unwrap())
}

const YELLOW: [u8; 4] = [255, 255, 0, 255];
const MAGENTA: [u8; 4] = [255, 0, 255, 255];
const CYAN: [u8; 4] = [0, 255, 255, 255];
const GREY: [u8; 4] = [9, 9, 9, 255];

#[test]
fn each_face_is_read_by_its_direction() {
    let Some(gpu) = common::gpu() else { return };
    let faces = layered(&gpu, (4, 4), 6, 1);
    let colours = [RED, GREEN, BLUE, YELLOW, MAGENTA, CYAN];
    for (face, colour) in (0..6).zip(colours) {
        fill(&gpu, &faces.layer(face, 0).unwrap(), colour);
    }
    let cube = faces.cube().unwrap();
    assert_eq!(cube.shape(), TextureShape::Cube);
    let row = sampled_row(
        &gpu,
        &cube,
        TextureShape::Cube,
        6,
        "
        @group(0) @binding(0) var t: texture_cube<f32>;
        @group(0) @binding(1) var s: sampler;
        @fragment fn fs(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
            var d = array<vec3<f32>, 6>(
                vec3(1.0, 0.0, 0.0), vec3(-1.0, 0.0, 0.0),
                vec3(0.0, 1.0, 0.0), vec3(0.0, -1.0, 0.0),
                vec3(0.0, 0.0, 1.0), vec3(0.0, 0.0, -1.0));
            return textureSampleLevel(t, s, d[u32(p.x)], 0.0);
        }",
    );
    assert_eq!(row, colours, "+X, -X, +Y, -Y, +Z, -Z");
    assert!(gpu.take_errors().is_empty());
}

#[test]
fn an_array_is_read_by_its_index() {
    let Some(gpu) = common::gpu() else { return };
    let array = layered(&gpu, (2, 2), 3, 1);
    let colours = [RED, GREEN, BLUE];
    for (layer, colour) in (0..3).zip(colours) {
        gpu.write_texture(&array.layer(layer, 0).unwrap(), &colour.repeat(4))
            .unwrap();
    }
    let row = sampled_row(
        &gpu,
        &array,
        TextureShape::Array,
        3,
        "
        @group(0) @binding(0) var t: texture_2d_array<f32>;
        @group(0) @binding(1) var s: sampler;
        @fragment fn fs(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
            return textureSampleLevel(t, s, vec2(0.5, 0.5), i32(p.x), 0.0);
        }",
    );
    assert_eq!(row, colours);
    assert!(gpu.take_errors().is_empty());
}

#[test]
fn one_layer_and_level_is_drawn_alone() {
    let Some(gpu) = common::gpu() else { return };
    let texture = layered(&gpu, (8, 8), 3, 2);
    assert_eq!((texture.layers(), texture.mip_levels()), (3, 2));
    let parts = [(0, 0), (0, 1), (1, 0), (1, 1), (2, 0), (2, 1)];
    for (layer, level) in parts {
        let part = texture.layer(layer, level).unwrap();
        let side = 8 >> level;
        assert_eq!((part.width(), part.height()), (side, side));
        assert_eq!((part.layers(), part.mip_levels()), (1, 1));
        gpu.write_texture(&part, &GREY.repeat((side * side) as usize))
            .unwrap();
    }
    // One part is drawn into and a rectangle of another is written.
    fill(&gpu, &texture.layer(1, 1).unwrap(), RED);
    let last = texture.layer(2, 0).unwrap();
    gpu.write_texture_region(&last, [1, 2, 3, 1], &BLUE.repeat(8 * 8), 8 * 4)
        .unwrap();
    for (layer, level) in parts {
        let part = texture.layer(layer, level).unwrap();
        let mut want = vec![GREY; (part.width() * part.height()) as usize];
        match (layer, level) {
            (1, 1) => want.fill(RED),
            (2, 0) => want[17..20].fill(BLUE),
            _ => {}
        }
        let got = common::pixels(&gpu.read_texture(&part).unwrap());
        assert_eq!(got, want, "layer {layer}, level {level}");
    }
    for (layer, level) in [(3, 0), (0, 2)] {
        let past = refused(texture.layer(layer, level));
        assert_eq!(past.as_deref(), Some("ATL-RHI-0009"), "{layer}, {level}");
    }
    assert!(gpu.take_errors().is_empty());
}

#[test]
fn a_cube_with_five_layers_is_a_coded_error() {
    let Some(gpu) = common::gpu() else { return };
    let message = layered(&gpu, (4, 4), 5, 1)
        .cube()
        .err()
        .map(|e| e.to_string())
        .unwrap_or_default();
    assert!(
        message.contains("ATL-RHI-0009") && message.contains("5 layers"),
        "{message}"
    );
    for (size, layers, want) in [
        ((4, 4), 7, Some("ATL-RHI-0009")),
        ((4, 2), 6, Some("ATL-RHI-0009")),
        ((4, 4), 6, None),
    ] {
        let cube = refused(layered(&gpu, size, layers, 1).cube());
        assert_eq!(cube.as_deref(), want, "{size:?}, {layers} layers");
    }
    assert!(gpu.take_errors().is_empty());
}

#[test]
fn an_array_over_the_limit_is_a_coded_error() {
    assert_eq!(
        Capabilities::software_baseline().limits.max_texture_layers,
        256
    );
    let Some(gpu) = common::gpu() else { return };
    let most = gpu.capabilities().limits.max_texture_layers;
    let make =
        |layers| gpu.create_texture_layers("array", (1, 1), layers, RGBA, TextureUsage::SAMPLED, 1);
    assert_eq!(refused(make(most)), None);
    for layers in [0, most + 1] {
        let message = make(layers).err().map(|e| e.to_string());
        let message = message.unwrap_or_default();
        assert!(
            message.contains("ATL-RHI-0009") && message.contains(&most.to_string()),
            "{layers}: {message}"
        );
    }
    assert!(gpu.take_errors().is_empty());
}

#[test]
fn a_texture_fits_only_a_binding_of_its_shape() {
    let Some(gpu) = common::gpu() else { return };
    let array = layered(&gpu, (4, 4), 6, 1);
    let (one, cube) = (array.layer(5, 0).unwrap(), array.cube().unwrap());
    // An array of one layer is still an array.
    let single = layered(&gpu, (4, 4), 1, 1);
    let shapes = [TextureShape::D2, TextureShape::Array, TextureShape::Cube];
    for shape in shapes {
        let binding = Binding::texture(0).with_shape(shape);
        let layout = gpu.create_bind_layout("shaped", &[binding]).unwrap();
        for texture in [&one, &array, &cube, &single] {
            let group = gpu.create_bind_group_for(&layout, &[Resource::Texture(texture)]);
            let want = (texture.shape() != shape).then_some("ATL-RHI-0008");
            assert_eq!(
                refused(group).as_deref(),
                want,
                "{:?} at a binding of {shape:?}",
                texture.shape()
            );
        }
    }
    let buffer = [Binding::uniform(0).with_shape(TextureShape::Cube)];
    let layout = refused(gpu.create_bind_layout("buffer", &buffer));
    assert_eq!(layout.as_deref(), Some("ATL-RHI-0008"));
    assert!(gpu.take_errors().is_empty());
}

#[test]
fn a_whole_array_is_not_drawn_into_written_or_read() {
    let Some(gpu) = common::gpu() else { return };
    let array = layered(&gpu, (4, 4), 2, 1);
    let mipped = layered(&gpu, (4, 4), 1, 3);
    let single = common::target(&gpu, 4, 4);
    let depth = gpu
        .create_texture_layers(
            "depth",
            (4, 4),
            2,
            TextureFormat::Depth32Float,
            TextureUsage::RENDER_TARGET,
            1,
        )
        .unwrap();
    let far = depth.layer(1, 0).unwrap();
    let mut frame = gpu.begin_frame();
    let mut pass = |color: Option<(&Texture, Option<&Texture>)>, depth: Option<&Texture>| {
        let colors: Vec<ColorAttachment<'_>> = color
            .into_iter()
            .map(|(texture, resolve)| ColorAttachment {
                texture,
                load: LoadOp::Clear([0.0; 4]),
                resolve,
            })
            .collect();
        let depth = depth.map(|texture| DepthAttachment {
            texture,
            load: DepthLoad::Clear(1.0),
        });
        let desc = RenderPassDesc {
            colors: &colors,
            depth,
        };
        refused(frame.begin_pass(&gpu, &desc))
    };
    let no = Some("ATL-RHI-0009".to_owned());
    assert_eq!(pass(Some((&array, None)), None), no, "a whole array");
    assert_eq!(pass(Some((&mipped, None)), None), no, "a whole mip chain");
    assert_eq!(pass(Some((&single, Some(&array))), None), no, "a resolve");
    assert_eq!(pass(None, Some(&depth)), no, "a whole depth array");
    assert_eq!(pass(Some((&single, None)), Some(&far)), None, "one layer");
    gpu.submit(frame);
    let whole = RED.repeat(16);
    assert_eq!(refused(gpu.write_texture(&array, &whole)), no);
    let region = gpu.write_texture_region(&array, [0, 0, 4, 4], &whole, 16);
    assert_eq!(refused(region), no);
    assert_eq!(refused(gpu.read_texture(&array)), no);
    assert!(gpu.take_errors().is_empty());
}
