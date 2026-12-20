//! A device that refuses a pipeline (runtime robustness RR-11): a pass a frame can do without is
//! off with one warning and the rest of the frame is drawn; the lit meshes are the error of the
//! renderer. Rendering tests need a GPU adapter and skip with a message without one.

use atlas_math::Vec3;
use atlas_rhi::{Gpu, TextureFormat, TextureUsage};

use crate::lights_tests::sky;
use crate::skin_tests::{bend, cylinder};
use crate::tests::{camera_at, front_light, gpu, item, pixel, CLEAR, SIZE};
use crate::{
    CameraStack, ContactShadow, Grid, MeshData, Outline, Renderer, ResolvedAa, SkinPath, SunShadow,
    ViewRect, ViewSize, ViewTexture,
};

const FORMAT: TextureFormat = TextureFormat::Rgba8Unorm;

/// Every pass after the scene but the bare scale, which runs only without the two others.
const EVERYTHING: ResolvedAa = ResolvedAa {
    samples: 4,
    fxaa: true,
    sharpen: 0.5,
    scale: 0.5,
    tone_map_pass: true,
};

const SCALED: ResolvedAa = ResolvedAa {
    scale: 0.5,
    ..ResolvedAa::OFF
};

fn target(gpu: &Gpu) -> atlas_rhi::Texture {
    let usage = TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC;
    gpu.create_texture("target", SIZE, SIZE, FORMAT, usage)
        .unwrap()
}

/// A renderer with a cube, a floor, the sun's shadows, the contact shadows and a sky.
fn renderer(gpu: &Gpu, aa: ResolvedAa) -> Renderer {
    let mut r = Renderer::with_aa(gpu, FORMAT, aa).unwrap();
    r.add_mesh(gpu, &MeshData::cuboid([0.5; 3])).unwrap();
    r.add_mesh(gpu, &MeshData::cuboid([3.0, 0.05, 3.0]))
        .unwrap();
    r.set_sun_shadow(Some(SunShadow::default()));
    r.set_contact_shadow(Some(ContactShadow::default()));
    r.set_lighting(Some(sky()));
    r
}

/// A frame of every pass; its pixels.
fn frame(gpu: &Gpu, r: &mut Renderer) -> Vec<u8> {
    let target = target(gpu);
    let cube = item(0, Vec3::ZERO, [1.0, 0.0, 0.0, 1.0]);
    let floor = item(1, Vec3::new(0.0, -0.55, 0.0), [0.5, 0.5, 0.5, 1.0]);
    r.set_grid(Grid::new(5.0));
    let (left, right) = (Vec3::new(-2.0, 1.5, 0.0), Vec3::new(2.0, 1.5, 0.0));
    r.debug_line(left, right, [1.0; 4]);
    r.overlay_triangle(left, right, Vec3::new(0.0, 1.8, 0.0), [0.0, 1.0, 0.0, 1.0]);
    r.outline(Outline {
        mesh: 0,
        matrix: cube.matrix,
        color: [1.0, 1.0, 0.0],
        width: 2.0,
    })
    .unwrap();
    let camera = camera_at(Vec3::new(0.0, 0.5, 5.0), Vec3::ZERO);
    r.render(gpu, &target, &camera, &front_light(), &[cube, floor], CLEAR)
        .unwrap();
    let errors = gpu.take_errors();
    assert!(errors.is_empty(), "{errors:?}");
    gpu.read_texture(&target).unwrap()
}

/// The one warning of `r`, which names `pass`.
fn one_warning(r: &mut Renderer, pass: &str) {
    let warnings = r.take_warnings();
    assert_eq!(warnings.len(), 1, "{pass}: {warnings:?}");
    let text = warnings[0].to_string();
    assert!(
        text.starts_with(&format!(
            "ATL-RENDER-0020: The graphics device refused {pass}, so it is off: ATL-RHI-0011: "
        )),
        "{text}"
    );
}

fn draws(r: &Renderer, pass: &str) -> bool {
    r.frame_graph_json().contains(&format!("\"{pass}\""))
}

#[test]
fn a_failing_optional_pipeline_turns_its_pass_off() {
    let Some(whole) = gpu() else { return };
    let mut all = renderer(&whole, EVERYTHING);
    frame(&whole, &mut all);
    let mut scaled = renderer(&whole, SCALED);
    frame(&whole, &mut scaled);
    assert!(all.take_warnings().is_empty());
    for (label, aa, warned, passes) in [
        (
            "atlas-render shadow",
            EVERYTHING,
            "the sun's shadows",
            &["shadow", "depth-prepass"][..],
        ),
        (
            "atlas-render depth prepass",
            EVERYTHING,
            "the contact shadows",
            &["depth-prepass"],
        ),
        (
            "atlas-render debug lines",
            EVERYTHING,
            "the debug lines",
            &["debug-lines"],
        ),
        ("atlas-render grid", EVERYTHING, "the grid", &["grid"]),
        (
            "atlas-render overlay",
            EVERYTHING,
            "the overlay",
            &["overlay-hidden", "overlay"],
        ),
        (
            "atlas-render outline",
            EVERYTHING,
            "the outlines",
            &["outline-mask", "outline"],
        ),
        ("aa.fxaa", EVERYTHING, "the FXAA pass", &["aa.fxaa"]),
        (
            "aa.sharpen",
            EVERYTHING,
            "the sharpening pass",
            &["aa.sharpen"],
        ),
        ("aa.scale", SCALED, "the render scale", &["aa.scale"]),
        (
            "tonemap",
            EVERYTHING,
            "the passes after the scene (anti-aliasing and render scale)",
            &["tonemap", "aa.fxaa", "aa.sharpen"],
        ),
    ] {
        let whole = if aa == SCALED { &scaled } else { &all };
        let Some(gpu) = gpu() else { return };
        gpu.inject_pipeline_failure_of(label, u32::MAX);
        let mut r = renderer(&gpu, aa);
        for _ in 0..2 {
            let pixels = frame(&gpu, &mut r);
            let [red, green, ..] = pixel(&pixels, SIZE / 2, SIZE / 2);
            assert!(red > 60 && red > green, "{label}: the cube is drawn");
        }
        one_warning(&mut r, warned);
        for pass in passes {
            assert!(draws(whole, pass), "{pass} is a pass of a whole frame");
            assert!(!draws(&r, pass), "{label}: {}", r.frame_graph_json());
        }
        assert!(draws(&r, "scene"));
    }
}

#[test]
fn a_failing_required_pipeline_is_an_error() {
    let Some(gpu) = gpu() else { return };
    gpu.inject_pipeline_failure_of("atlas-render lit", u32::MAX);
    for aa in [ResolvedAa::OFF, EVERYTHING] {
        let error = Renderer::with_aa(&gpu, FORMAT, aa).err().unwrap();
        assert_eq!(error.code().to_string(), "ATL-RHI-0011", "{error}");
    }
}

/// The sky has no pass of its own: the scene is cleared to the colour it was asked.
#[test]
fn a_refused_sky_leaves_the_clear_colour() {
    let Some(gpu) = gpu() else { return };
    let corner = |r: &mut Renderer| pixel(&frame(&gpu, r), 1, 1);
    assert_ne!(corner(&mut renderer(&gpu, ResolvedAa::OFF)), [0, 0, 0, 255]);
    gpu.inject_pipeline_failure_of("atlas-render sky", u32::MAX);
    let mut r = renderer(&gpu, ResolvedAa::OFF);
    assert_eq!(corner(&mut r), [0, 0, 0, 255]);
    one_warning(&mut r, "the sky");
}

#[test]
fn a_device_that_refuses_multisampling_draws_one_sample() {
    let Some(gpu) = gpu() else { return };
    let aa = ResolvedAa {
        samples: 4,
        fxaa: true,
        ..ResolvedAa::OFF
    };
    gpu.inject_pipeline_failure_of("atlas-render lit", 1);
    let mut r = renderer(&gpu, aa);
    assert_eq!(r.aa(), ResolvedAa { samples: 1, ..aa });
    one_warning(&mut r, "multisampling");
    frame(&gpu, &mut r);
    assert!(draws(&r, "aa.fxaa"), "the rest of the anti-aliasing stays");
}

/// The shadow pass is made again when the slope bias changes, in the middle of a run.
#[test]
fn a_shadow_pass_refused_later_is_off_from_then_on() {
    let Some(gpu) = gpu() else { return };
    let mut r = renderer(&gpu, ResolvedAa::OFF);
    frame(&gpu, &mut r);
    assert!(draws(&r, "shadow") && r.last_cascades().is_some());
    gpu.inject_pipeline_failure_of("atlas-render shadow", u32::MAX);
    r.set_sun_shadow(Some(SunShadow {
        slope_bias: 3.0,
        ..SunShadow::default()
    }));
    frame(&gpu, &mut r);
    assert!(!draws(&r, "shadow") && r.last_cascades().is_none());
    one_warning(&mut r, "the sun's shadows");
    frame(&gpu, &mut r);
    assert!(r.take_warnings().is_empty(), "said once");
}

#[test]
fn a_refused_skinning_pipeline_deforms_on_the_cpu() {
    let Some(gpu) = gpu() else { return };
    let deformed = |r: &mut Renderer| {
        let mesh = r.add_mesh(&gpu, &cylinder(9, 12)).unwrap();
        r.add_mesh(&gpu, &cylinder(9, 12)).unwrap();
        r.set_skin_palette(mesh, &bend(0.7)).unwrap();
        frame(&gpu, r);
        r.skinned_vertices(&gpu, mesh).unwrap()
    };
    let mut on_cpu = renderer(&gpu, ResolvedAa::OFF);
    on_cpu.set_skinning(SkinPath::Cpu);
    let expected = deformed(&mut on_cpu);
    gpu.inject_pipeline_failure_of("atlas-render skin", u32::MAX);
    let mut r = renderer(&gpu, ResolvedAa::OFF);
    let vertices = deformed(&mut r);
    assert_eq!(r.skinning(), SkinPath::Cpu);
    assert!(vertices == expected, "the vertices of the CPU path");
    r.set_skinning(SkinPath::Gpu);
    assert_eq!(r.skinning(), SkinPath::Cpu, "there is no other");
    one_warning(&mut r, "the skinning on the GPU");
}

#[test]
fn a_refused_view_layer_shows_no_view_in_the_interface() {
    let Some(gpu) = gpu() else { return };
    gpu.inject_pipeline_failure_of("view texture", u32::MAX);
    let mut r = renderer(&gpu, ResolvedAa::OFF);
    let target = target(&gpu);
    let camera = camera_at(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO);
    let view = ViewTexture {
        name: "map",
        texture: None,
        size: ViewSize::Fixed(32, 32),
        camera,
        stack: CameraStack::default(),
    };
    let whole = [0, 0, SIZE.cast_signed(), SIZE.cast_signed()];
    let rect = ViewRect {
        name: "map".to_owned(),
        rect: whole,
        clip: whole,
    };
    for _ in 0..2 {
        r.render_views(&gpu, &target, &[view], &front_light(), &[], CLEAR)
            .unwrap();
        r.lay_views(&gpu, &target, std::slice::from_ref(&rect))
            .unwrap();
    }
    assert!(gpu.take_errors().is_empty());
    one_warning(&mut r, "the view textures of the interface");
}

/// A project with a slope bias of its own does not make a refused shadow pass be tried again.
#[test]
fn a_refused_shadow_pass_is_not_tried_again_for_another_bias() {
    let Some(gpu) = gpu() else { return };
    gpu.inject_pipeline_failure_of("atlas-render shadow", u32::MAX);
    let mut r = renderer(&gpu, ResolvedAa::OFF);
    r.set_sun_shadow(Some(SunShadow {
        slope_bias: 3.0,
        ..SunShadow::default()
    }));
    frame(&gpu, &mut r);
    one_warning(&mut r, "the sun's shadows");
}
