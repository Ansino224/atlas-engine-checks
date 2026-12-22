//! The camera scheme of studio-ux section 8 (audit AC-09, owner report 2026-12-03) in the Studio,
//! by the events of a window and the time that passes: the look and the fly of the right button,
//! the orbit, the pan and the wheel about what is under the pointer, and the rest after a move.

use std::time::Duration;

use atlas_math::Vec3;
use atlas_platform::{Key as PKey, MouseButton, PlatformEvent};

use super::bridge_tests::SCENE;
use super::camera::{Projection, ViewportCamera, DOLLY_PER_LINE, PITCH_LIMIT};
use super::gizmo::project;
use super::panel_tests::{at, camera, mouse, view_rect};
use super::pick::pick;
use crate::session::ThemeChoice;
use crate::strings::Lang;
use crate::studio_support::{key, Rig, CTRL, SHIFT};

fn rig(test: &str) -> Rig {
    Rig::with(test, SCENE, (1280, 720), Lang::En, ThemeChoice::Dark)
}

fn centre(r: &Rig) -> (f64, f64) {
    let v = view_rect(r);
    (f64::from(v.x + v.w / 2.0), f64::from(v.y + v.h / 2.0))
}

/// Where `p` is in the window.
#[expect(clippy::many_single_char_names, reason = "projection maths")]
fn on_screen(r: &Rig, p: Vec3) -> (f64, f64) {
    let v = view_rect(r);
    let [x, y] = project(&camera(r), p, f64::from(v.w), f64::from(v.h)).expect("in front");
    (f64::from(v.x) + x, f64::from(v.y) + y)
}

/// The point of the scene under the window point `(x, y)`.
#[expect(clippy::many_single_char_names, reason = "projection maths")]
fn under(r: &Rig, (x, y): (f64, f64)) -> Vec3 {
    let v = view_rect(r);
    let (w, h) = (f64::from(v.w), f64::from(v.h));
    let ray = camera(r).ray(x - f64::from(v.x), y - f64::from(v.y), w, h);
    let view = &r.studio().shared().view;
    let hit = pick(&ray, view.draw.items(), &view.meshes).expect("a surface");
    ray.at(hit.distance)
}

fn near(a: (f64, f64), b: (f64, f64)) -> bool {
    (a.0 - b.0).abs() < 0.05 && (a.1 - b.1).abs() < 0.05
}

fn frame(r: &mut Rig, events: &[PlatformEvent], ms: u64) {
    r.s.frame(events, Duration::from_millis(ms));
}

/// Frames of `step` milliseconds with nothing happening, for `total`.
fn pass(r: &mut Rig, step: u64, total: u64) {
    for _ in 0..total / step {
        frame(r, &[], step);
    }
}

fn scroll(dy: f64) -> PlatformEvent {
    PlatformEvent::Scroll { dx: 0.0, dy }
}

fn eye_moved(a: &ViewportCamera, b: &ViewportCamera) -> f64 {
    (a.eye() - b.eye()).length()
}

/// A point of the crate that is not in the middle of the view.
const ON_CRATE: Vec3 = Vec3::new(-2.0, 0.8, 1.0);

fn orthographic(r: &mut Rig) {
    let view = &mut r.s.app_mut().shared_mut().view;
    view.camera_op(|c| c.set_projection(Projection::Orthographic));
    r.settle();
}

#[test]
fn right_drag_looks_from_the_eye() {
    let mut r = rig("scheme-look");
    let start = camera(&r);
    let (x, y) = centre(&r);
    r.events(&[at(x, y), mouse(MouseButton::Right, true)]);
    r.events(&[at(x + 50.0, y + 20.0)]);
    let c = camera(&r);
    assert!(eye_moved(&c, &start) < 1e-9, "the eye stays: {c:?}");
    assert!(
        (c.yaw - (start.yaw - 0.25)).abs() < 1e-9,
        "right turns right"
    );
    assert!(
        (c.pitch - (start.pitch + 0.1)).abs() < 1e-9,
        "down looks down"
    );
    let (right, _, _) = c.axes();
    assert!(right.y.abs() < 1e-12, "no roll");
    // It stops short of straight down, and the eye stays there too.
    r.events(&[at(x + 50.0, y + 9000.0)]);
    assert!((camera(&r).pitch - PITCH_LIMIT).abs() < 1e-12);
    assert!(eye_moved(&camera(&r), &start) < 1e-9);
    // Neither the release nor the pointer after it moves anything; another button meanwhile
    // neither.
    let c = camera(&r);
    r.events(&[
        mouse(MouseButton::Left, true),
        mouse(MouseButton::Left, false),
    ]);
    r.events(&[mouse(MouseButton::Right, false)]);
    r.events(&[at(x - 200.0, y - 100.0)]);
    assert_eq!(camera(&r), c);
    assert!(r.selected().is_empty(), "a look selects nothing");
    // With Shift (a faster fly) it is still a look.
    let c = camera(&r);
    r.events(&[at(x, y), key(SHIFT, true), mouse(MouseButton::Right, true)]);
    r.events(&[at(x + 10.0, y)]);
    assert!(eye_moved(&camera(&r), &c) < 1e-9);
    assert!((camera(&r).yaw - (c.yaw - 0.05)).abs() < 1e-9);
    r.events(&[mouse(MouseButton::Right, false), key(SHIFT, false)]);
    // A click (both in one frame) leaves nothing behind.
    let c = camera(&r);
    r.events(&[
        mouse(MouseButton::Right, true),
        mouse(MouseButton::Right, false),
    ]);
    r.events(&[at(x + 90.0, y + 30.0)]);
    assert_eq!(camera(&r), c);
}

/// How far a second of `W` flies, in frames of `step` milliseconds.
fn flown(test: &str, step: u64, more: &[PlatformEvent]) -> (f64, f64) {
    let mut r = rig(test);
    let (x, y) = centre(&r);
    let start = camera(&r);
    frame(&mut r, &[at(x, y), mouse(MouseButton::Right, true)], 16);
    frame(&mut r, more, 1);
    frame(&mut r, &[key(PKey::Char('W'), true)], 0);
    pass(&mut r, step, 1000);
    let c = camera(&r);
    let (_, _, forward) = start.axes();
    let way = c.eye() - start.eye();
    assert_eq!(
        (c.yaw, c.pitch, c.distance),
        (start.yaw, start.pitch, start.distance)
    );
    (way.dot(forward), way.cross(forward).length())
}

#[test]
fn held_keys_fly_continuously_at_any_frame_rate() {
    let (far, aside) = flown("scheme-fly-250", 4, &[]);
    assert!(far > 1.0 && aside < 1e-9, "{far} {aside}");
    for step in [8, 20, 50] {
        let (d, _) = flown(&format!("scheme-fly-{step}"), step, &[]);
        assert!((d - far).abs() < far * 1e-6, "{step} ms: {d}, {far}");
    }
    let (fast, _) = flown("scheme-fly-shift", 8, &[key(SHIFT, true)]);
    assert!(fast > far * 3.0, "Shift: {fast}, {far}");
    let (wheel, _) = flown("scheme-fly-wheel", 8, &[scroll(2.0)]);
    assert!(wheel > far * 1.4, "the wheel: {wheel}, {far}");
    let (half, _) = flown("scheme-fly-half", 8, &[scroll(0.5), scroll(1.5)]);
    assert!((half - wheel).abs() < 1e-6, "fractions of a line add up");
    // It starts and stops over a moment, and opposite keys rest.
    let mut r = rig("scheme-fly-ramp");
    let (x, y) = centre(&r);
    frame(&mut r, &[at(x, y), mouse(MouseButton::Right, true)], 16);
    frame(&mut r, &[key(PKey::Char('E'), true)], 0);
    let mut last = camera(&r).eye().y;
    let mut step = |r: &mut Rig, events: &[PlatformEvent]| {
        frame(r, events, 10);
        let y = camera(r).eye().y;
        let d = y - last;
        last = y;
        d
    };
    let first = step(&mut r, &[]);
    let second = step(&mut r, &[]);
    assert!(
        first > 0.0 && second > first,
        "{first} {second}: it speeds up"
    );
    for _ in 0..100 {
        step(&mut r, &[]);
    }
    let full = step(&mut r, &[]);
    let slowing = step(&mut r, &[key(PKey::Char('Q'), true)]);
    assert!(slowing > 0.0 && slowing < full, "{slowing} {full}");
    for _ in 0..200 {
        step(&mut r, &[]);
    }
    assert!(step(&mut r, &[]).abs() < f64::EPSILON, "E and Q rest");
}

#[test]
fn middle_drag_orbits_the_point_under_the_pointer() {
    for parallel in [false, true] {
        let mut r = rig(&format!("scheme-orbit-{parallel}"));
        if parallel {
            orthographic(&mut r);
        }
        let start = on_screen(&r, ON_CRATE);
        let p = under(&r, start);
        let before = camera(&r);
        r.events(&[at(start.0, start.1), mouse(MouseButton::Middle, true)]);
        r.events(&[at(start.0 + 40.0, start.1 + 10.0)]);
        r.events(&[at(start.0 + 60.0, start.1 + 30.0)]);
        let c = camera(&r);
        assert!((c.yaw - (before.yaw - 0.6)).abs() < 1e-9);
        assert!((c.pitch - (before.pitch + 0.3)).abs() < 1e-9);
        assert!(near(on_screen(&r, p), start), "{parallel}: the point stays");
        // The pointer is in f32.
        assert!(((c.eye() - p).length() - (before.eye() - p).length()).abs() < 1e-4);
        // Past the limit of the pitch nothing slides.
        r.events(&[at(start.0 + 60.0, start.1 + 4000.0)]);
        assert!(near(on_screen(&r, p), start), "{parallel}: at the limit");
        r.events(&[mouse(MouseButton::Middle, false)]);
        let c = camera(&r);
        r.events(&[at(start.0 - 90.0, start.1)]);
        assert_eq!(camera(&r), c);
    }
    // The selection is the pivot when there is one, for Alt and left too.
    for (button, held) in [
        (MouseButton::Middle, None),
        (MouseButton::Left, Some(PKey::Alt)),
    ] {
        let mut r = rig("scheme-orbit-selection");
        r.click_row("ent_sphere", &[]);
        let pivot = Vec3::new(2.0, 1.0, 0.0);
        let (x, y) = on_screen(&r, ON_CRATE);
        let place = on_screen(&r, pivot);
        let mut ev: Vec<PlatformEvent> = held.iter().map(|k| key(*k, true)).collect();
        ev.extend([at(x, y), mouse(button, true)]);
        r.events(&ev);
        r.events(&[at(x + 70.0, y - 20.0)]);
        assert!(near(on_screen(&r, pivot), place));
        assert!(!near(on_screen(&r, ON_CRATE), (x, y)), "it turned");
        r.events(&[mouse(button, false)]);
        assert_eq!(r.selected(), ["ent_sphere"]);
    }
}

#[test]
fn pan_keeps_the_grabbed_point_under_the_pointer() {
    for parallel in [false, true] {
        let mut r = rig(&format!("scheme-pan-{parallel}"));
        if parallel {
            orthographic(&mut r);
        }
        let start = on_screen(&r, ON_CRATE);
        let p = under(&r, start);
        let before = camera(&r);
        r.events(&[
            key(SHIFT, true),
            at(start.0, start.1),
            mouse(MouseButton::Middle, true),
        ]);
        for (dx, dy) in [(10.0, 5.0), (80.0, -60.0), (-120.0, 40.0)] {
            r.events(&[at(start.0 + dx, start.1 + dy)]);
            let shown = on_screen(&r, p);
            assert!(
                near(shown, (start.0 + dx, start.1 + dy)),
                "{parallel} {shown:?}"
            );
        }
        let c = camera(&r);
        assert_eq!(
            (c.yaw, c.pitch, c.distance),
            (before.yaw, before.pitch, before.distance)
        );
        r.events(&[mouse(MouseButton::Middle, false), key(SHIFT, false)]);
        r.events(&[at(start.0, start.1)]);
        assert_eq!(camera(&r), c);
    }
}

#[test]
fn the_wheel_dollies_toward_the_pointer() {
    for parallel in [false, true] {
        let mut r = rig(&format!("scheme-wheel-{parallel}"));
        if parallel {
            orthographic(&mut r);
        }
        let start = on_screen(&r, ON_CRATE);
        let p = under(&r, start);
        let before = camera(&r);
        let far = (before.eye() - p).length();
        r.events(&[at(start.0, start.1), scroll(1.0)]);
        let c = camera(&r);
        assert!(near(on_screen(&r, p), start), "{parallel}: the point stays");
        assert!((c.distance - before.distance * DOLLY_PER_LINE).abs() < 1e-9);
        assert!(((c.eye() - p).length() - far * DOLLY_PER_LINE).abs() < 1e-6);
        // Fractions of a line (a trackpad) add up to the line, and back out again.
        r.events(&[scroll(0.25)]);
        r.events(&[scroll(0.75)]);
        assert!((camera(&r).distance - before.distance * DOLLY_PER_LINE.powi(2)).abs() < 1e-9);
        r.events(&[scroll(-2.0)]);
        assert!(eye_moved(&camera(&r), &before) < 1e-6, "{parallel}");
    }
}

#[test]
fn releasing_or_losing_focus_stops_the_fly() {
    let ends: [(&str, Vec<PlatformEvent>); 4] = [
        ("release", vec![mouse(MouseButton::Right, false)]),
        ("focus", vec![PlatformEvent::FocusLost]),
        (
            "escape",
            vec![key(PKey::Escape, true), key(PKey::Escape, false)],
        ),
        (
            "menu",
            vec![
                key(CTRL, true),
                key(PKey::Char('K'), true),
                key(PKey::Char('K'), false),
                key(CTRL, false),
            ],
        ),
    ];
    for (name, events) in ends {
        let mut r = rig(&format!("scheme-stop-{name}"));
        let (x, y) = centre(&r);
        frame(&mut r, &[at(x, y), mouse(MouseButton::Right, true)], 16);
        frame(&mut r, &[key(PKey::Char('W'), true)], 16);
        let start = camera(&r);
        pass(&mut r, 16, 320);
        assert!(eye_moved(&camera(&r), &start) > 0.1, "{name}: it flies");
        // W is still held, and the pointer goes on moving.
        frame(&mut r, &events, 16);
        frame(&mut r, &[], 16);
        let stopped = camera(&r);
        pass(&mut r, 50, 500);
        frame(&mut r, &[at(x + 60.0, y + 60.0)], 16);
        pass(&mut r, 50, 100);
        assert_eq!(camera(&r), stopped, "{name}");
    }
}

#[test]
fn the_view_rests_after_a_move() {
    let mut r = rig("scheme-rest");
    let generation = |r: &Rig| r.studio().shared().view.generation();
    let (x, y) = centre(&r);
    frame(&mut r, &[at(x, y), mouse(MouseButton::Right, true)], 16);
    frame(&mut r, &[key(PKey::Char('D'), true)], 16);
    for _ in 0..10 {
        let before = generation(&r);
        frame(&mut r, &[], 16);
        assert!(generation(&r) > before, "each frame of a fly is drawn");
    }
    frame(&mut r, &[key(PKey::Char('D'), false)], 16);
    pass(&mut r, 16, 2000);
    let still = (generation(&r), camera(&r));
    pass(&mut r, 16, 500);
    assert_eq!(
        (generation(&r), camera(&r)),
        still,
        "at rest with the button held"
    );
    frame(&mut r, &[mouse(MouseButton::Right, false)], 16);
    // Framing is a short move that ends exactly there, and rests.
    r.click_row("ent_sphere", &[]);
    let start = camera(&r);
    frame(
        &mut r,
        &[key(PKey::Char('F'), true), key(PKey::Char('F'), false)],
        16,
    );
    frame(&mut r, &[], 50);
    let half = r.studio().shared().view.shown_camera();
    let (goal, size) = (Vec3::new(2.0, 1.0, 0.0), start.target);
    assert!(half.target != start.target && (half.target - goal).length() > 1e-3);
    assert!((half.target - goal).length() < (size - goal).length());
    pass(&mut r, 16, 400);
    let c = camera(&r);
    assert_eq!(r.studio().shared().view.shown_camera(), c);
    assert!((c.target - goal).length() < 1e-9, "{c:?}");
    assert!((c.distance - 0.75_f64.sqrt() / 0.5 * 1.1).abs() < 1e-9);
    let still = generation(&r);
    pass(&mut r, 16, 500);
    assert_eq!(generation(&r), still);
    // Moved by hand on its way, it stays where the hand put it.
    r.click_row("ent_crate", &[]);
    frame(
        &mut r,
        &[key(PKey::Char('F'), true), key(PKey::Char('F'), false)],
        16,
    );
    frame(&mut r, &[], 50);
    r.events(&[at(x, y), mouse(MouseButton::Middle, true)]);
    r.events(&[mouse(MouseButton::Middle, false)]);
    let held = camera(&r);
    let there = r.studio().shared().view.selected_bounds().unwrap().center();
    assert!(
        (held.target - there).length() > 1e-3,
        "it landed on its way"
    );
    pass(&mut r, 50, 500);
    assert_eq!(camera(&r), held);
    assert_eq!(r.studio().shared().view.shown_camera(), held);
}

#[test]
fn a_held_pointer_looks_by_its_raw_motion_alone() {
    let mut r = rig("scheme-raw");
    let (x, y) = centre(&r);
    let raw = |dx, dy| PlatformEvent::MouseDelta { dx, dy };
    let start = camera(&r);
    r.events(&[at(x, y), raw(50.0, 50.0)]);
    assert_eq!(camera(&r), start, "raw motion alone moves nothing");
    r.events(&[mouse(MouseButton::Right, true)]);
    assert!(r.studio().wants_pointer());
    r.s.app_mut().set_pointer_held(true);
    // The same motion comes both ways: it counts once.
    r.events(&[at(x + 20.0, y), raw(20.0, 0.0)]);
    let c = camera(&r);
    assert!((c.yaw - (start.yaw - 0.1)).abs() < 1e-9);
    assert!(eye_moved(&c, &start) < 1e-9);
    r.events(&[mouse(MouseButton::Right, false), raw(90.0, 90.0)]);
    assert!(!r.studio().wants_pointer());
    assert_eq!(camera(&r), c);
}
