//! The sun's shadow: the fit of the map to the view as data, then on the GPU a cube casting on
//! a plane (in the shadow, out of it, no acne, contact at the base), the filter softening the
//! edge, a reference picture, and the engine default drawing bit for bit as before materials and
//! shadows existed. Rendering tests need a GPU adapter and skip with a message without one.

use atlas_image::{Image, ReferenceSet, Tolerance};
use atlas_math::{Quat, Real, Transform, Vec3, Vec4};
use atlas_rhi::{Gpu, TextureFormat, TextureUsage};

use crate::lights_tests::{mixed_scene, sky};
use crate::shadow::{fit, view_sphere};
use crate::{Camera, DrawItem, Grade, Light, MeshData, Renderer, SunShadow, ToneMap};

pub(crate) const SIZE: u32 = 256;
/// The lit shader as it was before materials and shadows (the commit before V1-7).
const SHADER_BEFORE: &str = include_str!("../tests/fixtures/lit_before_v1_7.wgsl");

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

pub(crate) fn camera() -> Camera {
    Camera::looking_at(Vec3::new(0.0, 5.0, 5.0), Vec3::ZERO, Vec3::Y)
}

/// A sun travelling towards `+X` and down, steep enough to light the floor well: the cube's
/// shadow falls on its `+X` side, two thirds of its height long.
pub(crate) fn sun() -> Light {
    Light {
        direction: Vec3::new(1.0, -1.5, 0.0),
        ambient: 0.2,
    }
}

/// S0: one map over 20 metres (the references of these tests predate the cascades).
pub(crate) fn settings() -> SunShadow {
    SunShadow {
        cascades: 1,
        distance: 20.0,
        ..SunShadow::default()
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

/// A floor whose top is at y = 0 and a unit cube standing on it at the origin.
pub(crate) fn cube_on_floor(gpu: &Gpu, renderer: &mut Renderer) -> Vec<DrawItem> {
    let floor = renderer
        .add_mesh(gpu, &MeshData::cuboid([5.0, 0.05, 5.0]))
        .unwrap();
    let cube = renderer.add_mesh(gpu, &MeshData::cuboid([0.5; 3])).unwrap();
    vec![
        placed(floor, Vec3::new(0.0, -0.05, 0.0), [0.8, 0.8, 0.8, 1.0]),
        placed(cube, Vec3::new(0.0, 0.5, 0.0), [0.9, 0.5, 0.2, 1.0]),
    ]
}

pub(crate) fn draw(
    gpu: &Gpu,
    renderer: &mut Renderer,
    items: &[DrawItem],
    format: TextureFormat,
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
        .render(gpu, &target, &camera(), &sun(), items, [0.0, 0.0, 0.0, 1.0])
        .unwrap();
    assert!(gpu.take_errors().is_empty(), "GPU validation must be clean");
    gpu.read_texture(&target).unwrap()
}

/// The pixel of world point `p` (column, row).
fn pixel_of(point: Vec3) -> (u32, u32) {
    let view = camera();
    let matrix = atlas_math::Mat4::from_cols_array(&view.view_projection(1.0).map(Real::from));
    let clip = matrix * Vec4::from((point - view.position, 1.0));
    let ndc = clip.truncate() / clip.w;
    let x = (ndc.x * 0.5 + 0.5) * Real::from(SIZE);
    let y = (0.5 - ndc.y * 0.5) * Real::from(SIZE);
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the points are on screen"
    )]
    (x as u32, y as u32)
}

/// The red of world point `p` in a linear 8-bit render.
pub(crate) fn red(pixels: &[u8], p: Vec3) -> u8 {
    let (x, y) = pixel_of(p);
    pixels[((y * SIZE + x) * 4) as usize]
}

#[test]
fn shadow_map_fits_the_view_and_casts_on_the_plane() {
    // As data: the sphere holds the view's corners and does not change size when the camera
    // turns; the map's centre is on the texel grid; a caster towards the light is inside the
    // depth range.
    let c = camera();
    let s = settings();
    let (centre, radius) = view_sphere(&c, 1.0, Real::from(s.distance));
    let turned = Camera {
        rotation: Quat::from_rotation_y(1.0) * c.rotation,
        ..c
    };
    let (_, turned_radius) = view_sphere(&turned, 1.0, Real::from(s.distance));
    assert!(
        (radius - turned_radius).abs() < 1e-9,
        "rotation-invariant size"
    );
    let tan = (c.fov_y * 0.5).tan();
    let forward = c.rotation * Vec3::NEG_Z;
    let right = c.rotation * Vec3::X;
    let up = c.rotation * Vec3::Y;
    for depth in [c.near, Real::from(s.distance)] {
        for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            let corner =
                c.position + forward * depth + right * (sx * tan * depth) + up * (sy * tan * depth);
            assert!(
                (corner - centre).length() <= radius + 1e-6,
                "corner {corner:?}"
            );
        }
    }
    // A caster far up the sun's ray through the origin, outside the view sphere.
    let high = -sun().direction.normalize() * 60.0;
    let view = fit(&c, 1.0, sun().direction, &s, 2048, &[(high, 1.0)]).unwrap();
    let depth_of = |p: Vec3| (view.world_to_clip * Vec4::from((p, 1.0))).z;
    assert!(
        (0.0..=1.0).contains(&depth_of(high)),
        "the caster is in range"
    );
    assert!(
        depth_of(high) > depth_of(Vec3::ZERO),
        "nearer the light is deeper"
    );
    let snapped = view.world_to_clip * Vec4::from((view.centre, 1.0));
    assert!(snapped.x.abs() < 1e-9 && snapped.y.abs() < 1e-9);
    let moved = Camera {
        position: c.position + Vec3::new(view.texel * 0.3, 0.0, 0.0),
        ..c
    };
    let after = fit(&moved, 1.0, sun().direction, &s, 2048, &[(high, 1.0)]).unwrap();
    let shift = after.centre - view.centre;
    let in_texels = |v: Real| (v / view.texel - (v / view.texel).round()).abs() < 1e-6;
    let light = crate::shadow::light_basis(sun().direction);
    assert!(
        in_texels(shift.dot(light.0)) && in_texels(shift.dot(light.1)),
        "the map moves by whole texels: {shift:?}"
    );

    // On the GPU: the floor in the cube's shadow is darker than the floor in the sun.
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(&gpu, TextureFormat::Rgba8Unorm).unwrap();
    let items = cube_on_floor(&gpu, &mut r);
    r.set_sun_shadow(Some(settings()));
    let pixels = draw(&gpu, &mut r, &items, TextureFormat::Rgba8Unorm);
    assert!(r.last_shadow_view().is_some(), "the frame drew the shadow");
    let lit = red(&pixels, Vec3::new(-2.0, 0.0, 1.5));
    let shaded = red(&pixels, Vec3::new(0.9, 0.0, 0.0));
    assert!(
        f32::from(shaded) < 0.45 * f32::from(lit),
        "shadow {shaded} against sunlit {lit}"
    );
    // Without the shadow the same point is lit.
    r.set_sun_shadow(None);
    let unshadowed = draw(&gpu, &mut r, &items, TextureFormat::Rgba8Unorm);
    assert!(r.last_shadow_view().is_none());
    assert!(red(&unshadowed, Vec3::new(0.9, 0.0, 0.0)) + 2 >= lit);
}

#[test]
fn shadow_has_no_acne_with_bias_and_normal_offset() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(&gpu, TextureFormat::Rgba8Unorm).unwrap();
    let items = cube_on_floor(&gpu, &mut r);
    let floor = &items[..1];
    // The sunlit floor, sampled on a grid away from the cube: one value everywhere.
    let spread = |pixels: &[u8]| {
        let mut values = Vec::new();
        for i in 0..9 {
            for j in 0..5 {
                let p = Vec3::new(-3.0 + 0.4 * Real::from(i), 0.0, -1.0 + 0.5 * Real::from(j));
                values.push(red(pixels, p));
            }
        }
        let lo = values.iter().copied().min().unwrap_or(0);
        let hi = values.iter().copied().max().unwrap_or(0);
        (lo, hi)
    };
    r.set_sun_shadow(Some(settings()));
    let (lo, hi) = spread(&draw(&gpu, &mut r, floor, TextureFormat::Rgba8Unorm));
    r.set_sun_shadow(None);
    let (plain, _) = spread(&draw(&gpu, &mut r, floor, TextureFormat::Rgba8Unorm));
    assert!(
        hi - lo <= 1 && lo + 1 >= plain,
        "no acne: {lo}..{hi}, unshadowed {plain}"
    );

    // A larger depth bias alone also keeps the sunlit floor clean at this angle.
    r.set_sun_shadow(Some(SunShadow {
        normal_offset: 0.0,
        depth_bias: 3.0,
        ..settings()
    }));
    let (lo, hi) = spread(&draw(&gpu, &mut r, floor, TextureFormat::Rgba8Unorm));
    assert!(
        hi - lo <= 1 && lo + 1 >= plain,
        "bias alone: {lo}..{hi}, unshadowed {plain}"
    );

    // Without bias or offset the floor shadows itself: the test can see acne.
    r.set_sun_shadow(Some(SunShadow {
        depth_bias: 0.0,
        normal_offset: 0.0,
        slope_bias: 0.0,
        ..settings()
    }));
    let (lo, hi) = spread(&draw(&gpu, &mut r, floor, TextureFormat::Rgba8Unorm));
    assert!(
        lo + 4 < plain || hi - lo > 4,
        "acne without bias: {lo}..{hi}"
    );

    // Contact: right next to the cube's base, on its shadow side, the floor is dark (the bias
    // does not detach the shadow from its caster).
    r.set_sun_shadow(Some(settings()));
    let pixels = draw(&gpu, &mut r, &items, TextureFormat::Rgba8Unorm);
    let lit = red(&pixels, Vec3::new(-2.0, 0.0, 1.5));
    let contact = red(&pixels, Vec3::new(0.56, 0.0, 0.3));
    assert!(
        f32::from(contact) < 0.5 * f32::from(lit),
        "contact {contact} against sunlit {lit}"
    );
}

#[test]
fn pcf_softens_the_edge() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(&gpu, TextureFormat::Rgba8Unorm).unwrap();
    let items = cube_on_floor(&gpu, &mut r);
    // The floor across the shadow's far edge (near x = 0.5 + 2/3).
    let mut between = |radius: f32| {
        r.set_sun_shadow(Some(SunShadow {
            resolution: 256,
            pcf_radius: radius,
            ..settings()
        }));
        let pixels = draw(&gpu, &mut r, &items, TextureFormat::Rgba8Unorm);
        let lit = red(&pixels, Vec3::new(2.5, 0.0, 0.0));
        let dark = red(&pixels, Vec3::new(0.8, 0.0, 0.0));
        (0..200)
            .map(|i| red(&pixels, Vec3::new(0.9 + 0.003 * Real::from(i), 0.0, 0.0)))
            .filter(|v| *v > dark + 3 && *v + 3 < lit)
            .count()
    };
    let hard = between(0.0);
    let soft = between(2.5);
    assert!(
        soft > hard + 10,
        "a wider filter blends more: {hard} then {soft}"
    );
}

fn assert_reference(name: &str, pixels: Vec<u8>, tolerance: Tolerance) {
    let set = ReferenceSet::from_env(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/reference"));
    let image = Image::new(SIZE, SIZE, pixels).unwrap();
    let outcome = set.check(name, &image, tolerance).unwrap();
    if let atlas_image::Outcome::Matched(m) = outcome {
        println!(
            "reference {name}: PSNR {:.1} dB, SSIM {:.4}, {} pixels differ",
            m.psnr, m.ssim, m.differing_pixels
        );
    }
}

#[test]
fn shadowed_scene_gpu_reference() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(&gpu, TextureFormat::Rgba8UnormSrgb).unwrap();
    let items = cube_on_floor(&gpu, &mut r);
    r.set_lighting(Some(sky()));
    r.set_grade(Grade {
        tone_map: ToneMap::Agx,
        exposure_ev: 0.0,
        ..Grade::default()
    });
    r.set_sun_shadow(Some(settings()));
    let pixels = draw(&gpu, &mut r, &items, TextureFormat::Rgba8UnormSrgb);
    // A shadow edge is where each implementation rounds its own comparisons, as a cut edge.
    let tolerance = Tolerance {
        min_psnr: 35.0,
        min_ssim: 0.995,
    };
    assert_reference("shadow_cube_on_floor", pixels, tolerance);
}

#[test]
fn engine_default_without_materials_or_shadow_is_bit_identical() {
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
        assert!(now.sun_shadow().is_none() && now.material_count() == 0);
        assert!(
            mixed_scene(&gpu, &mut now) == expected,
            "{lighting:?}: the default draws bit for bit as before"
        );

        let mut shadowed = Renderer::new(&gpu, TextureFormat::Rgba8UnormSrgb).unwrap();
        shadowed.set_grade(grade);
        shadowed.set_lighting(lighting);
        // This scene's only shadow is each shape's own at its terminator, which the slope bias
        // removes: without it the shadow path visibly runs.
        shadowed.set_sun_shadow(Some(SunShadow {
            slope_bias: 0.0,
            ..SunShadow::default()
        }));
        let with_shadow = mixed_scene(&gpu, &mut shadowed);
        assert!(with_shadow != expected, "the shadow changes the picture");
        shadowed.set_sun_shadow(None);
        assert!(
            mixed_scene(&gpu, &mut shadowed) == expected,
            "{lighting:?}: without the shadow, the picture is the default again"
        );
    }
}
