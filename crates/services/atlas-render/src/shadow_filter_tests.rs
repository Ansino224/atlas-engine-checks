//! The sun shadow's filters, its slope-scaled bias and the stability of its fit: the filters
//! soften the edge in order, the slope bias cleans a tilted floor that a constant bias alone
//! does not, the shadow texels stay where they are while the camera moves, and a golden picture
//! of the 16-tap disk. Rendering tests need a GPU adapter and skip with a message without one.

use atlas_image::{Image, ReferenceSet, Tolerance};
use atlas_math::{Quat, Real, Transform, Vec3, Vec4};
use atlas_rhi::TextureFormat;

use crate::aa::{RenderSettings, ShadowFilter};
use crate::shadow::fit;
use crate::shadow_tests::{camera, cube_on_floor, draw, gpu, red, settings, sun, SIZE};
use crate::{Camera, DrawItem, Grade, MeshData, Renderer, SunShadow, ToneMap};

/// How many floor pixels across the shadow's far edge are between dark and lit.
fn blended_across_the_edge(renderer: &mut Renderer, gpu: &atlas_rhi::Gpu) -> usize {
    let items = cube_on_floor(gpu, renderer);
    renderer.set_sun_shadow(Some(SunShadow {
        resolution: 256,
        ..settings()
    }));
    let pixels = draw(gpu, renderer, &items, TextureFormat::Rgba8Unorm);
    let lit = red(&pixels, Vec3::new(2.5, 0.0, 0.0));
    let dark = red(&pixels, Vec3::new(0.8, 0.0, 0.0));
    (0..200)
        .map(|i| red(&pixels, Vec3::new(0.9 + 0.003 * Real::from(i), 0.0, 0.0)))
        .filter(|v| *v > dark + 3 && *v + 3 < lit)
        .count()
}

#[test]
fn pcf_softens_the_shadow_edge() {
    let Some(gpu) = gpu() else { return };
    let count = |filter: ShadowFilter| {
        let mut r = Renderer::new(&gpu, TextureFormat::Rgba8Unorm).unwrap();
        r.set_shadow_filter(filter);
        assert_eq!(r.shadow_filter(), filter);
        blended_across_the_edge(&mut r, &gpu)
    };
    let hard = count(ShadowFilter::Hard);
    let pcf = count(ShadowFilter::Pcf3x3);
    let disk = count(ShadowFilter::Disk16);
    assert!(
        pcf > hard + 5,
        "3x3 blends more than one tap: {hard} then {pcf}"
    );
    assert!(
        disk > hard + 5,
        "the disk blends more than one tap: {hard} then {disk}"
    );
    // The settings choose the filter of a new renderer; PCF by default.
    let r = Renderer::with_settings(&gpu, TextureFormat::Rgba8Unorm, &RenderSettings::default())
        .unwrap();
    assert_eq!(r.shadow_filter(), ShadowFilter::Pcf3x3);
    let disk16 = RenderSettings {
        shadow_filter: ShadowFilter::Disk16,
        ..RenderSettings::default()
    };
    let r = Renderer::with_settings(&gpu, TextureFormat::Rgba8Unorm, &disk16).unwrap();
    assert_eq!(r.shadow_filter(), ShadowFilter::Disk16);
}

/// The floor turned about `Z` so the sun meets it at a grazing angle, and the points of a grid on
/// its top face away from its edges.
fn tilted_floor(gpu: &atlas_rhi::Gpu, renderer: &mut Renderer) -> (DrawItem, Vec<Vec3>) {
    let floor = renderer
        .add_mesh(gpu, &MeshData::cuboid([5.0, 0.05, 5.0]))
        .unwrap();
    let rotation = Quat::from_rotation_z(-0.7);
    let item = DrawItem {
        mesh: floor,
        matrix: Transform {
            rotation,
            ..Transform::default()
        }
        .matrix(),
        color: [0.8, 0.8, 0.8, 1.0],
        texture: None,
        material: None,
    };
    let along = rotation * Vec3::X;
    let top = rotation * Vec3::new(0.0, 0.05, 0.0);
    let mut points = Vec::new();
    for i in 0..9 {
        for j in 0..5 {
            let u = -1.6 + 0.4 * Real::from(i);
            let v = -1.0 + 0.5 * Real::from(j);
            points.push(top + along * u + Vec3::Z * v);
        }
    }
    (item, points)
}

#[test]
fn slope_bias_removes_acne_on_a_tilted_floor() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(&gpu, TextureFormat::Rgba8Unorm).unwrap();
    let (floor, points) = tilted_floor(&gpu, &mut r);
    let mut spread = |shadow: Option<SunShadow>| {
        r.set_sun_shadow(shadow);
        let pixels = draw(&gpu, &mut r, &[floor], TextureFormat::Rgba8Unorm);
        let values: Vec<u8> = points.iter().map(|p| red(&pixels, *p)).collect();
        let lo = values.iter().copied().min().unwrap_or(0);
        let hi = values.iter().copied().max().unwrap_or(0);
        (lo, hi)
    };
    let (plain, _) = spread(None);
    let bare = SunShadow {
        depth_bias: 0.0,
        normal_offset: 0.0,
        ..settings()
    };
    let (lo, hi) = spread(Some(SunShadow {
        slope_bias: 0.0,
        ..bare
    }));
    assert!(
        lo + 4 < plain || hi - lo > 4,
        "acne without any bias: {lo}..{hi}, unshadowed {plain}"
    );
    let (lo, hi) = spread(Some(bare));
    assert!(
        hi - lo <= 2 && lo + 2 >= plain,
        "the slope bias alone keeps the tilted floor clean: {lo}..{hi}, unshadowed {plain}"
    );
}

#[test]
fn shadow_fit_is_stable_under_small_camera_moves() {
    let shadow = settings();
    let base = camera();
    let start = fit(&base, 1.0, sun().direction, &shadow, 2048, &[]).unwrap();
    // A fixed world point, in shadow texels of the map.
    let texel_of = |view: &crate::ShadowView, p: Vec3| {
        let clip = view.world_to_clip * Vec4::from((p, 1.0));
        (clip.x * 1024.0, clip.y * 1024.0)
    };
    let points = [
        Vec3::ZERO,
        Vec3::new(3.1, 0.2, -4.7),
        Vec3::new(-7.3, 1.9, 2.2),
    ];
    let fraction = |v: Real| v - v.floor();
    for step in 1..40 {
        let k = Real::from(step);
        // Moves of less than one texel, and small turns.
        let moved = Camera {
            position: base.position
                + Vec3::new(0.37 * k, -0.11 * k, 0.23 * k) * (start.texel / 40.0),
            rotation: Quat::from_rotation_y(0.002 * k) * base.rotation,
            ..base
        };
        let after = fit(&moved, 1.0, sun().direction, &shadow, 2048, &[]).unwrap();
        assert!(
            (after.texel - start.texel).abs() < 1e-12,
            "the texel size does not change"
        );
        for p in points {
            let (a, b) = (texel_of(&start, p), texel_of(&after, p));
            let same = |x: Real, y: Real| {
                let d = (fraction(x) - fraction(y)).abs();
                d < 1e-6 || (1.0 - d) < 1e-6
            };
            assert!(
                same(a.0, b.0) && same(a.1, b.1),
                "step {step}: {p:?} moved inside its texel: {a:?} then {b:?}"
            );
        }
    }
}

#[test]
fn disk_filtered_shadow_gpu_reference() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(&gpu, TextureFormat::Rgba8UnormSrgb).unwrap();
    let items = cube_on_floor(&gpu, &mut r);
    r.set_lighting(Some(crate::lights_tests::sky()));
    r.set_grade(Grade {
        tone_map: ToneMap::Agx,
        exposure_ev: 0.0,
        ..Grade::default()
    });
    r.set_shadow_filter(ShadowFilter::Disk16);
    r.set_sun_shadow(Some(settings()));
    let pixels = draw(&gpu, &mut r, &items, TextureFormat::Rgba8UnormSrgb);
    let set = ReferenceSet::from_env(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/reference"));
    let image = Image::new(SIZE, SIZE, pixels).unwrap();
    let tolerance = Tolerance {
        min_psnr: 35.0,
        min_ssim: 0.995,
    };
    let outcome = set
        .check("shadow_disk16_cube_on_floor", &image, tolerance)
        .unwrap();
    if let atlas_image::Outcome::Matched(m) = outcome {
        println!(
            "reference shadow_disk16_cube_on_floor: PSNR {:.1} dB, SSIM {:.4}",
            m.psnr, m.ssim
        );
    }
}
