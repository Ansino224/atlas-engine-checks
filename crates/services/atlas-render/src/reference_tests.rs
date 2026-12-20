//! Reference images of point and spot lights and of the alpha modes (solid pass only, as the
//! other references): a floor and three shapes under two point lights and a spot, a masked
//! foliage-like quad over a ground, and blended glass in front of an opaque cube.
//! `ATLAS_UPDATE_REFERENCES=1` creates or replaces them. Rendering tests need a GPU adapter and
//! skip with a message without one.

use atlas_image::{Image, ReferenceSet, Tolerance};
use atlas_math::{Quat, Transform, Vec3};
use atlas_rhi::{Gpu, TextureFormat, TextureUsage};

use crate::alpha_tests::square;
use crate::{
    AlphaMode, Camera, DrawItem, Exposure, Grade, Light, LightKind, LocalLight, MeshData, Renderer,
    ToneMap,
};

const SIZE: u32 = 128;

/// The tolerance of the other mesh references (`tests.rs`): a card and the software adapter
/// differ by 74 to 76 dB on a scene of triangles.
const TOLERANCE: Tolerance = Tolerance {
    min_psnr: 60.0,
    min_ssim: 0.999,
};

/// Lit by point and spot lights (a square root, a window and a cone per light and pixel): the
/// card and the software adapter differ by 62.3 dB, SSIM 0.9998 (1745 pixels by a level).
const LIGHTS_TOLERANCE: Tolerance = Tolerance {
    min_psnr: 55.0,
    min_ssim: 0.999,
};

/// A cut edge falls where the filtered alpha crosses the cutoff, which each implementation
/// rounds its own way: the card and the software adapter differ by 41.0 dB, SSIM 0.9988 (the
/// edge pixels of the leaves), as lines do.
const MASK_TOLERANCE: Tolerance = Tolerance {
    min_psnr: 35.0,
    min_ssim: 0.995,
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

fn placed(mesh: usize, translation: Vec3, rotation: Quat, color: [f32; 4]) -> DrawItem {
    DrawItem {
        mesh,
        matrix: Transform {
            translation,
            rotation,
            ..Transform::default()
        }
        .matrix(),
        color,
        texture: None,
        material: None,
    }
}

fn draw(
    gpu: &Gpu,
    renderer: &mut Renderer,
    camera: &Camera,
    light: &Light,
    items: &[DrawItem],
) -> Vec<u8> {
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
        .render(gpu, &target, camera, light, items, [0.02, 0.02, 0.03, 1.0])
        .unwrap();
    assert!(gpu.take_errors().is_empty(), "GPU validation must be clean");
    gpu.read_texture(&target).unwrap()
}

/// A faint ambient (the indoor exposure brightens it 256 times) and no sun: the local lights
/// show.
fn night() -> Light {
    Light {
        direction: Vec3::Y,
        ambient: 0.0002,
    }
}

fn camera() -> Camera {
    Camera::looking_at(Vec3::new(0.0, 4.0, 7.0), Vec3::new(0.0, 0.5, 0.0), Vec3::Y)
}

fn sun() -> Light {
    Light {
        direction: Vec3::new(-0.3, -0.8, -0.5),
        ambient: 0.3,
    }
}

/// Two point lights (warm and cool) and a spot pointing down, over a floor and three shapes,
/// at the indoor exposure.
fn point_and_spot(gpu: &Gpu) -> Vec<u8> {
    let mut r = Renderer::new(gpu, TextureFormat::Rgba8UnormSrgb).unwrap();
    for mesh in [
        MeshData::cuboid([6.0, 0.1, 6.0]),
        MeshData::cuboid([0.5; 3]),
        MeshData::uv_sphere(0.6, 24),
        MeshData::cone(0.5, 1.2, 16),
    ] {
        r.add_mesh(gpu, &mesh).unwrap();
    }
    r.set_grade(Grade {
        tone_map: ToneMap::Aces,
        exposure_ev: Exposure::Indoor.compensation(),
        ..Grade::default()
    });
    let lamp = |position, color| LocalLight {
        kind: LightKind::Point,
        position,
        direction: Vec3::NEG_Y,
        color,
        intensity: 400.0,
        range: 6.0,
    };
    r.set_lights(vec![
        lamp(Vec3::new(-2.0, 1.5, 1.0), [1.0, 0.7, 0.4]),
        lamp(Vec3::new(2.0, 1.5, 1.0), [0.4, 0.6, 1.0]),
        LocalLight {
            kind: LightKind::Spot {
                inner: 15.0_f32.to_radians(),
                outer: 25.0_f32.to_radians(),
            },
            intensity: 2000.0,
            range: 8.0,
            ..lamp(Vec3::new(0.0, 4.0, 0.0), [1.0, 1.0, 1.0])
        },
    ]);
    let white = [0.8, 0.8, 0.8, 1.0];
    let items = [
        placed(0, Vec3::new(0.0, -0.1, 0.0), Quat::IDENTITY, white),
        placed(
            1,
            Vec3::new(-2.0, 0.5, -0.5),
            Quat::from_rotation_y(0.5),
            white,
        ),
        placed(2, Vec3::new(0.0, 0.6, 0.0), Quat::IDENTITY, white),
        placed(
            3,
            Vec3::new(2.0, 0.6, -0.5),
            Quat::from_rotation_x(-1.57),
            white,
        ),
    ];
    draw(gpu, &mut r, &camera(), &night(), &items)
}

/// A foliage-like quad: a leaf pattern cut by its alpha, over a ground.
fn foliage(gpu: &Gpu) -> Vec<u8> {
    let mut r = Renderer::new(gpu, TextureFormat::Rgba8UnormSrgb).unwrap();
    r.add_mesh(gpu, &MeshData::cuboid([6.0, 0.1, 6.0])).unwrap();
    r.add_mesh(gpu, &square(1.2, AlphaMode::Mask { cutoff: 0.5 }))
        .unwrap();
    let leaves: Vec<u8> = (0..16 * 16)
        .flat_map(|i: i32| {
            let (x, y) = (i % 16 - 8, i / 16 - 8);
            let leaf = (x * x + y * y < 40) && (x + y) % 3 != 0;
            [40, 150, 50, if leaf { 255 } else { 0 }]
        })
        .collect();
    let texture = r.add_texture(gpu, 16, 16, &leaves, true).unwrap();
    let quad = DrawItem {
        texture: Some(texture),
        ..placed(1, Vec3::new(0.0, 1.2, 0.0), Quat::IDENTITY, [1.0; 4])
    };
    let ground = placed(
        0,
        Vec3::new(0.0, -0.1, 0.0),
        Quat::IDENTITY,
        [0.6, 0.5, 0.4, 1.0],
    );
    draw(gpu, &mut r, &camera(), &sun(), &[ground, quad])
}

/// Blended glass, tinted blue, in front of an opaque orange cube.
fn glass(gpu: &Gpu) -> Vec<u8> {
    let mut r = Renderer::new(gpu, TextureFormat::Rgba8UnormSrgb).unwrap();
    r.add_mesh(gpu, &MeshData::cuboid([0.6; 3])).unwrap();
    r.add_mesh(gpu, &square(1.0, AlphaMode::Blend)).unwrap();
    let cube = placed(
        0,
        Vec3::new(0.0, 0.6, -0.5),
        Quat::from_rotation_y(0.6),
        [0.9, 0.5, 0.2, 1.0],
    );
    let pane = placed(
        1,
        Vec3::new(0.0, 0.8, 1.0),
        Quat::IDENTITY,
        [0.3, 0.6, 1.0, 0.4],
    );
    draw(gpu, &mut r, &camera(), &sun(), &[pane, cube])
}

#[test]
fn lights_and_alpha_gpu_references() {
    let Some(gpu) = gpu() else { return };
    assert_reference(
        "lights_point_and_spot",
        point_and_spot(&gpu),
        LIGHTS_TOLERANCE,
    );
    assert_reference("alpha_mask_foliage", foliage(&gpu), MASK_TOLERANCE);
    assert_reference("alpha_blend_glass", glass(&gpu), TOLERANCE);
}
