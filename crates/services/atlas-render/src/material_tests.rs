//! The standard PBR material: validation and its codes, specular anti-aliasing against its CPU
//! reference, a normal map turning the shading the way its texels say, and a reference picture
//! of a sphere grid (metallic by roughness). Rendering tests need a GPU adapter and skip with a
//! message without one.

use atlas_image::{Image, ReferenceSet, Tolerance};
use atlas_math::{Quat, Real, Transform, Vec3};
use atlas_rhi::{Gpu, TextureFormat, TextureUsage};

use crate::alpha_tests::square;
use crate::{
    specular_aa_roughness, AlphaMode, Camera, DrawItem, Grade, Light, LightKind, LocalLight,
    Material, MeshData, NullRenderer, RenderBackend, Renderer, SceneLighting, ToneMap,
    MIN_ROUGHNESS,
};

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

fn item(mesh: usize, translation: Vec3, material: Option<usize>) -> DrawItem {
    DrawItem {
        mesh,
        matrix: Transform {
            translation,
            ..Transform::default()
        }
        .matrix(),
        color: [1.0; 4],
        texture: None,
        material,
    }
}

#[test]
fn material_values_and_ids_are_checked() {
    let code = |e: atlas_core::AtlasError| e.to_diagnostic().code.to_string();
    let mut null = NullRenderer::new(TextureFormat::Rgba8Unorm);
    for bad in [
        Material {
            roughness: 1.5,
            ..Material::default()
        },
        Material {
            emissive: [-1.0, 0.0, 0.0],
            ..Material::default()
        },
        Material {
            normal_texture: Some(0),
            ..Material::default()
        },
    ] {
        assert_eq!(
            code(null.add_material(&bad).unwrap_err()),
            "ATL-RENDER-0014"
        );
    }
    null.add_mesh(&MeshData::cuboid([0.5; 3])).unwrap();
    let camera = Camera::looking_at(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, Vec3::Y);
    let light = Light {
        direction: Vec3::NEG_Z,
        ambient: 0.2,
    };
    let unknown = [item(0, Vec3::ZERO, Some(0))];
    let error = null
        .render(&camera, &light, &unknown, [0.0; 4])
        .unwrap_err();
    assert_eq!(code(error), "ATL-RENDER-0015");
    let id = null.add_material(&Material::default()).unwrap();
    let stats = null
        .render(
            &camera,
            &light,
            &[
                item(0, Vec3::ZERO, Some(id)),
                item(0, Vec3::X, None),
                item(0, Vec3::Y, Some(id)),
            ],
            [0.0; 4],
        )
        .unwrap();
    assert_eq!(stats.draw_calls, 2, "a material splits the runs of a mesh");
}

#[test]
fn specular_aa_limits_roughness_on_curved_normals() {
    let flat = [0.0; 3];
    for r in [0.1_f32, 0.3, 0.6, 1.0] {
        assert!((specular_aa_roughness(r, flat, flat) - r).abs() < 1e-6);
    }
    assert!((specular_aa_roughness(0.0, flat, flat) - MIN_ROUGHNESS).abs() < 1e-6);
    // The normal turns by a tenth of a radian per pixel: a mirror becomes visibly rough.
    let curved = [0.1, 0.0, 0.0];
    let smooth = specular_aa_roughness(0.05, curved, curved);
    assert!(smooth > 0.2, "{smooth}");
    // More curvature, more roughness, up to the limit.
    let mut last = 0.0;
    for step in [0.05_f32, 0.1, 0.2, 0.4, 1.0, 4.0] {
        let r = specular_aa_roughness(0.05, [step, 0.0, 0.0], [0.0, step, 0.0]);
        assert!(r >= last, "{r} after {last}");
        last = r;
    }
    let ceiling = (0.05_f32.powi(4) + 0.18).sqrt().sqrt();
    assert!((last - ceiling).abs() < 1e-5, "{last} against {ceiling}");
}

const NORMAL_SIZE: u32 = 64;

/// The centre of a lit square seen head on, with `normal_texel` as its normal map (`None`: no
/// map), under a sun coming from `from`, in linear 8-bit red.
fn lit_square(gpu: &Gpu, normal_texel: Option<[u8; 4]>, from: Vec3) -> u8 {
    let mut r = Renderer::new(gpu, TextureFormat::Rgba8Unorm).unwrap();
    let mut mesh = square(1.0, AlphaMode::Opaque);
    mesh.tangents = vec![[1.0, 0.0, 0.0, 1.0]; 4];
    let mesh = r.add_mesh(gpu, &mesh).unwrap();
    let normal_texture = normal_texel.map(|t| r.add_texture(gpu, 1, 1, &t, false).unwrap());
    let material = r
        .add_material(
            gpu,
            &Material {
                roughness: 1.0,
                normal_texture,
                ..Material::default()
            },
        )
        .unwrap();
    let target = gpu
        .create_texture(
            "target",
            NORMAL_SIZE,
            NORMAL_SIZE,
            TextureFormat::Rgba8Unorm,
            TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC,
        )
        .unwrap();
    let camera = Camera::looking_at(Vec3::new(0.0, 0.0, 3.0), Vec3::ZERO, Vec3::Y);
    let light = Light {
        direction: -from,
        ambient: 0.0,
    };
    r.render(
        gpu,
        &target,
        &camera,
        &light,
        &[item(mesh, Vec3::ZERO, Some(material))],
        [0.0; 4],
    )
    .unwrap();
    assert!(gpu.take_errors().is_empty(), "GPU validation must be clean");
    let pixels = gpu.read_texture(&target).unwrap();
    let centre = ((NORMAL_SIZE / 2 * NORMAL_SIZE + NORMAL_SIZE / 2) * 4) as usize;
    pixels[centre]
}

#[test]
fn normal_map_changes_shading_as_expected() {
    let Some(gpu) = gpu() else { return };
    // A sun 45 degrees to the right of the view: the flat square gets cos 45 of it.
    let right = Vec3::new(1.0, 0.0, 1.0).normalize();
    let flat = lit_square(&gpu, None, right);
    let expected = 255.0 * std::f32::consts::FRAC_1_SQRT_2;
    assert!(
        (f32::from(flat) - expected).abs() < 0.05 * expected,
        "flat {flat} against {expected}"
    );
    // A flat texel (0, 0, 1) changes nothing.
    let neutral = lit_square(&gpu, Some([128, 128, 255, 255]), right);
    assert!(flat.abs_diff(neutral) <= 2, "{flat} {neutral}");
    // Normals turned towards the sun (+X, red above half) light more; away, less.
    let towards = lit_square(&gpu, Some([218, 128, 218, 255]), right);
    let away = lit_square(&gpu, Some([38, 128, 218, 255]), right);
    assert!(
        towards > flat + 20 && away + 20 < flat,
        "{away} {flat} {towards}"
    );
    // Green is up the picture, which is +Y on the square: a sun from above lights it more.
    let above = Vec3::new(0.0, 1.0, 1.0).normalize();
    let up = lit_square(&gpu, Some([128, 218, 218, 255]), above);
    let down = lit_square(&gpu, Some([128, 38, 218, 255]), above);
    assert!(up > down + 40, "green up {up}, green down {down}");
}

const GRID_SIZE: u32 = 160;

#[test]
fn material_sphere_grid_gpu_reference() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(&gpu, TextureFormat::Rgba8UnormSrgb).unwrap();
    let sphere = r.add_mesh(&gpu, &MeshData::uv_sphere(0.4, 32)).unwrap();
    r.set_lighting(Some(SceneLighting {
        zenith: [0.2, 0.4, 0.8],
        horizon: [0.7, 0.75, 0.8],
        ground: [0.4, 0.3, 0.2],
        sun_color: [1.0, 0.95, 0.9],
        sun_intensity: 2.0,
        fog_start: 0.0,
        fog_end: 0.0,
        ground_color: [0.35, 0.3, 0.25],
        ground_bounce: 0.5,
        haze: 0.3,
        ambient_shape: 0.5,
        horizon_haze: 1.5,
        ..SceneLighting::default()
    }));
    r.set_grade(Grade {
        tone_map: ToneMap::Agx,
        exposure_ev: 0.0,
        ..Grade::default()
    });
    let mut items = Vec::new();
    for row in 0..4_u8 {
        for column in 0..5_u8 {
            let material = r
                .add_material(
                    &gpu,
                    &Material {
                        base_colour: [0.9, 0.55, 0.25, 1.0],
                        metallic: f32::from(row) / 3.0,
                        roughness: (f32::from(column) + 0.5) / 5.0,
                        ..Material::default()
                    },
                )
                .unwrap();
            let at = Vec3::new(Real::from(column) - 2.0, 1.5 - Real::from(row), 0.0);
            items.push(item(sphere, at, Some(material)));
        }
    }
    let target = gpu
        .create_texture(
            "target",
            GRID_SIZE,
            GRID_SIZE,
            TextureFormat::Rgba8UnormSrgb,
            TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC,
        )
        .unwrap();
    let mut camera = Camera::looking_at(Vec3::new(0.0, 0.0, 7.5), Vec3::ZERO, Vec3::Y);
    camera.rotation = Quat::IDENTITY;
    let light = Light {
        direction: Vec3::new(-0.4, -0.6, -0.7),
        ambient: 0.5,
    };
    r.render(&gpu, &target, &camera, &light, &items, [0.0, 0.0, 0.0, 1.0])
        .unwrap();
    assert!(gpu.take_errors().is_empty(), "GPU validation must be clean");
    let pixels = gpu.read_texture(&target).unwrap();
    let set = ReferenceSet::from_env(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/reference"));
    let image = Image::new(GRID_SIZE, GRID_SIZE, pixels).unwrap();
    // Highlights are a power of a dot product per pixel, as the point and spot lights.
    let tolerance = Tolerance {
        min_psnr: 50.0,
        min_ssim: 0.998,
    };
    if let atlas_image::Outcome::Matched(m) = set
        .check("material_sphere_grid", &image, tolerance)
        .unwrap()
    {
        println!(
            "reference material_sphere_grid: PSNR {:.1} dB, SSIM {:.4}, {} pixels differ",
            m.psnr, m.ssim, m.differing_pixels
        );
    }
}

/// A light held at the eye leaves every pixel of a floor lit with a number: where the light and
/// the eye are the same way, the half vector's cosine may round past one, and WGSL leaves the
/// power of what is then below zero undefined. The shader keeps it at zero; the hosted software
/// adapter gives a number without that too.
#[test]
fn a_light_at_the_eye_leaves_no_pixel_without_a_number() {
    const SIZE: u32 = 256; // fixed: 65 536 directions between the eye and the floor
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(&gpu, TextureFormat::Rgba16Float).unwrap();
    let floor = r
        .add_mesh(&gpu, &MeshData::cuboid([10.0, 0.5, 10.0]))
        .unwrap();
    let material = Material {
        roughness: 0.6,
        ..Material::default()
    };
    let material = r.add_material(&gpu, &material).unwrap();
    let eye = Vec3::new(0.3, 3.0, 1.7);
    r.set_lights(vec![LocalLight {
        kind: LightKind::Point,
        position: eye,
        direction: Vec3::NEG_Y,
        color: [1.0, 1.0, 1.0],
        intensity: 3000.0,
        range: 40.0,
    }]);
    let target = gpu
        .create_texture(
            "target",
            SIZE,
            SIZE,
            TextureFormat::Rgba16Float,
            TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC,
        )
        .unwrap();
    let light = Light {
        direction: Vec3::Y,
        ambient: 0.0,
    };
    let camera = Camera::looking_at(eye, Vec3::ZERO, Vec3::Y);
    let floor = item(floor, Vec3::new(0.0, -0.5, 0.0), Some(material));
    r.render(&gpu, &target, &camera, &light, &[floor], [0.0; 4])
        .unwrap();
    assert!(gpu.take_errors().is_empty(), "GPU validation must be clean");
    let pixels = gpu.read_texture(&target).unwrap();
    // The three colours of each pixel as the bits of half floats: every exponent set is no
    // number, and nothing at all is a pixel the light left out.
    let half = |at: usize| u16::from_le_bytes([pixels[at], pixels[at + 1]]);
    let wrong = |at: usize| half(at) & 0x7c00 == 0x7c00 || half(at) == 0;
    let count = (0..(SIZE * SIZE) as usize)
        .filter(|p| (0..3).any(|c| wrong(p * 8 + c * 2)))
        .count();
    assert_eq!(count, 0, "of {} pixels", SIZE * SIZE);
}
