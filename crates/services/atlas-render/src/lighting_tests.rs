//! Scene lighting: the CPU references of the hemisphere ambient, the sky and the fog, the GPU
//! against them, and the engine default (no scene lighting) drawing bit for bit what the lit
//! shader drew before scene lighting existed. Rendering tests need a GPU adapter and skip with
//! a message without one.

#![expect(
    clippy::float_cmp,
    reason = "the CPU references are exact at the ends of their ranges, and the tests hold them to it"
)]

use atlas_math::{Transform, Vec3};
use atlas_rhi::{Gpu, TextureFormat, TextureUsage};

use crate::lighting::{fog_factor, ground_haze, hemisphere, sky_color};
use crate::{Camera, DrawItem, Grade, Light, MeshData, Renderer, SceneLighting, ToneMap};

const SIZE: u32 = 128;
/// The lit shader as it was before scene lighting (the commit before LK-0).
const SHADER_BEFORE: &str = include_str!("../tests/fixtures/lit_before_lk0.wgsl");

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

fn lighting() -> SceneLighting {
    SceneLighting {
        zenith: [0.2, 0.4, 0.8],
        horizon: [0.7, 0.75, 0.8],
        ground: [0.6, 0.3, 0.1],
        sun_color: [1.0, 0.9, 0.8],
        sun_intensity: 0.0,
        fog_start: 0.0,
        fog_end: 0.0,
        ..SceneLighting::default()
    }
}

fn ambient_only() -> Light {
    Light {
        direction: Vec3::new(0.0, -1.0, 0.0),
        ambient: 1.0,
    }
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

/// Draws `items` with `renderer` into a fresh target of `format` and returns its bytes.
fn draw_with(
    gpu: &Gpu,
    renderer: &mut Renderer,
    format: TextureFormat,
    camera: &Camera,
    light: &Light,
    items: &[DrawItem],
) -> Vec<u8> {
    let target = gpu
        .create_texture(
            "target",
            SIZE,
            SIZE,
            format,
            TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC,
        )
        .unwrap();
    renderer
        .render(gpu, &target, camera, light, items, [0.0, 0.0, 0.0, 1.0])
        .unwrap();
    assert!(gpu.take_errors().is_empty(), "GPU validation must be clean");
    gpu.read_texture(&target).unwrap()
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

/// The linear colour of pixel `(x, y)` of a 16-bit float render.
fn rgb_at(data: &[u8], x: u32, y: u32) -> [f32; 3] {
    let at = ((y * SIZE + x) * 8) as usize;
    [0, 1, 2].map(|c| half_to_f32(u16::from_le_bytes([data[at + 2 * c], data[at + 2 * c + 1]])))
}

/// The sun straight up.
const OVERHEAD: [f32; 3] = [0.0, 1.0, 0.0];

/// A unit normal of vertical component `up`.
fn tilted(up: f32) -> [f32; 3] {
    [(1.0 - up * up).max(0.0).sqrt(), up, 0.0]
}

/// One white unit cube at the origin, drawn with `lighting` and no curve, in float colour.
fn white_cube(gpu: &Gpu, lighting: SceneLighting, camera: &Camera) -> Vec<u8> {
    white_cube_in(gpu, lighting, camera, &ambient_only())
}

fn white_cube_in(gpu: &Gpu, lighting: SceneLighting, camera: &Camera, light: &Light) -> Vec<u8> {
    let mut renderer = Renderer::new(gpu, TextureFormat::Rgba16Float).unwrap();
    renderer
        .add_mesh(gpu, &MeshData::cuboid([0.5, 0.5, 0.5]))
        .unwrap();
    renderer.set_lighting(Some(lighting));
    let cube = [item(0, Vec3::ZERO, [1.0; 4])];
    draw_with(
        gpu,
        &mut renderer,
        TextureFormat::Rgba16Float,
        camera,
        light,
        &cube,
    )
}

fn assert_close(actual: [f32; 3], expected: [f32; 3], tolerance: f32, what: &str) {
    for (a, e) in actual.iter().zip(expected) {
        assert!(
            (a - e).abs() <= tolerance,
            "{what}: {actual:?} against {expected:?}"
        );
    }
}

#[test]
fn hemisphere_ambient_follows_sky_colours() {
    let l = lighting();
    // The oracle: the gradient's irradiance over pi, summed over the sphere of directions round a
    // normal of vertical component `up` (the sky depends on the height of a direction only, and
    // the cosine to the normal averaged round the vertical axis is taken in 64 steps).
    let summed = |up: f32| {
        let side = (1.0 - up * up).max(0.0).sqrt();
        let mut out = [0.0_f32; 3];
        for i in 0..400 {
            let v = -1.0 + (i as f32 + 0.5) / 200.0;
            let across = (1.0 - v * v).sqrt() * side;
            let mut seen = 0.0;
            for k in 0..64 {
                let turn = (k as f32 + 0.5) / 64.0 * std::f32::consts::TAU;
                seen += (v * up + across * turn.cos()).max(0.0) / 64.0;
            }
            let colour = sky_color(v, l.ground, &l);
            for c in 0..3 {
                out[c] += colour[c] * seen * 2.0 / 200.0;
            }
        }
        out
    };
    for up in [-1.0_f32, -0.6, 0.0, 0.3, 1.0] {
        let (got, want) = (hemisphere(tilted(up), OVERHEAD, &l), summed(up));
        assert_close(got, want, 0.012, &format!("up {up}"));
    }
    // A sky of one colour lights every side with that colour, exactly.
    let even = SceneLighting {
        zenith: [0.3; 3],
        horizon: [0.3; 3],
        ground: [0.3; 3],
        ..l
    };
    for up in [-1.0_f32, 0.2, 1.0] {
        assert_close(
            hemisphere(tilted(up), OVERHEAD, &even),
            [0.3; 3],
            1.0e-6,
            "even",
        );
    }
    let Some(gpu) = gpu() else { return };
    let slanted = slanted();
    let views = [
        (Vec3::new(0.0, 6.0, 0.0), "from above"),
        (Vec3::new(0.0, -6.0, 0.0), "from below"),
        (Vec3::new(6.0, 0.0, 0.0), "from the side"),
        (Vec3::new(-6.0, 0.0, 0.0), "from the other side"),
    ];
    // The bounce and the haze of a slanted sun, and no light of the sun itself on what is seen.
    let full = SceneLighting {
        ground_color: [0.3, 0.25, 0.2],
        ground_bounce: 0.4,
        haze: 0.3,
        ambient_shape: 0.6,
        sun_intensity: 2.0,
        ..l
    };
    for (eye, what) in views {
        let camera = Camera::looking_at(eye, Vec3::ZERO, Vec3::Z);
        let data = white_cube(&gpu, l, &camera);
        let normal = eye.normalize().as_vec3().to_array();
        let want = hemisphere(normal, OVERHEAD, &l);
        assert_close(rgb_at(&data, 64, 64), want, 2.0e-3, what);
        let light = Light {
            direction: -Vec3::from_array(slanted.map(f64::from)),
            ambient: 1.0,
        };
        let data = white_cube_in(&gpu, full, &camera, &light);
        let want = hemisphere(normal, slanted, &full);
        let facing = (0..3).map(|i| normal[i] * slanted[i]).sum::<f32>().max(0.0);
        let want = [0, 1, 2].map(|i| want[i] + 2.0 * full.sun_color[i] * facing);
        assert_close(rgb_at(&data, 64, 64), want, 3.0e-3, what);
    }
}

/// A sun at 30 degrees.
fn slanted() -> [f32; 3] {
    [0.75_f32.sqrt(), 0.5, 0.0]
}

#[test]
fn the_haze_the_shape_and_the_bounce_follow_the_sun() {
    let l = lighting();
    // The haze spreads a share of the sun's light over the upper half of the sky, by the sun's
    // height, none below the horizon and none when the sun is down.
    let hazy = SceneLighting {
        sun_intensity: 2.0,
        haze: 0.3,
        ..l
    };
    let added = |normal: [f32; 3], to_sun: [f32; 3]| {
        let with = hemisphere(normal, to_sun, &hazy);
        with[0] - hemisphere(normal, to_sun, &l)[0]
    };
    let slanted = slanted();
    assert!((added([0.0, 1.0, 0.0], slanted) - 0.3).abs() < 1.0e-6);
    assert!((added([0.0, 0.0, 1.0], slanted) - 0.15).abs() < 1.0e-6);
    assert_eq!(added([0.0, -1.0, 0.0], slanted), 0.0);
    assert_eq!(added([0.0, 1.0, 0.0], [0.0, -0.5, 0.75_f32.sqrt()]), 0.0);
    // The shape brightens the sun's side and dims the other, by the same: level surfaces keep
    // theirs, and a sun well under the horizon gives none.
    let shaped = SceneLighting {
        ambient_shape: 0.6,
        ..l
    };
    let share = |normal: [f32; 3], to_sun: [f32; 3]| {
        hemisphere(normal, to_sun, &shaped)[0] / hemisphere(normal, to_sun, &l)[0]
    };
    let lean = 0.6;
    assert!((share([1.0, 0.0, 0.0], slanted) - 1.0 - lean).abs() < 1.0e-5);
    assert!((share([-1.0, 0.0, 0.0], slanted) - 1.0 + lean).abs() < 1.0e-5);
    assert_eq!(share([0.0, 1.0, 0.0], slanted), 1.0);
    assert!((share([1.0, 0.0, 0.0], [0.3, 0.91_f32.sqrt(), 0.0]) - 1.3).abs() < 1.0e-5);
    assert_eq!(share([1.0, 0.0, 0.0], [0.8, -0.6, 0.0]), 1.0);
    // The ground's bounce lights what faces it and not what faces the sky.
    let bounce = SceneLighting {
        ground_color: [0.5; 3],
        ground_bounce: 0.4,
        sun_intensity: 2.0,
        ..l
    };
    let added = |normal: [f32; 3]| {
        hemisphere(normal, OVERHEAD, &bounce)[0] - hemisphere(normal, OVERHEAD, &l)[0]
    };
    assert!((added([0.0, -1.0, 0.0]) - 0.4 * 0.965).abs() < 1.0e-2);
    assert!((added([1.0, 0.0, 0.0]) - 0.4 * 0.419).abs() < 1.0e-2);
    assert!(added([0.0, 1.0, 0.0]).abs() < 0.01);
    // And the drawn ground is a lit floor of its colour.
    let sky = hemisphere([0.0, 1.0, 0.0], OVERHEAD, &bounce);
    let lit = bounce.lit_ground(OVERHEAD, 0.5);
    let want = [0, 1, 2].map(|i| 0.5 * (0.5 * sky[i] + 2.0 * bounce.sun_color[i]));
    assert_close(lit, want, 1.0e-6, "lit ground");
}

#[test]
fn fog_blends_by_distance() {
    assert_eq!(fog_factor(2.0, 5.0, 15.0), 0.0);
    assert_eq!(fog_factor(5.0, 5.0, 15.0), 0.0);
    assert!((fog_factor(10.0, 5.0, 15.0) - 0.5).abs() < 1.0e-6);
    assert_eq!(fog_factor(15.0, 5.0, 15.0), 1.0);
    assert_eq!(fog_factor(90.0, 5.0, 15.0), 1.0);
    assert_eq!(
        fog_factor(90.0, 15.0, 15.0),
        0.0,
        "no fog when end <= start"
    );
    let Some(gpu) = gpu() else { return };
    let mut l = lighting();
    l.ground = l.zenith;
    l.fog_start = 5.0;
    l.fog_end = 15.0;
    // A haze of no height leaves the fog alone (the centre ray is level, so it is looked at from a
    // hair above).
    l.horizon_haze = 0.0;
    // The front face is at z = 0.5: the centre ray meets it `eye - 0.5` metres away.
    for eye in [3.0_f32, 10.0, 30.0] {
        let camera = Camera::looking_at(Vec3::new(0.0, 0.0, f64::from(eye)), Vec3::ZERO, Vec3::Y);
        let data = white_cube(&gpu, l, &camera);
        let fog = fog_factor(eye - 0.5, l.fog_start, l.fog_end);
        let lit = hemisphere([0.0, 0.0, 1.0], OVERHEAD, &l);
        let expected = [0, 1, 2].map(|c| lit[c] + (l.horizon[c] - lit[c]) * fog);
        assert_close(
            rgb_at(&data, 64, 64),
            expected,
            2.0e-3,
            &format!("eye {eye}"),
        );
    }
}

#[test]
fn the_sky_is_drawn_behind_everything_from_the_view_rays() {
    let l = lighting();
    assert_eq!(sky_color(0.0, l.ground, &l), l.horizon);
    assert_eq!(sky_color(1.0, l.ground, &l), l.zenith);
    assert_eq!(sky_color(-1.0, l.ground, &l), l.ground);
    let l = SceneLighting {
        ground_color: [0.4, 0.3, 0.2],
        horizon_haze: 4.0,
        fog_start: 3.0,
        fog_end: 40.0,
        ..l
    };
    let lit = l.lit_ground(OVERHEAD, 1.0);
    let Some(gpu) = gpu() else { return };
    let mut renderer = Renderer::new(&gpu, TextureFormat::Rgba16Float).unwrap();
    renderer.set_lighting(Some(l));
    let camera = Camera::looking_at(Vec3::ZERO, Vec3::new(0.0, 0.0, -1.0), Vec3::Y);
    let data = draw_with(
        &gpu,
        &mut renderer,
        TextureFormat::Rgba16Float,
        &camera,
        &ambient_only(),
        &[],
    );
    let tan = (camera.fov_y / 2.0).tan();
    for y in [0_u32, 20, 63, 64, 100, 127] {
        let ndc_y = 1.0 - (f64::from(y) + 0.5) / f64::from(SIZE) * 2.0;
        let ndc_x = (64.5 / f64::from(SIZE)) * 2.0 - 1.0;
        let (dy, dx) = (ndc_y * tan, ndc_x * tan);
        let up = (dy / (1.0 + dy * dy + dx * dx).sqrt()) as f32;
        // Below, the ground of its colour in the fog and the haze, from an eye at the least height.
        let k = ground_haze(up, 1.0, &l);
        let want = if up >= 0.0 {
            sky_color(up, l.ground, &l)
        } else {
            [0, 1, 2].map(|c| lit[c] * (1.0 - k) + l.horizon[c] * k)
        };
        assert_close(rgb_at(&data, 64, y), want, 3.0e-3, &format!("row {y}"));
    }
}

/// The mixed scene of the reference images: three meshes, four instances, a slanted light.
fn mixed_scene(gpu: &Gpu, renderer: &mut Renderer) -> Vec<u8> {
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
    draw_with(
        gpu,
        renderer,
        TextureFormat::Rgba8UnormSrgb,
        &camera,
        &light,
        &items,
    )
}

#[test]
fn engine_default_without_preset_is_bit_identical() {
    let Some(gpu) = gpu() else { return };
    for tone_map in [ToneMap::None, ToneMap::Aces] {
        let grade = Grade {
            tone_map,
            exposure_ev: 0.5,
            ..Grade::default()
        };
        let mut before = Renderer::new(&gpu, TextureFormat::Rgba8UnormSrgb).unwrap();
        before.set_shader_source(&gpu, SHADER_BEFORE).unwrap();
        before.set_grade(grade);
        let expected = mixed_scene(&gpu, &mut before);

        let mut now = Renderer::new(&gpu, TextureFormat::Rgba8UnormSrgb).unwrap();
        now.set_grade(grade);
        assert_eq!(now.lighting(), None, "no scene lighting by default");
        assert!(
            mixed_scene(&gpu, &mut now) == expected,
            "{tone_map:?}: the default draws bit for bit as before"
        );

        let mut switched = Renderer::new(&gpu, TextureFormat::Rgba8UnormSrgb).unwrap();
        switched.set_grade(grade);
        switched.set_lighting(Some(lighting()));
        let lit = mixed_scene(&gpu, &mut switched);
        assert!(lit != expected, "the scene lighting changes the picture");
        switched.set_lighting(None);
        assert!(
            mixed_scene(&gpu, &mut switched) == expected,
            "{tone_map:?}: switched off, the picture is the default again"
        );
    }
}

/// A lit shader kept from before the ambient of the whole gradient (2026-12-03, SA-9), with
/// today's ambient in its scene lighting path: the fixtures stay as they were and the
/// bit-for-bit tests hold everything else.
pub(crate) fn with_todays_ambient(source: &str) -> String {
    const OLD: &str = "mix(globals.ground.rgb, globals.zenith.rgb, 0.5 + 0.5 * n.y)";
    let today = include_str!("shader.wgsl");
    let start = today.find("fn ambient_light(n: vec3<f32>)").unwrap();
    let end = start + today[start..].find("\n}").unwrap() + 2;
    assert_eq!(source.matches(OLD).count(), 1, "the fixture's ambient");
    format!(
        "{}\n{}\n",
        source.replace(OLD, "ambient_light(n)"),
        &today[start..end]
    )
}
