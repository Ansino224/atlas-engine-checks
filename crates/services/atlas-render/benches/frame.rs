//! The CPU side of a frame against the number of items (audit 2026-11-28, O1, O12, O13), on the
//! null renderer: it checks the draw list, builds the instance runs and bytes the GPU renderer
//! uploads, and plans the frame graph, without a device. `frame_static` draws `n` static items
//! all in view; `frame_culled` draws the same items with most of them outside the view;
//! `frame_moving` is `frame_static` with a camera that moves every frame; `frame_still` is the
//! same with the items handed over once as things that stay where they are, and
//! `frame_still_close` sees a few hundred of them (T-197). They print what a frame sends;
//! `frame_plan` is a frame without items (the plan and the checks). Run with
//! `cargo bench -p atlas-render --bench frame`.

use atlas_math::{Mat4, Vec3};
use atlas_render::{Camera, DrawItem, FrameStats, Light, MeshData, NullRenderer, RenderBackend};
use atlas_rhi::TextureFormat;

const SIZES: [usize; 2] = [10_000, 100_000];
const CLEAR: [f64; 4] = [0.0, 0.0, 0.0, 1.0];

fn main() {
    divan::main();
}

fn light() -> Light {
    Light {
        direction: Vec3::new(-0.3, -1.0, -0.2),
        ambient: 0.2,
    }
}

/// The side of the square grid of `n` items, two metres apart.
fn side(n: usize) -> f64 {
    (n as f64).sqrt().ceil()
}

/// `n` items on a square grid on the ground, alternating a cuboid and a sphere.
fn items(n: usize) -> Vec<DrawItem> {
    let side = side(n);
    (0..n)
        .map(|i| {
            let f = i as f64;
            DrawItem {
                mesh: i % 2,
                matrix: Mat4::from_translation(Vec3::new(
                    (f % side) * 2.0,
                    0.5,
                    (f / side).floor() * 2.0,
                )),
                color: [1.0; 4],
                texture: None,
                material: None,
            }
        })
        .collect()
}

/// A null renderer with the two meshes, or `None` (and the reason printed) if they fail.
fn renderer() -> Option<NullRenderer> {
    let mut null = NullRenderer::new(TextureFormat::Rgba8UnormSrgb);
    for mesh in [MeshData::cuboid([0.5; 3]), MeshData::uv_sphere(0.5, 16)] {
        if let Err(error) = null.add_mesh(&mesh) {
            eprintln!("the bench mesh is refused: {error}");
            return None;
        }
    }
    Some(null)
}

/// A camera high above the middle of the grid looking down, seeing all of it.
fn overview(n: usize) -> Camera {
    let middle = side(n);
    Camera::looking_at(
        Vec3::new(middle, middle * 2.0, middle + 1.0),
        Vec3::new(middle, 0.0, middle),
        Vec3::Y,
    )
}

/// A camera low over the middle of the grid looking down: it sees a few hundred items.
fn close(n: usize) -> Camera {
    let middle = side(n);
    Camera::looking_at(
        Vec3::new(middle, 20.0, middle + 1.0),
        Vec3::new(middle, 0.0, middle),
        Vec3::Y,
    )
}

/// One frame of `items` seen from `camera`, after a first frame (warm buffers).
fn bench_frame(bencher: divan::Bencher<'_, '_>, camera: &Camera, items: &[DrawItem]) {
    let Some(mut null) = renderer() else {
        return;
    };
    if let Err(error) = null.render(camera, &light(), items, CLEAR) {
        eprintln!("the bench frame fails: {error}");
        return;
    }
    bencher.bench_local(|| null.render(camera, &light(), items, CLEAR));
}

#[divan::bench(args = SIZES, sample_count = 20, sample_size = 1)]
fn frame_static(bencher: divan::Bencher<'_, '_>, n: usize) {
    bench_frame(bencher, &overview(n), &items(n));
}

#[divan::bench(args = SIZES, sample_count = 20, sample_size = 1)]
fn frame_culled(bencher: divan::Bencher<'_, '_>, n: usize) {
    bench_frame(bencher, &close(n), &items(n));
}

/// `camera` a little farther along at each frame.
fn moved(camera: &Camera, step: &mut f64) -> Camera {
    *step += 1.0;
    Camera {
        position: camera.position + Vec3::new(0.013, 0.007, -0.011) * *step,
        ..*camera
    }
}

#[divan::bench(args = SIZES, sample_count = 20, sample_size = 1)]
fn frame_moving(bencher: divan::Bencher<'_, '_>, n: usize) {
    let (items, camera) = (items(n), overview(n));
    let Some(mut null) = renderer() else {
        return;
    };
    let mut step = 0.0;
    let mut frame = || null.render(&moved(&camera, &mut step), &light(), &items, CLEAR);
    if let Err(error) = frame() {
        eprintln!("the bench frame fails: {error}");
        return;
    }
    bencher.bench_local(frame);
}

/// Frames of `n` still items from `camera`, which moves, after a first one that sends them.
fn bench_still(bencher: divan::Bencher<'_, '_>, n: usize, camera: &Camera) {
    let Some(mut null) = renderer() else {
        return;
    };
    let mut step = 0.0;
    let first = null
        .set_still(0, &items(n), &[])
        .and_then(|()| null.render(camera, &light(), &[], CLEAR));
    if let Err(error) = first {
        eprintln!("the bench frame fails: {error}");
        return;
    }
    let first = null.last_writes();
    let mut drawn = FrameStats::default();
    bencher.bench_local(|| {
        let done = null.render(&moved(camera, &mut step), &light(), &[], CLEAR);
        drawn = done.unwrap_or_default();
    });
    let after = null.last_writes();
    println!(
        "{n} still: {} drawn in {} calls; {} bytes at first, then {} a frame with {} instances",
        drawn.instances, drawn.draw_calls, first.bytes, after.bytes, after.instances
    );
}

#[divan::bench(args = SIZES, sample_count = 100, sample_size = 1)]
fn frame_still(bencher: divan::Bencher<'_, '_>, n: usize) {
    bench_still(bencher, n, &overview(n));
}

#[divan::bench(args = SIZES, sample_count = 100, sample_size = 1)]
fn frame_still_close(bencher: divan::Bencher<'_, '_>, n: usize) {
    bench_still(bencher, n, &close(n));
}

/// The group cut in blocks, without a frame: 4 096 is a chunk of the world.
#[divan::bench(args = [4_096, 100_000], sample_count = 20, sample_size = 1)]
fn hand_over(bencher: divan::Bencher<'_, '_>, n: usize) {
    let items = items(n);
    bencher.with_inputs(renderer).bench_local_values(|null| {
        let mut null = null?;
        let done = null.set_still(0, &items, &[]).ok();
        done.map(|()| null)
    });
}

#[divan::bench(sample_count = 100, sample_size = 10)]
fn frame_plan(bencher: divan::Bencher<'_, '_>) {
    bench_frame(bencher, &overview(1), &[]);
}
