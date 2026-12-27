//! GPU tests of samplers, textures in bind groups, multisampling, blending and compute. They run
//! on the first adapter, or on the software adapter with `ATLAS_TEST_GPU=software`; without an
//! adapter they skip with a visible message.

use crate::{
    AddressMode, BindLayout, Binding, BlendMode, BufferUsage, CullMode, FilterMode, Gpu, PassDesc,
    PipelineDesc, PrimitiveTopology, Resource, SamplerDesc, Stages, Texture, TextureFormat,
    TextureUsage,
};

pub(crate) fn gpu() -> Option<Gpu> {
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

const VERTEX: &str = "
@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    var p = array<vec2<f32>, 3>(vec2(-1.0, -1.0), vec2(3.0, -1.0), vec2(-1.0, 3.0));
    return vec4<f32>(p[i], 0.0, 1.0);
}
";

pub(crate) const RGBA: TextureFormat = TextureFormat::Rgba8Unorm;

pub(crate) fn target(gpu: &Gpu, w: u32, h: u32) -> Texture {
    gpu.create_texture(
        "target",
        w,
        h,
        RGBA,
        TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC,
    )
    .unwrap()
}

pub(crate) fn pixels(data: &[u8]) -> Vec<[u8; 4]> {
    data.chunks(4).map(|p| [p[0], p[1], p[2], p[3]]).collect()
}

fn close(a: [u8; 4], b: [u8; 4], tolerance: u8) -> bool {
    a.iter().zip(&b).all(|(x, y)| x.abs_diff(*y) <= tolerance)
}

/// Draws one full-screen triangle with `fragment` (WGSL source of an `fs` entry point) into
/// `target`, with an optional layout and group and a blend mode. Clears to `clear`.
pub(crate) fn draw(
    gpu: &Gpu,
    fragment: &str,
    layout: Option<&BindLayout>,
    group: Option<&crate::BindGroup>,
    target: &Texture,
    clear: [f64; 4],
    blend: BlendMode,
) {
    let shader = gpu
        .create_shader("test", &format!("{VERTEX}{fragment}"))
        .unwrap();
    let pipeline = gpu
        .create_pipeline(&PipelineDesc {
            label: "test",
            shader: &shader,
            vertex_entry: "vs",
            fragment_entry: "fs",
            vertex_buffers: &[],
            color_format: RGBA,
            depth_format: None,
            topology: PrimitiveTopology::TriangleList,
            cull: CullMode::None,
            uniform_buffers: 0,
            bind_layout: layout,
            blend,
            samples: 1,
        })
        .unwrap();
    let mut frame = gpu.begin_frame();
    {
        let mut pass = frame.render_pass(&PassDesc {
            color: target,
            clear,
            depth: None,
            resolve: None,
        });
        pass.set_pipeline(&pipeline);
        if let Some(group) = group {
            pass.set_bind_group(group);
        }
        pass.draw(3, 0..1);
    }
    gpu.submit(frame);
}

pub(crate) fn texture_layout(gpu: &Gpu) -> BindLayout {
    gpu.create_bind_layout("texture", &[Binding::texture(0), Binding::sampler(1)])
        .unwrap()
}

fn sampled(gpu: &Gpu, w: u32, h: u32, texels: &[[u8; 4]]) -> Texture {
    let texture = gpu
        .create_texture(
            "sampled",
            w,
            h,
            RGBA,
            TextureUsage::SAMPLED | TextureUsage::COPY_SRC,
        )
        .unwrap();
    gpu.write_texture(&texture, &texels.concat()).unwrap();
    texture
}

pub(crate) const RED: [u8; 4] = [255, 0, 0, 255];
pub(crate) const GREEN: [u8; 4] = [0, 255, 0, 255];
pub(crate) const BLUE: [u8; 4] = [0, 0, 255, 255];
const WHITE: [u8; 4] = [255, 255, 255, 255];
const BLACK: [u8; 4] = [0, 0, 0, 255];

#[test]
fn a_nearest_sampler_reads_each_texel_exactly() {
    let Some(gpu) = gpu() else { return };
    let texture = sampled(&gpu, 2, 2, &[RED, GREEN, BLUE, WHITE]);
    let sampler = gpu.create_sampler(&SamplerDesc::new(FilterMode::Nearest, AddressMode::Clamp));
    let layout = texture_layout(&gpu);
    let group = gpu
        .create_bind_group_for(
            &layout,
            &[Resource::Texture(&texture), Resource::Sampler(&sampler)],
        )
        .unwrap();
    let out = target(&gpu, 4, 4);
    let fragment = "
    @group(0) @binding(0) var t: texture_2d<f32>;
    @group(0) @binding(1) var s: sampler;
    @fragment fn fs(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
        return textureSample(t, s, p.xy / 4.0);
    }";
    draw(
        &gpu,
        fragment,
        Some(&layout),
        Some(&group),
        &out,
        [0.0; 4],
        BlendMode::Opaque,
    );
    let image = pixels(&gpu.read_texture(&out).unwrap());
    for y in 0..4_usize {
        for x in 0..4_usize {
            let want = [RED, GREEN, BLUE, WHITE][(y / 2) * 2 + x / 2];
            assert_eq!(image[y * 4 + x], want, "pixel ({x}, {y})");
        }
    }
    assert!(gpu.take_errors().is_empty());
}

#[test]
fn a_linear_sampler_blends_neighbouring_texels() {
    let Some(gpu) = gpu() else { return };
    let texture = sampled(&gpu, 2, 1, &[BLACK, WHITE]);
    let layout = texture_layout(&gpu);
    let fragment = "
    @group(0) @binding(0) var t: texture_2d<f32>;
    @group(0) @binding(1) var s: sampler;
    @fragment fn fs() -> @location(0) vec4<f32> {
        return textureSample(t, s, vec2<f32>(0.5, 0.5));
    }";
    let out = target(&gpu, 1, 1);
    let mut results = Vec::new();
    for filter in [FilterMode::Linear, FilterMode::Nearest] {
        let sampler = gpu.create_sampler(&SamplerDesc::new(filter, AddressMode::Clamp));
        let group = gpu
            .create_bind_group_for(
                &layout,
                &[Resource::Texture(&texture), Resource::Sampler(&sampler)],
            )
            .unwrap();
        draw(
            &gpu,
            fragment,
            Some(&layout),
            Some(&group),
            &out,
            [0.0; 4],
            BlendMode::Opaque,
        );
        results.push(pixels(&gpu.read_texture(&out).unwrap())[0]);
    }
    assert!(
        close(results[0], [128, 128, 128, 255], 3),
        "linear: {:?}",
        results[0]
    );
    assert!(
        results[1] == BLACK || results[1] == WHITE,
        "nearest picks one texel: {:?}",
        results[1]
    );
    assert!(gpu.take_errors().is_empty());
}

#[test]
fn address_modes_decide_what_lies_outside_the_texture() {
    let Some(gpu) = gpu() else { return };
    let texture = sampled(&gpu, 2, 1, &[RED, BLUE]);
    let layout = texture_layout(&gpu);
    // u = 1.25: clamp gives the last texel (blue), repeat wraps to 0.25 (red), mirror reflects
    // to 0.75 (blue).
    let fragment = "
    @group(0) @binding(0) var t: texture_2d<f32>;
    @group(0) @binding(1) var s: sampler;
    @fragment fn fs() -> @location(0) vec4<f32> {
        return textureSample(t, s, vec2<f32>(1.25, 0.5));
    }";
    let out = target(&gpu, 1, 1);
    let mut got = Vec::new();
    for address in [AddressMode::Clamp, AddressMode::Repeat, AddressMode::Mirror] {
        let sampler = gpu.create_sampler(&SamplerDesc::new(FilterMode::Nearest, address));
        let group = gpu
            .create_bind_group_for(
                &layout,
                &[Resource::Texture(&texture), Resource::Sampler(&sampler)],
            )
            .unwrap();
        draw(
            &gpu,
            fragment,
            Some(&layout),
            Some(&group),
            &out,
            [0.0; 4],
            BlendMode::Opaque,
        );
        got.push(pixels(&gpu.read_texture(&out).unwrap())[0]);
    }
    assert_eq!(got, vec![BLUE, RED, BLUE]);
}

#[test]
fn texture_uploads_round_trip_and_bad_ones_are_refused() {
    let Some(gpu) = gpu() else { return };
    let data: Vec<u8> = (0..5 * 3 * 4_u32).map(|i| (i * 13 % 256) as u8).collect();
    let texture = gpu
        .create_texture(
            "up",
            5,
            3,
            RGBA,
            TextureUsage::SAMPLED | TextureUsage::COPY_SRC,
        )
        .unwrap();
    gpu.write_texture(&texture, &data).unwrap();
    assert_eq!(gpu.read_texture(&texture).unwrap(), data);
    let wrong = gpu
        .write_texture(&texture, &data[1..])
        .unwrap_err()
        .to_string();
    assert!(wrong.contains("ATL-RHI-0007"), "{wrong}");
    let depth = gpu
        .create_texture(
            "d",
            4,
            4,
            TextureFormat::Depth32Float,
            TextureUsage::RENDER_TARGET,
        )
        .unwrap();
    let error = gpu.write_texture(&depth, &[0; 64]).unwrap_err().to_string();
    assert!(error.contains("ATL-RHI-0009"), "{error}");
    assert!(gpu.take_errors().is_empty());
}

#[test]
fn bad_bindings_are_refused_before_the_api_sees_them() {
    let Some(gpu) = gpu() else { return };
    let texture = sampled(&gpu, 2, 2, &[RED; 4]);
    let unsampled = gpu
        .create_texture("plain", 2, 2, RGBA, TextureUsage::RENDER_TARGET)
        .unwrap();
    let sampler = gpu.create_sampler(&SamplerDesc::new(FilterMode::Linear, AddressMode::Repeat));
    let buffer = gpu.create_buffer_with("b", BufferUsage::UNIFORM, &[0; 16]);
    let layout = texture_layout(&gpu);
    let refused = |resources: &[Resource<'_>]| {
        gpu.create_bind_group_for(&layout, resources)
            .map(|_| ())
            .unwrap_err()
            .to_string()
    };
    assert!(refused(&[Resource::Texture(&texture)]).contains("2 bindings and 1 resources"));
    assert!(
        refused(&[Resource::Buffer(&buffer), Resource::Sampler(&sampler)])
            .contains("expects Texture")
    );
    assert!(
        refused(&[Resource::Texture(&texture), Resource::Texture(&texture)])
            .contains("expects Sampler")
    );
    assert!(
        refused(&[Resource::Texture(&unsampled), Resource::Sampler(&sampler)])
            .contains("lacks the SAMPLED usage")
    );
    let twice = gpu
        .create_bind_layout("dup", &[Binding::uniform(0), Binding::texture(0)])
        .map(|_| ())
        .unwrap_err()
        .to_string();
    assert!(
        twice.contains("ATL-RHI-0008") && twice.contains("appears twice"),
        "{twice}"
    );
    assert!(gpu.take_errors().is_empty());
}

#[test]
fn alpha_and_additive_blending_combine_with_the_target() {
    let Some(gpu) = gpu() else { return };
    let half_red =
        "@fragment fn fs() -> @location(0) vec4<f32> { return vec4<f32>(1.0, 0.0, 0.0, 0.5); }";
    let out = target(&gpu, 1, 1);
    let blue = [0.0, 0.0, 1.0, 1.0];
    draw(&gpu, half_red, None, None, &out, blue, BlendMode::Opaque);
    let opaque = pixels(&gpu.read_texture(&out).unwrap())[0];
    assert!(
        close(opaque, [255, 0, 0, 128], 1),
        "opaque replaces: {opaque:?}"
    );
    draw(&gpu, half_red, None, None, &out, blue, BlendMode::Alpha);
    let alpha = pixels(&gpu.read_texture(&out).unwrap())[0];
    assert!(
        close(alpha, [128, 0, 128, 255], 2),
        "alpha blends: {alpha:?}"
    );
    draw(&gpu, half_red, None, None, &out, blue, BlendMode::Additive);
    let additive = pixels(&gpu.read_texture(&out).unwrap())[0];
    assert!(
        close(additive, [128, 0, 255, 255], 2),
        "additive adds: {additive:?}"
    );
}

/// A triangle whose edge crosses pixels diagonally: with 4 samples per pixel the edge pixels get
/// intermediate values; with one sample every pixel is fully in or out.
fn edge_pixels(gpu: &Gpu, samples: u32) -> Vec<[u8; 4]> {
    let shader = gpu
        .create_shader(
            "edge",
            "@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
                var p = array<vec2<f32>, 3>(vec2(-1.0, -1.0), vec2(1.0, -1.0), vec2(-1.0, 1.0));
                return vec4<f32>(p[i], 0.0, 1.0);
            }
            @fragment fn fs() -> @location(0) vec4<f32> { return vec4<f32>(1.0, 1.0, 1.0, 1.0); }",
        )
        .unwrap();
    let pipeline = gpu
        .create_pipeline(&PipelineDesc {
            label: "edge",
            shader: &shader,
            vertex_entry: "vs",
            fragment_entry: "fs",
            vertex_buffers: &[],
            color_format: RGBA,
            depth_format: None,
            topology: PrimitiveTopology::TriangleList,
            cull: CullMode::None,
            uniform_buffers: 0,
            bind_layout: None,
            blend: BlendMode::Opaque,
            samples,
        })
        .unwrap();
    let resolved = target(gpu, 16, 16);
    let mut frame = gpu.begin_frame();
    if samples == 1 {
        let mut pass = frame.render_pass(&PassDesc {
            color: &resolved,
            clear: [0.0, 0.0, 0.0, 1.0],
            depth: None,
            resolve: None,
        });
        pass.set_pipeline(&pipeline);
        pass.draw(3, 0..1);
    } else {
        let multisampled = gpu
            .create_texture_ms("ms", 16, 16, RGBA, TextureUsage::RENDER_TARGET, samples)
            .unwrap();
        let mut pass = frame.render_pass(&PassDesc {
            color: &multisampled,
            clear: [0.0, 0.0, 0.0, 1.0],
            depth: None,
            resolve: Some(&resolved),
        });
        pass.set_pipeline(&pipeline);
        pass.draw(3, 0..1);
    }
    gpu.submit(frame);
    assert!(gpu.take_errors().is_empty());
    pixels(&gpu.read_texture(&resolved).unwrap())
}

#[test]
fn multisampling_smooths_edges_and_a_single_sample_does_not() {
    let Some(gpu) = gpu() else { return };
    let partial = |image: &[[u8; 4]]| image.iter().filter(|p| p[0] > 10 && p[0] < 245).count();
    let single = edge_pixels(&gpu, 1);
    assert_eq!(partial(&single), 0, "one sample: every pixel is in or out");
    let four = edge_pixels(&gpu, 4);
    assert!(
        partial(&four) >= 10,
        "four samples: the diagonal edge crosses at least 10 pixels with partial coverage, got {}",
        partial(&four)
    );
    // The triangle covers the lower-left half: deep inside it the colour is full, deep outside it
    // is the clear colour (rows run from the top).
    assert_eq!(four[13 * 16 + 2], [255, 255, 255, 255]);
    assert_eq!(four[2 * 16 + 14], [0, 0, 0, 255]);
}

#[test]
fn multisampled_textures_have_rules() {
    let Some(gpu) = gpu() else { return };
    let ms = gpu
        .create_texture_ms("ms", 8, 8, RGBA, TextureUsage::RENDER_TARGET, 4)
        .unwrap();
    assert_eq!(ms.sample_count(), 4);
    assert_eq!(target(&gpu, 8, 8).sample_count(), 1);
    // Counts that are not 1, 2, 4 or 8 are refused everywhere; 2 and 8 where the format has them.
    for samples in [0, 3, 16] {
        let refused = gpu
            .create_texture_ms("odd", 8, 8, RGBA, TextureUsage::RENDER_TARGET, samples)
            .map(|_| ())
            .unwrap_err()
            .to_string();
        assert!(refused.contains("ATL-RHI-0009"), "{samples}: {refused}");
    }
    for samples in [2, 8] {
        let offered = gpu.capabilities().format(RGBA).supports_samples(samples);
        let made = gpu.create_texture_ms("n", 8, 8, RGBA, TextureUsage::RENDER_TARGET, samples);
        assert_eq!(made.is_ok(), offered, "{samples} samples");
        if let Ok(texture) = made {
            assert_eq!(texture.sample_count(), samples);
        }
    }
    let caps = crate::Capabilities::software_baseline().format(RGBA);
    assert!(caps.supports_samples(1) && caps.supports_samples(4));
    assert!(!caps.supports_samples(2) && !caps.supports_samples(8) && !caps.supports_samples(3));
    let sampled = gpu
        .create_texture_ms("s", 8, 8, RGBA, TextureUsage::SAMPLED, 4)
        .map(|_| ())
        .unwrap_err()
        .to_string();
    assert!(sampled.contains("cannot be sampled"), "{sampled}");
    let error = gpu.write_texture(&ms, &[0; 256]).unwrap_err().to_string();
    assert!(error.contains("ATL-RHI-0009"), "{error}");
}

const DOUBLE: &str = "
struct Params { count: u32, add: u32 };
@group(0) @binding(0) var<storage, read_write> data: array<u32>;
@group(0) @binding(1) var<uniform> params: Params;
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x < params.count) {
        data[id.x] = data[id.x] * 2u + params.add;
    }
}";

#[test]
fn a_compute_shader_transforms_a_storage_buffer() {
    let Some(gpu) = gpu() else { return };
    let count = 1000_u32;
    let input: Vec<u8> = (0..count).flat_map(u32::to_ne_bytes).collect();
    let data = gpu.create_buffer_with("data", BufferUsage::STORAGE | BufferUsage::COPY_SRC, &input);
    let params = gpu.create_buffer_with(
        "params",
        BufferUsage::UNIFORM,
        &[count.to_ne_bytes(), 7_u32.to_ne_bytes()].concat(),
    );
    let layout = gpu
        .create_bind_layout(
            "compute",
            &[
                Binding::storage(0, false),
                Binding::uniform(1).seen_by(Stages::COMPUTE),
            ],
        )
        .unwrap();
    let group = gpu
        .create_bind_group_for(
            &layout,
            &[Resource::Buffer(&data), Resource::Buffer(&params)],
        )
        .unwrap();
    let shader = gpu.create_shader("double", DOUBLE).unwrap();
    let pipeline = gpu
        .create_compute_pipeline("double", &shader, "main", &[&layout])
        .unwrap();
    // Two passes in one submission: the second sees the result of the first.
    let mut frame = gpu.begin_frame();
    for _ in 0..2 {
        let mut pass = frame.compute_pass();
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group);
        pass.dispatch(count.div_ceil(64), 1, 1);
    }
    gpu.submit(frame);
    let out = gpu.read_buffer(&data).unwrap();
    for i in 0..count {
        let at = (i * 4) as usize;
        let got = u32::from_ne_bytes([out[at], out[at + 1], out[at + 2], out[at + 3]]);
        assert_eq!(got, (i * 2 + 7) * 2 + 7, "element {i}");
    }
    assert!(gpu.take_errors().is_empty());
}

#[test]
fn a_compute_pipeline_with_a_missing_entry_point_is_refused() {
    let Some(gpu) = gpu() else { return };
    let layout = gpu
        .create_bind_layout(
            "compute",
            &[
                Binding::storage(0, false),
                Binding::uniform(1).seen_by(Stages::COMPUTE),
            ],
        )
        .unwrap();
    let shader = gpu.create_shader("double", DOUBLE).unwrap();
    let error = gpu
        .create_compute_pipeline("double", &shader, "nope", &[&layout])
        .map(|_| ())
        .unwrap_err()
        .to_string();
    assert!(error.contains("ATL-RHI-0011"), "{error}");
}

#[test]
fn a_read_only_storage_binding_matches_a_read_only_shader_variable() {
    let Some(gpu) = gpu() else { return };
    let input: Vec<u8> = (0..64_u32).flat_map(u32::to_ne_bytes).collect();
    let source = gpu.create_buffer_with("in", BufferUsage::STORAGE, &input);
    let sink = gpu.create_buffer_with(
        "out",
        BufferUsage::STORAGE | BufferUsage::COPY_SRC,
        &[0; 256],
    );
    let layout = gpu
        .create_bind_layout(
            "io",
            &[Binding::storage(0, true), Binding::storage(1, false)],
        )
        .unwrap();
    let group = gpu
        .create_bind_group_for(
            &layout,
            &[Resource::Buffer(&source), Resource::Buffer(&sink)],
        )
        .unwrap();
    let shader = gpu
        .create_shader(
            "copy",
            "@group(0) @binding(0) var<storage, read> source: array<u32>;
             @group(0) @binding(1) var<storage, read_write> sink: array<u32>;
             @compute @workgroup_size(64) fn main(@builtin(global_invocation_id) id: vec3<u32>) {
                 sink[id.x] = source[id.x] + 1u;
             }",
        )
        .unwrap();
    let pipeline = gpu
        .create_compute_pipeline("copy", &shader, "main", &[&layout])
        .unwrap();
    let mut frame = gpu.begin_frame();
    {
        let mut pass = frame.compute_pass();
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group);
        pass.dispatch(1, 1, 1);
    }
    gpu.submit(frame);
    let out = gpu.read_buffer(&sink).unwrap();
    assert_eq!(u32::from_ne_bytes([out[40], out[41], out[42], out[43]]), 11);
    assert!(gpu.take_errors().is_empty());
}

#[test]
fn a_region_upload_changes_only_its_rectangle_and_reads_the_source_in_place() {
    let Some(gpu) = gpu() else { return };
    let texture = sampled(&gpu, 4, 4, &[BLACK; 16]);
    // A 6 x 4 source image (stride 24); the region (1, 1) 2 x 2 is read from where it lies.
    let mut source = vec![0_u8; 6 * 4 * 4];
    for y in 1..3_usize {
        for x in 1..3_usize {
            source[(y * 6 + x) * 4..(y * 6 + x) * 4 + 4].copy_from_slice(&RED);
        }
    }
    gpu.write_texture_region(&texture, [1, 1, 2, 2], &source, 24)
        .unwrap();
    let image = pixels(&gpu.read_texture(&texture).unwrap());
    for y in 0..4_usize {
        for x in 0..4_usize {
            let want = if (1..3).contains(&x) && (1..3).contains(&y) {
                RED
            } else {
                BLACK
            };
            assert_eq!(image[y * 4 + x], want, "pixel ({x}, {y})");
        }
    }
    assert!(gpu.take_errors().is_empty());
}

#[test]
fn a_region_outside_the_texture_or_beyond_the_data_is_refused() {
    let Some(gpu) = gpu() else { return };
    let texture = sampled(&gpu, 4, 4, &[BLACK; 16]);
    let data = vec![0_u8; 64];
    for region in [[3, 0, 2, 1], [0, 3, 1, 2], [0, 0, 0, 1], [0, 0, 1, 0]] {
        assert!(
            gpu.write_texture_region(&texture, region, &data, 16)
                .is_err(),
            "{region:?}"
        );
    }
    assert!(gpu
        .write_texture_region(&texture, [0, 0, 4, 4], &data[..60], 16)
        .is_err());
    assert!(gpu
        .write_texture_region(&texture, [0, 0, 4, 4], &data, 8)
        .is_err());
}

#[test]
fn the_vertex_stage_reads_a_storage_buffer_where_the_record_says_so() {
    let Some(mut gpu) = gpu() else { return };
    if !gpu.capabilities().features.vertex_storage {
        eprintln!("skipping: the vertex stage of this device reads no storage buffer");
        return;
    }
    let layout = gpu
        .create_bind_layout(
            "corners",
            &[Binding {
                stages: Stages::VERTEX,
                ..Binding::storage(0, true)
            }],
        )
        .unwrap();
    let shader = gpu
        .create_shader(
            "corners",
            "@group(0) @binding(0) var<storage, read> corners: array<vec4<f32>>;
@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    return corners[i];
}
@fragment fn fs() -> @location(0) vec4<f32> { return vec4<f32>(1.0, 0.0, 0.0, 1.0); }",
        )
        .unwrap();
    let pipeline = gpu
        .create_pipeline(&PipelineDesc {
            label: "corners",
            shader: &shader,
            vertex_entry: "vs",
            fragment_entry: "fs",
            vertex_buffers: &[],
            color_format: RGBA,
            depth_format: None,
            topology: PrimitiveTopology::TriangleList,
            cull: CullMode::None,
            uniform_buffers: 0,
            bind_layout: Some(&layout),
            blend: BlendMode::Opaque,
            samples: 1,
        })
        .unwrap();
    let corners: [f32; 12] = [
        -1.0, -1.0, 0.0, 1.0, 3.0, -1.0, 0.0, 1.0, -1.0, 3.0, 0.0, 1.0,
    ];
    let corners: Vec<u8> = corners.iter().flat_map(|v| v.to_ne_bytes()).collect();
    let buffer = gpu.create_buffer_with("corners", BufferUsage::STORAGE, &corners);
    let group = gpu
        .create_bind_group_for(&layout, &[Resource::Buffer(&buffer)])
        .unwrap();
    let target = target(&gpu, 4, 4);
    let mut frame = gpu.begin_frame();
    {
        let mut pass = frame.render_pass(&PassDesc {
            color: &target,
            clear: [0.0, 0.0, 0.0, 1.0],
            resolve: None,
            depth: None,
        });
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(&group);
        pass.draw(3, 0..1);
    }
    gpu.submit(frame);
    assert!(gpu.take_errors().is_empty());
    let image = pixels(&gpu.read_texture(&target).unwrap());
    assert!(image.iter().all(|p| *p == RED));
    let baseline = crate::Capabilities::software_baseline();
    assert!(!baseline.features.vertex_storage);
    gpu.inject_no_vertex_storage();
    assert!(!gpu.capabilities().features.vertex_storage);
    assert!(!gpu.for_worker().capabilities().features.vertex_storage);
}
