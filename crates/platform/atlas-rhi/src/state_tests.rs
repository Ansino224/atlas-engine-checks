//! Render state as data (GI-1) and the capability record it reads (GI-0): depth compare and
//! write per pipeline, load operations and the depth clear value, several colour targets each
//! with its own blend, depth-only passes, depth sampling with a comparison sampler, and the
//! refusals. GPU tests skip with a message without an adapter.

use crate::{
    BindLayout, Binding, BlendMode, Capabilities, ColorAttachment, ColorTarget, Compare, CullMode,
    DepthAttachment, DepthLoad, DepthMode, DepthState, Gpu, LoadOp, PipelineDesc, PipelineState,
    PrimitiveTopology, RenderPassDesc, RenderPipeline, Resource, Texture, TextureFormat,
    TextureUsage,
};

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

const RGBA: TextureFormat = TextureFormat::Rgba8Unorm;
const DEPTH: TextureFormat = TextureFormat::Depth32Float;
const SIZE: u32 = 4;

/// A full-screen triangle at depth `z` whose fragment returns `body`.
fn source(z: &str, outputs: &str, body: &str) -> String {
    format!(
        "@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {{
    var p = array<vec2<f32>, 3>(vec2(-1.0, -1.0), vec2(3.0, -1.0), vec2(-1.0, 3.0));
    return vec4<f32>(p[i], {z}, 1.0);
}}
@fragment fn fs() {outputs} {{ {body} }}"
    )
}

fn desc(shader: &crate::Shader, depth: Option<TextureFormat>) -> PipelineDesc<'_> {
    PipelineDesc {
        label: "state",
        shader,
        vertex_entry: "vs",
        fragment_entry: "fs",
        vertex_buffers: &[],
        color_format: RGBA,
        depth_format: depth,
        topology: PrimitiveTopology::TriangleList,
        cull: CullMode::None,
        uniform_buffers: 0,
        bind_layout: None,
        blend: BlendMode::Opaque,
        samples: 1,
    }
}

/// A pipeline drawing a full-screen triangle at `z` in `colour` with `depth`.
fn flat(gpu: &Gpu, z: &str, colour: &str, depth: DepthState) -> RenderPipeline {
    let body = format!("return vec4<f32>({colour}, 1.0);");
    let shader = gpu
        .create_shader("state", &source(z, "-> @location(0) vec4<f32>", &body))
        .unwrap();
    gpu.create_pipeline_with(
        &desc(&shader, Some(DEPTH)),
        &PipelineState {
            depth,
            targets: None,
        },
    )
    .unwrap()
}

fn colour_target(gpu: &Gpu) -> Texture {
    gpu.create_texture(
        "colour",
        SIZE,
        SIZE,
        RGBA,
        TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC,
    )
    .unwrap()
}

fn depth_target(gpu: &Gpu, usage: TextureUsage) -> Texture {
    gpu.create_texture("depth", SIZE, SIZE, DEPTH, usage)
        .unwrap()
}

fn centre(gpu: &Gpu, texture: &Texture) -> [u8; 4] {
    let data = gpu.read_texture(texture).unwrap();
    let at = ((SIZE / 2) * SIZE + SIZE / 2) as usize * 4;
    [data[at], data[at + 1], data[at + 2], data[at + 3]]
}

/// Draws `pipelines` in order into one pass whose depth is cleared to `clear`; the centre pixel.
fn draw_all(gpu: &Gpu, clear: f32, pipelines: &[&RenderPipeline]) -> [u8; 4] {
    let colour = colour_target(gpu);
    let depth = depth_target(gpu, TextureUsage::RENDER_TARGET);
    let mut frame = gpu.begin_frame();
    {
        let colors = [ColorAttachment {
            texture: &colour,
            load: LoadOp::Clear([0.0; 4]),
            resolve: None,
        }];
        let mut pass = frame
            .begin_pass(
                gpu,
                &RenderPassDesc {
                    colors: &colors,
                    depth: Some(DepthAttachment {
                        texture: &depth,
                        load: DepthLoad::Clear(clear),
                    }),
                },
            )
            .unwrap();
        for pipeline in pipelines {
            pass.set_pipeline(pipeline);
            pass.draw(3, 0..1);
        }
    }
    gpu.submit(frame);
    centre(gpu, &colour)
}

const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

#[test]
fn depth_state_per_pipeline_compare_and_write() {
    let Some(gpu) = gpu() else { return };
    // Reverse-Z: the larger depth is nearer, the depth is cleared to 0.
    let near = |colour, mode: DepthMode| flat(&gpu, "0.9", colour, mode.reversed());
    let far = |colour, mode: DepthMode| flat(&gpu, "0.5", colour, mode.reversed());
    let (near_blue, far_red) = (
        near("0.0, 0.0, 1.0", DepthMode::Write),
        far("1.0, 0.0, 0.0", DepthMode::Write),
    );
    assert_eq!(draw_all(&gpu, 0.0, &[&near_blue, &far_red]), BLUE);
    assert_eq!(draw_all(&gpu, 0.0, &[&far_red, &near_blue]), BLUE);
    // Test only: the near one left the depth alone, so the far one drawn after still shows.
    let near_read = near("0.0, 0.0, 1.0", DepthMode::Read);
    assert_eq!(draw_all(&gpu, 0.0, &[&near_read, &far_red]), RED);
    // The same pipelines under the conventional clear of 1.0 never pass `GreaterEqual`.
    assert_eq!(draw_all(&gpu, 1.0, &[&near_blue]), [0, 0, 0, 0]);
    // The compare is the pipeline's own: `Greater` refuses an equal depth, `GreaterEqual` passes.
    let state = |compare| DepthState {
        compare,
        write: true,
        bias: crate::DepthBias::default(),
    };
    let equal_blue = flat(&gpu, "0.5", "0.0, 0.0, 1.0", state(Compare::Greater));
    let equal_blue_ge = flat(&gpu, "0.5", "0.0, 0.0, 1.0", state(Compare::GreaterEqual));
    assert_eq!(draw_all(&gpu, 0.0, &[&far_red, &equal_blue]), RED);
    assert_eq!(draw_all(&gpu, 0.0, &[&far_red, &equal_blue_ge]), BLUE);
    // The conventional state still works as before.
    let forward = flat(&gpu, "0.5", "1.0, 0.0, 0.0", DepthMode::Write.forward());
    assert_eq!(draw_all(&gpu, 1.0, &[&forward]), RED);
    assert!(gpu.take_errors().is_empty());
}

#[test]
fn several_colour_targets_each_blend_with_their_own_mode_and_load_keeps_contents() {
    let Some(gpu) = gpu() else { return };
    let shader = gpu
        .create_shader(
            "targets",
            &source(
                "0.5",
                "-> Out",
                "var o: Out; o.a = vec4<f32>(1.0, 0.0, 0.0, 0.5); o.b = o.a; return o;",
            )
            .replace(
                "@fragment",
                "struct Out { @location(0) a: vec4<f32>, @location(1) b: vec4<f32> };\n@fragment",
            ),
        )
        .unwrap();
    let targets = [
        ColorTarget {
            format: RGBA,
            blend: BlendMode::Opaque,
        },
        ColorTarget {
            format: RGBA,
            blend: BlendMode::Alpha,
        },
    ];
    let pipeline = gpu
        .create_pipeline_with(
            &desc(&shader, None),
            &PipelineState {
                depth: DepthMode::Off.reversed(),
                targets: Some(&targets),
            },
        )
        .unwrap();
    let (a, b) = (colour_target(&gpu), colour_target(&gpu));
    let mut frame = gpu.begin_frame();
    // A first pass clears `b` to blue; the second loads it and blends over it.
    {
        let colors = [ColorAttachment {
            texture: &b,
            load: LoadOp::Clear([0.0, 0.0, 1.0, 1.0]),
            resolve: None,
        }];
        let _pass = frame
            .begin_pass(
                &gpu,
                &RenderPassDesc {
                    colors: &colors,
                    depth: None,
                },
            )
            .unwrap();
    }
    {
        let colors = [
            ColorAttachment {
                texture: &a,
                load: LoadOp::Clear([0.0, 1.0, 0.0, 1.0]),
                resolve: None,
            },
            ColorAttachment {
                texture: &b,
                load: LoadOp::Load,
                resolve: None,
            },
        ];
        let mut pass = frame
            .begin_pass(
                &gpu,
                &RenderPassDesc {
                    colors: &colors,
                    depth: None,
                },
            )
            .unwrap();
        pass.set_pipeline(&pipeline);
        pass.draw(3, 0..1);
    }
    gpu.submit(frame);
    // Opaque replaces; alpha mixes half red over the blue that the load kept.
    let opaque = centre(&gpu, &a);
    assert_eq!(&opaque[..3], &[255, 0, 0]);
    let blended = centre(&gpu, &b);
    assert!(
        blended[0].abs_diff(128) <= 1 && blended[1] == 0,
        "{blended:?}"
    );
    assert!(blended[2].abs_diff(127) <= 1, "{blended:?}");
    assert!(gpu.take_errors().is_empty());
}

#[test]
fn a_depth_only_pass_is_sampled_and_compared_in_a_later_pass() {
    let Some(gpu) = gpu() else { return };
    let depth = depth_target(&gpu, TextureUsage::RENDER_TARGET | TextureUsage::SAMPLED);
    let writer = gpu
        .create_shader("depth only", &source("0.25", "", ""))
        .unwrap();
    let write = gpu
        .create_pipeline_with(
            &desc(&writer, Some(DEPTH)),
            &PipelineState {
                depth: DepthMode::Write.reversed(),
                targets: Some(&[]),
            },
        )
        .unwrap();
    let layout: BindLayout = gpu
        .create_bind_layout(
            "depth read",
            &[Binding::depth_texture(0), Binding::comparison_sampler(1)],
        )
        .unwrap();
    let reader = gpu
        .create_shader(
            "depth read",
            &source(
                "0.5",
                "-> @location(0) vec4<f32>",
                "let d = textureLoad(depth, vec2<i32>(1, 1), 0);
                 let lit = textureSampleCompare(depth, compare, vec2<f32>(0.5, 0.5), 0.5);
                 return vec4<f32>(d, lit, 0.0, 1.0);",
            )
            .replace(
                "@fragment",
                "@group(0) @binding(0) var depth: texture_depth_2d;\n\
                 @group(0) @binding(1) var compare: sampler_comparison;\n@fragment",
            ),
        )
        .unwrap();
    let read = gpu
        .create_pipeline_with(
            &PipelineDesc {
                bind_layout: Some(&layout),
                ..desc(&reader, None)
            },
            &PipelineState {
                depth: DepthMode::Off.reversed(),
                targets: None,
            },
        )
        .unwrap();
    // The reference 0.5 is greater than the stored 0.25: the comparison passes everywhere.
    let sampler = gpu.create_comparison_sampler(Compare::Greater);
    let group = gpu
        .create_bind_group_for(
            &layout,
            &[Resource::Texture(&depth), Resource::Sampler(&sampler)],
        )
        .unwrap();
    let colour = colour_target(&gpu);
    let mut frame = gpu.begin_frame();
    {
        let mut pass = frame
            .begin_pass(
                &gpu,
                &RenderPassDesc {
                    colors: &[],
                    depth: Some(DepthAttachment {
                        texture: &depth,
                        load: DepthLoad::Clear(0.0),
                    }),
                },
            )
            .unwrap();
        pass.set_pipeline(&write);
        pass.draw(3, 0..1);
    }
    {
        let colors = [ColorAttachment {
            texture: &colour,
            load: LoadOp::Clear([0.0; 4]),
            resolve: None,
        }];
        let mut pass = frame
            .begin_pass(
                &gpu,
                &RenderPassDesc {
                    colors: &colors,
                    depth: None,
                },
            )
            .unwrap();
        pass.set_pipeline(&read);
        pass.set_bind_group(&group);
        pass.draw(3, 0..1);
    }
    gpu.submit(frame);
    let [d, lit, _, _] = centre(&gpu, &colour);
    assert!(d.abs_diff(64) <= 1, "depth read back {d}");
    assert_eq!(lit, 255, "the comparison passes");
    assert!(gpu.take_errors().is_empty());
}

#[test]
fn the_capability_record_is_what_the_device_was_created_with() {
    let baseline = Capabilities::software_baseline();
    assert_eq!(baseline.limits.max_color_attachments, 8);
    assert_eq!(baseline.formats.len(), TextureFormat::ALL.len());
    assert!(baseline.format(DEPTH).depth && !baseline.format(DEPTH).blendable);
    assert!(baseline.format(RGBA).blendable && !baseline.format(RGBA).depth);
    let Some(gpu) = gpu() else { return };
    let caps = gpu.capabilities();
    assert_eq!(&caps.adapter, gpu.adapter_info());
    assert_eq!(caps.limits.max_texture_side, gpu.max_texture_side());
    assert!(caps.limits.max_color_attachments >= 8);
    assert_eq!(caps.features.timestamps, gpu.supports_timestamps());
    for format in TextureFormat::ALL {
        let f = caps.format(format);
        assert!(f.render_target && f.sampled, "{format:?}");
        assert_eq!(f.depth, format.is_depth(), "{format:?}");
    }
    assert!(caps.format(RGBA).blendable && caps.format(RGBA).filterable);
    assert!(caps.format(TextureFormat::Rgba16Float).blendable);
    assert!(!caps.format(DEPTH).blendable);
}

#[test]
fn render_state_the_device_cannot_do_is_refused_with_a_code() {
    let Some(gpu) = gpu() else { return };
    let shader = gpu
        .create_shader(
            "refused",
            &source("0.5", "-> @location(0) vec4<f32>", "return vec4<f32>(1.0);"),
        )
        .unwrap();
    let most = gpu.capabilities().limits.max_color_attachments as usize;
    let many = vec![
        ColorTarget {
            format: RGBA,
            blend: BlendMode::Opaque,
        };
        most + 1
    ];
    let state = |targets| PipelineState {
        depth: DepthMode::Write.reversed(),
        targets: Some(targets),
    };
    let error = gpu
        .create_pipeline_with(&desc(&shader, None), &state(&many))
        .err()
        .map(|e| e.to_string())
        .unwrap();
    assert!(
        error.contains("ATL-RHI-0009") && error.contains("colour targets"),
        "{error}"
    );
    let into_depth = [ColorTarget {
        format: DEPTH,
        blend: BlendMode::Alpha,
    }];
    let error = gpu
        .create_pipeline_with(&desc(&shader, None), &state(&into_depth))
        .err()
        .map(|e| e.to_string())
        .unwrap();
    assert!(error.contains("ATL-RHI-0009"), "{error}");
    let not_depth = gpu
        .create_pipeline_with(&desc(&shader, Some(RGBA)), &state(&many[..1]))
        .err()
        .map(|e| e.to_string())
        .unwrap();
    assert!(not_depth.contains("as a depth format"), "{not_depth}");

    let depth = depth_target(&gpu, TextureUsage::RENDER_TARGET | TextureUsage::SAMPLED);
    let colour = colour_target(&gpu);
    let mut frame = gpu.begin_frame();
    let colors = [ColorAttachment {
        texture: &depth,
        load: LoadOp::Load,
        resolve: None,
    }];
    let wrong = frame
        .begin_pass(
            &gpu,
            &RenderPassDesc {
                colors: &colors,
                depth: None,
            },
        )
        .err()
        .map(|e| e.to_string())
        .unwrap();
    assert!(wrong.contains("as a colour target"), "{wrong}");
    let wrong = frame
        .begin_pass(
            &gpu,
            &RenderPassDesc {
                colors: &[],
                depth: Some(DepthAttachment {
                    texture: &colour,
                    load: DepthLoad::Load,
                }),
            },
        )
        .err()
        .map(|e| e.to_string())
        .unwrap();
    assert!(wrong.contains("as the depth target"), "{wrong}");
}

#[test]
fn a_depth_texture_and_a_comparison_sampler_fit_only_their_own_bindings() {
    let Some(gpu) = gpu() else { return };
    let depth = depth_target(&gpu, TextureUsage::RENDER_TARGET | TextureUsage::SAMPLED);
    // A depth texture is not a float texture, and a comparison sampler is not a plain one.
    let plain = gpu
        .create_bind_layout("plain", &[Binding::texture(0), Binding::sampler(1)])
        .unwrap();
    let compare = gpu.create_comparison_sampler(Compare::Less);
    let filtering = gpu.create_sampler(&crate::SamplerDesc::new(
        crate::FilterMode::Linear,
        crate::AddressMode::Clamp,
    ));
    let sampled = gpu
        .create_texture("sampled", SIZE, SIZE, RGBA, TextureUsage::SAMPLED)
        .unwrap();
    assert!(gpu
        .create_bind_group_for(
            &plain,
            &[Resource::Texture(&sampled), Resource::Sampler(&filtering)]
        )
        .is_ok());
    for resources in [
        [Resource::Texture(&depth), Resource::Sampler(&filtering)],
        [Resource::Texture(&sampled), Resource::Sampler(&compare)],
    ] {
        let error = gpu
            .create_bind_group_for(&plain, &resources)
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default();
        assert!(error.contains("ATL-RHI-0008"), "{error}");
    }
}

#[test]
fn set_viewport_draws_into_one_tile_only() {
    let Some(gpu) = gpu() else { return };
    let colour = colour_target(&gpu);
    let shader = gpu
        .create_shader(
            "viewport",
            &source(
                "0.5",
                "-> @location(0) vec4<f32>",
                "return vec4<f32>(1.0, 0.0, 0.0, 1.0);",
            ),
        )
        .unwrap();
    let red = gpu
        .create_pipeline_with(
            &desc(&shader, None),
            &PipelineState {
                depth: DepthMode::Off.reversed(),
                targets: None,
            },
        )
        .unwrap();
    let mut frame = gpu.begin_frame();
    {
        let colors = [ColorAttachment {
            texture: &colour,
            load: LoadOp::Clear([0.0; 4]),
            resolve: None,
        }];
        let mut pass = frame
            .begin_pass(
                &gpu,
                &RenderPassDesc {
                    colors: &colors,
                    depth: None,
                },
            )
            .unwrap();
        pass.set_pipeline(&red);
        // The top-right tile of a 2x2 split: a full-screen triangle fills that tile only.
        pass.set_viewport(SIZE / 2, 0, SIZE / 2, SIZE / 2);
        pass.draw(3, 0..1);
    }
    gpu.submit(frame);
    assert!(gpu.take_errors().is_empty());
    let data = gpu.read_texture(&colour).unwrap();
    for y in 0..SIZE {
        for x in 0..SIZE {
            let at = ((y * SIZE + x) * 4) as usize;
            let inside = x >= SIZE / 2 && y < SIZE / 2;
            let expected: [u8; 4] = if inside { RED } else { [0; 4] };
            assert_eq!(data[at..at + 4], expected, "pixel {x}, {y}");
        }
    }
}

#[test]
fn a_pipeline_gives_the_shader_its_constants() {
    let Some(gpu) = gpu() else { return };
    let text = source(
        "0.5",
        "-> @location(0) vec4<f32>",
        "if (chosen_red) { return vec4<f32>(1.0, 0.0, 0.0, 1.0); } return vec4<f32>(0.0, 0.0, f32(chosen_blue) / 3.0, 1.0);",
    );
    let text =
        format!("override chosen_red: bool = true;\noverride chosen_blue: u32 = 0u;\n{text}");
    let shader = gpu.create_shader("state", &text).unwrap();
    let state = PipelineState {
        depth: DepthMode::Write.forward(),
        targets: None,
    };
    let make = |constants: &[(&str, f64)]| {
        gpu.create_pipeline_with_constants(&desc(&shader, Some(DEPTH)), &state, constants)
    };
    let drawn = |constants: &[(&str, f64)]| draw_all(&gpu, 1.0, &[&make(constants).unwrap()]);
    assert_eq!(drawn(&[]), RED, "the shader's own values");
    let blue = [("chosen_red", 0.0), ("chosen_blue", 3.0)];
    assert_eq!(drawn(&blue), BLUE);
    assert!(gpu.take_errors().is_empty());
    // A name the shader does not declare is refused, not passed over.
    let error = make(&[("chosen_green", 1.0)]).map(|_| ()).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-RHI-0011");
}
