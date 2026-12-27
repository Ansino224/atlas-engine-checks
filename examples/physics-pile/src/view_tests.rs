//! Tests of the picture and the mouse: what is drawn, how the camera turns, and the title.

use atlas_platform::{ButtonState, InputState, MouseButton, PlatformEvent};
use atlas_rhi::Gpu;

use crate::scene::{Engine, Figures, Scene};
use crate::view::{title, Orbit, Picture};

fn input(events: &[PlatformEvent]) -> InputState {
    let mut input = InputState::default();
    for event in events {
        input.apply(event);
    }
    input
}

const MOVE: PlatformEvent = PlatformEvent::MouseDelta {
    dx: 100.0,
    dy: 40.0,
};
const RIGHT: PlatformEvent = PlatformEvent::MouseButton {
    button: MouseButton::Right,
    state: ButtonState::Pressed,
};

#[test]
fn the_mouse_turns_the_camera_only_with_the_right_button() {
    let start = Orbit::around(10);
    let mut orbit = start;
    orbit.steer(&input(&[MOVE]));
    assert_eq!(orbit, start);
    orbit.steer(&input(&[RIGHT, MOVE]));
    let (a, b) = (start.camera().position, orbit.camera().position);
    assert!((a - b).length() > 1.0, "{a:?} to {b:?}");
    let far = |o: Orbit| (o.camera().position - o.target).length();
    assert!((far(start) - far(orbit)).abs() < 1e-9, "it only turns");
}

#[test]
fn the_camera_stays_over_the_ground_and_the_wheel_has_ends() {
    let drag = |dy| [RIGHT, PlatformEvent::MouseDelta { dx: 0.0, dy }];
    let wheel = |dy| [PlatformEvent::Scroll { dx: 0.0, dy }];
    for sign in [-1.0, 1.0] {
        let mut orbit = Orbit::around(10);
        orbit.steer(&input(&drag(sign * 1e6)));
        assert!(orbit.camera().position.y > orbit.target.y);
        orbit.steer(&input(&wheel(sign * 1e6)));
        let far = (orbit.camera().position - orbit.target).length();
        assert!((1.0..1_000.0).contains(&far), "{far}");
    }
    let (start, mut nearer) = (Orbit::around(10), Orbit::around(10));
    nearer.steer(&input(&wheel(1.0)));
    assert!(nearer.camera().position.y < start.camera().position.y);
}

#[test]
fn the_title_says_the_engine_and_its_figures() {
    let figures = Figures {
        step_ms: 2.345,
        awake: 700,
        asleep: 300,
        threads: 6,
    };
    let own = title(Engine::Own, figures);
    assert!(own.contains("Atlas physics"), "{own}");
    for part in ["2.3 ms", "700 awake", "300 asleep", "6 threads"] {
        assert!(own.contains(part), "{own}");
    }
    let rapier = title(Engine::Rapier, figures);
    assert!(
        rapier.contains("Rapier") && !rapier.contains("Atlas physics"),
        "{rapier}"
    );
}

#[test]
fn the_picture_shows_the_cubes_and_the_ones_asleep_are_darker() {
    let gpu = match Gpu::headless() {
        Ok(gpu) => gpu,
        Err(error) => {
            eprintln!("skipping GPU test: {error}");
            return;
        }
    };
    let mut scene = Scene::new(Engine::Own, 27, 1).unwrap();
    let mut picture = Picture::new(&gpu, atlas_rhi::TextureFormat::Rgba8UnormSrgb).unwrap();
    let orbit = Orbit::around(scene.side());
    let mut shot = |scene: &Scene| {
        picture
            .pixels(&gpu, scene, &orbit.camera(), (160, 90))
            .unwrap()
    };
    let falling = shot(&scene);
    assert_eq!(falling.len(), 160 * 90 * 4);
    assert_eq!(falling, shot(&scene), "the same scene, the same picture");
    for _ in 0..2_400 {
        scene
            .advance(std::time::Duration::from_micros(16_667))
            .unwrap();
    }
    assert_eq!(scene.figures().awake, 0);
    let asleep = shot(&scene);
    let changed = falling
        .chunks(4)
        .zip(asleep.chunks(4))
        .filter(|(a, b)| a != b)
        .count();
    assert!(changed > 200, "{changed} pixels changed");
    let awake = picture_color(&scene, false);
    let slept = picture_color(&scene, true);
    assert!(awake.iter().zip(slept).take(3).all(|(a, s)| s < *a));
    assert!(gpu.take_errors().is_empty());
}

/// The colour of the first cube, awake or asleep.
fn picture_color(scene: &Scene, asleep: bool) -> [f32; 4] {
    let mut cube = scene.cubes()[0];
    cube.asleep = asleep;
    crate::view::color(0, &cube)
}
