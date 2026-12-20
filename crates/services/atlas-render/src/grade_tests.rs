//! Tone mapping and exposure on the GPU against the CPU reference.

use atlas_math::Vec3;
use atlas_rhi::{Gpu, TextureFormat, TextureUsage};

use crate::tests::{
    assert_reference, camera_at, front_light, gpu, item, pixel, CLEAR, MESH_TOLERANCE, SIZE,
};
use crate::tonemap::{exposure_scale, tone_map};
use crate::{DrawItem, Grade, Light, MeshData, Renderer, ToneMap};

/// Renders five flat grey cubes side by side, every one fully lit (its front face looks at the
/// camera and the light), into a target of `format`; returns the raw bytes of the target.
fn ramp_bytes(gpu: &Gpu, greys: [f32; 5], grade: Grade, format: TextureFormat) -> Vec<u8> {
    let mut renderer = Renderer::new(gpu, format).unwrap();
    renderer
        .add_mesh(gpu, &MeshData::cuboid([0.5, 0.5, 0.5]))
        .unwrap();
    renderer.set_grade(grade);
    let target = gpu
        .create_texture(
            "target",
            SIZE,
            SIZE,
            format,
            TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC,
        )
        .unwrap();
    let cam = camera_at(Vec3::new(0.0, 0.0, 12.0), Vec3::ZERO);
    let items: Vec<DrawItem> = greys
        .iter()
        .enumerate()
        .map(|(i, g)| {
            item(
                0,
                Vec3::new(-4.0 + 2.0 * i as f64, 0.0, 0.0),
                [*g, *g, *g, 1.0],
            )
        })
        .collect();
    renderer
        .render(gpu, &target, &cam, &front_light(), &items, CLEAR)
        .unwrap();
    assert!(gpu.take_errors().is_empty(), "GPU validation must be clean");
    gpu.read_texture(&target).unwrap()
}

/// Pixel column of the centre of cube `index`. The front face is 11.5 units from the camera
/// and one unit is 105 / 11.5 pixels at this size.
fn ramp_column(index: usize) -> u32 {
    (64.0 + (-4.0 + 2.0 * index as f64) * 105.0 / 11.5).round() as u32
}

/// The red value (0 to 255) of each cube's centre in an 8-bit render.
fn grey_ramp(gpu: &Gpu, greys: [f32; 5], grade: Grade) -> [u8; 5] {
    let data = ramp_bytes(gpu, greys, grade, TextureFormat::Rgba8Unorm);
    let mut out = [0_u8; 5];
    for (i, slot) in out.iter_mut().enumerate() {
        *slot = pixel(&data, ramp_column(i), 64)[0];
    }
    out
}

/// Decodes an IEEE half-precision float.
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

/// The red value of each cube's centre in a 16-bit float render: unclamped and good to about
/// three decimal digits, so it can tell a wrong constant in a curve from a rounding.
fn grey_ramp_hdr(gpu: &Gpu, greys: [f32; 5], grade: Grade) -> [f32; 5] {
    let data = ramp_bytes(gpu, greys, grade, TextureFormat::Rgba16Float);
    let mut out = [0.0_f32; 5];
    for (i, slot) in out.iter_mut().enumerate() {
        let at = ((64 * SIZE + ramp_column(i)) * 8) as usize;
        *slot = half_to_f32(u16::from_le_bytes([data[at], data[at + 1]]));
    }
    out
}

fn expected_level(grey: f32, grade: Grade) -> f32 {
    let scaled = grey * exposure_scale(grade.exposure_ev);
    (tone_map([scaled; 3], grade.tone_map)[0].clamp(0.0, 1.0) * 255.0).round()
}

/// Every tone curve.
const CURVES: [ToneMap; 6] = [
    ToneMap::None,
    ToneMap::Reinhard,
    ToneMap::Aces,
    ToneMap::Neutral,
    ToneMap::Agx,
    ToneMap::AgxPunchy,
];

#[test]
fn the_gpu_applies_the_same_tone_curve_and_exposure_as_the_cpu_reference() {
    let Some(gpu) = gpu() else { return };
    let greys = [0.05, 0.18, 0.5, 1.0, 4.0];
    for tone in CURVES {
        for exposure_ev in [-1.0, 0.0, 1.5] {
            let grade = Grade {
                tone_map: tone,
                exposure_ev,
                ..Grade::default()
            };
            let rendered = grey_ramp(&gpu, greys, grade);
            for (grey, level) in greys.iter().zip(rendered) {
                let expected = expected_level(*grey, grade);
                assert!(
                    (f32::from(level) - expected).abs() <= 2.0,
                    "{tone:?} at {exposure_ev} EV, grey {grey}: GPU {level}, CPU {expected}"
                );
            }
        }
    }
}

#[test]
fn the_gpu_matches_the_cpu_curve_to_half_float_precision_not_just_to_eight_bits() {
    let Some(gpu) = gpu() else { return };
    let greys = [0.05, 0.18, 0.5, 1.0, 4.0];
    for tone in CURVES {
        for exposure_ev in [-1.0, 0.0, 1.5] {
            let grade = Grade {
                tone_map: tone,
                exposure_ev,
                ..Grade::default()
            };
            let rendered = grey_ramp_hdr(&gpu, greys, grade);
            for (grey, value) in greys.iter().zip(rendered) {
                let scaled = grey * exposure_scale(exposure_ev);
                let expected = tone_map([scaled; 3], tone)[0];
                assert!(
                    (value - expected).abs() <= 1.5e-3 * expected.max(1.0),
                    "{tone:?} at {exposure_ev} EV, grey {grey}: GPU {value}, CPU {expected}"
                );
            }
        }
    }
}

#[test]
fn the_gpu_lifts_the_white_as_the_cpu_reference() {
    let Some(gpu) = gpu() else { return };
    let greys = [0.05, 0.18, 0.5, 1.0, 4.0];
    for (white_lift, changes) in [(0.0, false), (0.6, true), (1.0, true)] {
        let grade = Grade {
            tone_map: ToneMap::AgxPunchy,
            white_lift,
            ..Grade::default()
        };
        let rendered = grey_ramp_hdr(&gpu, greys, grade);
        for (grey, value) in greys.iter().zip(rendered) {
            let expected = crate::tonemap::agx_lifted([*grey; 3], white_lift)[0];
            assert!((value - expected).abs() <= 1.5e-3, "{grey} {white_lift}");
        }
        let plain = tone_map([1.0; 3], ToneMap::AgxPunchy)[0];
        assert_eq!(rendered[3] > plain + 0.05, changes, "{rendered:?}");
        // No other curve reads it.
        let aces = |white_lift| {
            let tone_map = ToneMap::Aces;
            let grade = Grade {
                tone_map,
                exposure_ev: 0.0,
                white_lift,
            };
            grey_ramp(&gpu, greys, grade)
        };
        assert_eq!(aces(white_lift), aces(0.0));
    }
}

#[test]
fn a_float_target_keeps_values_above_one_when_no_curve_is_applied() {
    let Some(gpu) = gpu() else { return };
    let values = grey_ramp_hdr(&gpu, [0.5, 1.0, 2.0, 4.0, 8.0], Grade::default());
    for (value, expected) in values.iter().zip([0.5, 1.0, 2.0, 4.0, 8.0]) {
        assert!(
            (value - expected).abs() < 0.01 * expected,
            "{value} against {expected}"
        );
    }
}

#[test]
fn a_filmic_curve_keeps_bright_values_apart_where_clamping_loses_them() {
    let Some(gpu) = gpu() else { return };
    let greys = [0.5, 1.0, 2.0, 4.0, 8.0];
    let clamped = grey_ramp(&gpu, greys, Grade::default());
    assert_eq!(
        clamped[1..],
        [255, 255, 255, 255],
        "everything from 1.0 up clips"
    );
    let aces = grey_ramp(
        &gpu,
        greys,
        Grade {
            tone_map: ToneMap::Aces,
            exposure_ev: 0.0,
            ..Grade::default()
        },
    );
    assert!(
        aces.windows(2).all(|pair| pair[0] < pair[1]),
        "still increasing: {aces:?}"
    );
    assert!(aces[3] < 255 || aces[4] < 255, "{aces:?}");
}

#[test]
fn the_default_grade_changes_nothing() {
    assert_eq!(
        Grade::default(),
        Grade {
            tone_map: ToneMap::None,
            exposure_ev: 0.0,
            ..Grade::default()
        }
    );
    assert!((exposure_scale(0.0) - 1.0).abs() < f32::EPSILON);
    for value in [0.0_f32, 0.3, 1.0, 7.0] {
        let mapped = tone_map([value; 3], ToneMap::None);
        assert!(
            mapped.iter().all(|m| m.to_bits() == value.to_bits()),
            "no curve returns the colour bit for bit"
        );
    }
}

#[test]
fn exposure_is_a_power_of_two_per_stop() {
    assert!((exposure_scale(1.0) - 2.0).abs() < 1e-6);
    assert!((exposure_scale(-2.0) - 0.25).abs() < 1e-6);
    assert!((exposure_scale(3.0) / exposure_scale(2.0) - 2.0).abs() < 1e-6);
}

#[test]
fn the_curves_have_their_known_values_and_the_right_shape() {
    let at = |x: f32, mode| tone_map([x; 3], mode)[0];
    // Reinhard: x / (1 + x).
    assert!((at(1.0, ToneMap::Reinhard) - 0.5).abs() < 1e-6);
    assert!((at(3.0, ToneMap::Reinhard) - 0.75).abs() < 1e-6);
    // The ACES fit at middle grey, worked out by hand from its formula.
    assert!(
        (at(0.18, ToneMap::Aces) - 0.2669).abs() < 1e-4,
        "{}",
        at(0.18, ToneMap::Aces)
    );
    assert!(
        (at(1.0, ToneMap::Aces) - 0.8038).abs() < 1e-4,
        "{}",
        at(1.0, ToneMap::Aces)
    );
    for mode in [ToneMap::Reinhard, ToneMap::Aces] {
        assert!(at(0.0, mode).abs() < 1e-6, "{mode:?} keeps black");
        let samples: Vec<f32> = (0..200).map(|i| at(i as f32 * 0.05, mode)).collect();
        assert!(
            samples.windows(2).all(|w| w[0] <= w[1] + 1e-6),
            "{mode:?} is monotonic"
        );
        assert!(
            samples.iter().all(|v| (0.0..=1.0).contains(v)),
            "{mode:?} stays in 0..=1"
        );
        assert!(at(1000.0, mode) > 0.99, "{mode:?} approaches white");
    }
}

#[test]
fn each_channel_is_mapped_on_its_own() {
    let mapped = tone_map([0.2, 1.0, 4.0], ToneMap::Reinhard);
    assert!((mapped[0] - 0.2 / 1.2).abs() < 1e-6);
    assert!((mapped[1] - 0.5).abs() < 1e-6);
    assert!((mapped[2] - 0.8).abs() < 1e-6);
}

#[test]
fn a_bright_scene_with_a_filmic_curve_matches_its_reference_image() {
    let Some(gpu) = gpu() else { return };
    let cam = camera_at(Vec3::new(0.0, 3.0, 9.0), Vec3::ZERO);
    let light = Light {
        direction: Vec3::new(0.3, -0.8, -0.5),
        ambient: 0.2,
    };
    // Colours brighter than 1.0, as a strong light on a pale surface would give.
    let items = [
        item(0, Vec3::new(-2.5, 0.0, 0.0), [0.6, 2.4, 0.9, 1.0]),
        item(1, Vec3::new(0.0, 0.0, 0.0), [3.0, 3.0, 3.2, 1.0]),
        item(2, Vec3::new(2.5, 0.0, 0.0), [4.0, 0.6, 0.9, 1.0]),
        item(1, Vec3::new(1.0, 0.0, -3.0), [0.9, 1.2, 3.5, 1.0]),
    ];
    let meshes = [
        MeshData::cuboid([0.8, 0.8, 0.8]),
        MeshData::uv_sphere(1.0, 24),
        MeshData::cone(0.8, 1.8, 16),
    ];
    let mut renderer = Renderer::new(&gpu, TextureFormat::Rgba8Unorm).unwrap();
    for mesh in &meshes {
        renderer.add_mesh(&gpu, mesh).unwrap();
    }
    renderer.set_grade(Grade {
        tone_map: ToneMap::Aces,
        exposure_ev: 0.0,
        ..Grade::default()
    });
    let target = gpu
        .create_texture(
            "target",
            SIZE,
            SIZE,
            TextureFormat::Rgba8Unorm,
            TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC,
        )
        .unwrap();
    renderer
        .render(&gpu, &target, &cam, &light, &items, CLEAR)
        .unwrap();
    assert!(gpu.take_errors().is_empty(), "GPU validation must be clean");
    let data = gpu.read_texture(&target).unwrap();
    assert_reference("bright_scene_aces", data, MESH_TOLERANCE);
}
