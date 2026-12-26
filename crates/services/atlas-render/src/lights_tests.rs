//! Point and spot lights: the CPU references of the falloff and the cone, the GPU against them,
//! the bounded light list with its coded warning, and the engine default (no lights, opaque
//! meshes) drawing bit for bit what the lit shader drew before lights and alpha existed.
//! Rendering tests need a GPU adapter and skip with a message without one.

#![expect(
    clippy::float_cmp,
    reason = "the CPU references are exact at the ends of their ranges, and the tests hold them to it"
)]

use atlas_math::{Transform, Vec3};
use atlas_rhi::{Gpu, TextureFormat, TextureUsage};

use crate::lights::{irradiance, light_floats, range_window, spot_cone, LUX_PER_UNIT};
use crate::{
    select_lights, Camera, DrawItem, Grade, Light, LightKind, LocalLight, MeshData, Renderer,
    SceneLighting, ToneMap, MAX_LIGHTS,
};

const SIZE: u32 = 128;
/// The lit shader as it was before point and spot lights and alpha (the commit before V1-6).
const SHADER_BEFORE: &str = include_str!("../tests/fixtures/lit_before_v1_6.wgsl");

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

/// No ambient and a sun from below: only the local lights light a surface facing up.
fn dark() -> Light {
    Light {
        direction: Vec3::Y,
        ambient: 0.0,
    }
}

fn half_to_f32(bits: u16) -> f32 {
    let sign = if bits & 0x8000 == 0 { 1.0 } else { -1.0 };
    let exponent = i32::from((bits >> 10) & 0x1f);
    let fraction = f32::from(bits & 0x3ff);
    match exponent {
        0 => sign * fraction * 2.0_f32.powi(-24),
        31 => sign * f32::INFINITY,
        _ => sign * (1.0 + fraction / 1024.0) * 2.0_f32.powi(exponent - 15),
    }
}

/// The linear red of pixel `(x, y)` of a 16-bit float render.
fn red_at(data: &[u8], x: u32, y: u32) -> f32 {
    let at = ((y * SIZE + x) * 8) as usize;
    half_to_f32(u16::from_le_bytes([data[at], data[at + 1]]))
}

/// A white floor 20 m wide whose top is at y = 0, seen from 6 m straight above, lit by `lights`
/// only, in float colour with no curve.
fn floor(gpu: &Gpu, lights: Vec<LocalLight>) -> Vec<u8> {
    let mut renderer = Renderer::new(gpu, TextureFormat::Rgba16Float).unwrap();
    renderer
        .add_mesh(gpu, &MeshData::cuboid([10.0, 0.5, 10.0]))
        .unwrap();
    renderer.set_lights(lights);
    let floor = DrawItem {
        mesh: 0,
        matrix: Transform {
            translation: Vec3::new(0.0, -0.5, 0.0),
            ..Transform::default()
        }
        .matrix(),
        color: [1.0; 4],
        texture: None,
        material: None,
    };
    let camera = top_camera();
    let target = gpu
        .create_texture(
            "target",
            SIZE,
            SIZE,
            TextureFormat::Rgba16Float,
            TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC,
        )
        .unwrap();
    renderer
        .render(gpu, &target, &camera, &dark(), &[floor], [0.0; 4])
        .unwrap();
    assert!(gpu.take_errors().is_empty(), "GPU validation must be clean");
    gpu.read_texture(&target).unwrap()
}

fn top_camera() -> Camera {
    Camera::looking_at(Vec3::new(0.0, 6.0, 0.0), Vec3::ZERO, Vec3::NEG_Z)
}

/// The floor point under the centre of pixel `(x, 64)` (the camera looks straight down, `-Z` is
/// up in the picture).
fn floor_point(x: u32) -> Vec3 {
    let tan = (top_camera().fov_y / 2.0).tan();
    let ndc = (f64::from(x) + 0.5) / f64::from(SIZE) * 2.0 - 1.0;
    let y = (64.5 / f64::from(SIZE)) * 2.0 - 1.0;
    Vec3::new(ndc * tan * 6.0, 0.0, y * tan * 6.0)
}

fn point(position: Vec3, intensity: f32, range: f32) -> LocalLight {
    LocalLight {
        kind: LightKind::Point,
        position,
        direction: Vec3::NEG_Y,
        color: [1.0, 1.0, 1.0],
        intensity,
        range,
    }
}

fn assert_near(actual: f32, expected: f32, what: &str) {
    assert!(
        (actual - expected).abs() <= 2.0e-3 + expected.abs() * 0.01,
        "{what}: {actual} against {expected}"
    );
}

#[test]
fn point_light_falls_off_with_range() {
    assert_eq!(range_window(0.0, 4.0), 1.0);
    assert_eq!(range_window(4.0, 4.0), 0.0);
    assert_eq!(range_window(9.0, 4.0), 0.0);
    assert_eq!(range_window(2.0, 4.0), 0.878_906_25, "(1 - 1/16)^2 halfway");
    let samples: Vec<f32> = (0..=40)
        .map(|i| range_window(i as f32 * 0.1, 4.0))
        .collect();
    assert!(
        samples.windows(2).all(|w| w[1] <= w[0]),
        "the window only falls"
    );
    // A light 1 m above the floor: 1/d^2 times the window, times the intensity in shader units.
    let light = point(Vec3::new(0.0, 1.0, 0.0), 50_000.0, 2.0);
    let centre = irradiance(&light, Vec3::ZERO, Vec3::Y)[0];
    assert_eq!(centre, 50_000.0 / LUX_PER_UNIT * range_window(1.0, 2.0));
    let beside = irradiance(&light, Vec3::new(1.0, 0.0, 0.0), Vec3::Y)[0];
    assert!(beside < centre && beside > 0.0);
    assert_eq!(
        irradiance(&light, Vec3::new(1.8, 0.0, 0.0), Vec3::Y)[0],
        0.0
    );
    let Some(gpu) = gpu() else { return };
    let data = floor(&gpu, vec![light]);
    for x in [64_u32, 76, 84] {
        let expected = irradiance(&light, floor_point(x), Vec3::Y)[0];
        assert_near(red_at(&data, x, 64), expected, &format!("pixel {x}"));
    }
    // Past the range nothing at all.
    assert_eq!(red_at(&data, 120, 64), 0.0);
    assert_eq!(red_at(&floor(&gpu, Vec::new()), 64, 64), 0.0);
}

#[test]
fn spot_light_cone_angles_limit_light() {
    let (inner, outer) = (10.0_f32.to_radians(), 20.0_f32.to_radians());
    assert_eq!(spot_cone(1.0, inner.cos(), outer.cos()), 1.0);
    assert_eq!(spot_cone(inner.cos(), inner.cos(), outer.cos()), 1.0);
    assert_eq!(spot_cone(outer.cos(), inner.cos(), outer.cos()), 0.0);
    assert_eq!(
        spot_cone(30.0_f32.to_radians().cos(), inner.cos(), outer.cos()),
        0.0
    );
    let half = spot_cone(15.0_f32.to_radians().cos(), inner.cos(), outer.cos());
    assert!(half > 0.0 && half < 1.0);
    assert_eq!(
        spot_cone(0.5, 1.0, 0.0),
        0.25,
        "a squared ramp: half way is a quarter"
    );
    // Straight down from 2 m: the cone ends 0.73 m from the centre, a point light does not.
    let spot = LocalLight {
        kind: LightKind::Spot { inner, outer },
        ..point(Vec3::new(0.0, 2.0, 0.0), 200_000.0, 10.0)
    };
    let as_point = point(Vec3::new(0.0, 2.0, 0.0), 200_000.0, 10.0);
    let outside = Vec3::new(1.2, 0.0, 0.0);
    assert_eq!(irradiance(&spot, outside, Vec3::Y)[0], 0.0);
    assert!(irradiance(&as_point, outside, Vec3::Y)[0] > 0.1);
    let Some(gpu) = gpu() else { return };
    let data = floor(&gpu, vec![spot]);
    for x in [64_u32, 70, 76, 80] {
        let expected = irradiance(&spot, floor_point(x), Vec3::Y)[0];
        assert_near(red_at(&data, x, 64), expected, &format!("pixel {x}"));
    }
    assert_eq!(red_at(&data, 100, 64), 0.0, "outside the outer cone");
    assert!(red_at(&floor(&gpu, vec![as_point]), 100, 64) > 0.05);
}

#[test]
fn light_list_is_bounded_per_frame_with_a_coded_warning() {
    // Ten lights in a row, ever farther from the camera at the origin.
    let row: Vec<LocalLight> = (0..10)
        .map(|i| point(Vec3::new(f64::from(i) * 10.0 + 20.0, 0.0, 0.0), 1000.0, 2.0))
        .collect();
    let (kept, warning) = select_lights(&row, Vec3::ZERO);
    assert_eq!(kept.len(), MAX_LIGHTS);
    assert_eq!(
        kept,
        row[..MAX_LIGHTS].to_vec(),
        "the nearest, in their order"
    );
    let text = warning.map(|w| w.to_string()).unwrap_or_default();
    assert!(
        text.contains("ATL-RENDER-0013") && text.contains("10") && text.contains("2 that"),
        "{text}"
    );
    // A bright far light outranks a dim near one; ties keep the input order.
    let mut mixed = row.clone();
    mixed[9].intensity = 1.0e9;
    let (kept, _) = select_lights(&mixed, Vec3::ZERO);
    assert!(kept.contains(&mixed[9]) && !kept.contains(&mixed[7]));
    // Within the cap: no warning; an unusable light is skipped, not counted.
    let mut few = row[..MAX_LIGHTS].to_vec();
    few.push(point(Vec3::ZERO, 1000.0, 0.0));
    few.push(point(Vec3::new(f64::NAN, 0.0, 0.0), 1000.0, 2.0));
    let (kept, warning) = select_lights(&few, Vec3::ZERO);
    assert_eq!(kept.len(), MAX_LIGHTS);
    assert!(warning.is_none());
    // The uniform holds the count and at most the cap.
    let floats = light_floats(&row, Vec3::ZERO);
    assert_eq!(floats[0], MAX_LIGHTS as f32);
    assert_eq!(floats[4..7], [20.0, 0.0, 0.0]);
    let Some(gpu) = gpu() else { return };
    let mut renderer = Renderer::new(&gpu, TextureFormat::Rgba8Unorm).unwrap();
    let target = gpu
        .create_texture(
            "target",
            8,
            8,
            TextureFormat::Rgba8Unorm,
            TextureUsage::RENDER_TARGET,
        )
        .unwrap();
    renderer.set_lights(row.clone());
    renderer
        .render(&gpu, &target, &top_camera(), &dark(), &[], [0.0; 4])
        .unwrap();
    let warned = renderer.take_light_warning().map(|w| w.to_string());
    assert!(warned.is_some_and(|w| w.contains("ATL-RENDER-0013")));
    assert!(renderer.take_light_warning().is_none(), "reported once");
    renderer.set_lights(row[..3].to_vec());
    renderer
        .render(&gpu, &target, &top_camera(), &dark(), &[], [0.0; 4])
        .unwrap();
    assert!(renderer.take_light_warning().is_none());
}

fn item(mesh: usize, translation: Vec3, color: [f32; 4]) -> DrawItem {
    DrawItem {
        mesh,
        matrix: Transform {
            translation,
            ..Transform::default()
        }
        .matrix(),
        color,
        texture: None,
        material: None,
    }
}

/// The mixed scene of the reference images: three meshes, four instances, a slanted light.
pub(crate) fn mixed_scene(gpu: &Gpu, renderer: &mut Renderer) -> Vec<u8> {
    for mesh in [
        MeshData::cuboid([0.8, 0.8, 0.8]),
        MeshData::uv_sphere(1.0, 24),
        MeshData::cone(0.8, 1.8, 16),
    ] {
        renderer.add_mesh(gpu, &mesh).unwrap();
    }
    let camera = Camera::looking_at(Vec3::new(0.0, 3.0, 9.0), Vec3::ZERO, Vec3::Y);
    let light = Light {
        direction: Vec3::new(0.3, -0.8, -0.5),
        ambient: 0.2,
    };
    let items = [
        item(0, Vec3::new(-2.5, 0.0, 0.0), [0.2, 0.7, 0.3, 1.0]),
        item(1, Vec3::new(0.0, 0.0, 0.0), [0.8, 0.8, 0.9, 1.0]),
        item(2, Vec3::new(2.5, 0.0, 0.0), [0.9, 0.2, 0.3, 1.0]),
        item(1, Vec3::new(1.0, 0.0, -3.0), [0.3, 0.4, 0.9, 1.0]),
    ];
    let target = gpu
        .create_texture(
            "target",
            SIZE,
            SIZE,
            TextureFormat::Rgba8UnormSrgb,
            TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC,
        )
        .unwrap();
    renderer
        .render(gpu, &target, &camera, &light, &items, [0.0, 0.0, 0.0, 1.0])
        .unwrap();
    assert!(gpu.take_errors().is_empty(), "GPU validation must be clean");
    gpu.read_texture(&target).unwrap()
}

pub(crate) fn sky() -> SceneLighting {
    SceneLighting {
        zenith: [0.2, 0.4, 0.8],
        horizon: [0.7, 0.75, 0.8],
        ground: [0.6, 0.3, 0.1],
        sun_color: [1.0, 0.9, 0.8],
        sun_intensity: 1.2,
        fog_start: 5.0,
        fog_end: 40.0,
        ground_color: [0.35, 0.3, 0.25],
        ground_bounce: 0.5,
        haze: 0.3,
        ambient_shape: 0.5,
        horizon_haze: 0.0,
        ..SceneLighting::default()
    }
}

#[test]
fn engine_default_without_lights_is_bit_identical() {
    let Some(gpu) = gpu() else { return };
    let grade = Grade {
        tone_map: ToneMap::Aces,
        exposure_ev: 0.5,
        ..Grade::default()
    };
    for lighting in [None, Some(sky())] {
        let mut before = Renderer::new(&gpu, TextureFormat::Rgba8UnormSrgb).unwrap();
        before
            .set_shader_source(
                &gpu,
                &crate::lighting_tests::with_todays_ambient(SHADER_BEFORE),
            )
            .unwrap();
        before.set_grade(grade);
        before.set_lighting(lighting);
        let expected = mixed_scene(&gpu, &mut before);

        let mut now = Renderer::new(&gpu, TextureFormat::Rgba8UnormSrgb).unwrap();
        now.set_grade(grade);
        now.set_lighting(lighting);
        assert!(now.lights().is_empty(), "no lights by default");
        assert!(
            mixed_scene(&gpu, &mut now) == expected,
            "{lighting:?}: the default draws bit for bit as before"
        );

        let mut lit = Renderer::new(&gpu, TextureFormat::Rgba8UnormSrgb).unwrap();
        lit.set_grade(grade);
        lit.set_lighting(lighting);
        lit.set_lights(vec![point(Vec3::new(0.0, 2.0, 2.0), 5.0e5, 8.0)]);
        assert!(
            mixed_scene(&gpu, &mut lit) != expected,
            "a light changes the picture"
        );
        lit.set_lights(Vec::new());
        assert!(
            mixed_scene(&gpu, &mut lit) == expected,
            "{lighting:?}: without lights, the picture is the default again"
        );
    }
}
