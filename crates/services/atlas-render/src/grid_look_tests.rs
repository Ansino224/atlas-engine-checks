//! How the ground grid reads (audit SA-9): evenly on lit and shadowed, light and dark floors
//! whose top is the grid's own plane. GPU tests skip with a message without an adapter
//! (`ATLAS_TEST_GPU=software` draws with the software one).

use atlas_math::{Transform, Vec3};
use atlas_rhi::{Gpu, TextureFormat, TextureUsage};

use crate::shadow_tests::gpu;
use crate::{Camera, DrawItem, Grid, Light, MeshData, Renderer};

const SIZE: u32 = 128;

/// Draws a floor whose top is at `top`, its left half `left` and its right half `right` (linear
/// greys shown exactly), with the grid of `alpha` (none: without it), into an sRGB target.
fn two_tone_floor(
    gpu: &Gpu,
    camera: &Camera,
    (left, right): (f32, f32),
    grid: bool,
    top: f64,
) -> Vec<u8> {
    if grid {
        return floor_with(gpu, camera, (left, right), top, |_| ());
    }
    floor_drawn(gpu, camera, (left, right), top, None)
}

/// [`two_tone_floor`] with the default grid after `change`.
fn floor_with(
    gpu: &Gpu,
    camera: &Camera,
    floors: (f32, f32),
    top: f64,
    change: impl FnOnce(&mut Grid),
) -> Vec<u8> {
    let mut g = Grid::new(camera.position.y);
    g.axis_alpha = 0.0;
    change(&mut g);
    floor_drawn(gpu, camera, floors, top, Some(g))
}

fn floor_drawn(
    gpu: &Gpu,
    camera: &Camera,
    (left, right): (f32, f32),
    top: f64,
    grid: Option<Grid>,
) -> Vec<u8> {
    let format = TextureFormat::Rgba8UnormSrgb;
    let mut renderer = Renderer::new(gpu, format).unwrap();
    renderer.add_mesh(gpu, &MeshData::cuboid([0.5; 3])).unwrap();
    let half = |x: f64, v: f32| DrawItem {
        mesh: 0,
        matrix: Transform {
            translation: Vec3::new(x, top - 0.5, 0.0),
            scale: Vec3::new(100.0, 1.0, 200.0),
            ..Transform::default()
        }
        .matrix(),
        color: [v, v, v, 1.0],
        texture: None,
        material: None,
    };
    if let Some(g) = grid {
        renderer.set_grid(g);
    }
    let usage = TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC;
    let target = gpu
        .create_texture("target", SIZE, SIZE, format, usage)
        .unwrap();
    let light = Light {
        direction: Vec3::NEG_Y,
        ambient: 1.0,
    };
    let items = [half(-50.0, left), half(50.0, right)];
    renderer
        .render(gpu, &target, camera, &light, &items, [0.0; 4])
        .unwrap();
    assert!(gpu.take_errors().is_empty(), "GPU validation must be clean");
    gpu.read_texture(&target).unwrap()
}

/// How the grid shows in these columns: the share of their pixels it changes by at least 10 of
/// 255, and the mean of the strongest change of each row.
fn shown(plain: &[u8], with: &[u8], columns: std::ops::Range<u32>) -> (f64, f64) {
    let (mut changed, mut strongest) = (0_u32, 0.0);
    for y in 0..SIZE {
        let mut best = 0;
        for x in columns.clone() {
            let at = ((y * SIZE + x) * 4) as usize;
            let d = i32::from(plain[at]) - i32::from(with[at]);
            changed += u32::from(d.abs() >= 10);
            best = best.max(d.abs());
        }
        strongest += f64::from(best) / f64::from(SIZE);
    }
    let pixels = f64::from((columns.end - columns.start) * SIZE);
    (f64::from(changed) / pixels, strongest)
}

#[test]
fn the_grid_shows_on_lit_and_shadowed_floors() {
    let Some(gpu) = gpu() else { return };
    // The displayed floors of the samples: lit and shadowed, mid and dark, white and black. Seen
    // from above and at an angle.
    for floors in [(0.48, 0.1), (0.35, 0.04), (0.2, 0.2), (0.9, 0.0)] {
        for from in [Vec3::new(0.0, 4.0, 0.01), Vec3::new(0.13, 3.1, 3.7)] {
            let camera = Camera::looking_at(from, Vec3::ZERO, Vec3::Y);
            let plain = two_tone_floor(&gpu, &camera, floors, false, 0.0);
            let with = two_tone_floor(&gpu, &camera, floors, true, 0.0);
            let half = SIZE / 2;
            let l = shown(&plain, &with, 0..half - 2);
            let r = shown(&plain, &with, half + 2..SIZE);
            println!("{floors:?} from {from}: {l:?} {r:?}");
            for (side, (share, strength)) in [("lit", l), ("shadowed", r)] {
                assert!(share > 0.02, "{side} {floors:?}: share {share:.3}");
                // SA-16: quieter than SA-9's 16 on purpose, still over the 10 that count as shown.
                assert!(strength > 11.0, "{side} {floors:?}: {strength:.1} of 255");
                assert!(strength < 90.0, "{side}: not a wall: {strength:.1}");
            }
            let (low, high) = (l.1.min(r.1), l.1.max(r.1));
            assert!(
                high < 3.0 * low,
                "{floors:?}: even: {low:.1} against {high:.1}"
            );
        }
    }
}

#[test]
fn a_floor_at_the_grids_height_does_not_fight_it() {
    let Some(gpu) = gpu() else { return };
    // A floor that is just under the plane cannot hide the grid; one whose top is the plane
    // shows as much of it, from near and far.
    for height in [1.0, 3.0, 11.0, 37.0] {
        let camera = Camera::looking_at(Vec3::new(0.7, height, height), Vec3::ZERO, Vec3::Y);
        let share = |top: f64| {
            let plain = two_tone_floor(&gpu, &camera, (0.5, 0.05), false, top);
            let with = two_tone_floor(&gpu, &camera, (0.5, 0.05), true, top);
            shown(&plain, &with, 0..SIZE).0
        };
        let (on, under) = (share(0.0), share(-0.02 * height));
        println!("height {height}: on {on:.3} under {under:.3}");
        assert!(on > 0.02 && on > 0.85 * under, "{height}: {on} {under}");
    }
}

#[test]
fn far_cells_fade_before_they_shimmer() {
    let Some(gpu) = gpu() else { return };
    // Cells a few pixels wide are gone: a decade of the grid looked at from far away (its finest
    // cell under two pixels, the middle one under twenty) has no pattern finer than 6 pixels.
    let camera = Camera::looking_at(Vec3::new(0.0, 60.0, 0.01), Vec3::ZERO, Vec3::Y);
    let draw = |grid: bool| {
        let mut renderer = Renderer::new(&gpu, TextureFormat::Rgba8UnormSrgb).unwrap();
        if grid {
            // 100 m of fade and cells of 0.5, 5 and 50 m: 60 m up, a pixel is 0.54 m.
            let mut g = Grid::new(10.0);
            g.step = 1.5;
            g.fine = 1.0;
            g.coarse = 0.0;
            g.axis_alpha = 0.0;
            g.fade_distance = 1.0e4;
            renderer.set_grid(g);
        }
        let usage = TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC;
        let target = gpu
            .create_texture("target", SIZE, SIZE, TextureFormat::Rgba8UnormSrgb, usage)
            .unwrap();
        let light = Light {
            direction: Vec3::NEG_Y,
            ambient: 1.0,
        };
        renderer
            .render(&gpu, &target, &camera, &light, &[], [0.2, 0.2, 0.2, 1.0])
            .unwrap();
        gpu.read_texture(&target).unwrap()
    };
    let (plain, with) = (draw(false), draw(true));
    // The 1.5 m cells are 2.8 pixels wide: only the 15 m lines (28 pixels apart) are left.
    let (share, _) = shown(&plain, &with, 0..SIZE);
    println!("share {share:.3}");
    assert!((0.01..0.25).contains(&share), "{share}");
}

#[test]
fn the_grid_is_quieter_on_lit_floors() {
    let Some(gpu) = gpu() else { return };
    // A lit floor of a light grey beside a dark one: the grid hints on the first and is as strong
    // as before on the second, seen from above (SA-9 drew 34 and 28 of 255).
    let camera = Camera::looking_at(Vec3::new(0.13, 3.1, 3.7), Vec3::ZERO, Vec3::Y);
    let plain = two_tone_floor(&gpu, &camera, (0.48, 0.04), false, 0.0);
    let with = two_tone_floor(&gpu, &camera, (0.48, 0.04), true, 0.0);
    let (_, lit) = shown(&plain, &with, 0..SIZE / 2 - 2);
    let (_, dark) = shown(&plain, &with, SIZE / 2 + 2..SIZE);
    println!("lit {lit:.1} dark {dark:.1}");
    assert!((10.0..=24.0).contains(&lit), "lit {lit:.1}");
    assert!((10.0..=40.0).contains(&dark), "dark {dark:.1}");
}

#[test]
fn the_grid_is_strongest_at_its_focus() {
    let Some(gpu) = gpu() else { return };
    let camera = Camera::looking_at(Vec3::new(0.0, 12.0, 0.01), Vec3::ZERO, Vec3::Y);
    let plain = two_tone_floor(&gpu, &camera, (0.48, 0.48), false, 0.0);
    let strength = |focus: Option<(Vec3, f64)>, columns: std::ops::Range<u32>| {
        let with = floor_with(&gpu, &camera, (0.48, 0.48), 0.0, |g| g.focus = focus);
        shown(&plain, &with, columns).1
    };
    // The focus 5 m to the right of the middle, a metre round it.
    let at = Some((Vec3::new(5.0, 0.0, 0.0), 1.0));
    let (near, far) = (strength(at, 108..SIZE), strength(at, 0..20));
    let even = strength(None, 0..20);
    println!("near {near:.1} far {far:.1} even {even:.1}");
    assert!(near > 1.3 * far && far > 2.0, "{near} {far}");
    assert!(far < 0.5 * even, "{even} {far}");
}
