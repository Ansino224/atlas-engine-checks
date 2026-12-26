//! Gravity in a running project, measured (fix-gravity, L-physics-25): a crate dropped from rest
//! falls the free-fall distance `g t^2 / 2` within one tick's travel, the character controller
//! falls like a body, a jump reaches `v^2 / 2g` at `v / g`, and a fall multiplier makes the
//! way down faster than the way up while the rise stays the same.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use atlas_platform::{ButtonState, InputState, Key, PlatformEvent};

use crate::project::{run_project, ProjectRun};

/// The run's step at the default rate (`boot.rate_hz` 60).
const DT: f64 = 1.0 / 60.0;
/// The real gravity, the default of the world and of the controller.
const G: f64 = 9.81;
/// Where a standing character's centre is above a floor at height 0 (capsule and skin).
const STANDING: f64 = 0.6 + 0.3 + 0.02;

/// A temporary project folder, removed on drop.
struct Folder(PathBuf);

impl Folder {
    fn new(entities: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("atlas-runtime-gravity-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("scenes")).unwrap();
        std::fs::write(
            dir.join("project.atl"),
            "//! atlas project 1\n{ name: \"level\", engine_api: \"0.1..0.2\", trust: \"full\", \
             entry_scene: \"scenes/main.atl\", settings: \"settings.atl\" }\n",
        )
        .unwrap();
        std::fs::write(dir.join("settings.atl"), "//! atlas settings 1\n{}\n").unwrap();
        std::fs::write(
            dir.join("scenes/main.atl"),
            format!("//! atlas scene 1\n{{\n  entities: [\n{entities}  ],\n}}\n"),
        )
        .unwrap();
        Self(dir)
    }

    fn run(&self) -> ProjectRun {
        run_project(&self.0, |_| {}).unwrap()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A dynamic crate of half a metre at (x, y, 0).
fn crate_at(id: &str, x: f64, y: f64) -> String {
    format!(
        "    {{ id: \"{id}\", transform: {{ position: [{x:?}, {y:?}, 0.0] }}, \
         RigidBody: {{ kind: \"dynamic\", ccd: false }}, \
         Collider: {{ shape: \"box\", half_extents: {{ x: 0.5, y: 0.5, z: 0.5 }}, radius: 0.0, \
         half_height: 0.0, boxes: [], friction: 0.5, restitution: 0.0, density: 1000.0 }} }},\n"
    )
}

/// A static floor whose top is at height 0.
fn floor() -> String {
    "    { id: \"ent_floor\", transform: { position: [0.0, -0.5, 0.0] }, \
     RigidBody: { kind: \"static\", ccd: false }, \
     Collider: { shape: \"box\", half_extents: { x: 50.0, y: 0.5, z: 50.0 }, radius: 0.0, \
     half_height: 0.0, boxes: [], friction: 0.5, restitution: 0.0, density: 1000.0 } },\n"
        .to_owned()
}

/// A character at (x, y, 0) with the controller fields `extra` (after the capsule's).
fn character_at(id: &str, x: f64, y: f64, extra: &str) -> String {
    format!(
        "    {{ id: \"{id}\", transform: {{ position: [{x:?}, {y:?}, 0.0] }}, \
         CharacterController: {{ radius: 0.3, half_height: 0.6, skin: 0.02, max_step: 0.35, \
         max_slope: 45.0, snap: 0.3, speed: 4.0{extra} }} }},\n"
    )
}

fn height(run: &mut ProjectRun, id: &str) -> f64 {
    run.places()
        .unwrap()
        .into_iter()
        .find(|(name, _)| name == id)
        .unwrap()
        .1[1]
}

/// The heights of `ids` after each of `ticks` ticks.
fn fall(run: &mut ProjectRun, ids: &[&str], ticks: usize) -> Vec<Vec<f64>> {
    let mut out = vec![Vec::with_capacity(ticks); ids.len()];
    for _ in 0..ticks {
        run.step().unwrap();
        for (trace, id) in out.iter_mut().zip(ids) {
            trace.push(height(run, id));
        }
    }
    out
}

#[test]
fn a_dropped_crate_falls_the_free_fall_distance_in_one_second() {
    let folder = Folder::new(&crate_at("ent_faller", 0.0, 100.0));
    let mut run = folder.run();
    let trace = fall(&mut run, &["ent_faller"], 120).remove(0);
    // One second: g / 2 = 4.905 m, within one tick's travel at that speed (g * dt).
    let one_second = 100.0 - trace[59];
    assert!(
        (one_second - G / 2.0).abs() <= G * DT,
        "fell {one_second} m in 60 ticks"
    );
    // Ten metres: sqrt(2 * 10 / g) = 1.428 s, within one tick.
    let ticks = trace.iter().position(|y| 100.0 - y >= 10.0).unwrap() + 1;
    let expected = (2.0 * 10.0 / G).sqrt() / DT;
    assert!(
        (ticks as f64 - expected).abs() <= 1.0,
        "fell 10 m in {ticks} ticks, free fall {expected:.1}"
    );
}

#[test]
fn the_character_falls_like_a_body() {
    let folder = Folder::new(&format!(
        "{}{}",
        crate_at("ent_faller", 10.0, 100.0),
        character_at("ent_mover", 0.0, 100.0, "")
    ));
    let mut run = folder.run();
    let traces = fall(&mut run, &["ent_faller", "ent_mover"], 90);
    for (tick, (body, character)) in traces[0].iter().zip(&traces[1]).enumerate() {
        let t = (tick + 1) as f64 * DT;
        assert!(
            (body - character).abs() <= G * t * DT,
            "tick {tick}: the body at {body}, the character at {character}"
        );
    }
}

/// A character standing on a floor with the controller fields `extra` jumps once; its heights
/// over the floor's standing height from the tick of the jump until it lands.
fn jump(extra: &str) -> Vec<f64> {
    let folder = Folder::new(&format!(
        "{}{}",
        floor(),
        character_at("ent_mover", 0.0, STANDING, extra)
    ));
    let mut run = folder.run();
    let mut raw = InputState::default();
    let space = |state| PlatformEvent::Key {
        key: Key::Space,
        state,
        repeat: false,
    };
    let mut heights = Vec::new();
    for tick in 0..300 {
        raw.begin_frame();
        match tick {
            10 => raw.apply(&space(ButtonState::Pressed)),
            11 => raw.apply(&space(ButtonState::Released)),
            _ => {}
        }
        run.feed(&raw);
        run.step().unwrap();
        if tick >= 10 {
            let above = height(&mut run, "ent_mover") - STANDING;
            heights.push(above);
            if heights.len() > 2 && above.abs() < 1e-6 {
                break;
            }
        }
    }
    heights
}

/// The apex height, the ticks from the jump to the apex and from the apex to the landing.
fn arc(heights: &[f64]) -> (f64, usize, usize) {
    let (top, apex) =
        heights.iter().enumerate().fold(
            (0, f64::MIN),
            |best, (i, h)| {
                if *h > best.1 {
                    (i, *h)
                } else {
                    best
                }
            },
        );
    (apex, top + 1, heights.len() - 1 - top)
}

#[test]
fn jump_apex_matches_the_launch_speed() {
    let heights = jump(", jump_speed: 5.0, gravity: 9.81");
    let (apex, rise, down) = arc(&heights);
    let v = 5.0;
    assert!(
        (apex - v * v / (2.0 * G)).abs() <= v * DT,
        "apex {apex} m, v^2/2g {}",
        v * v / (2.0 * G)
    );
    assert!(
        (rise as f64 - v / G / DT).abs() <= 1.0,
        "{rise} ticks to the apex"
    );
    assert!(rise.abs_diff(down) <= 1, "up {rise} ticks, down {down}");
}

#[test]
fn a_fall_multiplier_makes_the_fall_faster_than_the_rise() {
    // The samples' feel: 15 m/s2 up, 1.5 times that down, launched at 6 m/s.
    let heights = jump(", jump_speed: 6.0, gravity: 15.0, fall_multiplier: 1.5");
    let (apex, rise, down) = arc(&heights);
    let (v, g) = (6.0, 15.0);
    assert!(
        (apex - v * v / (2.0 * g)).abs() <= v * DT,
        "apex {apex} m, v^2/2g {}",
        v * v / (2.0 * g)
    );
    assert!(
        (rise as f64 - v / g / DT).abs() <= 1.0,
        "{rise} ticks to the apex"
    );
    let falling = (2.0 * apex / (1.5 * g)).sqrt() / DT;
    assert!(
        (down as f64 - falling).abs() <= 1.0,
        "{down} ticks down, {falling:.1} at 1.5 g"
    );
    assert!(down < rise, "up {rise} ticks, down {down}");
}

#[test]
fn a_fall_multiplier_of_one_falls_as_before() {
    let plain = jump(", jump_speed: 5.0, gravity: 9.81");
    let one = jump(", jump_speed: 5.0, gravity: 9.81, fall_multiplier: 1.0");
    assert_eq!(plain, one);
}
