//! The scene `Environment` as renderer settings, and the GPU reference picture of the default
//! scene with the default look. Rendering tests need a GPU adapter and skip with a message
//! without one; `ATLAS_UPDATE_REFERENCES=1` writes the reference again.

use atlas_image::{Image, ReferenceSet, Tolerance};
use atlas_math::{Transform, Vec3};
use atlas_reflect::{Reflect, Value};
use atlas_render::{Camera, DrawItem, MeshData, Renderer, ToneMap};
use atlas_rhi::{Gpu, TextureFormat, TextureUsage};
use atlas_scene::Environment;

use crate::environment::{apply, scene_environment, shading, ENVIRONMENT};

const WIDTH: u32 = 192; // fixed: a 16:9 test picture
const HEIGHT: u32 = 108; // fixed: a 16:9 test picture
/// As the solid references of `atlas-render`: the card and the software adapter agree to this.
const TOLERANCE: Tolerance = Tolerance {
    min_psnr: 60.0,
    min_ssim: 0.999,
};

#[test]
fn the_default_look_becomes_a_sun_a_sky_and_the_agx_curve() {
    let s = shading("ent_env", &Environment::default()).unwrap();
    let d = s.light.direction;
    // 60 degrees up: the light travels down at sin 60.
    assert!((d.y + 60.0_f64.to_radians().sin()).abs() < 1.0e-6, "{d:?}");
    assert!((d.length() - 1.0).abs() < 1.0e-9);
    // Azimuth 150 degrees from -Z towards +X: the sun stands at +X and +Z, behind and to the right
    // of the default view, so the light travels towards -X and -Z.
    assert!(d.x < 0.0 && d.z < 0.0, "{d:?}");
    let e = Environment::default();
    assert_eq!(s.light.ambient.to_bits(), e.ambient.to_bits());
    assert_eq!(s.lighting.zenith.to_vec(), e.sky_zenith);
    assert_eq!(s.lighting.horizon.to_vec(), e.sky_horizon);
    assert_eq!(s.lighting.ground.to_vec(), e.sky_ground);
    assert_eq!(
        s.lighting.sun_intensity.to_bits(),
        e.sun_intensity.to_bits()
    );
    assert_eq!(
        (s.lighting.fog_start, s.lighting.fog_end),
        (e.fog_start, e.fog_end)
    );
    assert_eq!(s.grade.tone_map, ToneMap::AgxPunchy, "agx with its look");
    assert_eq!(s.grade.exposure_ev.to_bits(), 0.0_f32.to_bits());
    let stylised = shading("ent_env", &Environment::stylised()).unwrap();
    assert_eq!(stylised.grade.tone_map, ToneMap::Neutral);
    let indoor = Environment {
        exposure: "indoor".into(),
        exposure_offset: -0.5,
        ..Environment::default()
    };
    let ev = shading("e", &indoor).unwrap().grade.exposure_ev;
    assert_eq!(ev.to_bits(), 7.5_f32.to_bits());
}

#[test]
fn a_bad_environment_value_is_refused_with_its_code_and_field() {
    let cases = [
        Environment {
            tone_curve: "filmic".into(),
            ..Environment::default()
        },
        Environment {
            exposure: "noon".into(),
            ..Environment::default()
        },
        Environment {
            sky_zenith: vec![0.1, 0.2],
            ..Environment::default()
        },
        Environment {
            sun_intensity: f32::NAN,
            ..Environment::default()
        },
    ];
    let fields = ["tone_curve", "exposure", "sky_zenith", "sun_intensity"];
    for (e, field) in cases.iter().zip(fields) {
        let error = shading("ent_env", e).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-DRAW-0003", "{field}");
        let text = error.to_string();
        assert!(text.contains("ent_env") && text.contains(field), "{text}");
    }
}

#[test]
fn the_first_entity_with_an_environment_gives_it_over_the_defaults() {
    let partial = Value::Struct(vec![("tone_curve".into(), Value::Str("neutral".into()))]);
    let a: Vec<(String, Value)> = vec![("Look".into(), Value::Struct(Vec::new()))];
    let b: Vec<(String, Value)> = vec![(ENVIRONMENT.into(), partial)];
    let c: Vec<(String, Value)> = vec![(ENVIRONMENT.into(), Environment::default().to_value())];
    let rows = [
        ("ent_a", a.as_slice()),
        ("ent_b", b.as_slice()),
        ("ent_c", c.as_slice()),
    ];
    let (id, found) = scene_environment(rows).unwrap().unwrap();
    assert_eq!(id, "ent_b");
    assert_eq!(found.tone_curve, "neutral");
    assert_eq!(found.sky_zenith, Environment::default().sky_zenith);
    assert!(scene_environment([("ent_a", a.as_slice())])
        .unwrap()
        .is_none());
    let bad: Vec<(String, Value)> = vec![(ENVIRONMENT.into(), Value::Str("x".into()))];
    let error = scene_environment([("ent_x", bad.as_slice())]).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-DRAW-0003");
}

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

fn placed(mesh: usize, translation: Vec3, color: [f32; 4]) -> DrawItem {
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

#[test]
fn default_scene_gpu_reference_with_preset() {
    let Some(gpu) = gpu() else { return };
    let s = shading("ent_env", &Environment::default()).unwrap();
    let mut renderer = Renderer::new(&gpu, TextureFormat::Rgba8UnormSrgb).unwrap();
    for mesh in [
        MeshData::cuboid([12.0, 0.05, 12.0]),
        MeshData::cuboid([0.5, 0.5, 0.5]),
        MeshData::uv_sphere(0.5, 24),
    ] {
        renderer.add_mesh(&gpu, &mesh).unwrap();
    }
    apply(&mut renderer, Some(&s));
    assert_eq!(renderer.lighting(), Some(s.lighting));
    let grey = [0.8, 0.8, 0.8, 1.0];
    let items = [
        placed(0, Vec3::new(0.0, -0.05, 0.0), [0.3, 0.3, 0.3, 1.0]),
        placed(1, Vec3::new(-0.8, 0.5, 0.0), grey),
        placed(2, Vec3::new(0.8, 0.5, 0.3), grey),
    ];
    let camera = Camera::looking_at(Vec3::new(2.5, 1.5, 5.0), Vec3::new(0.0, 0.7, 0.0), Vec3::Y);
    let target = gpu
        .create_texture(
            "target",
            WIDTH,
            HEIGHT,
            TextureFormat::Rgba8UnormSrgb,
            TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC,
        )
        .unwrap();
    renderer
        .render(
            &gpu,
            &target,
            &camera,
            &s.light,
            &items,
            [0.0, 0.0, 0.0, 1.0],
        )
        .unwrap();
    assert!(gpu.take_errors().is_empty(), "GPU validation must be clean");
    let image = Image::new(WIDTH, HEIGHT, gpu.read_texture(&target).unwrap()).unwrap();
    let references =
        ReferenceSet::from_env(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/reference"));
    references
        .check("default_scene_with_preset", &image, TOLERANCE)
        .unwrap();
    apply(&mut renderer, None);
    assert_eq!(renderer.lighting(), None);
    assert_eq!(renderer.grade(), atlas_render::Grade::default());
}
