//! The jump of the samples' character feels like a game character's (fix-gravity, L-physics-25):
//! in `samples/third-person` and `samples/feature-lab` the character standing still reaches its
//! apex in 0.3 to 0.45 s (third-person and platformer games; the real 9.81 m/s2 with a 5 m/s
//! launch took 0.51 s), the apex stays between 1.0 and 1.4 m (what the courses were made for),
//! and it comes down faster than it went up; and the lab keeps its bodies in the world while
//! the character walks and jumps. The samples are copied to a folder of the test.

#![allow(
    clippy::unwrap_used,
    reason = "a test unwraps what its own setup must give"
)]

use std::path::Path;

use crate::common::Scratch;
use crate::third_person::copy;

use atlas_platform::{ButtonState, InputState, Key, PlatformEvent};
use atlas_runtime::project::{run_project, ProjectRun};

/// The run's step at the samples' rate (`boot.rate_hz` 60).
const DT: f64 = 1.0 / 60.0;

fn height(run: &mut ProjectRun) -> f64 {
    run.places()
        .unwrap()
        .into_iter()
        .find(|(name, _)| name == "ent_player1")
        .unwrap()
        .1[1]
}

/// The character of the sample `name` stands for a second, then Space is tapped: its heights over
/// the standing height from the tap until it is back at that height.
fn jump(name: &str) -> Vec<f64> {
    let scratch = Scratch::new(&format!("jump-feel-{name}"));
    copy(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../samples")
            .join(name),
        scratch.path(),
    );
    let mut run = run_project(scratch.path(), |_| {}).unwrap();
    let mut raw = InputState::default();
    let mut standing = 0.0;
    let mut heights = Vec::new();
    for tick in 0..400 {
        raw.begin_frame();
        match tick {
            60 => {
                standing = height(&mut run);
                raw.apply(&key(Key::Space, ButtonState::Pressed));
            }
            61 => raw.apply(&key(Key::Space, ButtonState::Released)),
            _ => {}
        }
        run.feed(&raw);
        run.step().unwrap();
        if tick >= 60 {
            let above = height(&mut run) - standing;
            heights.push(above);
            // Back at the take-off height (the third-person character takes off from a platform
            // 0.2 m above the ground, so it lands lower).
            if heights.len() > 2 && above < 1e-3 {
                break;
            }
        }
    }
    assert!(
        heights.len() > 2 && heights.last().is_some_and(|h| *h < 1e-3),
        "{name}: the character did not come down: {heights:?}"
    );
    heights
}

/// The apex height, the seconds to the apex and from it back to the take-off height.
fn arc(heights: &[f64]) -> (f64, f64, f64) {
    let mut top = 0;
    for (i, h) in heights.iter().enumerate() {
        if *h > heights[top] {
            top = i;
        }
    }
    let rise = (top + 1) as f64 * DT;
    let down = (heights.len() - 1 - top) as f64 * DT;
    (heights[top], rise, down)
}

fn feels_like_a_game_character(name: &str) {
    let (apex, rise, down) = arc(&jump(name));
    assert!(
        (0.3..=0.45).contains(&rise),
        "{name}: {rise:.3} s to the apex of {apex:.2} m"
    );
    assert!(
        (1.0..=1.4).contains(&apex),
        "{name}: apex {apex:.2} m in {rise:.3} s"
    );
    assert!(down < rise, "{name}: up {rise:.3} s, down {down:.3} s");
}

/// A key press or release.
fn key(key: Key, state: ButtonState) -> PlatformEvent {
    PlatformEvent::Key {
        key,
        state,
        repeat: false,
    }
}

#[test]
fn the_lab_keeps_its_bodies_while_the_character_walks_and_jumps() {
    // The lab's out-of-bounds lines (`ATL-PROJECT-0036`) name a dynamic body under the kill
    // height or outside the bounds. Untouched, and with the character walking 20 s each way
    // (right, ahead, left, back, right: off the ground's edge and through the zones) and jumping
    // every second, no body leaves the world and the log stays empty.
    let scratch = Scratch::new("jump-feel-lab-bounds");
    copy(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../samples/feature-lab"),
        scratch.path(),
    );
    let mut run = run_project(scratch.path(), |_| {}).unwrap();
    let mut raw = InputState::default();
    let ways = ['D', 'W', 'A', 'S', 'D'].map(Key::Char);
    for tick in 0..6000u64 {
        raw.begin_frame();
        let way = (tick / 1200) as usize;
        if tick % 1200 == 0 {
            if way > 0 {
                raw.apply(&key(ways[way - 1], ButtonState::Released));
            }
            raw.apply(&key(ways[way], ButtonState::Pressed));
        }
        match tick % 60 {
            0 => raw.apply(&key(Key::Space, ButtonState::Pressed)),
            1 => raw.apply(&key(Key::Space, ButtonState::Released)),
            _ => {}
        }
        run.feed(&raw);
        run.step().unwrap();
        let lines = run.diagnostic_lines().unwrap();
        assert!(lines.is_empty(), "tick {tick}: {lines:?}");
    }
}

#[test]
fn the_third_person_jump_feels_like_a_game_character() {
    feels_like_a_game_character("third-person");
}

#[test]
fn the_feature_lab_jump_feels_like_a_game_character() {
    feels_like_a_game_character("feature-lab");
}
