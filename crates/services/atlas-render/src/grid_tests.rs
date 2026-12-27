//! The grid pass (alpha blended, depth tested, no depth write) and the overlay pass (drawn over
//! everything, the hidden part faint). GPU tests skip with a message without an adapter.

use atlas_math::{Transform, Vec3};
use atlas_rhi::{Gpu, TextureFormat, TextureUsage};

use crate::{grid_levels, Camera, DrawItem, Grid, Light, MeshData, Renderer};

const SIZE: u32 = 128;
const CLEAR: [f64; 4] = [0.0, 0.0, 0.0, 1.0];
const LIGHT: Light = Light {
    direction: Vec3::new(0.0, 0.0, -1.0),
    ambient: 0.5,
};

fn gpu() -> Option<Gpu> {
    match Gpu::shared_headless() {
        Ok(gpu) => Some(gpu),
        Err(e) => {
            eprintln!("skipping GPU test: {e}");
            None
        }
    }
}

/// Draws with `setup` run on a fresh renderer (a unit cube is mesh 0) and returns the pixels.
fn draw(
    gpu: &Gpu,
    camera: &Camera,
    items: &[DrawItem],
    setup: impl FnOnce(&mut Renderer),
) -> Vec<u8> {
    let mut renderer = Renderer::new(gpu, TextureFormat::Rgba8Unorm).unwrap();
    renderer.add_mesh(gpu, &MeshData::cuboid([0.5; 3])).unwrap();
    setup(&mut renderer);
    let target = gpu
        .create_texture(
            "target",
            SIZE,
            SIZE,
            TextureFormat::Rgba8Unorm,
            TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC,
        )
        .unwrap();
    renderer
        .render(gpu, &target, camera, &LIGHT, items, CLEAR)
        .unwrap();
    assert!(gpu.take_errors().is_empty(), "GPU validation must be clean");
    gpu.read_texture(&target).unwrap()
}

fn pixel(data: &[u8], x: u32, y: u32) -> [u8; 4] {
    let at = ((y * SIZE + x) * 4) as usize;
    [data[at], data[at + 1], data[at + 2], data[at + 3]]
}

fn looking(from: Vec3, to: Vec3) -> Camera {
    Camera::looking_at(from, to, Vec3::Y)
}

fn grid(distance: f64) -> Grid {
    Grid::new(distance)
}

/// The brightest red-minus-blue and blue-minus-red in a band of pixels.
fn tint(
    data: &[u8],
    xs: std::ops::RangeInclusive<u32>,
    ys: std::ops::RangeInclusive<u32>,
) -> (i32, i32) {
    let mut best = (i32::MIN, i32::MIN);
    for y in ys {
        for x in xs.clone() {
            let p = pixel(data, x, y);
            let d = i32::from(p[0]) - i32::from(p[2]);
            best = (best.0.max(d), best.1.max(-d));
        }
    }
    best
}

#[test]
fn grid_pass_does_not_write_depth() {
    let Some(gpu) = gpu() else { return };
    let camera = looking(Vec3::new(0.3, 5.0, 3.3), Vec3::new(0.3, 0.0, 0.3));
    // A white line under the plane, drawn after the grid: it shows only if the grid left the
    // depth alone.
    let data = draw(&gpu, &camera, &[], |r| {
        r.set_grid(grid(6.0));
        r.debug_line(
            Vec3::new(-3.0, -1.0, 0.37),
            Vec3::new(3.0, -1.0, 0.37),
            [1.0; 4],
        );
    });
    let seen = data
        .chunks_exact(4)
        .any(|p| p[0] > 230 && p[1] > 230 && p[2] > 230);
    assert!(
        seen,
        "the line below the grid plane must show through the grid"
    );
}

#[test]
fn grid_fades_with_distance_and_view_angle() {
    let Some(gpu) = gpu() else { return };
    let lit = |data: &[u8], rows: std::ops::Range<u32>| {
        rows.flat_map(|y| (0..SIZE).map(move |x| (x, y)))
            .any(|(x, y)| pixel(data, x, y)[..3].iter().any(|c| *c > 8))
    };
    // From above the grid is drawn near the camera and gone past its fade distance.
    let mut g = grid(6.0);
    g.fade_distance = 12.0;
    let camera = looking(Vec3::new(0.0, 4.0, 10.0), Vec3::new(0.0, 0.0, 0.0));
    let data = draw(&gpu, &camera, &[], |r| r.set_grid(g));
    assert!(lit(&data, SIZE / 2..SIZE), "grid near the camera");
    let far = looking(Vec3::new(0.0, 20.0, 40.0), Vec3::new(0.0, 20.0, 0.0));
    let data = draw(&gpu, &far, &[], |r| r.set_grid(g));
    assert!(
        !lit(&data, 0..SIZE),
        "nothing of the grid past its fade distance"
    );
    // Along the plane the grid fades out instead of shimmering, however far it reaches; farther
    // down the view, at a steeper angle, it is drawn.
    let mut reaching = grid(6.0);
    reaching.fade_distance = 1.0e6;
    let level = looking(Vec3::new(0.0, 2.0, 0.0), Vec3::new(0.0, 2.0, -10.0));
    let data = draw(&gpu, &level, &[], |r| r.set_grid(reaching));
    let mid = SIZE / 2;
    assert!(!lit(&data, mid..mid + 3), "grid at a grazing angle");
    assert!(lit(&data, mid + 40..SIZE), "grid at a steeper angle");
}

#[test]
fn grid_axis_lines_have_axis_colours() {
    let Some(gpu) = gpu() else { return };
    let camera = looking(Vec3::new(0.0, 6.0, 3.0), Vec3::ZERO);
    let data = draw(&gpu, &camera, &[], |r| r.set_grid(grid(6.7)));
    let half = SIZE / 2;
    // The z axis (x = 0) runs down the middle: blue. The x axis (z = 0) crosses it: red.
    let (_, blue) = tint(&data, half - 2..=half + 2, half + 20..=SIZE - 4);
    assert!(blue > 40, "z axis blue by {blue}");
    let (red, _) = tint(&data, half + 20..=half + 40, half - 3..=half + 3);
    assert!(red > 40, "x axis red by {red}");
}

#[test]
fn grid_levels_cross_fade_without_jump() {
    // The weight of each power of ten metres, as seen at one distance.
    let weights = |d: f64| {
        let l = grid_levels(d);
        [0.1, 1.0, 10.0, 100.0, 1000.0].map(|scale: f64| {
            let ratio = (scale / l.step).log10().round();
            match ratio as i32 {
                0 => l.fine,
                1 => 1.0,
                2 => l.coarse,
                _ => 0.0,
            }
        })
    };
    for boundary in [1.0, 10.0, 100.0, 1000.0] {
        let (below, above) = (weights(boundary * 0.999), weights(boundary * 1.001));
        for (a, b) in below.iter().zip(&above) {
            assert!(
                (a - b).abs() < 0.01,
                "{boundary}: {below:?} against {above:?}"
            );
        }
    }
    // Inside a decade the fine level fades out as the coarse one fades in.
    let (near, far) = (grid_levels(1.5), grid_levels(8.0));
    assert!(near.fine > far.fine && near.coarse < far.coarse);
    assert!(near.fine <= 1.0 && far.coarse <= 1.0);
}

#[test]
fn gizmo_pass_draws_over_geometry_with_hidden_part_at_35_percent() {
    let Some(gpu) = gpu() else { return };
    let camera = looking(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO);
    let cube = [DrawItem {
        mesh: 0,
        matrix: Transform::default().matrix(),
        color: [1.0, 0.0, 0.0, 1.0],
        texture: None,
        material: None,
    }];
    let covering = |z: f64| {
        move |r: &mut Renderer| {
            r.overlay_triangle(
                Vec3::new(-9.0 * (5.0 - z) / 5.0, -9.0 * (5.0 - z) / 5.0, z),
                Vec3::new(9.0 * (5.0 - z) / 5.0, -9.0 * (5.0 - z) / 5.0, z),
                Vec3::new(0.0, 9.0 * (5.0 - z) / 5.0, z),
                [1.0, 1.0, 1.0, 1.0],
            );
        }
    };
    let half = SIZE / 2;
    // Behind the cube: faint over the cube, full over the empty background.
    let behind = draw(&gpu, &camera, &cube, covering(-2.0));
    let p = pixel(&behind, half, half);
    assert!(
        (75..=105).contains(&p[1]),
        "hidden part at 35 percent: {p:?}"
    );
    assert!(p[0] > 200, "the cube still shows through: {p:?}");
    assert!(
        pixel(&behind, 4, SIZE - 8)[1] > 240,
        "visible part at full strength"
    );
    // In front of the cube: full strength.
    let front = draw(&gpu, &camera, &cube, covering(2.0));
    assert!(pixel(&front, half, half)[1] > 240);
}

#[test]
fn grid_overlay_and_picking_follow_reverse_z() {
    let Some(gpu) = gpu() else { return };
    // Looking down at a red cube standing on the grid, with a line and an overlay triangle
    // behind it: in reverse-Z (cleared to 0, `GreaterEqual`) the grid shows on the empty ground
    // and is hidden by the cube, the line behind the cube is hidden, and the overlay behind it
    // is faint over the cube and full beside it.
    let camera = looking(Vec3::new(0.0, 4.0, 4.0), Vec3::ZERO);
    let cube = [DrawItem {
        mesh: 0,
        matrix: Transform {
            translation: Vec3::new(0.0, 0.5, 0.0),
            ..Transform::default()
        }
        .matrix(),
        color: [1.0, 0.0, 0.0, 1.0],
        texture: None,
        material: None,
    }];
    let plain = draw(&gpu, &camera, &cube, |_| {});
    let with_grid = draw(&gpu, &camera, &cube, |r| r.set_grid(grid(6.0)));
    let half = SIZE / 2;
    assert_eq!(
        pixel(&plain, half, half),
        pixel(&with_grid, half, half),
        "the grid is hidden behind the cube"
    );
    let ground_changed = (0..SIZE)
        .flat_map(|y| (0..SIZE).map(move |x| (x, y)))
        .any(|(x, y)| pixel(&plain, x, y) != pixel(&with_grid, x, y));
    assert!(ground_changed, "the grid shows on the empty ground");
    let line = draw(&gpu, &camera, &cube, |r| {
        r.debug_line(
            Vec3::new(-0.2, 0.5, -0.8),
            Vec3::new(0.2, 0.5, -0.8),
            [0.0, 1.0, 0.0, 1.0],
        );
    });
    assert_eq!(line, plain, "the line behind the cube is hidden");
    let overlay = draw(&gpu, &camera, &cube, |r| {
        r.overlay_triangle(
            Vec3::new(-3.0, -1.0, -1.5),
            Vec3::new(3.0, -1.0, -1.5),
            Vec3::new(0.0, 3.0, -1.5),
            [0.0, 1.0, 0.0, 1.0],
        );
    });
    // The top of the cube (lit at half strength) under 35 percent of green.
    let over_cube = pixel(&overlay, half, half - 14);
    assert!(
        (60..=100).contains(&over_cube[0]) && (70..=110).contains(&over_cube[1]),
        "faint over the cube: {over_cube:?}"
    );
    let beside = pixel(&overlay, half - 25, half - 17);
    assert!(beside[1] > 240, "full beside the cube: {beside:?}");
}
