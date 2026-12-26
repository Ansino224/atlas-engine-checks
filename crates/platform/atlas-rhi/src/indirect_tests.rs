//! Indirect dispatch and draws (VX-1): the counts a shader wrote are the ones that run, a wrong
//! buffer, offset or range is a coded error before any GPU work, and a compute pass is timed. The
//! GPU tests run on the first adapter, or on the software one with `ATLAS_TEST_GPU=software`.

use crate::feature_tests::{gpu, target, RGBA};
use crate::{
    BindGroup, Binding, BlendMode, Buffer, BufferUsage, ComputePipeline, CullMode, Gpu, PassDesc,
    PipelineDesc, PrimitiveTopology, RenderPass, RenderPipeline, Resource,
};

fn words(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn read_words(gpu: &Gpu, buffer: &Buffer) -> Vec<u32> {
    gpu.read_buffer(buffer)
        .unwrap()
        .chunks_exact(4)
        .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect()
}

/// The arguments buffer of these tests.
fn arguments(gpu: &Gpu, values: &[u32]) -> Buffer {
    gpu.create_buffer_with(
        "arguments",
        BufferUsage::INDIRECT | BufferUsage::STORAGE | BufferUsage::COPY_SRC,
        &words(values),
    )
}

/// A compute pipeline over `buffers`, all of them writable, in group 0.
fn compute(gpu: &Gpu, source: &str, buffers: &[&Buffer]) -> (ComputePipeline, BindGroup) {
    let bindings: Vec<Binding> = (0..).zip(buffers).map(|(i, _)| storage(i)).collect();
    let layout = gpu.create_bind_layout("compute", &bindings).unwrap();
    let resources: Vec<Resource<'_>> = buffers.iter().map(|b| Resource::Buffer(b)).collect();
    let group = gpu.create_bind_group_for(&layout, &resources).unwrap();
    let shader = gpu.create_shader("compute", source).unwrap();
    let pipeline = gpu
        .create_compute_pipeline("compute", &shader, "main", &[&layout])
        .unwrap();
    (pipeline, group)
}

fn storage(binding: u32) -> Binding {
    Binding::storage(binding, false)
}

/// Marks one word per workgroup that ran.
const MARK: &str = "
@group(0) @binding(0) var<storage, read_write> ran: array<u32>;
@compute @workgroup_size(1) fn main(@builtin(workgroup_id) id: vec3<u32>) {
    ran[id.x + id.y * 4u + id.z * 12u] += 1u;
}";

/// Each instance fills one column of a target of four pixels in a row with six vertices.
const COLUMNS: &str = "
@vertex fn vs(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32)
    -> @builtin(position) vec4<f32> {
    var corners = array<u32, 6>(0u, 1u, 2u, 2u, 1u, 3u);
    let corner = corners[v];
    let x = -1.0 + 0.5 * f32(i + (corner & 1u));
    let y = -1.0 + 2.0 * f32(corner >> 1u);
    return vec4<f32>(x, y, 0.0, 1.0);
}
@fragment fn fs() -> @location(0) vec4<f32> { return vec4<f32>(1.0, 1.0, 1.0, 1.0); }
";

fn columns(gpu: &Gpu) -> RenderPipeline {
    let shader = gpu.create_shader("columns", COLUMNS).unwrap();
    gpu.create_pipeline(&PipelineDesc {
        label: "columns",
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
        samples: 1,
    })
    .unwrap()
}

/// Which of the four columns are filled after `draw`.
fn filled(
    gpu: &Gpu,
    pipeline: &RenderPipeline,
    draw: impl FnOnce(&mut RenderPass<'_>),
) -> [bool; 4] {
    let color = target(gpu, 4, 1);
    let mut frame = gpu.begin_frame();
    {
        let mut pass = frame.render_pass(&PassDesc {
            color: &color,
            clear: [0.0, 0.0, 0.0, 1.0],
            depth: None,
            resolve: None,
        });
        pass.set_pipeline(pipeline);
        draw(&mut pass);
    }
    gpu.submit(frame);
    let data = gpu.read_texture(&color).unwrap();
    [0, 4, 8, 12].map(|at| data[at] == 255)
}

#[test]
fn indirect_dispatch_runs_the_count_a_shader_wrote() {
    let Some(gpu) = gpu() else { return };
    // Words 0 to 2 are not the arguments: a dispatch that forgot the offset runs 1 workgroup.
    let args = arguments(&gpu, &[1, 1, 1, 0, 0, 0]);
    let ran = gpu.create_buffer_with(
        "ran",
        BufferUsage::STORAGE | BufferUsage::COPY_SRC,
        &words(&[0; 32]),
    );
    let (count, count_group) = compute(
        &gpu,
        "@group(0) @binding(0) var<storage, read_write> args: array<u32>;
         @compute @workgroup_size(1) fn main() { args[3] = 4u; args[4] = 3u; args[5] = 2u; }",
        &[&args],
    );
    let (mark, mark_group) = compute(&gpu, MARK, &[&ran]);
    let mut frame = gpu.begin_frame();
    {
        let mut pass = frame.compute_pass();
        pass.set_pipeline(&count);
        pass.set_bind_group(0, &count_group);
        pass.dispatch(1, 1, 1);
    }
    {
        let mut pass = frame.compute_pass();
        pass.set_pipeline(&mark);
        pass.set_bind_group(0, &mark_group);
        pass.dispatch_indirect(&args, 12).unwrap();
    }
    gpu.submit(frame);
    let ran = read_words(&gpu, &ran);
    assert_eq!(ran[..24], [1; 24], "4 x 3 x 2 workgroups, each once");
    assert_eq!(ran[24..], [0; 8], "and no more");
    assert!(gpu.take_errors().is_empty());
}

#[test]
fn a_count_over_the_limit_of_the_device_runs_nothing() {
    let Some(gpu) = gpu() else { return };
    let args = arguments(&gpu, &[u32::MAX, 1, 1]);
    let ran = gpu.create_buffer_with(
        "ran",
        BufferUsage::STORAGE | BufferUsage::COPY_SRC,
        &words(&[0; 4]),
    );
    let (mark, group) = compute(&gpu, MARK, &[&ran]);
    let mut frame = gpu.begin_frame();
    {
        let mut pass = frame.compute_pass();
        pass.set_pipeline(&mark);
        pass.set_bind_group(0, &group);
        pass.dispatch_indirect(&args, 0).unwrap();
    }
    gpu.submit(frame);
    assert_eq!(read_words(&gpu, &ran), [0; 4]);
    assert!(gpu.take_errors().is_empty());
}

#[test]
fn draw_indirect_draws_the_written_instance_count() {
    let Some(gpu) = gpu() else { return };
    let args = arguments(&gpu, &[0; 5]);
    let (write, group) = compute(
        &gpu,
        "@group(0) @binding(0) var<storage, read_write> args: array<u32>;
         @compute @workgroup_size(1) fn main() { args[1] = 6u; args[2] = 3u; }",
        &[&args],
    );
    let mut frame = gpu.begin_frame();
    {
        let mut pass = frame.compute_pass();
        pass.set_pipeline(&write);
        pass.set_bind_group(0, &group);
        pass.dispatch(1, 1, 1);
    }
    gpu.submit(frame);
    let pipeline = columns(&gpu);
    let drawn = filled(&gpu, &pipeline, |pass| {
        pass.draw_indirect(&args, 4).unwrap();
    });
    assert_eq!(drawn, [true, true, true, false]);
    assert!(gpu.take_errors().is_empty());
}

#[test]
fn draw_indexed_indirect_draws_the_written_indices_and_instances() {
    let Some(gpu) = gpu() else { return };
    // Two indices to skip, then the vertices 0, 1, 2, 2, 1 and 5, each one too high.
    let indices = gpu.create_buffer_with(
        "indices",
        BufferUsage::INDEX,
        &words(&[0, 0, 1, 2, 3, 3, 2, 6]),
    );
    let mut bytes = words(&[7]);
    bytes.extend(gpu.draw_indexed_args(2..8, -1, 0..2).unwrap());
    let args = gpu.create_buffer_with("arguments", BufferUsage::INDIRECT, &bytes);
    let pipeline = columns(&gpu);
    let drawn = filled(&gpu, &pipeline, |pass| {
        pass.set_index_buffer(&indices);
        pass.draw_indexed_indirect(&args, 4).unwrap();
    });
    assert_eq!(drawn, [true, true, false, false]);
    assert!(gpu.take_errors().is_empty());
}

/// The three indirect calls and the bytes of their arguments.
const CALLS: [(&str, u64); 3] = [("dispatch", 12), ("draw", 16), ("indexed draw", 20)];

/// What the call `what` answers for `buffer` at `offset`, in a pass with nothing bound: a call
/// that is refused must not reach the graphics library.
fn answer(gpu: &Gpu, what: &str, buffer: &Buffer, offset: u64) -> String {
    let color = target(gpu, 4, 1);
    let mut frame = gpu.begin_frame();
    let answer = if what == "dispatch" {
        frame.compute_pass().dispatch_indirect(buffer, offset)
    } else {
        let mut pass = frame.render_pass(&PassDesc {
            color: &color,
            clear: [0.0; 4],
            depth: None,
            resolve: None,
        });
        if what == "draw" {
            pass.draw_indirect(buffer, offset)
        } else {
            pass.draw_indexed_indirect(buffer, offset)
        }
    };
    gpu.submit(frame);
    assert!(gpu.take_errors().is_empty(), "refused before the library");
    answer.unwrap_err().to_string()
}

/// What all three calls answer.
fn answers(gpu: &Gpu, buffer: &Buffer, offset: u64) -> [String; 3] {
    CALLS.map(|(what, _)| answer(gpu, what, buffer, offset))
}

#[test]
fn misaligned_indirect_offset_is_atl_rhi_0014() {
    let Some(gpu) = gpu() else { return };
    let args = arguments(&gpu, &[1; 16]);
    for offset in [1, 2, 3, 6] {
        for answer in answers(&gpu, &args, offset) {
            assert!(
                answer.contains("ATL-RHI-0014") && answer.contains(&format!("offset {offset} ")),
                "{answer}"
            );
        }
    }
    assert!(args.check_indirect("draw", 8, 16).is_ok());
}

#[test]
fn indirect_range_past_the_buffer_is_atl_rhi_0014() {
    let Some(gpu) = gpu() else { return };
    let args = arguments(&gpu, &[0; 5]);
    // The last offset that fits, then one word past it.
    for (what, bytes) in CALLS {
        let last = 20 - bytes;
        assert!(args.check_indirect(what, last, bytes).is_ok(), "{what}");
        let past = answer(&gpu, what, &args, last + 4);
        assert!(
            past.contains("ATL-RHI-0014") && past.contains(what),
            "{past}"
        );
    }
    for offset in [12, 20, 24, u64::MAX - 3] {
        for answer in answers(&gpu, &args, offset) {
            assert!(
                answer.contains("ATL-RHI-0014") && answer.contains("20 bytes"),
                "{answer}"
            );
        }
    }
    // The padding of the allocation is not the caller's data.
    let short = gpu.create_buffer_with("short", BufferUsage::INDIRECT, &[0; 18]);
    assert!(answer(&gpu, "indexed draw", &short, 0).contains("ATL-RHI-0014"));
}

#[test]
fn a_buffer_without_the_indirect_usage_is_refused_by_name() {
    let Some(gpu) = gpu() else { return };
    let plain = gpu.create_buffer_with("plain", BufferUsage::STORAGE, &[0; 32]);
    for answer in answers(&gpu, &plain, 0) {
        assert!(
            answer.contains("ATL-RHI-0014") && answer.contains("BufferUsage::INDIRECT"),
            "{answer}"
        );
    }
}

#[test]
fn a_refused_call_leaves_the_pass_usable() {
    let Some(gpu) = gpu() else { return };
    let args = arguments(&gpu, &[6, 1, 0, 0]);
    let pipeline = columns(&gpu);
    let drawn = filled(&gpu, &pipeline, |pass| {
        assert!(pass.draw_indirect(&args, 4).is_err());
        pass.draw_indirect(&args, 0).unwrap();
    });
    assert_eq!(drawn, [true, false, false, false]);
    assert!(gpu.take_errors().is_empty());
}

#[test]
fn a_device_without_indirect_execution_says_so_with_a_code() {
    let Some(gpu) = gpu() else { return };
    // No desktop device lacks it, so the library refuses the usage for another reason: a mapped
    // buffer takes no other usage than the source of a copy.
    let (inner, refused) = gpu.indirect_or_plain(|usage| {
        gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("refused"),
            size: 32,
            usage: if usage.contains(wgpu::BufferUsages::INDIRECT) {
                usage | wgpu::BufferUsages::MAP_READ
            } else {
                usage | wgpu::BufferUsages::COPY_DST
            },
            mapped_at_creation: false,
        })
    });
    assert!(refused.is_some());
    let mut buffer = arguments(&gpu, &[7; 8]);
    buffer.inner = inner;
    buffer.refused = refused;
    for answer in answers(&gpu, &buffer, 0) {
        assert!(
            answer.contains("ATL-RHI-0009") && answer.contains("indirect"),
            "{answer}"
        );
    }
    // The buffer itself is a good one for its other usages.
    gpu.write_buffer(&buffer, 0, &words(&[5]));
    assert!(gpu.take_errors().is_empty());
}

#[test]
fn a_first_instance_needs_the_feature_of_the_device() {
    let Some(gpu) = gpu() else { return };
    assert_eq!(
        gpu.draw_args(2..6, 0..3).unwrap().to_vec(),
        words(&[4, 3, 2, 0])
    );
    assert_eq!(
        gpu.draw_indexed_args(2..8, -1, 0..3).unwrap().to_vec(),
        words(&[6, 3, 2, u32::MAX, 0])
    );
    let has = gpu.supports_indirect_first_instance();
    for made in [
        gpu.draw_args(0..4, 1..3).map(|a| a.to_vec()),
        gpu.draw_indexed_args(0..4, 0, 1..3).map(|a| a.to_vec()),
    ] {
        if has {
            assert!(made.is_ok());
        } else {
            let refused = made.unwrap_err().to_string();
            assert!(
                refused.contains("ATL-RHI-0009") && refused.contains("first instance 1"),
                "{refused}"
            );
        }
    }
    // Written by hand (or by a shader) nothing can refuse it: the draw is skipped, whole.
    let args = arguments(&gpu, &[6, 2, 0, 1]);
    let pipeline = columns(&gpu);
    let drawn = filled(&gpu, &pipeline, |pass| {
        pass.draw_indirect(&args, 0).unwrap();
    });
    assert_eq!(drawn, [false, has, has, false]);
    assert!(gpu.take_errors().is_empty());
}

#[test]
fn timed_compute_pass_reports_a_time() {
    let Some(gpu) = gpu() else { return };
    if !gpu.supports_timestamps() {
        eprintln!("skipping: no timestamp queries on this adapter");
        return;
    }
    let data = gpu.create_buffer_with(
        "data",
        BufferUsage::STORAGE | BufferUsage::COPY_SRC,
        &words(&[1; 4096]),
    );
    let (work, group) = compute(
        &gpu,
        "@group(0) @binding(0) var<storage, read_write> data: array<u32>;
         @compute @workgroup_size(64) fn main(@builtin(global_invocation_id) id: vec3<u32>) {
             var x = data[id.x];
             for (var i = 0u; i < 1000u; i++) { x = x * 1664525u + 1013904223u; }
             data[id.x] = x;
         }",
        &[&data],
    );
    let timer = gpu.create_timer(2).unwrap();
    let mut frame = gpu.begin_frame();
    {
        let mut pass = frame.compute_pass_timed(&timer.slot(1).unwrap());
        pass.set_pipeline(&work);
        pass.set_bind_group(0, &group);
        pass.dispatch(64, 1, 1);
    }
    {
        let _empty = frame.compute_pass_timed(&timer.slot(0).unwrap());
    }
    frame.resolve_timer(&timer, 2);
    let started = std::time::Instant::now();
    gpu.submit(frame);
    let spent = gpu.read_timer(&timer, 2).unwrap();
    let wall_ms = started.elapsed().as_secs_f64() * 1e3;
    assert!(
        spent[1] > 0.0 && spent.iter().all(|t| *t <= wall_ms + 1.0),
        "{spent:?} against {wall_ms} ms"
    );
    let expected = (0..1000).fold(1_u32, |x, _| {
        x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223)
    });
    assert_eq!(read_words(&gpu, &data), [expected; 4096]);
    assert!(gpu.take_errors().is_empty());
}
