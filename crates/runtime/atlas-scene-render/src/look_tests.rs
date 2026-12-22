//! How the default look reads (audit SA-9): a shadow of a neutral floor is bluish but not
//! saturated and keeps a plausible share of the sun's light, and a lit colour reads near the
//! colour that was chosen. Measured on the picture. Rendering tests need a GPU adapter and skip
//! with a message without one (`ATLAS_TEST_GPU=software` draws with the software one).

use atlas_math::{Transform, Vec3};
use atlas_render::{Camera, DrawItem, MeshData, Renderer, ToneMap};
use atlas_rhi::{Gpu, TextureFormat, TextureUsage};

use crate::environment::{apply, default_shading};
use crate::environment_tests::gpu;

const SIZE: u32 = 128;
/// Where the picture is read: on the lit floor, and in the shadow of the hanging slab.
const LIT: Vec3 = Vec3::new(3.0, 0.0, 0.0);
const SHADOWED: Vec3 = Vec3::ZERO;

/// The colours of the lit and of the shadowed floor of `albedo`, as the display bytes (`0..=1`)
/// of the default look, or its scene light with no curve (`linear`).
fn floor(gpu: &Gpu, albedo: [f32; 3], linear: bool) -> [[f64; 3]; 2] {
    let mut s = default_shading();
    let format = if linear {
        // Half the light, so the lit floor stays inside an 8-bit target.
        s.grade.tone_map = ToneMap::None;
        s.grade.exposure_ev = -1.0;
        TextureFormat::Rgba8Unorm
    } else {
        TextureFormat::Rgba8UnormSrgb
    };
    let mut renderer = Renderer::new(gpu, format).unwrap();
    renderer.add_mesh(gpu, &MeshData::cuboid([0.5; 3])).unwrap();
    apply(&mut renderer, Some(&s));
    let placed = |at: Vec3, size: Vec3, c: [f32; 3]| DrawItem {
        mesh: 0,
        matrix: Transform {
            translation: at,
            scale: size,
            ..Transform::default()
        }
        .matrix(),
        color: [c[0], c[1], c[2], 1.0],
        texture: None,
        material: None,
    };
    // The slab hangs up the sun's ray from the origin, beside the line from the camera.
    let items = [
        placed(
            Vec3::new(0.0, -0.1, 0.0),
            Vec3::new(20.0, 0.2, 20.0),
            albedo,
        ),
        placed(-s.light.direction * 5.0, Vec3::new(1.6, 0.1, 1.6), [0.5; 3]),
    ];
    let camera = Camera::looking_at(Vec3::new(0.0, 6.0, 8.0), Vec3::ZERO, Vec3::Y);
    let usage = TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC;
    let target = gpu
        .create_texture("target", SIZE, SIZE, format, usage)
        .unwrap();
    renderer
        .render(gpu, &target, &camera, &s.light, &items, [0.0; 4])
        .unwrap();
    assert!(gpu.take_errors().is_empty(), "GPU validation must be clean");
    let data = gpu.read_texture(&target).unwrap();
    [LIT, SHADOWED].map(|p| {
        let seen = camera.rotation.inverse() * (p - camera.position);
        let tan = (camera.fov_y / 2.0).tan();
        let half = f64::from(SIZE) / 2.0;
        let (x, y) = (
            half + half * seen.x / (-seen.z * tan),
            half - half * seen.y / (-seen.z * tan),
        );
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "both points are on screen"
        )]
        let at = ((y as u32 * SIZE + x as u32) * 4) as usize;
        [0, 1, 2].map(|c| f64::from(data[at + c]) / 255.0)
    })
}

/// How saturated a colour is: 0 grey, 1 with a channel at nothing.
fn saturation(c: [f64; 3]) -> f64 {
    let (lo, hi) = (c[0].min(c[1]).min(c[2]), c[0].max(c[1]).max(c[2]));
    1.0 - lo / hi.max(1.0e-9)
}

fn luminance(c: [f64; 3]) -> f64 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

#[test]
fn a_shadowed_neutral_floor_is_not_saturated() {
    let Some(gpu) = gpu() else { return };
    // The light that reaches the floor, with no curve.
    let [lit, shadow] = floor(&gpu, [0.8; 3], true);
    let ratio = luminance(shadow) / luminance(lit);
    let s = saturation(shadow);
    println!("scene light: lit {lit:?} shadow {shadow:?} ratio {ratio:.3} saturation {s:.3}");
    // A clear sky lights a shadow with a tenth to a fifth of what the sun and the sky give.
    assert!((0.1..=0.2).contains(&ratio), "shadow to lit {ratio:.3}");
    assert!((0.2..=0.55).contains(&s), "bluish, not saturated: {s:.3}");
    assert!(shadow[2] > shadow[0], "the sky is blue: {shadow:?}");
    // What the display shows.
    let [lit, shadow] = floor(&gpu, [0.8; 3], false);
    let s = saturation(shadow);
    println!("display: lit {lit:?} shadow {shadow:?} saturation {s:.3}");
    assert!(s <= 0.4, "shown saturation {s:.3}");
    assert!(saturation(lit) < 0.05, "the lit floor is neutral: {lit:?}");
}

#[test]
fn a_lit_albedo_reads_near_its_colour() {
    let Some(gpu) = gpu() else { return };
    let encode = |v: f64| 1.055 * v.powf(1.0 / 2.4) - 0.055; // the sRGB of a value above 0.0031
    for albedo in [[0.75_f32, 0.4, 0.4], [0.35, 0.42, 0.33], [0.4, 0.4, 0.4]] {
        let [lit, _] = floor(&gpu, albedo, false);
        let chosen = albedo.map(|v| encode(f64::from(v)));
        println!("{albedo:?}: shown {lit:?} chosen {chosen:?}");
        for (shown, want) in lit.iter().zip(chosen) {
            assert!(
                (shown - want).abs() <= 0.1,
                "{albedo:?}: {lit:?} {chosen:?}"
            );
        }
        let kept = saturation(lit) / saturation(chosen).max(0.05);
        assert!(
            saturation(chosen) < 0.05 || kept >= 0.75,
            "{albedo:?} keeps {kept:.2} of its saturation"
        );
    }
}
