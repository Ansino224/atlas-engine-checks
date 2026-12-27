//! The sun's cascades (LG-3a): the splits and the fit of each cascade as data (monotone splits
//! covering the view, the overlap, one cascade equal to the S0 fit, spheres that hold their
//! slices, whole-texel moves, the same matrices far from the origin, per-cascade casters, the
//! clamped settings), then on the GPU the shadow pass in the frame graph, no seam at a split,
//! the slow-pan flicker against its baseline and the long-floor reference picture. Rendering
//! tests need a GPU adapter and skip with a message without one.

use atlas_image::{Image, ReferenceSet, Tolerance};
use atlas_math::{Mat4, Quat, Real, Transform, Vec3, Vec4};
use atlas_rhi::{Gpu, TextureFormat, TextureUsage};
use proptest::prelude::*;

use crate::shadow::{
    cascade_splits, fit, fit_cascades, light_basis, slice_sphere, touches, MAX_CASCADES,
};
use crate::shadow_tests::gpu;
use crate::{Camera, DrawItem, Light, MeshData, Renderer, ShadowFilter, SunShadow};

/// The default cascades over a short distance, so a scene of a few metres reaches several.
fn four(distance: f32) -> SunShadow {
    SunShadow {
        cascades: 4,
        distance,
        first_far: 10.0,
        ..SunShadow::default()
    }
}

fn sun() -> Light {
    Light {
        direction: Vec3::new(1.0, -1.0, 0.3),
        ambient: 0.2,
    }
}

fn corners(camera: &Camera, aspect: Real, near: Real, far: Real) -> Vec<Vec3> {
    let tan = (camera.fov_y * 0.5).tan();
    let forward = camera.rotation * Vec3::NEG_Z;
    let right = camera.rotation * Vec3::X;
    let up = camera.rotation * Vec3::Y;
    let mut out = Vec::new();
    for depth in [near, far] {
        for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            out.push(
                camera.position
                    + forward * depth
                    + right * (sx * tan * aspect * depth)
                    + up * (sy * tan * depth),
            );
        }
    }
    out
}

fn arb_settings() -> impl Strategy<Value = SunShadow> {
    (
        1_u32..=4,
        20.0..2000.0_f32,
        0.0..1.0_f32,
        0.0..0.5_f32,
        0.0..1.0_f32,
    )
        .prop_map(|(cascades, distance, first, overlap, lambda)| SunShadow {
            cascades,
            distance,
            first_far: 1.0 + first * (distance * 0.5 - 1.0).min(199.0),
            overlap,
            lambda,
            ..SunShadow::default()
        })
}

fn arb_camera() -> impl Strategy<Value = (Camera, Real)> {
    (
        prop::array::uniform3(-500.0..500.0_f64),
        -3.1..3.1_f64,
        -1.4..1.4_f64,
        0.4..1.8_f64,
        0.05..1.0_f64,
        0.5..2.5_f64,
    )
        .prop_map(|(at, yaw, pitch, fov, near, aspect)| {
            let camera = Camera {
                position: Vec3::from_array(at),
                rotation: Quat::from_rotation_y(yaw) * Quat::from_rotation_x(pitch),
                fov_y: fov,
                near,
                far: 1_000_000.0,
                ortho_height: None,
            };
            (camera, aspect)
        })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(200))]

    /// Each cascade starts where the one before it starts or later and ends later, the first
    /// starts at the near plane and the last ends at the shadow distance.
    #[test]
    fn cascade_splits_are_monotone_and_cover_near_to_distance(
        settings in arb_settings(),
        near in 0.05..1.0_f64,
    ) {
        let end = Real::from(settings.distance);
        let splits = cascade_splits(near, end, &settings);
        let bounds = splits.as_slice();
        prop_assert_eq!(bounds.len(), settings.cascades as usize);
        prop_assert!((bounds[0].0 - near).abs() < 1e-12);
        prop_assert!((bounds[bounds.len() - 1].1 - end).abs() <= end * 1e-12);
        for (n, f) in bounds {
            prop_assert!(n < f, "{bounds:?}");
        }
        for pair in bounds.windows(2) {
            prop_assert!(pair[1].0 >= pair[0].0 && pair[1].1 > pair[0].1, "{bounds:?}");
            prop_assert!(pair[1].0 <= pair[0].1, "no gap: {bounds:?}");
        }
    }

    /// The bounding sphere of every cascade holds the eight corners of its slice of the view,
    /// and the fitted map holds the sphere's centre.
    #[test]
    fn every_cascade_sphere_contains_its_slice(
        (camera, aspect) in arb_camera(),
        settings in arb_settings(),
    ) {
        let cascades = fit_cascades(&camera, aspect, sun().direction, &settings, 4096, &[])
            .unwrap();
        for (view, (near, far)) in cascades.views().iter().zip(cascades.splits()) {
            let (centre, radius) = slice_sphere(&camera, aspect, *near, *far);
            for corner in corners(&camera, aspect, *near, *far) {
                let gap = (corner - centre).length() - radius;
                prop_assert!(gap <= radius * 1e-9, "{gap} outside, slice {near}..{far}");
            }
            let clip = view.world_to_clip * Vec4::from((centre, 1.0));
            let texel = 2.0 / Real::from(cascades.tile());
            prop_assert!(clip.x.abs() <= texel + 1e-9 && clip.y.abs() <= texel + 1e-9);
            prop_assert!((view.radius - radius).abs() <= radius * 1e-12);
        }
    }
}

#[test]
fn cascade_overlap_matches_the_setting() {
    for overlap in [0.0, 0.1, 0.25, 0.5] {
        let settings = SunShadow {
            overlap,
            ..four(150.0)
        };
        let splits = cascade_splits(0.1, 150.0, &settings);
        let bounds = splits.as_slice();
        assert_eq!(bounds.len(), 4);
        assert!((bounds[0].1 - 10.0).abs() < 1e-9, "the first far bound");
        for pair in bounds.windows(2) {
            let shared = (pair[0].1 - pair[1].0) / pair[0].1;
            assert!(
                (shared - Real::from(overlap)).abs() < 1e-6,
                "overlap {overlap}: {bounds:?}"
            );
        }
    }
    // The practical scheme: lambda 0 is uniform, lambda 1 logarithmic, past the first cascade.
    let uniform = cascade_splits(
        0.1,
        150.0,
        &SunShadow {
            lambda: 0.0,
            overlap: 0.0,
            ..four(150.0)
        },
    );
    let fars: Vec<Real> = uniform.as_slice().iter().map(|b| b.1).collect();
    assert!((fars[1] - (10.0 + 140.0 / 3.0)).abs() < 1e-9, "{fars:?}");
    let log = cascade_splits(
        0.1,
        150.0,
        &SunShadow {
            lambda: 1.0,
            overlap: 0.0,
            ..four(150.0)
        },
    );
    let fars: Vec<Real> = log.as_slice().iter().map(|b| b.1).collect();
    assert!(
        (fars[1] - 10.0 * 15.0_f64.powf(1.0 / 3.0)).abs() < 1e-9,
        "{fars:?}"
    );
}

#[test]
fn one_cascade_equals_the_s0_fit() {
    let camera = Camera::looking_at(Vec3::new(3.0, 5.0, 5.0), Vec3::ZERO, Vec3::Y);
    let settings = SunShadow {
        cascades: 1,
        distance: 20.0,
        ..SunShadow::default()
    };
    let casters = [(Vec3::new(-8.0, 12.0, 0.0), 1.0), (Vec3::ZERO, 0.5)];
    let side = settings.atlas_side(16384);
    assert_eq!(
        side, settings.resolution,
        "one cascade is the whole texture"
    );
    let cascades = fit_cascades(&camera, 1.5, sun().direction, &settings, side, &casters).unwrap();
    let s0 = fit(&camera, 1.5, sun().direction, &settings, side, &casters).unwrap();
    assert_eq!(cascades.views(), &[s0]);
    assert_eq!(cascades.tile(), side);
    assert_eq!(cascades.splits(), &[(camera.near, 20.0)]);
    assert_eq!(cascades.tile_origin(0), (0, 0));
    // More cascades share an atlas twice as wide, kept to the device limit and even.
    let four = SunShadow::default();
    assert_eq!(four.atlas_side(16384), 4096);
    assert_eq!(four.atlas_side(2048), 2048, "each tile halves to fit");
    let odd = SunShadow {
        resolution: 3000,
        ..four
    };
    assert_eq!(odd.atlas_side(5001), 5000);
    let fitted = fit_cascades(&camera, 1.5, sun().direction, &four, 4096, &casters).unwrap();
    assert_eq!(fitted.tile(), 2048);
    assert_eq!(fitted.atlas(), 4096);
    let origins: Vec<(u32, u32)> = (0..4).map(|k| fitted.tile_origin(k)).collect();
    assert_eq!(origins, [(0, 0), (2048, 0), (0, 2048), (2048, 2048)]);
}

#[test]
fn every_cascade_moves_by_whole_texels_under_small_camera_moves() {
    let camera = Camera::looking_at(Vec3::new(0.0, 5.0, 5.0), Vec3::ZERO, Vec3::Y);
    let settings = four(150.0);
    let first = fit_cascades(&camera, 1.0, sun().direction, &settings, 4096, &[]).unwrap();
    let (ax, ay) = light_basis(sun().direction);
    for step in [0.3, 1.7, 5.2] {
        let moved = Camera {
            position: camera.position + Vec3::new(first.views()[0].texel * step, 0.0, 0.01),
            ..camera
        };
        let after = fit_cascades(&moved, 1.0, sun().direction, &settings, 4096, &[]).unwrap();
        for (a, b) in first.views().iter().zip(after.views()) {
            assert_eq!(
                a.texel.to_bits(),
                b.texel.to_bits(),
                "the texel keeps its size"
            );
            let shift = b.centre - a.centre;
            let whole = |v: Real| (v / a.texel - (v / a.texel).round()).abs() < 1e-6;
            assert!(
                whole(shift.dot(ax)) && whole(shift.dot(ay)),
                "step {step}: the cascade moved by {shift:?}, texel {}",
                a.texel
            );
        }
    }
    // Turning the camera does not change any cascade's size.
    let turned = Camera {
        rotation: Quat::from_rotation_y(0.7) * camera.rotation,
        ..camera
    };
    let after = fit_cascades(&turned, 1.0, sun().direction, &settings, 4096, &[]).unwrap();
    for (a, b) in first.views().iter().zip(after.views()) {
        assert_eq!(a.radius.to_bits(), b.radius.to_bits());
    }
}

#[test]
fn cascade_matrices_at_1e9_equal_those_at_the_origin() {
    let settings = four(150.0);
    let camera = Camera::looking_at(Vec3::new(0.3, 5.0, 5.0), Vec3::ZERO, Vec3::Y);
    let offset = Vec3::new(1.0e9, 0.0, -1.0e9);
    let far = Camera {
        position: camera.position + offset,
        ..camera
    };
    let casters = [(Vec3::new(-8.0, 12.0, 0.0), 1.0)];
    let moved = [(casters[0].0 + offset, 1.0)];
    let near = fit_cascades(&camera, 1.0, sun().direction, &settings, 4096, &casters).unwrap();
    let away = fit_cascades(&far, 1.0, sun().direction, &settings, 4096, &moved).unwrap();
    let texel = 2.0 / Real::from(near.tile());
    for (a, b) in near.views().iter().zip(away.views()) {
        let ra = a.world_to_clip * Mat4::from_translation(camera.position);
        let rb = b.world_to_clip * Mat4::from_translation(far.position);
        for column in 0..3 {
            let (ca, cb) = (ra.col(column), rb.col(column));
            assert!(
                (ca - cb).abs().max_element() < 1e-9,
                "{ca:?} against {cb:?}"
            );
        }
        // The camera-relative origin differs at most by the snap of one texel, never by the
        // lost precision of large numbers.
        let (ta, tb) = (ra.col(3), rb.col(3));
        assert!((ta.x - tb.x).abs() <= texel + 1e-6, "{ta:?} against {tb:?}");
        assert!((ta.y - tb.y).abs() <= texel + 1e-6, "{ta:?} against {tb:?}");
        assert!((ta.z - tb.z).abs() < 1e-6, "{ta:?} against {tb:?}");
    }
}

#[test]
fn caster_far_from_a_cascade_is_not_drawn_into_it() {
    let camera = Camera::looking_at(
        Vec3::new(0.0, 2.0, 0.0),
        Vec3::new(0.0, 0.0, -30.0),
        Vec3::Y,
    );
    let settings = four(150.0);
    let near_post = (Vec3::new(0.0, 1.0, -4.0), 1.0);
    let far_post = (Vec3::new(0.0, 1.0, -120.0), 1.0);
    let cascades = fit_cascades(
        &camera,
        1.0,
        sun().direction,
        &settings,
        4096,
        &[near_post, far_post],
    )
    .unwrap();
    let count = |caster: (Vec3, Real)| {
        cascades
            .views()
            .iter()
            .map(|v| touches(v, caster.0, caster.1))
            .collect::<Vec<bool>>()
    };
    let near_in = count(near_post);
    let far_in = count(far_post);
    assert!(near_in[0], "the near post is in the first cascade");
    assert!(
        !far_in[0],
        "the far post is not drawn into the first cascade"
    );
    assert!(far_in[3], "the far post is in the last cascade");

    // The renderer draws each caster only into the cascades it touches.
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(&gpu, TextureFormat::Rgba8Unorm).unwrap();
    r.set_sun_shadow(Some(settings));
    let post = r
        .add_mesh(&gpu, &MeshData::cuboid([0.25, 1.0, 0.25]))
        .unwrap();
    let floor = r
        .add_mesh(&gpu, &MeshData::cuboid([10.0, 0.05, 100.0]))
        .unwrap();
    let items = [
        placed(floor, Vec3::new(0.0, -0.05, -100.0)),
        placed(post, near_post.0),
        placed(post, far_post.0),
    ];
    let target = target(&gpu, 64);
    r.render(&gpu, &target, &camera, &sun(), &items, [0.0; 4])
        .unwrap();
    let drawn = r.cascade_instances();
    assert_eq!(drawn.len(), MAX_CASCADES);
    let expected: Vec<u32> = (0..MAX_CASCADES)
        .map(|k| {
            u32::from(touches(
                &r.last_cascades().unwrap().views()[k],
                near_post.0,
                1.0,
            )) + u32::from(touches(
                &r.last_cascades().unwrap().views()[k],
                far_post.0,
                1.0,
            )) + 1
        })
        .collect();
    assert_eq!(
        drawn.to_vec(),
        expected,
        "the floor plus the posts each cascade touches"
    );
    assert!(gpu.take_errors().is_empty());
}

#[test]
fn cascade_settings_out_of_range_clamp_with_a_coded_warning() {
    let wild = SunShadow {
        cascades: 9,
        first_far: 500.0,
        overlap: 0.9,
        lambda: -1.0,
        ..four(150.0)
    };
    let (used, warnings) = wild.resolved();
    assert_eq!(used.cascades, 4);
    assert!((0.0..=0.5).contains(&used.overlap) && (0.0..=1.0).contains(&used.lambda));
    assert!(
        used.first_far < used.distance,
        "a first bound inside the distance"
    );
    assert_eq!(warnings.len(), 4, "{warnings:?}");
    assert!(warnings
        .iter()
        .all(|w| w.to_string().contains("ATL-RENDER-0017")));
    let none = SunShadow {
        cascades: 0,
        ..four(150.0)
    };
    assert_eq!(none.resolved().0.cascades, 1);
    // A first bound at or past the distance is inconsistent for more than one cascade.
    let past = SunShadow {
        first_far: 30.0,
        ..four(20.0)
    };
    let (used, warnings) = past.resolved();
    assert!(used.first_far < 20.0 && used.first_far >= 1.0);
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].to_string().contains("first_far"));
    // At the distance exactly is inconsistent too; one cascade has no first bound to compare.
    let at = SunShadow {
        first_far: 20.0,
        ..four(20.0)
    };
    assert_eq!(at.resolved().0.first_far.to_bits(), 5.0_f32.to_bits());
    let one = SunShadow {
        cascades: 1,
        first_far: 30.0,
        ..four(20.0)
    };
    assert!(one.resolved().1.is_empty());
    // Settings in range change nothing and warn of nothing.
    let (same, quiet) = four(150.0).resolved();
    assert_eq!(same, four(150.0));
    assert!(quiet.is_empty());
    // A not-a-number takes the default.
    let nan = SunShadow {
        overlap: f32::NAN,
        ..four(150.0)
    };
    let (used, warnings) = nan.resolved();
    assert_eq!(
        used.overlap.to_bits(),
        SunShadow::default().overlap.to_bits()
    );
    assert_eq!(warnings.len(), 1);

    // The renderer keeps the warnings of the settings it was given.
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(&gpu, TextureFormat::Rgba8Unorm).unwrap();
    r.set_sun_shadow(Some(wild));
    assert_eq!(r.sun_shadow().map(|s| s.cascades), Some(4));
    assert_eq!(r.take_shadow_warnings().len(), 4);
    assert!(r.take_shadow_warnings().is_empty(), "taken once");
}

fn placed(mesh: usize, translation: Vec3) -> DrawItem {
    DrawItem {
        mesh,
        matrix: Transform {
            translation,
            ..Transform::default()
        }
        .matrix(),
        color: [0.8, 0.8, 0.8, 1.0],
        texture: None,
        material: None,
    }
}

fn turned(mesh: usize, translation: Vec3, yaw: Real) -> DrawItem {
    DrawItem {
        matrix: Transform {
            translation,
            rotation: Quat::from_rotation_y(yaw),
            ..Transform::default()
        }
        .matrix(),
        ..placed(mesh, translation)
    }
}

fn target(gpu: &Gpu, size: u32) -> atlas_rhi::Texture {
    gpu.create_texture(
        "target",
        size,
        size,
        TextureFormat::Rgba8Unorm,
        TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC,
    )
    .unwrap()
}

#[test]
fn shadow_pass_is_in_the_frame_graph_json() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(&gpu, TextureFormat::Rgba8Unorm).unwrap();
    let floor = r
        .add_mesh(&gpu, &MeshData::cuboid([5.0, 0.05, 5.0]))
        .unwrap();
    let items = [placed(floor, Vec3::ZERO)];
    let camera = Camera::looking_at(Vec3::new(0.0, 5.0, 5.0), Vec3::ZERO, Vec3::Y);
    let t = target(&gpu, 64);
    r.render(&gpu, &t, &camera, &sun(), &items, [0.0; 4])
        .unwrap();
    assert!(
        !r.frame_graph_json().contains("shadow"),
        "no shadow, no pass"
    );
    r.set_sun_shadow(Some(four(50.0)));
    let timed = r.set_gpu_timing(&gpu, true).is_ok();
    r.render(&gpu, &t, &camera, &sun(), &items, [0.0; 4])
        .unwrap();
    let json = r.frame_graph_json();
    assert!(json.contains("\"name\":\"shadow\""), "{json}");
    assert!(json.contains("\"shadow-atlas\""), "{json}");
    let order = json.find("\"name\":\"shadow\"").unwrap_or(usize::MAX);
    let scene = json.find("\"name\":\"scene\"").unwrap_or(0);
    assert!(
        order < scene,
        "the shadow pass comes before the scene: {json}"
    );
    if timed {
        let names: Vec<&str> = r.gpu_timings().iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names.first(), Some(&"shadow"), "{names:?}");
    }
    assert!(gpu.take_errors().is_empty());
}

/// A floor along the view and a rail above it whose shadow stripe runs along the view across
/// the first split (at 10 m), its penumbra under the screen's middle column; the largest step
/// between neighbouring rows of that column from 6 to 16 metres, and the samples.
fn seam_step(gpu: &Gpu, overlap: f32) -> (u8, Vec<u8>) {
    let size = 256;
    let mut r = Renderer::new(gpu, TextureFormat::Rgba8Unorm).unwrap();
    r.set_shadow_filter(ShadowFilter::Pcf3x3);
    r.set_sun_shadow(Some(SunShadow {
        resolution: 256,
        overlap,
        ..four(150.0)
    }));
    let floor = r
        .add_mesh(gpu, &MeshData::cuboid([5.0, 0.05, 30.0]))
        .unwrap();
    let rail = r
        .add_mesh(gpu, &MeshData::cuboid([0.15, 0.15, 30.0]))
        .unwrap();
    let items = [
        placed(floor, Vec3::new(0.0, -0.05, -30.0)),
        placed(rail, Vec3::new(-1.0, 1.0, -30.0)),
    ];
    let camera = Camera::looking_at(
        Vec3::new(0.0, 4.0, 0.0),
        Vec3::new(0.0, 0.0, -20.0),
        Vec3::Y,
    );
    let light = Light {
        direction: Vec3::new(1.0, -1.0, 0.0),
        ambient: 0.2,
    };
    let t = target(gpu, size);
    r.render(gpu, &t, &camera, &light, &items, [0.0; 4])
        .unwrap();
    assert!(gpu.take_errors().is_empty());
    let pixels = gpu.read_texture(&t).unwrap();
    // The rows of the floor from 6 to 16 metres of view distance, down the screen's middle
    // column (the line x = 0, which the camera looks along, so a row changes only the depth).
    let forward = camera.rotation * Vec3::NEG_Z;
    let row_of = |d: Real| {
        let along = (d - camera.position.y * -forward.y) / -forward.z;
        let matrix = Mat4::from_cols_array(&camera.view_projection(1.0).map(Real::from));
        let clip = matrix * Vec4::from((Vec3::new(0.0, 0.0, -along) - camera.position, 1.0));
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "on screen"
        )]
        let row = ((0.5 - 0.5 * clip.y / clip.w) * Real::from(size)) as u32;
        row
    };
    let samples: Vec<u8> = (row_of(16.0)..=row_of(6.0))
        .map(|row| pixels[((row * size + size / 2) * 4) as usize])
        .collect();
    let step = samples
        .windows(2)
        .map(|w| w[0].abs_diff(w[1]))
        .max()
        .unwrap_or(0);
    (step, samples)
}

#[test]
fn cascade_blend_has_no_seam_at_the_split() {
    let Some(gpu) = gpu() else { return };
    let (blended, samples) = seam_step(&gpu, 0.1);
    assert!(samples.len() > 40, "the penumbra is on screen: {samples:?}");
    assert!(
        blended <= SEAM_STEP,
        "a step of {blended} at the split: {samples:?}"
    );
    // Without the overlap the split is a visible step: the test can see a seam (63 when
    // LG-3a landed, blended 7).
    let (hard, samples) = seam_step(&gpu, 0.0);
    assert!(
        hard >= 3 * SEAM_STEP,
        "{hard} against {blended}: {samples:?}"
    );
}

/// The largest luminance step (of 255) allowed between neighbouring rows across a blended
/// split.
const SEAM_STEP: u8 = 10;

/// The slow pan: 32 frames of a camera looking down at a floor, moving sideways an eighth of a
/// cascade-0 texel per frame, with the shadow of a rail outside the view on the floor; the
/// count of pixels that change by more than 8/255 between frames.
fn pan_flicker(gpu: &Gpu, snapped: bool) -> usize {
    let size = 256;
    let mut r = Renderer::new(gpu, TextureFormat::Rgba8Unorm).unwrap();
    r.set_shadow_filter(ShadowFilter::Pcf3x3);
    r.set_sun_shadow(Some(SunShadow {
        resolution: 64,
        first_far: 12.0,
        ..four(150.0)
    }));
    r.set_shadow_snapping(snapped);
    let floor = r
        .add_mesh(gpu, &MeshData::cuboid([30.0, 0.05, 30.0]))
        .unwrap();
    let rail = r
        .add_mesh(gpu, &MeshData::cuboid([0.3, 0.3, 10.0]))
        .unwrap();
    let items = [
        placed(floor, Vec3::new(0.0, -0.05, 0.0)),
        turned(rail, Vec3::new(-6.0, 4.0, 0.0), 0.15),
    ];
    let light = sun();
    let t = target(gpu, size);
    let mut camera = Camera::looking_at(Vec3::new(0.0, 8.0, 0.0), Vec3::ZERO, Vec3::NEG_Z);
    let mut last: Option<Vec<u8>> = None;
    let mut changed = 0;
    let mut step = 0.0;
    for _ in 0..33 {
        r.render(gpu, &t, &camera, &light, &items, [0.0; 4])
            .unwrap();
        let pixels = gpu.read_texture(&t).unwrap();
        if let Some(before) = &last {
            changed += pixels
                .chunks_exact(4)
                .zip(before.chunks_exact(4))
                .filter(|(a, b)| a[0].abs_diff(b[0]) > 8)
                .count();
        } else {
            step = r.last_cascades().unwrap().views()[0].texel / 8.0;
        }
        last = Some(pixels);
        camera.position.x += step;
    }
    assert!(gpu.take_errors().is_empty());
    changed
}

/// The flicker count of the slow pan with snapping on: 0 when LG-3a landed (128 494 without
/// snapping), plus room for another adapter's rounding at an exact texel boundary.
const PAN_BASELINE: usize = 64;

#[test]
fn slow_pan_shadow_flicker_is_below_baseline() {
    let Some(gpu) = gpu() else { return };
    let stable = pan_flicker(&gpu, true);
    let shimmer = pan_flicker(&gpu, false);
    println!("slow pan: {stable} changed pixels snapped, {shimmer} without snapping");
    assert!(
        stable <= PAN_BASELINE,
        "{stable} above the baseline {PAN_BASELINE}"
    );
    assert!(
        shimmer >= 4 * stable.max(25),
        "without snapping the test must see shimmer: {shimmer} against {stable}"
    );
}

/// A 200 m floor with 8 m posts at 5, 40 and 120 m, seen from one end, with a low sun from the
/// side and the fog far away.
fn long_floor(gpu: &Gpu, shadow: SunShadow) -> Vec<u8> {
    let size = 256;
    let mut r = Renderer::new(gpu, TextureFormat::Rgba8UnormSrgb).unwrap();
    r.set_lighting(Some(crate::SceneLighting {
        fog_start: 300.0,
        fog_end: 1000.0,
        ..crate::lights_tests::sky()
    }));
    r.set_grade(crate::Grade {
        tone_map: crate::ToneMap::Agx,
        exposure_ev: 0.0,
        ..crate::Grade::default()
    });
    r.set_sun_shadow(Some(shadow));
    let floor = r
        .add_mesh(gpu, &MeshData::cuboid([12.0, 0.05, 100.0]))
        .unwrap();
    let post = r.add_mesh(gpu, &MeshData::cuboid([0.5, 4.0, 0.5])).unwrap();
    let mut items = vec![placed(floor, Vec3::new(0.0, -0.05, -100.0))];
    for (x, z) in [(-3.0, -5.0), (2.0, -40.0), (-1.0, -120.0)] {
        items.push(placed(post, Vec3::new(x, 4.0, z)));
    }
    let camera = Camera::looking_at(
        Vec3::new(0.0, 3.0, 2.0),
        Vec3::new(0.0, 0.0, -60.0),
        Vec3::Y,
    );
    let light = Light {
        direction: Vec3::new(0.5, -0.6, 1.0),
        ambient: 0.3,
    };
    let t = gpu
        .create_texture(
            "target",
            size,
            size,
            TextureFormat::Rgba8UnormSrgb,
            TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC,
        )
        .unwrap();
    r.render(gpu, &t, &camera, &light, &items, [0.0, 0.0, 0.0, 1.0])
        .unwrap();
    assert!(gpu.take_errors().is_empty());
    gpu.read_texture(&t).unwrap()
}

#[test]
fn shadow_cascades_long_floor_gpu_reference() {
    let Some(gpu) = gpu() else { return };
    let pixels = long_floor(&gpu, SunShadow::default());
    let before = long_floor(
        &gpu,
        SunShadow {
            cascades: 1,
            distance: 50.0,
            ..SunShadow::default()
        },
    );
    assert!(pixels != before, "the cascades reach the far post");
    if let Ok(dir) = std::env::var("ATLAS_SHADOW_PICTURES") {
        for (name, data) in [("s0_long_floor", &before), ("cascades_long_floor", &pixels)] {
            let png = crate::encode_png(256, 256, data).unwrap();
            std::fs::write(std::path::Path::new(&dir).join(format!("{name}.png")), png).unwrap();
        }
    }
    let set = ReferenceSet::from_env(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/reference"));
    let image = Image::new(256, 256, pixels).unwrap();
    let tolerance = Tolerance {
        min_psnr: 35.0,
        min_ssim: 0.995,
    };
    let outcome = set
        .check("shadow_cascades_long_floor", &image, tolerance)
        .unwrap();
    if let atlas_image::Outcome::Matched(m) = outcome {
        println!(
            "reference shadow_cascades_long_floor: PSNR {:.1} dB, SSIM {:.4}",
            m.psnr, m.ssim
        );
    }
}
