//! Contact shadows for the sun (LG-3b): the linear-depth twin and the ray as data, the settings
//! clamped with a coded warning, the depth prepass in the frame graph only while they are on,
//! and on the GPU a bare floor left alone, the contact of a slab 2 cm above a floor restored
//! under a coarse cascade, the frame without them bit for bit the LG-3a frame, and a reference
//! picture. Rendering tests need a GPU adapter and skip with a message without one.

use atlas_config::{Config, Configurable, Layer};
use atlas_image::{Image, ReferenceSet, Tolerance};
use atlas_math::{Mat4, Quat, Real, Transform, Vec3, Vec4};
use atlas_rhi::{Gpu, TextureFormat, TextureUsage};
use proptest::prelude::*;

use crate::contact::{contact_ray, linear_depth};
use crate::lights_tests::sky;
use crate::shadow_tests::gpu;
use crate::{
    contact_shadow_of, Camera, ContactShadow, DrawItem, Light, Material, MeshData, RenderSettings,
    Renderer, ShadowFilter, SunShadow,
};

const SIZE: u32 = 256;
/// The lit shader as LG-3a left it (the commit before LG-3b).
const SHADER_LG3A: &str = include_str!("../tests/fixtures/lit_before_lg3b.wgsl");

proptest! {
    #[test]
    fn linear_depth_matches_the_view_distance(
        at in (-1.0e3..1.0e3_f64, -1.0e3..1.0e3_f64, -1.0e3..1.0e3_f64),
        (yaw, pitch) in (-3.1..3.1_f64, -1.4..1.4_f64),
        near in 0.01..1.0_f64,
        (right, up, how_far) in (-1.0..1.0_f64, -1.0..1.0_f64, 0.0..1.0_f64),
    ) {
        let mut camera = Camera::looking_at(Vec3::new(at.0, at.1, at.2), Vec3::ZERO, Vec3::Y);
        camera.rotation = Quat::from_rotation_y(yaw) * Quat::from_rotation_x(pitch);
        camera.near = near;
        let aspect = 1.5;
        // A point in the view, from just past the near plane to 2 km.
        let distance = near * 1.01 + how_far * how_far * 2.0e3;
        let tan = (camera.fov_y * 0.5).tan();
        let in_view = Vec3::new(right * distance * tan * aspect, up * distance * tan, -distance);
        let rel = camera.rotation * in_view;
        let matrix = Mat4::from_cols_array(&camera.view_projection(aspect).map(Real::from));
        let clip = matrix * Vec4::from((rel, 1.0));
        #[expect(clippy::cast_possible_truncation, reason = "a depth buffer holds f32")]
        let (depth, near32) = ((clip.z / clip.w) as f32, near as f32);
        let linear = Real::from(linear_depth(depth, near32));
        prop_assert!(
            (linear - distance).abs() <= distance * 1.0e-4,
            "{linear} for a view distance of {distance}"
        );
    }
}

#[test]
fn linear_depth_of_the_near_plane_and_of_the_sky() {
    assert!(
        (linear_depth(1.0, 0.1) - 0.1).abs() < 1.0e-7,
        "the near plane"
    );
    assert!((linear_depth(0.5, 0.1) - 0.2).abs() < 1.0e-7);
    assert!(
        linear_depth(0.0, 0.1) > 1.0e30,
        "the cleared depth is infinitely far"
    );
    assert!(linear_depth(-1.0, 0.1) > 1.0e30);
}

#[test]
fn contact_ray_stays_within_its_length() {
    let start = Vec3::new(1.0, 2.0, 3.0);
    for (toward, settings) in [
        (Vec3::new(0.0, 3.0, 0.0), ContactShadow::default()),
        (
            Vec3::new(-1.0, 1.0, 0.5),
            ContactShadow {
                length: 2.0,
                steps: 64,
                thickness: 0.1,
            },
        ),
        (
            Vec3::new(0.2, 0.1, -0.9),
            ContactShadow {
                length: 0.01,
                steps: 4,
                ..ContactShadow::default()
            },
        ),
    ] {
        let points = contact_ray(start, toward, &settings);
        assert_eq!(points.len(), settings.steps as usize, "{settings:?}");
        let length = Real::from(settings.length);
        let unit = toward.normalize();
        let mut last = 0.0;
        for p in &points {
            let along = (*p - start).dot(unit);
            let off = ((*p - start) - unit * along).length();
            assert!(off < 1.0e-9, "on the ray toward the light: {p:?}");
            assert!(along > last, "each sample farther than the one before");
            assert!(along <= length * (1.0 + 1.0e-9), "{along} past {length}");
            last = along;
        }
        assert!(
            (last - length).abs() < 1.0e-9,
            "the last sample is at the end"
        );
        let first = (points[0] - start).length();
        assert!((first - length / Real::from(settings.steps)).abs() < 1.0e-9);
    }
    assert!(
        contact_ray(start, Vec3::ZERO, &ContactShadow::default()).is_empty(),
        "no direction, no ray"
    );
}

#[test]
fn contact_settings_out_of_range_clamp_with_a_coded_warning() {
    let check = |wild: ContactShadow, expected: ContactShadow| {
        let (used, warnings) = wild.resolved();
        assert_eq!(used, expected, "{wild:?}");
        assert_eq!(warnings.len(), 3, "{warnings:?}");
        for (warning, key) in warnings.iter().zip(["length", "steps", "thickness"]) {
            let shown = warning.to_string();
            assert!(shown.contains("ATL-RENDER-0017"), "{shown}");
            assert!(
                shown.contains(&format!("render.shadow.contact.{key}")),
                "{shown}"
            );
        }
    };
    check(
        ContactShadow {
            length: 5.0,
            steps: 1,
            thickness: 0.0,
        },
        ContactShadow {
            length: 2.0,
            steps: 4,
            thickness: 0.005,
        },
    );
    check(
        ContactShadow {
            length: 0.001,
            steps: 100,
            thickness: 7.0,
        },
        ContactShadow {
            length: 0.01,
            steps: 64,
            thickness: 1.0,
        },
    );
    // The edges of each range are kept and warn of nothing.
    for edge in [
        ContactShadow {
            length: 0.01,
            steps: 4,
            thickness: 0.005,
        },
        ContactShadow {
            length: 2.0,
            steps: 64,
            thickness: 1.0,
        },
        ContactShadow::default(),
    ] {
        let (used, warnings) = edge.resolved();
        assert_eq!(used, edge);
        assert!(warnings.is_empty(), "{warnings:?}");
    }
    // A value that is not a number takes the default.
    let (used, warnings) = ContactShadow {
        length: f32::NAN,
        ..ContactShadow::default()
    }
    .resolved();
    assert_eq!(used.length.to_bits(), 0.3_f32.to_bits());
    assert_eq!(warnings.len(), 1);

    // The project keys: on by default with the design's starting values.
    let mut config = Config::new(RenderSettings::specs()).unwrap();
    assert_eq!(contact_shadow_of(&config), Some(ContactShadow::default()));
    for (key, value) in [
        ("render.shadow.contact.length", 0.5.into()),
        ("render.shadow.contact.steps", 32_i64.into()),
        ("render.shadow.contact.thickness", 0.2.into()),
    ] {
        config.set(Layer::Project, key, value).unwrap();
    }
    assert_eq!(
        contact_shadow_of(&config),
        Some(ContactShadow {
            length: 0.5,
            steps: 32,
            thickness: 0.2,
        })
    );
    config
        .set(Layer::Project, "render.shadow.contact", false.into())
        .unwrap();
    assert_eq!(contact_shadow_of(&config), None, "off draws none");

    // The renderer keeps the warnings of the settings it was given.
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(&gpu, TextureFormat::Rgba8Unorm).unwrap();
    r.set_contact_shadow(Some(ContactShadow {
        length: 5.0,
        steps: 1,
        thickness: 0.0,
    }));
    assert_eq!(
        r.contact_shadow(),
        Some(ContactShadow {
            length: 2.0,
            steps: 4,
            thickness: 0.005,
        })
    );
    assert_eq!(r.take_contact_warnings().len(), 3);
    assert!(r.take_contact_warnings().is_empty(), "taken once");
}

/// One cascade over 20 m at 64 texels: a texel of about 40 cm, far too coarse for a 2 cm gap.
fn coarse() -> SunShadow {
    SunShadow {
        resolution: 64,
        cascades: 1,
        distance: 20.0,
        ..SunShadow::default()
    }
}

fn placed(mesh: usize, translation: Vec3, material: Option<usize>) -> DrawItem {
    DrawItem {
        mesh,
        matrix: Transform {
            translation,
            ..Transform::default()
        }
        .matrix(),
        color: [0.8, 0.8, 0.8, 1.0],
        texture: None,
        material,
    }
}

fn target(gpu: &Gpu, format: TextureFormat) -> atlas_rhi::Texture {
    gpu.create_texture(
        "target",
        SIZE,
        SIZE,
        format,
        TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC,
    )
    .unwrap()
}

/// The camera of the slab scene: above the floor on the side away from the sun.
fn slab_camera() -> Camera {
    Camera::looking_at(Vec3::new(1.2, 0.9, 0.0), Vec3::new(0.25, 0.0, 0.0), Vec3::Y)
}

/// The sun of the slab scene: about 41 degrees up, travelling along +x.
fn slab_sun() -> Light {
    Light {
        direction: Vec3::new(1.0, -0.9, 0.2),
        ambient: 0.3,
    }
}

/// A 6 m floor with its top at 0 and a 60 cm square slab 2 cm thick whose underside is 2 cm
/// above it, both with `material` when given.
fn slab_items(gpu: &Gpu, r: &mut Renderer, material: Option<usize>) -> Vec<DrawItem> {
    let floor = r
        .add_mesh(gpu, &MeshData::cuboid([3.0, 0.05, 3.0]))
        .unwrap();
    let slab = r
        .add_mesh(gpu, &MeshData::cuboid([0.3, 0.01, 0.3]))
        .unwrap();
    vec![
        placed(floor, Vec3::new(0.0, -0.05, 0.0), material),
        placed(slab, Vec3::new(0.0, 0.03, 0.0), material),
    ]
}

/// The slab scene drawn with the plain lit model under the coarse cascade, with `contact`; the
/// pixels and the world size of the cascade's texel.
fn slab(gpu: &Gpu, contact: Option<ContactShadow>) -> (Vec<u8>, Real) {
    let mut r = Renderer::new(gpu, TextureFormat::Rgba8Unorm).unwrap();
    r.set_shadow_filter(ShadowFilter::Pcf3x3);
    r.set_sun_shadow(Some(coarse()));
    r.set_contact_shadow(contact);
    let items = slab_items(gpu, &mut r, None);
    let t = target(gpu, TextureFormat::Rgba8Unorm);
    r.render(gpu, &t, &slab_camera(), &slab_sun(), &items, [0.0; 4])
        .unwrap();
    assert!(gpu.take_errors().is_empty());
    let texel = r.last_cascades().map_or(0.0, |c| c.views()[0].texel);
    (gpu.read_texture(&t).unwrap(), texel)
}

/// The byte offset of the pixel `world` is drawn at by `camera`, when on screen.
fn pixel(camera: &Camera, world: Vec3) -> Option<usize> {
    let matrix = Mat4::from_cols_array(&camera.view_projection(1.0).map(Real::from));
    let clip = matrix * Vec4::from((world - camera.position, 1.0));
    let (x, y) = (0.5 + 0.5 * clip.x / clip.w, 0.5 - 0.5 * clip.y / clip.w);
    if clip.w <= 0.0 || !(0.0..1.0).contains(&x) || !(0.0..1.0).contains(&y) {
        return None;
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "on screen"
    )]
    let (col, row) = (
        (x * Real::from(SIZE)) as usize,
        (y * Real::from(SIZE)) as usize,
    );
    Some((row * SIZE as usize + col) * 4)
}

/// The red channel at each of `points` seen from the slab camera.
fn reds(pixels: &[u8], points: &[Vec3]) -> Vec<u8> {
    let camera = slab_camera();
    points
        .iter()
        .filter_map(|p| pixel(&camera, *p))
        .map(|i| pixels[i])
        .collect()
}

#[test]
fn contact_shadow_darkens_the_contact_of_a_thin_plank() {
    let Some(gpu) = gpu() else { return };
    let (off, texel) = slab(&gpu, None);
    let (on, _) = slab(&gpu, Some(ContactShadow::default()));
    assert!(texel > 0.1, "the cascade texel is {texel} m");
    // The floor just past the slab's edge on the side away from the sun, where its shadow
    // falls (the underside 2 cm up, the sun 41 degrees up: about 2 to 4 cm past the edge).
    let mut beside = Vec::new();
    for i in 0..5 {
        for k in -4..=4 {
            beside.push(Vec3::new(
                0.305 + 0.005 * Real::from(i),
                0.0,
                0.05 * Real::from(k),
            ));
        }
    }
    let (lit, dark) = (reds(&off, &beside), reds(&on, &beside));
    assert_eq!(lit.len(), beside.len(), "the contact is on screen");
    let mean = |v: &[u8]| v.iter().map(|x| f64::from(*x)).sum::<f64>() / v.len() as f64;
    assert!(
        mean(&lit) - mean(&dark) >= CONTACT_MARGIN,
        "off {lit:?}, on {dark:?}"
    );
    // The floor farther from the slab than the ray reaches is not touched, bit for bit.
    let mut far = Vec::new();
    for k in -6..=6 {
        let z = 0.1 * Real::from(k);
        far.push(Vec3::new(0.75, 0.0, z));
        far.push(Vec3::new(0.95, 0.0, z));
    }
    for i in -2..=6 {
        let x = 0.1 * Real::from(i);
        far.push(Vec3::new(x, 0.0, 0.75));
        far.push(Vec3::new(x, 0.0, -0.75));
    }
    let (before, after) = (reds(&off, &far), reds(&on, &far));
    assert!(before.len() > 20, "the far floor is on screen");
    assert_eq!(before, after, "past the ray's length nothing changes");
}

/// How much darker (of 255) the floor beside the slab must be with contact shadows on.
const CONTACT_MARGIN: f64 = 30.0;

#[test]
fn contact_shadow_does_not_darken_a_bare_lit_floor() {
    let Some(gpu) = gpu() else { return };
    let cameras = [
        // Looking down from above, then along the floor to the horizon.
        Camera::looking_at(Vec3::new(0.0, 6.0, 2.0), Vec3::ZERO, Vec3::Y),
        Camera::looking_at(
            Vec3::new(0.0, 0.6, 6.0),
            Vec3::new(0.0, 0.0, -40.0),
            Vec3::Y,
        ),
    ];
    let suns = [Vec3::new(0.3, -1.0, 0.2), Vec3::new(1.0, -0.27, 0.0)];
    for (case, camera) in cameras.iter().enumerate() {
        for sun in suns {
            for material in [false, true] {
                let draw = |contact: Option<ContactShadow>| {
                    let mut r = Renderer::new(&gpu, TextureFormat::Rgba8Unorm).unwrap();
                    r.set_sun_shadow(Some(SunShadow::default()));
                    r.set_contact_shadow(contact);
                    let m = material.then(|| r.add_material(&gpu, &Material::default()).unwrap());
                    let floor = r
                        .add_mesh(&gpu, &MeshData::cuboid([60.0, 0.05, 60.0]))
                        .unwrap();
                    let items = [placed(floor, Vec3::new(0.0, -0.05, 0.0), m)];
                    let light = Light {
                        direction: sun,
                        ambient: 0.3,
                    };
                    let t = target(&gpu, TextureFormat::Rgba8Unorm);
                    r.render(&gpu, &t, camera, &light, &items, [0.0; 4])
                        .unwrap();
                    assert!(gpu.take_errors().is_empty());
                    gpu.read_texture(&t).unwrap()
                };
                let off = draw(None);
                let on = draw(Some(ContactShadow::default()));
                let changed = off
                    .chunks_exact(4)
                    .zip(on.chunks_exact(4))
                    .filter(|(a, b)| a != b)
                    .count();
                assert_eq!(
                    changed, 0,
                    "camera {case}, sun {sun:?}, material {material}: no self-shadowing"
                );
            }
        }
    }
}

#[test]
fn contact_off_has_no_prepass_in_the_frame_graph() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(&gpu, TextureFormat::Rgba8Unorm).unwrap();
    let items = slab_items(&gpu, &mut r, None);
    let t = target(&gpu, TextureFormat::Rgba8Unorm);
    let graph = |r: &mut Renderer| {
        r.render(&gpu, &t, &slab_camera(), &slab_sun(), &items, [0.0; 4])
            .unwrap();
        r.frame_graph_json().to_owned()
    };
    r.set_sun_shadow(Some(coarse()));
    let json = graph(&mut r);
    assert!(json.contains("\"name\":\"shadow\""), "{json}");
    assert!(!json.contains("depth-prepass"), "off: no prepass: {json}");
    assert!(!json.contains("contact-depth"), "{json}");
    // On without the sun's shadow: nothing to darken, no prepass.
    r.set_sun_shadow(None);
    r.set_contact_shadow(Some(ContactShadow::default()));
    let json = graph(&mut r);
    assert!(!json.contains("depth-prepass"), "{json}");
    // On, then off again.
    r.set_sun_shadow(Some(coarse()));
    assert!(graph(&mut r).contains("depth-prepass"));
    r.set_contact_shadow(None);
    let json = graph(&mut r);
    assert!(!json.contains("depth-prepass"), "{json}");
    assert!(gpu.take_errors().is_empty());
}

#[test]
fn contact_on_draws_the_prepass_before_the_scene() {
    let Some(gpu) = gpu() else { return };
    for samples in [1, 4] {
        let mut r = Renderer::with_samples(&gpu, TextureFormat::Rgba8Unorm, samples).unwrap();
        r.set_sun_shadow(Some(coarse()));
        r.set_contact_shadow(Some(ContactShadow::default()));
        let items = slab_items(&gpu, &mut r, None);
        let timed = r.set_gpu_timing(&gpu, true).is_ok();
        let t = target(&gpu, TextureFormat::Rgba8Unorm);
        r.render(&gpu, &t, &slab_camera(), &slab_sun(), &items, [0.0; 4])
            .unwrap();
        assert!(gpu.take_errors().is_empty());
        let json = r.frame_graph_json();
        let at = |name: &str| {
            json.find(&format!("\"name\":\"{name}\""))
                .unwrap_or(usize::MAX)
        };
        assert!(at("depth-prepass") < at("scene"), "{samples}: {json}");
        assert!(at("shadow") < at("scene"), "{json}");
        assert!(json.contains("\"contact-depth\""), "{json}");
        if timed {
            let names: Vec<&str> = r.gpu_timings().iter().map(|(n, _)| n.as_str()).collect();
            let prepass = names.iter().position(|n| *n == "depth-prepass");
            let scene = names.iter().position(|n| n.starts_with("scene"));
            assert!(prepass.is_some() && prepass < scene, "{names:?}");
            // The cost at 1280x720 (the module page's numbers): the fastest of eight frames of
            // each group, contact shadows on and then off.
            let wide = gpu
                .create_texture(
                    "wide",
                    1280,
                    720,
                    TextureFormat::Rgba8Unorm,
                    TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC,
                )
                .unwrap();
            for contact in [Some(ContactShadow::default()), None] {
                r.set_contact_shadow(contact);
                let mut fastest: Vec<(String, f64)> = Vec::new();
                for _ in 0..8 {
                    r.render(&gpu, &wide, &slab_camera(), &slab_sun(), &items, [0.0; 4])
                        .unwrap();
                    for (name, ms) in r.gpu_timings() {
                        match fastest.iter_mut().find(|(n, _)| n == name) {
                            Some(entry) => entry.1 = entry.1.min(*ms),
                            None => fastest.push((name.clone(), *ms)),
                        }
                    }
                }
                println!(
                    "1280x720, {samples} samples, contact {}: {fastest:?}",
                    contact.is_some()
                );
            }
        }
    }
}

#[test]
fn contact_off_is_bit_identical_to_the_cascade_frame() {
    let Some(gpu) = gpu() else { return };
    for (lighting, samples) in [(None, 1), (Some(sky()), 1), (None, 4)] {
        let draw = |r: &mut Renderer| {
            r.set_lighting(lighting);
            r.set_sun_shadow(Some(coarse()));
            let items = slab_items(&gpu, r, None);
            let t = target(&gpu, TextureFormat::Rgba8UnormSrgb);
            r.render(&gpu, &t, &slab_camera(), &slab_sun(), &items, [0.0; 4])
                .unwrap();
            assert!(gpu.take_errors().is_empty());
            gpu.read_texture(&t).unwrap()
        };
        let made = || Renderer::with_samples(&gpu, TextureFormat::Rgba8UnormSrgb, samples).unwrap();
        let mut before = made();
        before
            .set_shader_source(
                &gpu,
                &crate::lighting_tests::with_todays_ambient(SHADER_LG3A),
            )
            .unwrap();
        let expected = draw(&mut before);

        let mut now = made();
        assert!(now.contact_shadow().is_none(), "off by default");
        assert!(
            draw(&mut now) == expected,
            "{samples}: off draws the LG-3a frame"
        );
        now.set_contact_shadow(Some(ContactShadow::default()));
        assert!(draw(&mut now) != expected, "on changes the picture");
        now.set_contact_shadow(None);
        assert!(
            draw(&mut now) == expected,
            "off again: the LG-3a frame again"
        );
    }
}

/// The slab scene in the standard material under the scene lighting with 4x MSAA, the slab
/// coloured, seen from close by and low over the corner on the side away from the sun.
fn slab_reference(gpu: &Gpu, contact: Option<ContactShadow>) -> Vec<u8> {
    let mut r = Renderer::with_samples(gpu, TextureFormat::Rgba8UnormSrgb, 4).unwrap();
    r.set_lighting(Some(sky()));
    r.set_sun_shadow(Some(coarse()));
    r.set_contact_shadow(contact);
    let material = r.add_material(gpu, &Material::default()).unwrap();
    let mut items = slab_items(gpu, &mut r, Some(material));
    items[1].color = [0.9, 0.45, 0.2, 1.0];
    let t = target(gpu, TextureFormat::Rgba8UnormSrgb);
    let camera = Camera::looking_at(
        Vec3::new(0.8, 0.35, 0.45),
        Vec3::new(0.25, 0.0, 0.05),
        Vec3::Y,
    );
    r.render(gpu, &t, &camera, &slab_sun(), &items, [0.0, 0.0, 0.0, 1.0])
        .unwrap();
    assert!(gpu.take_errors().is_empty());
    gpu.read_texture(&t).unwrap()
}

#[test]
fn contact_shadow_plank_gpu_reference() {
    let Some(gpu) = gpu() else { return };
    let pixels = slab_reference(&gpu, Some(ContactShadow::default()));
    let before = slab_reference(&gpu, None);
    assert!(pixels != before, "the contact shadow shows");
    if let Ok(dir) = std::env::var("ATLAS_SHADOW_PICTURES") {
        for (name, data) in [
            ("contact_plank_off", &before),
            ("contact_plank_on", &pixels),
        ] {
            let png = crate::encode_png(SIZE, SIZE, data).unwrap();
            std::fs::write(std::path::Path::new(&dir).join(format!("{name}.png")), png).unwrap();
        }
    }
    let set = ReferenceSet::from_env(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/reference"));
    let image = Image::new(SIZE, SIZE, pixels).unwrap();
    let tolerance = Tolerance {
        min_psnr: 35.0,
        min_ssim: 0.995,
    };
    let outcome = set
        .check("contact_shadow_plank", &image, tolerance)
        .unwrap();
    if let atlas_image::Outcome::Matched(m) = outcome {
        println!(
            "reference contact_shadow_plank: PSNR {:.1} dB, SSIM {:.4}",
            m.psnr, m.ssim
        );
    }
}
