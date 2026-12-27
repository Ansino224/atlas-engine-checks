//! Tests of the scene on both engines: the pile comes to rest on the ground, more cubes wake it,
//! and a slow frame drops time instead of piling up steps.

use std::time::Duration;

use atlas_platform::{ButtonState, InputState, Key, PlatformEvent};

use crate::scene::{Engine, Scene};

const FRAME: Duration = Duration::from_micros(16_667);
/// The frames a small pile gets to fall and fall asleep: 40 s of its time.
const FRAMES: u32 = 2_400;

/// Steps `scene` until every cube sleeps, and says after how many frames.
fn settle(scene: &mut Scene) -> u32 {
    for frame in 0..FRAMES {
        if scene.figures().awake == 0 {
            return frame;
        }
        scene.advance(FRAME).unwrap();
    }
    panic!("not at rest after {FRAMES} frames: {:?}", scene.figures());
}

/// Every cube rests on the ground or on another cube: none is in the ground (a centimetre is what
/// a contact may give) and none hangs where the pile cannot reach.
fn assert_on_the_ground(scene: &Scene) {
    let start = f64::from(scene.side()) * 1.8;
    for cube in scene.cubes() {
        let at = cube.now.0;
        assert!(at.y > 0.49 && at.y < start, "a cube at {at:?}");
        assert!(at.x.abs() < scene.ground_half() && at.z.abs() < scene.ground_half());
    }
}

#[test]
fn the_pile_comes_to_rest_above_the_ground_on_both_engines() {
    for engine in [Engine::Own, Engine::Rapier] {
        let mut scene = Scene::new(engine, 216, 2).unwrap();
        let high = scene.cubes()[215].now.0.y;
        assert_eq!(scene.figures().awake, 216, "they start awake, in the air");
        let frames = settle(&mut scene);
        assert!(frames > 30, "{engine:?} slept after {frames} frames");
        assert!(scene.cubes()[215].now.0.y < high - 1.0, "the top cube fell");
        assert_on_the_ground(&scene);
        let figures = scene.figures();
        assert_eq!((figures.awake, figures.asleep), (0, 216), "{engine:?}");
        assert!(figures.step_ms > 0.0);
    }
}

#[test]
fn the_same_scene_gives_the_same_pile_at_any_number_of_threads() {
    let end = |threads| {
        let mut scene = Scene::new(Engine::Own, 125, threads).unwrap();
        for _ in 0..120 {
            scene.advance(FRAME).unwrap();
        }
        scene.cubes().iter().map(|c| c.now).collect::<Vec<_>>()
    };
    assert_eq!(end(1), end(4));
}

#[test]
fn another_layer_starts_above_every_cube_and_wakes_the_pile() {
    let mut scene = Scene::new(Engine::Own, 64, 2).unwrap();
    settle(&mut scene);
    let top = scene.cubes().iter().map(|c| c.now.0.y).fold(0.0, f64::max);
    scene.drop_layer().unwrap();
    scene.drop_layer().unwrap();
    assert_eq!(
        scene.cubes().len(),
        64 + 2 * 16,
        "a layer is the pile's own"
    );
    let (first, second) = (&scene.cubes()[64..80], &scene.cubes()[80..]);
    assert!(first.iter().all(|c| c.now.0.y > top + 1.0));
    let first_top = first.iter().map(|c| c.now.0.y).fold(0.0, f64::max);
    assert!(second.iter().all(|c| c.now.0.y > first_top + 1.0));
    let mut woke = false;
    for _ in 0..240 {
        scene.advance(FRAME).unwrap();
        woke |= scene.cubes()[..64].iter().any(|c| !c.asleep);
    }
    assert!(woke, "the layer hit the pile");
    settle(&mut scene);
    assert_on_the_ground(&scene);
}

#[test]
fn a_restart_and_a_switch_give_the_first_scene_again() {
    let mut scene = Scene::new(Engine::Own, 27, 1).unwrap();
    let first: Vec<_> = scene.cubes().iter().map(|c| c.now).collect();
    let now = |scene: &Scene| scene.cubes().iter().map(|c| c.now).collect::<Vec<_>>();
    for _ in 0..40 {
        scene.advance(FRAME).unwrap();
    }
    scene.drop_layer().unwrap();
    scene.start(scene.engine()).unwrap();
    assert_eq!((scene.engine(), now(&scene)), (Engine::Own, first.clone()));
    scene.start(scene.engine().other()).unwrap();
    assert_eq!((scene.engine(), now(&scene)), (Engine::Rapier, first));
    scene.advance(FRAME).unwrap();
    assert_eq!(scene.engine().other(), Engine::Own);
}

#[test]
fn a_frame_of_a_minute_runs_a_few_steps_and_goes_on() {
    let mut scene = Scene::new(Engine::Own, 8, 1).unwrap();
    let steps = scene.advance(Duration::from_mins(1)).unwrap();
    assert!((1..=4).contains(&steps), "{steps} steps in one frame");
    assert_eq!(scene.advance(FRAME).unwrap(), 1);
}

#[test]
fn a_cube_is_drawn_between_its_last_two_steps() {
    let mut scene = Scene::new(Engine::Own, 1, 1).unwrap();
    scene.advance(FRAME * 10).unwrap();
    scene.advance(FRAME / 2).unwrap();
    let cube = scene.cubes()[0];
    let drawn = scene.pose(&cube).translation.y;
    assert!(cube.now.0.y < drawn && drawn < cube.before.0.y, "{drawn}");
}

#[test]
fn the_keys_drop_a_layer_start_again_and_change_the_engine_and_escape_does_nothing() {
    let mut scene = Scene::new(Engine::Own, 8, 1).unwrap();
    let mut press = |key| {
        let mut input = InputState::default();
        input.apply(&PlatformEvent::Key {
            key,
            state: ButtonState::Pressed,
            repeat: false,
        });
        scene.press(&input).unwrap();
        (scene.engine(), scene.cubes().len())
    };
    assert_eq!(press(Key::Space), (Engine::Own, 12));
    assert_eq!(press(Key::Escape), (Engine::Own, 12));
    assert_eq!(press(Key::Char('R')), (Engine::Own, 8));
    assert_eq!(press(Key::Char('B')), (Engine::Rapier, 8));
    assert_eq!(press(Key::Char('B')), (Engine::Own, 8));
}
