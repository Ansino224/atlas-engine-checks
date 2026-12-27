//! The post chain on the GPU: anti-aliasing off draws bit for bit as before, MSAA and FXAA
//! smooth an edge (FXAA leaves flat areas alone), the tone-map pass matches the inline grade, a
//! scaled and sharpened frame lands at display size, and golden pictures of MSAA and FXAA.
//! Rendering tests need a GPU adapter and skip with a message without one.

use atlas_image::{Image, ReferenceSet, Tolerance};
use atlas_math::{Quat, Transform, Vec3};
use atlas_rhi::{Gpu, TextureFormat, TextureUsage};

use crate::aa::{AaMode, RenderSettings, ResolvedAa};
use crate::lights_tests::{mixed_scene, sky};
use crate::tests::{camera_at, gpu, CLEAR, SIZE};
use crate::{DrawItem, Grade, Light, MeshData, Renderer, ToneMap};

const FORMAT: TextureFormat = TextureFormat::Rgba8Unorm;

fn settings(mode: AaMode) -> RenderSettings {
    RenderSettings {
        aa_mode: mode,
        ..RenderSettings::default()
    }
}

/// A light that only reaches the ambient term at full strength: every face is the item colour,
/// so a pixel strictly between that colour and the background is an edge pixel.
fn flat_light() -> Light {
    Light {
        direction: Vec3::new(0.0, 0.0, -1.0),
        ambient: 1.0,
    }
}

/// A white cube turned about the view axis, so its outline crosses the pixel grid at an angle.
fn turned_cube(gpu: &Gpu, renderer: &mut Renderer) -> DrawItem {
    renderer
        .add_mesh(gpu, &MeshData::cuboid([1.2, 1.2, 0.1]))
        .unwrap();
    DrawItem {
        mesh: 0,
        matrix: Transform {
            rotation: Quat::from_rotation_z(0.35),
            ..Transform::default()
        }
        .matrix(),
        color: [1.0, 1.0, 1.0, 1.0],
        texture: None,
        material: None,
    }
}

fn draw(gpu: &Gpu, renderer: &mut Renderer, items: &[DrawItem], size: u32) -> Vec<u8> {
    let target = gpu
        .create_texture(
            "target",
            size,
            size,
            FORMAT,
            TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC,
        )
        .unwrap();
    let camera = camera_at(Vec3::new(0.0, 0.0, 6.0), Vec3::ZERO);
    renderer
        .render(gpu, &target, &camera, &flat_light(), items, CLEAR)
        .unwrap();
    assert!(gpu.take_errors().is_empty(), "GPU validation must be clean");
    gpu.read_texture(&target).unwrap()
}

fn turned_cube_with(gpu: &Gpu, settings: &RenderSettings) -> Vec<u8> {
    let mut renderer = Renderer::with_settings(gpu, FORMAT, settings).unwrap();
    let cube = turned_cube(gpu, &mut renderer);
    draw(gpu, &mut renderer, &[cube], SIZE)
}

/// Pixels whose red is strictly between the background (0) and the cube (255).
fn between(pixels: &[u8]) -> usize {
    pixels.chunks(4).filter(|p| p[0] > 8 && p[0] < 247).count()
}

/// The red of the pixels whose 3x3 neighbourhood is one value in `reference`: the flat areas.
fn flat_pixels(reference: &[u8], size: u32) -> Vec<usize> {
    let red = |x: u32, y: u32| reference[((y * size + x) * 4) as usize];
    let mut flat = Vec::new();
    for y in 1..size - 1 {
        for x in 1..size - 1 {
            let centre = red(x, y);
            let uniform = (0..3).all(|j| (0..3).all(|i| red(x + i - 1, y + j - 1) == centre));
            if uniform {
                flat.push(((y * size + x) * 4) as usize);
            }
        }
    }
    flat
}

#[test]
fn aa_off_output_is_bit_identical() {
    let Some(gpu) = gpu() else { return };
    let grade = Grade {
        tone_map: ToneMap::Agx,
        exposure_ev: 0.5,
        ..Grade::default()
    };
    for lighting in [None, Some(sky())] {
        let mut plain = Renderer::new(&gpu, TextureFormat::Rgba8UnormSrgb).unwrap();
        plain.set_grade(grade);
        plain.set_lighting(lighting);
        let expected = mixed_scene(&gpu, &mut plain);

        let off = settings(AaMode::None);
        let mut renderer =
            Renderer::with_settings(&gpu, TextureFormat::Rgba8UnormSrgb, &off).unwrap();
        assert_eq!(renderer.aa(), ResolvedAa::OFF);
        assert!(renderer.take_aa_warnings().is_empty());
        renderer.set_grade(grade);
        renderer.set_lighting(lighting);
        assert!(
            mixed_scene(&gpu, &mut renderer) == expected,
            "{lighting:?}: anti-aliasing off draws bit for bit as before"
        );
        let graph = renderer.frame_graph_json();
        assert!(
            !graph.contains("tonemap") && !graph.contains("aa."),
            "{graph}"
        );
    }
}

#[test]
fn msaa_4x_smooths_an_edge() {
    let Some(gpu) = gpu() else { return };
    let off = turned_cube_with(&gpu, &settings(AaMode::None));
    let four = turned_cube_with(
        &gpu,
        &RenderSettings {
            msaa_samples: 4,
            ..settings(AaMode::Msaa)
        },
    );
    let (a, b) = (between(&off), between(&four));
    assert!(a < 4, "one sample draws hard edges: {a} edge pixels");
    assert!(b > 40, "four samples blend the edge: {b} edge pixels");
    // The middle of the face and a corner of the background are unchanged.
    for (x, y) in [(64, 64), (2, 2)] {
        let at = ((y * SIZE + x) * 4) as usize;
        assert_eq!(off[at..at + 4], four[at..at + 4], "pixel ({x}, {y})");
    }
}

#[test]
fn fxaa_smooths_an_edge_and_keeps_flat_areas() {
    let Some(gpu) = gpu() else { return };
    let off = turned_cube_with(&gpu, &settings(AaMode::None));
    let fxaa = turned_cube_with(&gpu, &settings(AaMode::Fxaa));
    let (a, b) = (between(&off), between(&fxaa));
    assert!(b > a + 40, "FXAA blends the edge: {a} then {b} edge pixels");
    let flat = flat_pixels(&off, SIZE);
    assert!(
        flat.len() > 8000,
        "the picture has flat areas: {}",
        flat.len()
    );
    for at in flat {
        assert!(
            off[at].abs_diff(fxaa[at]) <= 1,
            "a flat pixel moved: {} then {}",
            off[at],
            fxaa[at]
        );
    }
}

#[test]
fn tone_map_pass_matches_the_inline_grade() {
    let Some(gpu) = gpu() else { return };
    let grade = Grade {
        tone_map: ToneMap::Agx,
        exposure_ev: 0.5,
        ..Grade::default()
    };
    let mut inline = Renderer::new(&gpu, TextureFormat::Rgba8UnormSrgb).unwrap();
    inline.set_grade(grade);
    inline.set_lighting(Some(sky()));
    let expected = mixed_scene(&gpu, &mut inline);

    let pass = ResolvedAa {
        tone_map_pass: true,
        ..ResolvedAa::OFF
    };
    let mut separate = Renderer::with_aa(&gpu, TextureFormat::Rgba8UnormSrgb, pass).unwrap();
    separate.set_grade(grade);
    separate.set_lighting(Some(sky()));
    let got = mixed_scene(&gpu, &mut separate);
    assert!(separate.frame_graph_json().contains("tonemap"));
    // The scene is kept in 16-bit float between the passes: at most a step or two of 8 bits.
    let worst = expected
        .iter()
        .zip(&got)
        .map(|(a, b)| a.abs_diff(*b))
        .max()
        .unwrap_or(0);
    assert!(worst <= 2, "the separate pass differs by {worst}");
    assert!(expected != vec![0; expected.len()], "the scene drew");
}

#[test]
fn a_scaled_sharpened_frame_lands_at_display_size() {
    let Some(gpu) = gpu() else { return };
    let chain = RenderSettings {
        aa_mode: AaMode::Fxaa,
        sharpen: 0.5,
        scale: 0.5,
        ..RenderSettings::default()
    };
    let mut renderer = Renderer::with_settings(&gpu, FORMAT, &chain).unwrap();
    let cube = turned_cube(&gpu, &mut renderer);
    let pixels = draw(&gpu, &mut renderer, &[cube], 96);
    assert_eq!(pixels.len(), 96 * 96 * 4);
    let centre = ((48 * 96 + 48) * 4) as usize;
    assert!(pixels[centre] > 240, "the cube fills the middle");
    assert!(pixels[0] < 8, "the corner is background");
    let graph = renderer.frame_graph_json();
    for pass in ["tonemap", "aa.fxaa", "aa.sharpen"] {
        assert!(graph.contains(pass), "{pass}: {graph}");
    }
    // Scale alone runs the bilinear pass.
    let scaled = RenderSettings {
        aa_mode: AaMode::None,
        scale: 0.5,
        ..RenderSettings::default()
    };
    let mut renderer = Renderer::with_settings(&gpu, FORMAT, &scaled).unwrap();
    let cube = turned_cube(&gpu, &mut renderer);
    let pixels = draw(&gpu, &mut renderer, &[cube], 64);
    assert!(pixels[((32 * 64 + 32) * 4) as usize] > 240);
    assert!(renderer.frame_graph_json().contains("aa.scale"));
}

#[test]
fn a_renderer_with_msaa_follows_its_target_size_and_its_debug_lines() {
    let Some(gpu) = gpu() else { return };
    let mut renderer = Renderer::with_settings(&gpu, FORMAT, &RenderSettings::default()).unwrap();
    let cube = turned_cube(&gpu, &mut renderer);
    for size in [40, 72, 40] {
        renderer.debug_line(
            Vec3::new(-2.0, -1.5, 0.0),
            Vec3::new(2.0, 1.2, 0.0),
            [0.0, 1.0, 0.0, 1.0],
        );
        let pixels = draw(&gpu, &mut renderer, &[cube], size);
        assert_eq!(pixels.len(), (size * size * 4) as usize);
    }
    assert!(renderer.frame_graph_json().contains("debug-lines"));
}

fn assert_reference(name: &str, pixels: Vec<u8>) {
    let set = ReferenceSet::from_env(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/reference"));
    let image = Image::new(SIZE, SIZE, pixels).unwrap();
    // Edge pixels are where each implementation rounds its own coverage.
    let tolerance = Tolerance {
        min_psnr: 35.0,
        min_ssim: 0.99,
    };
    let outcome = set.check(name, &image, tolerance).unwrap();
    if let atlas_image::Outcome::Matched(m) = outcome {
        println!(
            "reference {name}: PSNR {:.1} dB, SSIM {:.4}, {} pixels differ",
            m.psnr, m.ssim, m.differing_pixels
        );
    }
}

#[test]
fn msaa_and_fxaa_gpu_references() {
    let Some(gpu) = gpu() else { return };
    assert_reference(
        "aa_msaa4_turned_cube",
        turned_cube_with(&gpu, &settings(AaMode::Msaa)),
    );
    assert_reference(
        "aa_fxaa_turned_cube",
        turned_cube_with(&gpu, &settings(AaMode::Fxaa)),
    );
}

/// A white square with a slightly darker, turned square in front of it: the edge between them is
/// bright and of low contrast, the kind of detail FXAA's contrast test leaves alone.
fn low_contrast_edge(gpu: &Gpu, settings: &RenderSettings) -> Vec<u8> {
    let mut renderer = Renderer::with_settings(gpu, FORMAT, settings).unwrap();
    let back = turned_cube(gpu, &mut renderer);
    let front = DrawItem {
        matrix: Transform {
            translation: Vec3::new(0.0, 0.0, 0.5),
            rotation: Quat::from_rotation_z(-0.3),
            scale: Vec3::splat(0.5),
        }
        .matrix(),
        color: [0.92, 0.92, 0.92, 1.0],
        ..back
    };
    draw(gpu, &mut renderer, &[back, front], SIZE)
}

#[test]
fn fxaa_leaves_low_contrast_edges_alone() {
    let Some(gpu) = gpu() else { return };
    let off = low_contrast_edge(&gpu, &settings(AaMode::None));
    let fxaa = low_contrast_edge(&gpu, &settings(AaMode::Fxaa));
    // Pixels whose 3x3 neighbourhood holds only the two bright values (and is not flat).
    let red = |x: u32, y: u32| off[((y * SIZE + x) * 4) as usize];
    let mut checked = 0;
    for y in 1..SIZE - 1 {
        for x in 1..SIZE - 1 {
            let values: Vec<u8> = (0..9).map(|k| red(x + k % 3 - 1, y + k / 3 - 1)).collect();
            let lo = values.iter().copied().min().unwrap_or(0);
            let hi = values.iter().copied().max().unwrap_or(0);
            if lo > 200 && hi - lo > 8 {
                let at = ((y * SIZE + x) * 4) as usize;
                assert!(
                    off[at].abs_diff(fxaa[at]) <= 1,
                    "({x}, {y}) on a low-contrast edge moved: {} then {}",
                    off[at],
                    fxaa[at]
                );
                checked += 1;
            }
        }
    }
    assert!(checked > 20, "the edge was seen: {checked} pixels");
}
