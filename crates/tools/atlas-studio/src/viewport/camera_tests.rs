//! The viewport camera: orbit, pan, dolly, fly, frame, reset and rays with exact values, and
//! seeded property tests (own generator): random operations keep the camera valid, framing
//! always shows the whole box.

#![expect(
    clippy::float_cmp,
    reason = "the expected values are exact by construction"
)]

use atlas_math::{Aabb, Vec3};

use super::camera::{
    Projection, ShadingMode, ViewportCamera, DOLLY_PER_LINE, FOV_Y, HOME_DISTANCE, HOME_PITCH,
    HOME_YAW, LOOK_PER_PX, MIN_DISTANCE, ORBIT_PER_PX, PITCH_LIMIT,
};
use super::gizmo::{project, Axis};

const EPS: f64 = 1e-12;

fn close(a: Vec3, b: Vec3) -> bool {
    (a - b).abs().max_element() < 1e-9
}

/// Looking along `-z` from `distance` metres, with a 90 degree field of view.
fn level(distance: f64) -> ViewportCamera {
    ViewportCamera {
        target: Vec3::ZERO,
        distance,
        yaw: 0.0,
        pitch: 0.0,
        fov_y: std::f64::consts::FRAC_PI_2,
        ..ViewportCamera::default()
    }
}

#[test]
fn the_eye_sits_behind_the_target_along_yaw_and_pitch() {
    let c = level(10.0);
    assert!(close(c.eye(), Vec3::new(0.0, 0.0, 10.0)));
    let (right, up, forward) = c.axes();
    assert!(close(right, Vec3::X));
    assert!(close(up, Vec3::Y));
    assert!(close(forward, Vec3::NEG_Z));
    let mut high = level(10.0);
    high.pitch = std::f64::consts::FRAC_PI_6;
    assert!(close(
        high.eye(),
        Vec3::new(0.0, 5.0, 10.0 * 0.75_f64.sqrt())
    ));
}

#[test]
fn orbit_turns_by_the_drag_and_its_sign_follows_the_pointer() {
    let mut c = level(10.0);
    c.orbit(100.0, 0.0);
    assert!(
        (c.yaw - -1.0).abs() < EPS,
        "right turns the eye left: {}",
        c.yaw
    );
    assert!(c.eye().x < 0.0);
    c.orbit(0.0, 50.0);
    assert!((c.pitch - 0.5).abs() < EPS, "down raises the eye");
    assert!(c.eye().y > 0.0);
}

#[test]
fn pitch_stops_at_its_limits() {
    let mut c = level(10.0);
    c.orbit(0.0, 1.0e6);
    assert_eq!(c.pitch, PITCH_LIMIT);
    c.orbit(0.0, -1.0e9);
    assert_eq!(c.pitch, -PITCH_LIMIT);
    assert!(c.is_valid());
}

#[test]
fn pan_moves_the_target_with_the_pointer() {
    // 90 degrees at 10 m in a 100 px view: 0.2 m per pixel.
    let mut c = level(10.0);
    c.pan(10.0, 0.0, 100.0);
    assert!(close(c.target, Vec3::new(-2.0, 0.0, 0.0)), "{:?}", c.target);
    c.pan(0.0, 10.0, 100.0);
    assert!(close(c.target, Vec3::new(-2.0, 2.0, 0.0)), "{:?}", c.target);
    assert_eq!(c.distance, 10.0);
}

#[test]
fn dolly_scales_the_distance_per_line_and_stops_at_the_minimum() {
    let mut c = level(10.0);
    c.dolly(1.0);
    assert!((c.distance - 10.0 * DOLLY_PER_LINE).abs() < EPS);
    c.dolly(-1.0);
    assert!((c.distance - 10.0).abs() < EPS);
    c.dolly(1.0e4);
    assert_eq!(c.distance, MIN_DISTANCE);
}

#[test]
fn a_shift_moves_eye_and_target_together() {
    let mut c = level(10.0);
    c.shift(Vec3::new(0.0, 0.0, -2.0));
    assert!(close(c.target, Vec3::new(0.0, 0.0, -2.0)));
    assert!(close(c.eye(), Vec3::new(0.0, 0.0, 8.0)));
    assert!((c.depth(Vec3::new(3.0, 1.0, 5.0)) - 3.0).abs() < EPS);
}

#[test]
fn a_look_turns_about_the_eye_and_an_orbit_about_its_pivot() {
    let mut c = level(10.0);
    // A quarter turn to the right: the target is to the right of the eye.
    c.look(std::f64::consts::FRAC_PI_2 / LOOK_PER_PX, 0.0);
    assert!(close(c.eye(), Vec3::new(0.0, 0.0, 10.0)));
    assert!(close(c.target, Vec3::new(10.0, 0.0, 10.0)), "{c:?}");
    // Half a turn about a point beside the view axis: the eye is beyond it, as far aside.
    let mut c = level(10.0);
    c.orbit_about(
        Vec3::new(2.0, 0.0, 4.0),
        -std::f64::consts::PI / ORBIT_PER_PX,
        0.0,
    );
    assert!(close(c.eye(), Vec3::new(4.0, 0.0, -2.0)), "{:?}", c.eye());
    // About its own target it is the orbit.
    let (mut a, mut b) = (level(10.0), level(10.0));
    a.orbit_about(Vec3::ZERO, 33.0, 12.0);
    b.orbit(33.0, 12.0);
    assert!(close(a.eye(), b.eye()) && close(a.target, b.target));
}

#[test]
fn a_dolly_at_a_point_stops_with_the_distance() {
    let mut c = level(10.0);
    c.dolly_at(Vec3::new(5.0, 0.0, 0.0), 1.0e4);
    assert_eq!(c.distance, MIN_DISTANCE);
    // The eye went as much nearer to the point as the distance shrank, no more.
    let share = MIN_DISTANCE / 10.0;
    let want = Vec3::new(5.0 - 5.0 * share, 0.0, 10.0 * share);
    assert!(close(c.eye(), want), "{:?}", c.eye());
}

#[test]
fn a_fly_is_as_fast_as_its_scene_and_a_hitch_does_not_throw_it() {
    use super::navigate::{Navigator, BASE_RANGE, RADIUS_SHARE};
    use atlas_platform::Key;
    use std::time::Duration;
    let speed = |half: f64| {
        let mut nav = Navigator::default();
        nav.look(Some(&Aabb::from_center_half(Vec3::ZERO, Vec3::splat(half))));
        nav.speed()
    };
    assert_eq!(speed(0.1), BASE_RANGE.0);
    assert_eq!(speed(1.0e6), BASE_RANGE.1);
    assert!((speed(40.0) - 40.0 * 3.0_f64.sqrt() * RADIUS_SHARE).abs() < 1e-9);
    // Diagonals are not faster, and one long frame moves no more than a tenth of a second.
    let mut nav = Navigator::default();
    nav.look(None);
    nav.key(Key::Char('W'), true);
    nav.key(Key::Char('D'), true);
    let mut c = level(10.0);
    nav.advance(&mut c, Duration::from_secs(30));
    let first = c.eye();
    assert!((first - level(10.0).eye()).length() < nav.speed() * 0.1);
    for _ in 0..100 {
        nav.advance(&mut c, Duration::from_millis(10));
    }
    let before = c.eye();
    nav.advance(&mut c, Duration::from_millis(100));
    let second = (c.eye() - before).length() * 10.0;
    assert!((second - nav.speed()).abs() < 1e-2, "{second}");
    // Keys lost with the focus do not fly when it looks again.
    nav.lose_keys();
    nav.look(None);
    let before = c;
    nav.advance(&mut c, Duration::from_millis(100));
    assert_eq!(c, before);
}

#[test]
fn frame_fits_the_bounding_sphere_in_the_narrower_angle() {
    let bounds = Aabb::from_center_half(Vec3::new(1.0, 2.0, 3.0), Vec3::ONE);
    let mut c = ViewportCamera::default();
    c.frame(&bounds, 1.0);
    assert!(close(c.target, Vec3::new(1.0, 2.0, 3.0)));
    // radius sqrt(3), half angle 30 degrees: sqrt(3) / sin(30) * 1.1
    let expected = 3.0_f64.sqrt() / 0.5 * 1.1;
    assert!((c.distance - expected).abs() < 1e-9, "{}", c.distance);
    // A tall view is limited by its width.
    let mut tall = ViewportCamera::default();
    tall.frame(&bounds, 0.5);
    let half_x = ((FOV_Y / 2.0).tan() * 0.5).atan();
    assert!((tall.distance - 3.0_f64.sqrt() / half_x.sin() * 1.1).abs() < 1e-9);
    assert!(tall.distance > c.distance);
}

#[test]
fn reset_returns_to_the_home_view() {
    let mut c = level(3.0);
    c.target = Vec3::splat(5.0);
    c.reset(None, 1.5);
    assert_eq!(
        (c.target, c.distance, c.yaw, c.pitch),
        (Vec3::ZERO, HOME_DISTANCE, HOME_YAW, HOME_PITCH)
    );
    let bounds = Aabb::from_center_half(Vec3::new(4.0, 0.0, 0.0), Vec3::splat(2.0));
    c.reset(Some(&bounds), 1.5);
    assert!(close(c.target, Vec3::new(4.0, 0.0, 0.0)));
    assert_eq!((c.yaw, c.pitch), (HOME_YAW, HOME_PITCH));
}

#[test]
fn rays_go_through_the_centre_and_the_corners() {
    let c = level(10.0);
    let centre = c.ray(50.0, 50.0, 100.0, 100.0);
    assert!(close(centre.origin, Vec3::new(0.0, 0.0, 10.0)));
    assert!(close(centre.dir, Vec3::NEG_Z));
    let corner = c.ray(0.0, 0.0, 100.0, 100.0);
    assert!(close(corner.dir, Vec3::new(-1.0, 1.0, -1.0).normalize()));
    let wide = c.ray(200.0, 100.0, 200.0, 100.0);
    assert!(close(wide.dir, Vec3::new(2.0, -1.0, -1.0).normalize()));
}

#[test]
fn the_render_camera_matches_eye_field_and_clip() {
    let mut c = level(10.0);
    c.scene_radius = 50.0;
    let cam = c.to_camera();
    assert!(close(cam.position, c.eye()));
    assert_eq!(cam.fov_y, c.fov_y);
    let (near, far) = c.clip();
    assert_eq!((cam.near, cam.far), (near, far));
    assert!(near > 0.0 && near < c.distance && far > c.distance + 2.0 * c.scene_radius);
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    /// A value in `-scale..scale`.
    #[expect(clippy::cast_precision_loss, reason = "test values")]
    fn signed(&mut self, scale: f64) -> f64 {
        ((self.next() % 2_000_001) as f64 / 1_000_000.0 - 1.0) * scale
    }
}

#[test]
fn random_operations_keep_the_camera_finite_with_a_valid_pitch() {
    for seed in 1..=8_u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut c = ViewportCamera::default();
        for step in 0..500 {
            match rng.next() % 6 {
                0 => c.orbit(rng.signed(5000.0), rng.signed(5000.0)),
                1 => c.pan(
                    rng.signed(5000.0),
                    rng.signed(5000.0),
                    1.0 + rng.signed(1.0).abs(),
                ),
                2 => c.dolly(rng.signed(200.0)),
                3 => {
                    let p = Vec3::new(rng.signed(1e4), rng.signed(1e4), rng.signed(1e4));
                    match rng.next() % 4 {
                        0 => c.shift(p),
                        1 => c.look(rng.signed(5000.0), rng.signed(5000.0)),
                        2 => c.orbit_about(p, rng.signed(5000.0), rng.signed(5000.0)),
                        _ => c.dolly_at(p, rng.signed(200.0)),
                    }
                }
                4 => {
                    let b = Aabb::from_center_half(
                        Vec3::new(rng.signed(1e5), rng.signed(1e5), rng.signed(1e5)),
                        Vec3::new(rng.signed(1e3), rng.signed(0.0), rng.signed(1e3)),
                    );
                    c.frame(&b, 0.1 + rng.signed(4.0).abs());
                }
                _ => c.reset(None, 1.0),
            }
            assert!(c.is_valid(), "seed {seed} step {step}: {c:?}");
            assert!(c.pitch.abs() <= PITCH_LIMIT);
            assert!(c.distance >= MIN_DISTANCE);
        }
    }
}

#[test]
#[expect(clippy::many_single_char_names, reason = "projection maths")]
fn framing_always_shows_every_corner_of_the_box() {
    for seed in 1..=8_u64 {
        let mut rng = Rng(seed.wrapping_mul(0xD1B5_4A32_D192_ED03));
        for _ in 0..200 {
            let mut c = ViewportCamera::default();
            c.orbit(rng.signed(1000.0), rng.signed(300.0));
            let centre = Vec3::new(rng.signed(100.0), rng.signed(100.0), rng.signed(100.0));
            let half = Vec3::new(rng.signed(20.0), rng.signed(20.0), rng.signed(20.0));
            let bounds = Aabb::from_center_half(centre, half);
            let aspect = 0.25 + rng.signed(3.0).abs();
            c.frame(&bounds, aspect);
            let (right, up, forward) = c.axes();
            let t = (c.fov_y / 2.0).tan();
            for i in 0..8 {
                let pick = |bit: usize, lo: f64, hi: f64| if i & bit == 0 { lo } else { hi };
                let p = Vec3::new(
                    pick(1, bounds.min.x, bounds.max.x),
                    pick(2, bounds.min.y, bounds.max.y),
                    pick(4, bounds.min.z, bounds.max.z),
                );
                let v = p - c.eye();
                let z = v.dot(forward);
                assert!(z > 0.0, "corner behind the eye");
                let x = v.dot(right) / (z * t * aspect);
                let y = v.dot(up) / (z * t);
                assert!(
                    x.abs() <= 1.0 && y.abs() <= 1.0,
                    "corner off screen: {x} {y}"
                );
            }
        }
    }
}

#[test]
fn the_camera_text_round_trips_and_a_damaged_one_is_refused() {
    let mut c = ViewportCamera::default();
    c.orbit(37.0, -12.0);
    c.pan(3.0, 4.0, 300.0);
    c.dolly(1.5);
    let text = c.to_text();
    assert!(text.starts_with("atlas-camera 1\n"), "{text}");
    assert_eq!(ViewportCamera::from_text(&text), Some(c));
    assert_eq!(ViewportCamera::from_text("atlas-camera 2\n"), None);
    assert_eq!(
        ViewportCamera::from_text(&text.replace("distance", "far")),
        None
    );
    let bad_pitch = text.replace(&format!("pitch {}", c.pitch), "pitch 3");
    assert_eq!(
        ViewportCamera::from_text(&bad_pitch),
        None,
        "an invalid camera"
    );
}

/// The half height of the picture at the target, metres: what a frame shows.
fn half_frame(c: &ViewportCamera) -> f64 {
    c.distance * (c.fov_y / 2.0).tan()
}

#[test]
fn orthographic_view_keeps_the_frame() {
    let mut c = ViewportCamera::default();
    c.orbit(40.0, 15.0);
    c.pan(12.0, -7.0, 400.0);
    let before = c;
    // Points in the plane through the target facing the camera keep their place on screen.
    let (right, up, _) = c.axes();
    let marks = [c.target, c.target + right * 2.0, c.target - up * 1.5];
    let seen = |c: &ViewportCamera| marks.map(|p| project(c, p, 800.0, 600.0).unwrap());
    let shown = seen(&c);
    c.set_projection(Projection::Orthographic);
    assert_eq!(c.projection, Projection::Orthographic);
    assert_eq!(c.fov_y, before.fov_y);
    assert!((half_frame(&c) - half_frame(&before)).abs() < 1e-9 * half_frame(&before));
    assert_eq!(
        (c.target, c.yaw, c.pitch),
        (before.target, before.yaw, before.pitch)
    );
    for (a, b) in seen(&c).iter().zip(shown) {
        assert!(
            (a[0] - b[0]).abs() < 1e-6 && (a[1] - b[1]).abs() < 1e-6,
            "{a:?} {b:?}"
        );
    }
    // Parallel: a point nearer the eye, or behind it, keeps its place.
    for closer in [1.0, 500.0] {
        let near = c.target - c.axes().2 * closer + right * 2.0;
        let moved = project(&c, near, 800.0, 600.0).unwrap()[0] - shown[1][0];
        assert!(moved.abs() < 1e-6, "{moved}");
    }
    // The grid's levels follow what is shown.
    assert!((c.view_distance() - before.distance).abs() < 1e-9 * before.distance);
    c.set_projection(Projection::Perspective);
    assert_eq!(c.fov_y, FOV_Y);
    assert!((c.distance - before.distance).abs() < 1e-9 * before.distance);
    // A reset keeps the projection.
    c.set_projection(Projection::Orthographic);
    c.reset(None, 1.0);
    assert_eq!((c.projection, c.fov_y), (Projection::Orthographic, FOV_Y));
    assert!((c.view_distance() - HOME_DISTANCE).abs() < 1e-9 * HOME_DISTANCE);
}

#[test]
fn align_looks_down_an_axis_and_again_from_the_other_side() {
    let mut c = ViewportCamera::default();
    c.pan(30.0, 10.0, 300.0);
    let target = c.target;
    for (axis, back) in [(Axis::X, Vec3::X), (Axis::Z, Vec3::Z), (Axis::Y, Vec3::Y)] {
        c.align(axis);
        assert!(c.back().dot(back) > 0.999, "{axis:?}: {:?}", c.back());
        assert_eq!(c.target, target, "the target stays");
        c.align(axis);
        assert!(c.back().dot(-back) > 0.999, "-{axis:?}: {:?}", c.back());
    }
    // From above, x is to the right of the picture.
    c.align(Axis::Y);
    assert!(close(c.axes().0, Vec3::X), "{:?}", c.axes().0);
    assert_eq!(c.pitch, PITCH_LIMIT);
}

#[test]
fn view_options_round_trip_and_an_old_text_takes_the_defaults() {
    let mut c = ViewportCamera::default();
    c.set_projection(Projection::Orthographic);
    c.shading = ShadingMode::Unlit;
    c.grid = false;
    let text = c.to_text();
    assert!(text.contains("projection orthographic\n"), "{text}");
    assert!(
        text.contains("shading unlit\n") && text.contains("grid off\n"),
        "{text}"
    );
    assert_eq!(ViewportCamera::from_text(&text), Some(c));
    // A text from before the view options (version 1 had none) reads with the defaults.
    let old = text.lines().take(6).collect::<Vec<_>>().join("\n") + "\n";
    let read = ViewportCamera::from_text(&old).unwrap();
    assert_eq!(
        (read.projection, read.shading, read.grid),
        (Projection::Perspective, ShadingMode::Lit, true)
    );
    assert_eq!(
        ViewportCamera::from_text(&text.replace("grid off", "grid maybe")),
        None
    );
}
