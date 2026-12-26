//! The sky and the finish of the view (audit SA-16), measured on the picture: the sun is drawn
//! where it shines, the sky and the ground join without a line, the void below the horizon is the
//! ground, a lit white reads near white, a shadowed side keeps its shape, and the numbers of SA-9
//! stay. Rendering tests need a GPU adapter and skip with a message without one
//! (`ATLAS_TEST_GPU=software` draws with the software one).

use atlas_math::{Quat, Transform, Vec3};
use atlas_reflect::Value;
use atlas_render::{Camera, DrawItem, MeshData, Renderer, ToneMap};
use atlas_rhi::{Gpu, TextureFormat, TextureUsage};

use crate::environment::{apply, scene_environment, shading, Shading, ENVIRONMENT};
use crate::environment_tests::gpu;

const WIDTH: u32 = 320;
const HEIGHT: u32 = 180;
/// The default ground colour.
const GROUND: [f32; 3] = [0.22, 0.215, 0.2];

/// The settings of the default environment with `fields` over it, as a scene gives them.
fn with(fields: &[(&str, Value)]) -> Shading {
    let fields = fields
        .iter()
        .map(|(k, v)| ((*k).to_owned(), v.clone()))
        .collect();
    let row = [(ENVIRONMENT.to_owned(), Value::Struct(fields))];
    let found = scene_environment([("ent_env", row.as_slice())]).unwrap();
    shading("ent_env", &found.unwrap().1).unwrap()
}

fn number(v: f64) -> Value {
    Value::Float(v)
}

fn colour(c: [f64; 3]) -> Value {
    Value::List(c.map(Value::Float).to_vec())
}

/// A cuboid of `size` at `at`, turned by `turn` degrees about the vertical.
fn cuboid(at: Vec3, size: Vec3, turn: f64, c: [f32; 3]) -> DrawItem {
    DrawItem {
        mesh: 0,
        matrix: Transform {
            translation: at,
            rotation: Quat::from_rotation_y(turn.to_radians()),
            scale: size,
        }
        .matrix(),
        color: [c[0], c[1], c[2], 1.0],
        texture: None,
        material: None,
    }
}

/// A floor whose top is the ground plane, `side` metres square.
fn floor(side: f64, c: [f32; 3]) -> DrawItem {
    cuboid(
        Vec3::new(0.0, -0.5, 0.0),
        Vec3::new(side, 1.0, side),
        0.0,
        c,
    )
}

struct Picture(Vec<u8>);

impl Picture {
    fn at(&self, x: u32, y: u32) -> [f64; 3] {
        let i = ((y * WIDTH + x) * 4) as usize;
        [0, 1, 2].map(|c| f64::from(self.0[i + c]))
    }

    /// The pixel `point` is drawn at.
    fn pixel(camera: &Camera, point: Vec3) -> (f64, f64) {
        let seen = camera.rotation.inverse() * (point - camera.position);
        let tan = (camera.fov_y / 2.0).tan();
        let (w, h) = (f64::from(WIDTH), f64::from(HEIGHT));
        (
            w / 2.0 + h / 2.0 * seen.x / (-seen.z * tan),
            h / 2.0 - h / 2.0 * seen.y / (-seen.z * tan),
        )
    }

    fn of(&self, camera: &Camera, point: Vec3) -> [f64; 3] {
        let (x, y) = Self::pixel(camera, point);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "the points are on screen"
        )]
        self.at(x as u32, y as u32)
    }
}

fn draw_as(
    gpu: &Gpu,
    s: &Shading,
    format: TextureFormat,
    camera: &Camera,
    items: &[DrawItem],
) -> Picture {
    let mut renderer = Renderer::with_samples(gpu, format, 4).unwrap();
    renderer.add_mesh(gpu, &MeshData::cuboid([0.5; 3])).unwrap();
    apply(&mut renderer, Some(s));
    let usage = TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC;
    let target = gpu
        .create_texture("target", WIDTH, HEIGHT, format, usage)
        .unwrap();
    renderer
        .render(gpu, &target, camera, &s.light, items, [0.0; 4])
        .unwrap();
    assert!(gpu.take_errors().is_empty(), "GPU validation must be clean");
    Picture(gpu.read_texture(&target).unwrap())
}

fn draw(gpu: &Gpu, s: &Shading, camera: &Camera, items: &[DrawItem]) -> Picture {
    draw_as(gpu, s, TextureFormat::Rgba8UnormSrgb, camera, items)
}

fn luminance(c: [f64; 3]) -> f64 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

fn saturation(c: [f64; 3]) -> f64 {
    1.0 - c[0].min(c[1]).min(c[2]) / c[0].max(c[1]).max(c[2]).max(1.0e-9)
}

/// The largest difference of a channel.
fn apart(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|c| (a[c] - b[c]).abs()).fold(0.0, f64::max)
}

/// A camera at `eye` that looks along the unit `dir`.
fn looking(eye: Vec3, dir: Vec3) -> Camera {
    Camera::looking_at(eye, eye + dir, Vec3::Y)
}

/// The mean place of the pixels of a picture that show nearly pure white, and how many.
fn white_at(p: &Picture) -> ((f64, f64), usize) {
    let (mut x, mut y, mut n) = (0.0, 0.0, 0_usize);
    for row in 0..HEIGHT {
        for column in 0..WIDTH {
            if p.at(column, row).iter().all(|v| *v >= 245.0) {
                x += f64::from(column) + 0.5;
                y += f64::from(row) + 0.5;
                n += 1;
            }
        }
    }
    let count = n.max(1) as f64;
    ((x / count, y / count), n)
}

#[test]
fn the_sun_is_drawn_where_it_shines() {
    let Some(gpu) = gpu() else { return };
    let eye = Vec3::new(0.0, 2.0, 0.0);
    for (altitude, azimuth) in [(60.0, 150.0), (25.0, -40.0)] {
        let s = with(&[
            ("sun_altitude", number(altitude)),
            ("sun_azimuth", number(azimuth)),
        ]);
        let to_sun = -s.light.direction;
        // Looked at off the middle of the picture.
        let camera = looking(eye, (to_sun + Vec3::new(0.1, -0.12, 0.07)).normalize());
        let p = draw(&gpu, &s, &camera, &[]);
        let (found, count) = white_at(&p);
        let (wx, wy) = Picture::pixel(&camera, eye + to_sun * 100.0);
        println!(
            "sun {altitude} {azimuth}: {count} white pixels at {found:?}, wanted {wx:.1} {wy:.1}"
        );
        assert!(count >= 5, "a disc: {count} white pixels");
        assert!(
            (found.0 - wx).hypot(found.1 - wy) < 1.5,
            "{found:?} for {wx} {wy}"
        );
        // Round the disc the halo brightens the sky, and fades with the angle.
        let off = |px: f64| {
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "on screen"
            )]
            luminance(p.at((wx + px) as u32, wy as u32))
        };
        let side = if wx < f64::from(WIDTH) / 2.0 {
            1.0
        } else {
            -1.0
        };
        let (near, mid, far) = (off(10.0 * side), off(40.0 * side), off(120.0 * side));
        println!("halo {near:.0} {mid:.0} {far:.0}");
        assert!(near > mid + 5.0 && mid > far + 3.0, "{near} {mid} {far}");
    }
    // A red sun has a red halo.
    let dir = -with(&[]).light.direction;
    let camera = looking(eye, (dir + Vec3::new(0.0, -0.12, 0.0)).normalize());
    let red = draw(
        &gpu,
        &with(&[("sun_color", colour([1.0, 0.2, 0.1]))]),
        &camera,
        &[],
    );
    let plain = draw(&gpu, &with(&[]), &camera, &[]);
    let beside = eye + (dir + Vec3::new(0.05, 0.0, 0.05)).normalize() * 100.0;
    let (r, w) = (red.of(&camera, beside), plain.of(&camera, beside));
    assert!(r[0] - r[2] > w[0] - w[2] + 10.0, "{r:?} {w:?}");
    // No size and no halo: no sun.
    let none = with(&[("sun_size", number(0.0)), ("sun_halo", number(0.0))]);
    assert_eq!(white_at(&draw(&gpu, &none, &camera, &[])).1, 0);
    // A larger sun covers more: four times the pixels for twice the size.
    let spot = |size: f64| {
        let s = with(&[("sun_size", number(size)), ("sun_halo", number(0.0))]);
        white_at(&draw(&gpu, &s, &camera, &[])).1 as f64
    };
    let ratio = spot(8.0) / spot(4.0);
    assert!((3.2..=4.8).contains(&ratio), "{ratio}");
    // Below the horizon it does not shine through the ground.
    let set = with(&[("sun_altitude", number(-4.0))]);
    let down = looking(eye, -set.light.direction);
    assert_eq!(white_at(&draw(&gpu, &set, &down, &[])).1, 0);
}

/// The largest step between neighbouring rows of the middle column, and its row.
fn steepest(p: &Picture) -> (f64, u32) {
    (1..HEIGHT)
        .map(|y| {
            let x = WIDTH / 2;
            (apart(p.at(x, y), p.at(x, y - 1)), y)
        })
        .fold((0.0, 0), |a, b| if b.0 > a.0 { b } else { a })
}

#[test]
fn the_horizon_has_no_hard_line() {
    let Some(gpu) = gpu() else { return };
    let s = with(&[]);
    // A floor to the edge of the fog, one that ends before it, and none.
    for items in [
        vec![floor(2000.0, GROUND)],
        vec![floor(80.0, GROUND)],
        Vec::new(),
    ] {
        for height in [1.7, 5.0, 12.0] {
            // Away from the sun, the horizon in the middle, as narrow as a capture of 720 rows.
            let mut camera = looking(Vec3::new(0.0, height, 0.0), Vec3::new(0.3, -0.02, -1.0));
            camera.fov_y = 20.0_f64.to_radians();
            let (step, row) = steepest(&draw(&gpu, &s, &camera, &items));
            println!(
                "{} items from {height} m: step {step} at row {row}",
                items.len()
            );
            assert!(step <= 9.0, "{step} of 255 between rows at {row}");
        }
    }
    // The sky, the ground and the fog are one colour where they meet, towards a low sun too.
    let low = with(&[("sun_altitude", number(8.0))]);
    let d = -low.light.direction;
    let mut camera = looking(Vec3::new(0.0, 1.7, 0.0), Vec3::new(d.x, -0.02, d.z));
    camera.fov_y = 10.0_f64.to_radians();
    let (step, row) = steepest(&draw(&gpu, &low, &camera, &[floor(2000.0, GROUND)]));
    println!("towards a low sun: step {step} at row {row}");
    assert!(step <= 9.0, "{step} at {row}");
}

#[test]
fn below_the_horizon_matches_the_ground() {
    let Some(gpu) = gpu() else { return };
    for albedo in [[0.22, 0.215, 0.2], [0.35, 0.42, 0.33]] {
        let s = with(&[("ground_color", colour(albedo.map(f64::from)))]);
        let camera = looking(Vec3::new(0.0, 4.0, 0.0), Vec3::new(0.0, -0.35, -1.0));
        let wide = draw(&gpu, &s, &camera, &[floor(4000.0, albedo)]);
        let none = draw(&gpu, &s, &camera, &[]);
        for metres in [5.0, 12.0, 30.0, 60.0, 120.0] {
            let at = Vec3::new(0.3, 0.0, -metres);
            let (real, drawn) = (wide.of(&camera, at), none.of(&camera, at));
            println!("{albedo:?} {metres} m: floor {real:?} void {drawn:?}");
            assert!(apart(real, drawn) <= 12.0, "{metres} m: {real:?} {drawn:?}");
            if metres < 40.0 {
                assert!(apart(real, drawn) <= 3.0, "{metres} m: {real:?} {drawn:?}");
            }
        }
    }
}

/// The colours a lit and a shadowed floor of `albedo` show, in `0..=255`.
fn lit_and_shadowed(
    gpu: &Gpu,
    s: &Shading,
    format: TextureFormat,
    albedo: [f32; 3],
) -> [[f64; 3]; 2] {
    let items = [
        floor(20.0, albedo),
        cuboid(
            -s.light.direction * 5.0,
            Vec3::new(1.6, 0.1, 1.6),
            0.0,
            [0.5; 3],
        ),
    ];
    let camera = Camera::looking_at(Vec3::new(0.0, 6.0, 8.0), Vec3::ZERO, Vec3::Y);
    let p = draw_as(gpu, s, format, &camera, &items);
    [Vec3::new(3.0, 0.0, 0.0), Vec3::ZERO].map(|at| p.of(&camera, at))
}

#[test]
fn a_lit_white_reads_near_white_and_does_not_clip() {
    let Some(gpu) = gpu() else { return };
    let s = with(&[]);
    let lit = |v: f32| lit_and_shadowed(&gpu, &s, TextureFormat::Rgba8UnormSrgb, [v; 3])[0];
    let [grey, light, white, full] = [0.4, 0.8, 0.9, 1.0].map(lit);
    println!("0.4 {grey:?} 0.8 {light:?} 0.9 {white:?} 1.0 {full:?}");
    // The colours on their own are 170, 231, 243 and 255.
    assert!(luminance(light) >= 215.0, "0.8: {light:?}");
    assert!(luminance(white) >= 222.0, "0.9: {white:?}");
    assert!(luminance(full) >= 228.0, "1.0: {full:?}");
    assert!(full.iter().all(|v| *v <= 248.0), "room above: {full:?}");
    assert!(luminance(full) > luminance(white) + 1.0, "still apart");
    // A grey stays a grey.
    assert!((luminance(grey) - 170.0).abs() <= 10.0, "0.4: {grey:?}");
    // A light over the sun's has room: each stop more shows brighter, and the next does not clip.
    let brighter = |ev: f64| {
        let s = with(&[("exposure_offset", number(ev))]);
        lit_and_shadowed(&gpu, &s, TextureFormat::Rgba8UnormSrgb, [0.8; 3])[0]
    };
    let steps = [0.0, 0.5, 1.0, 1.5].map(brighter);
    println!("by half stops: {steps:?}");
    for pair in steps.windows(2) {
        assert!(luminance(pair[1]) > luminance(pair[0]) + 2.0, "{steps:?}");
    }
    assert!(steps[2].iter().all(|v| *v < 254.0), "{steps:?}");
}

#[test]
fn shadowed_sides_keep_their_shape() {
    let Some(gpu) = gpu() else { return };
    let s = with(&[]);
    let d = s.light.direction;
    let (away, across) = (
        Vec3::new(d.x, 0.0, d.z).normalize(),
        Vec3::new(d.z, 0.0, -d.x).normalize(),
    );
    // A cube with no side to the sun but one, seen from its dark side: two sides turned 25 and 65
    // degrees from the sun's direction.
    let heading = away.x.atan2(away.z).to_degrees();
    let cube = cuboid(
        Vec3::new(0.0, 1.0, 0.0),
        Vec3::splat(2.0),
        heading + 25.0,
        [0.8; 3],
    );
    let camera = Camera::looking_at(
        away * 7.0 + across * 2.0 + Vec3::new(0.0, 1.5, 0.0),
        Vec3::new(0.0, 1.0, 0.0),
        Vec3::Y,
    );
    let p = draw(&gpu, &s, &camera, &[floor(40.0, [0.4; 3]), cube]);
    let normal = |turn: f64| {
        let a = (heading + turn).to_radians();
        Vec3::new(a.sin(), 0.0, a.cos())
    };
    // The middles of both sides.
    let (most, least) = (25.0, -65.0);
    let at = |turn: f64| p.of(&camera, Vec3::new(0.0, 1.0, 0.0) + normal(turn));
    let (dark, side) = (at(most), at(least));
    println!("shadowed sides: away {dark:?} across {side:?}");
    assert!(
        normal(most).dot(-d) < 0.0 && normal(least).dot(-d) < 0.0,
        "both are dark"
    );
    assert!(
        luminance(side) - luminance(dark) >= 8.0,
        "two shadowed sides of one block read apart: {side:?} {dark:?}"
    );
    // The ground's light takes the blue off a side.
    assert!(saturation(dark) <= 0.3, "{:.3} {dark:?}", saturation(dark));
    // An underside is lit by the ground and darker than a side.
    let shelf = cuboid(
        Vec3::new(0.0, 3.0, 0.0),
        Vec3::new(6.0, 0.2, 6.0),
        0.0,
        [0.8; 3],
    );
    let below = Camera::looking_at(
        away * 4.0 + Vec3::new(0.0, 0.4, 0.0),
        Vec3::new(0.0, 2.9, 0.0),
        Vec3::Y,
    );
    let under = draw(&gpu, &s, &below, &[shelf]).of(&below, Vec3::new(0.0, 2.9, 0.0));
    println!("underside {under:?}");
    assert!(
        luminance(under) >= 40.0 && luminance(under) < luminance(dark),
        "{under:?}"
    );
}

#[test]
fn sa9_numbers_do_not_get_worse() {
    let Some(gpu) = gpu() else { return };
    // The light of the scene, at half so the lit floor stays inside an 8-bit target.
    let mut linear = with(&[("exposure_offset", number(-1.0))]);
    linear.grade.tone_map = ToneMap::None;
    let [lit, shadow] = lit_and_shadowed(&gpu, &linear, TextureFormat::Rgba8Unorm, [0.8; 3]);
    let ratio = luminance(shadow) / luminance(lit);
    println!("ratio {ratio:.3} saturation {:.3}", saturation(shadow));
    // SA-9 measured 0.167 and 0.49.
    assert!((0.16..=0.175).contains(&ratio), "{ratio:.3}");
    assert!(saturation(shadow) <= 0.495, "{:.3}", saturation(shadow));
    let shown = |albedo: [f32; 3]| {
        lit_and_shadowed(&gpu, &with(&[]), TextureFormat::Rgba8UnormSrgb, albedo)
    };
    // SA-9 measured 0.35 as displayed, and kept 0.80, 0.86 and 0.93 of these saturations.
    let s = saturation(shown([0.8; 3])[1]);
    println!("shown {s:.3}");
    assert!(s <= 0.36, "{s:.3}");
    let encode = |v: f32| 1.055 * f64::from(v).powf(1.0 / 2.4) - 0.055;
    for (albedo, kept) in [
        ([0.35_f32, 0.42, 0.33], 0.75),
        ([0.75, 0.4, 0.4], 0.8),
        ([0.1, 0.3, 0.8], 0.9),
    ] {
        let now = saturation(shown(albedo)[0]) / saturation(albedo.map(encode));
        println!("{albedo:?} keeps {now:.3}");
        assert!(now >= kept, "{albedo:?} keeps {now:.3}");
    }
}
