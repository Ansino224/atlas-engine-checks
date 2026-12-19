//! The outline pass (studio-ux-v2 IC-1): a mask of the outlined meshes and a full-screen pass
//! that colours the pixels within the width around it, so the outline follows the real shape
//! (a sphere's outline is round, its bounding box's corners stay untouched), never covers the
//! object, and the last outline queued wins where two touch. Rendering tests need a GPU adapter
//! and skip with a message without one (`ATLAS_TEST_GPU=software` runs them on the software
//! adapter).

use atlas_math::{Mat4, Vec3};
use atlas_rhi::{Gpu, Texture, TextureFormat, TextureUsage};

use crate::{Camera, DrawItem, Light, MeshData, Outline, Renderer, MAX_OUTLINE_WIDTH};

const SIZE: u32 = 96;
const GREEN: [f32; 3] = [0.0, 1.0, 0.0];
const BLUE: [f32; 3] = [0.0, 0.0, 1.0];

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

fn target(gpu: &Gpu) -> Texture {
    gpu.create_texture(
        "target",
        SIZE,
        SIZE,
        TextureFormat::Rgba8Unorm,
        TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC,
    )
    .unwrap()
}

fn item(mesh: usize, at: Vec3) -> DrawItem {
    DrawItem {
        mesh,
        matrix: Mat4::from_translation(at),
        color: [1.0; 4],
        texture: None,
        material: None,
    }
}

/// Draws `items` and the `outlines` with `samples` per pixel; the RGBA rows.
fn draw(gpu: &Gpu, samples: u32, items: &[DrawItem], outlines: &[Outline]) -> Vec<u8> {
    let mut r = Renderer::with_samples(gpu, TextureFormat::Rgba8Unorm, samples).unwrap();
    r.add_mesh(gpu, &MeshData::uv_sphere(1.0, 32)).unwrap();
    for o in outlines {
        r.outline(*o).unwrap();
    }
    let camera = Camera::looking_at(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, Vec3::Y);
    let light = Light {
        direction: Vec3::new(0.0, 0.0, -1.0),
        ambient: 1.0,
    };
    let t = target(gpu);
    r.render(gpu, &t, &camera, &light, items, [0.0, 0.0, 0.0, 1.0])
        .unwrap();
    assert!(gpu.take_errors().is_empty(), "GPU validation must be clean");
    gpu.read_texture(&t).unwrap()
}

fn pixel(data: &[u8], x: u32, y: u32) -> [u8; 4] {
    let at = ((y * SIZE + x) * 4) as usize;
    [data[at], data[at + 1], data[at + 2], data[at + 3]]
}

fn is_background(p: [u8; 4]) -> bool {
    p[0] < 8 && p[1] < 8 && p[2] < 8
}

fn outline(color: [f32; 3], width: f32) -> Outline {
    Outline {
        mesh: 0,
        matrix: Mat4::IDENTITY,
        color,
        width,
    }
}

#[test]
fn outline_follows_the_silhouette_and_never_covers_the_object() {
    let Some(gpu) = gpu() else { return };
    for samples in [1, 4] {
        let items = [item(0, Vec3::ZERO)];
        let plain = draw(&gpu, samples, &items, &[]);
        let lined = draw(&gpu, samples, &items, &[outline(GREEN, 3.0)]);
        // The object's own pixels and its box on screen.
        let (mut lo, mut hi) = ([SIZE; 2], [0; 2]);
        let mut changed = 0;
        for y in 0..SIZE {
            for x in 0..SIZE {
                let (a, b) = (pixel(&plain, x, y), pixel(&lined, x, y));
                if !is_background(a) {
                    lo = [lo[0].min(x), lo[1].min(y)];
                    hi = [hi[0].max(x), hi[1].max(y)];
                }
                if a != b {
                    changed += 1;
                    assert!(
                        is_background(a) || samples > 1,
                        "the outline covered the object at {x},{y} ({samples} samples)"
                    );
                    assert!(
                        b[1] > b[0] && b[1] > b[2],
                        "{b:?} at {x},{y} is not the outline"
                    );
                }
            }
        }
        assert!(changed > 0, "no outline drawn ({samples} samples)");
        // Just outside the silhouette on the middle row: outlined.
        let mid = u32::midpoint(lo[1], hi[1]);
        let left = pixel(&lined, lo[0] - 2, mid);
        assert!(
            left[1] > 128 && left[0] < 64,
            "{left:?} ({samples} samples)"
        );
        // The corner of the object's box is far from a round silhouette: untouched, so the
        // outline is not a box.
        let corner = pixel(&lined, lo[0] + 1, lo[1] + 1);
        assert!(is_background(corner), "{corner:?} ({samples} samples)");
        // Beyond the width: untouched.
        let far = pixel(&lined, lo[0] - 3 - MAX_OUTLINE_WIDTH as u32, mid);
        assert!(is_background(far), "{far:?}");
    }
}

#[test]
fn a_wider_outline_reaches_farther_and_the_last_queued_wins() {
    let Some(gpu) = gpu() else { return };
    let items = [item(0, Vec3::ZERO)];
    let thin = draw(&gpu, 1, &items, &[outline(GREEN, 1.0)]);
    let wide = draw(&gpu, 1, &items, &[outline(GREEN, 4.0)]);
    let count = |data: &[u8]| {
        (0..SIZE * SIZE)
            .filter(|i| {
                let p = pixel(data, i % SIZE, i / SIZE);
                p[1] > 128 && p[0] < 64 && p[2] < 64
            })
            .count()
    };
    assert!(
        count(&wide) > 2 * count(&thin),
        "{} {}",
        count(&wide),
        count(&thin)
    );
    // The same mesh outlined twice: the colour queued last is the one drawn.
    let both = draw(&gpu, 1, &items, &[outline(GREEN, 3.0), outline(BLUE, 3.0)]);
    assert_eq!(count(&both), 0, "the green outline was replaced");
    assert!((0..SIZE * SIZE).any(|i| pixel(&both, i % SIZE, i / SIZE)[2] > 128));
}

#[test]
fn an_outline_of_an_unknown_mesh_is_refused_and_the_dump_shows_the_passes_only_with_outlines() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(&gpu, TextureFormat::Rgba8Unorm).unwrap();
    let e = r.outline(outline(GREEN, 2.0)).unwrap_err();
    assert_eq!(e.code().to_string(), "ATL-RENDER-0003");
    r.add_mesh(&gpu, &MeshData::uv_sphere(1.0, 8)).unwrap();
    let camera = Camera::looking_at(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, Vec3::Y);
    let light = Light {
        direction: Vec3::NEG_Z,
        ambient: 0.5,
    };
    let t = target(&gpu);
    let items = [item(0, Vec3::ZERO)];
    r.render(&gpu, &t, &camera, &light, &items, [0.0; 4])
        .unwrap();
    assert!(!r.frame_graph_json().contains("outline"));
    // A width above the most is clamped; a non-finite matrix or colour is dropped, like a
    // debug line.
    r.outline(outline(GREEN, 40.0)).unwrap();
    let mut bad = outline(GREEN, 2.0);
    bad.matrix = Mat4::from_translation(Vec3::new(f64::NAN, 0.0, 0.0));
    r.outline(bad).unwrap();
    r.outline(outline([f32::INFINITY, 0.0, 0.0], 2.0)).unwrap();
    assert_eq!(r.pending_outlines(), 1);
    r.render(&gpu, &t, &camera, &light, &items, [0.0; 4])
        .unwrap();
    let dump = r.frame_graph_json();
    assert!(dump.contains("\"name\":\"outline-mask\""), "{dump}");
    assert!(dump.contains("\"name\":\"outline\""), "{dump}");
    // Drawn once and forgotten, like the debug lines.
    r.render(&gpu, &t, &camera, &light, &items, [0.0; 4])
        .unwrap();
    assert!(!r.frame_graph_json().contains("outline"));
}
