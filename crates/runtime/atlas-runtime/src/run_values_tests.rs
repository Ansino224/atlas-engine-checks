//! The rate, the seed and the threads of a run (RN-1): who gives them, and that a second is a
//! second at 30, 60 and 120 ticks a second in every system of a run.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use atlas_assets::{EntryKind, PackManifest, PackWriter};
use atlas_platform::InputState;
use atlas_replay::Recorder;

use crate::content::{ContentSource, FolderSource, PackSource, Writes};
use crate::project::{run_project, run_source, ProjectRun, RunValues, SceneId};
use crate::{recorded_values, run_controlled, run_main, Animator, ProjectSource, ViewSource};

const RIG: &str = include_str!("../tests/data/rig.gltf");
/// The rates a second is checked at.
const RATES: [u32; 3] = [30, 60, 120];
const G: f64 = 9.81;

/// A floor, a falling crate, an animated rig, a walker with a goal far along x, a camera that
/// follows the marker the Lua script moves, and a sound.
const SCENE: &str = r#"//! atlas scene 1
{
  entities: [
    { id: "ent_floor", transform: { position: [0.0, -0.5, 0.0] }, RigidBody: { kind: "static", ccd: false },
      Collider: { shape: "box", half_extents: { x: 40.0, y: 0.5, z: 40.0 } } },
    { id: "ent_crate", transform: { position: [30.0, 100.0, 30.0] }, RigidBody: { kind: "dynamic", ccd: false },
      Collider: { shape: "box", half_extents: { x: 0.5, y: 0.5, z: 0.5 } } },
    { id: "ent_rig01", transform: { position: [0.0, 0.0, 20.0] },
      Mesh: { path: "models/rig.gltf", texture: "", color: [] },
      Animator: { skeleton: "models/rig.gltf", clip: "Walk", speed: 0.25, time: 0.0, playing: true, looping: true, pose_hash: 0 } },
    { id: "ent_area1", transform: { position: [0.0, 1.0, 0.0] },
      NavArea: { size: { x: 30.0, y: 6.0, z: 16.0 }, cell_size: 0.5 } },
    { id: "ent_walker", transform: { position: [-12.0, 0.92, 0.0] }, CharacterController: {},
      PathFollower: { goal: { x: 12.0, y: 0.0, z: 0.0 }, speed: 2.0 } },
    { id: "ent_platform", transform: { position: [0.0, 20.0, 0.0] },
      CollisionLayers: { layers: "", mask: "", contact_events: false } },
    { id: "ent_sound", transform: { position: [0.0, 0.0, 0.0] },
      AudioSource: { sound: "sounds/tone.wav", volume: 1.0, looping: true, spatial: false, play_on_start: true, bus: "effects", range: 20.0 } },
    { id: "ent_camera1", transform: { position: [0.0, 24.0, 10.0] },
      Camera: { priority: 1, fov_y: 60.0, near: 0.1, far: 1000.0, ortho_height: 0.0 },
      CameraFollow: { target: "ent_platform", offset: { x: 0.0, y: 4.0, z: 10.0 }, half_life: 0.25 } },
  ],
}
"#;
/// Moves the platform a metre a second along x, by the step scripts read.
const SCRIPT: &str = "void tick(LocalTransform& transform, const CollisionLayers& layers) {\n\
                      transform.translation.x += dt();\n}\n";

/// A temporary project with the scene above, removed on drop.
struct Folder(PathBuf);

impl Folder {
    fn new(settings: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("atlas-run-values-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let folder = Self(dir);
        folder.write(
            "project.atl",
            "//! atlas project 1\n{ name: \"level\", engine_api: \"0.1..0.2\", trust: \"full\", \
             entry_scene: \"scenes/main.atl\", settings: \"settings.atl\" }\n",
        );
        folder.settings(settings);
        folder.write("scenes/main.atl", SCENE);
        folder.write("scripts/platform.as", SCRIPT);
        folder.write("models/rig.gltf", RIG);
        folder.write("sounds/tone.wav", tone());
        folder
    }

    fn write(&self, path: &str, bytes: impl AsRef<[u8]>) {
        let full = self.0.join(path);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(full, bytes).unwrap();
    }

    fn settings(&self, body: &str) {
        self.write("settings.atl", format!("//! atlas settings 1\n{body}\n"));
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn run(&self) -> ProjectRun {
        run_project(self.path(), |_| {}).unwrap()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A 48 kHz sine of 200 Hz, four seconds of it.
fn tone() -> Vec<u8> {
    let samples = (0..4 * 48_000)
        .map(|n| (0.5 * (std::f64::consts::TAU * 200.0 * f64::from(n) / 48_000.0).sin()) as f32)
        .collect();
    atlas_audio::encode_wav16(&atlas_audio::Clip::new(48_000, 1, samples).unwrap())
}

fn boot(rate_hz: u32, seed: u64, threads: usize) -> String {
    format!("{{ boot: {{ rate_hz: {rate_hz}, seed: {seed}, threads: {threads} }} }}")
}

fn place(run: &mut ProjectRun, id: &str) -> [f64; 3] {
    let places = run.places().unwrap();
    places.into_iter().find(|(name, _)| name == id).unwrap().1
}

fn steps(run: &mut ProjectRun, ticks: u32) {
    for _ in 0..ticks {
        run.step().unwrap();
    }
    let lines = run.diagnostic_lines().unwrap();
    assert!(lines.is_empty(), "{lines:?}");
}

fn anim_time(run: &mut ProjectRun) -> f64 {
    let mut time = None;
    let world = &mut run.host.sim_mut().world;
    world
        .for_each::<(&SceneId, &Animator)>(|_, (_, a)| time = Some(a.time))
        .unwrap();
    time.unwrap()
}

/// What each system did in one and two seconds at a rate.
struct Seconds {
    fallen: f64,
    moved: f64,
    played: f64,
    walked: f64,
    camera: f64,
    sound: Vec<f32>,
}

fn seconds(rate_hz: u32) -> Seconds {
    let folder = Folder::new(&boot(rate_hz, 1, 1));
    let mut run = folder.run();
    assert_eq!(run.values().rate_hz, rate_hz);
    run.hear_offline().unwrap();
    steps(&mut run, rate_hz);
    let fallen = 100.0 - place(&mut run, "ent_crate")[1];
    let moved = place(&mut run, "ent_platform")[0];
    let played = anim_time(&mut run);
    let camera = run.active_camera().unwrap().position.x;
    let from = place(&mut run, "ent_walker")[0];
    steps(&mut run, rate_hz);
    Seconds {
        fallen,
        moved,
        played,
        walked: place(&mut run, "ent_walker")[0] - from,
        camera,
        sound: run.heard().unwrap().to_vec(),
    }
}

#[test]
fn a_second_is_a_second_at_every_rate() {
    let all = RATES.map(seconds);
    for (rate, s) in RATES.iter().zip(&all) {
        let dt = 1.0 / f64::from(*rate);
        assert!(
            (s.fallen - G / 2.0).abs() <= G * dt,
            "{rate} Hz: fell {}",
            s.fallen
        );
        assert!((s.moved - 1.0).abs() < 1e-9, "{rate} Hz: {}", s.moved);
        assert!((s.played - 0.25).abs() < 1e-6, "{rate} Hz: {}", s.played);
        assert!((s.walked - 2.0).abs() < 0.1, "{rate} Hz: {}", s.walked);
        // The camera trails a target of one metre a second by half_life / ln 2 = 0.36 m.
        assert!((s.camera - 0.66).abs() < 0.05, "{rate} Hz: {}", s.camera);
        // The same two seconds of sound, at the same pitch, to the sample.
        assert_eq!(s.sound.len(), 2 * 2 * 48_000, "{rate} Hz");
        let off = s
            .sound
            .iter()
            .zip(&all[1].sound)
            .map(|(a, b)| (a - b).abs());
        assert!(
            off.fold(0.0_f32, f32::max) < 1e-3,
            "{rate} Hz sounds another"
        );
    }
}

/// The files of `folder` in a pack whose manifest says `seed` and `tick_rate`.
fn pack(folder: &Folder, seed: u64, tick_rate: u32) -> PackSource {
    let source = FolderSource::new(folder.path());
    let mut writer = PackWriter::new(PackManifest {
        engine_version: "0.1.0".to_owned(),
        entry_scene: "scenes/main.atl".to_owned(),
        seed,
        tick_rate,
        features: Vec::new(),
    });
    for (path, kind) in [
        ("project.atl", EntryKind::Document),
        ("settings.atl", EntryKind::Document),
        ("scenes/main.atl", EntryKind::Scene),
    ] {
        writer.add(path, kind, source.read(path).unwrap()).unwrap();
    }
    PackSource::open("game.atlaspack", writer.finish().unwrap()).unwrap()
}

#[test]
fn the_stronger_source_gives_the_values_of_a_run() {
    let folder = Folder::new(&boot(30, 7, 2));
    let values = |rate_hz, seed, threads| RunValues {
        rate_hz,
        seed,
        threads,
    };
    assert_eq!(folder.run().values(), values(30, 7, 2), "the settings");
    let coded = run_project(folder.path(), |p| {
        p.threads(3);
    });
    assert_eq!(coded.unwrap().values(), values(30, 7, 3), "the code");
    let one = run_project(folder.path(), |p| {
        p.run_at(Some(9), None);
    });
    assert_eq!(
        one.unwrap().values(),
        values(30, 9, 2),
        "the seed asked for"
    );

    // An empty scene: a pack of this test has no products.
    folder.write("scenes/main.atl", "//! atlas scene 1\n{ entities: [] }\n");
    let user = Folder::new("{}");
    let packed = |rate, asked: Option<u32>| {
        let writes = Writes::User(user.path().to_owned());
        run_source(Arc::new(pack(&folder, 5, rate)), &writes, |p| {
            p.run_at(None, asked);
        })
    };
    assert_eq!(packed(120, None).unwrap().values(), values(120, 5, 2));
    assert_eq!(packed(120, Some(50)).unwrap().values(), values(50, 5, 2));
    folder.settings("{}");
    // No key: the defaults, with the count of workers the machine gives.
    let machine = RunValues::default().worker_threads();
    assert_eq!(folder.run().values(), values(60, 1, machine));

    // A rate no run has is refused with its key, wherever it comes from.
    let code = |r: atlas_core::Result<ProjectRun>| r.unwrap_err().code().to_string();
    assert_eq!(code(packed(481, None)), "ATL-PROJECT-0048");
    assert_eq!(code(packed(60, Some(0))), "ATL-PROJECT-0048");
    folder.settings("{ boot: { rate_hz: 0 } }");
    let error = run_project(folder.path(), |_| {}).unwrap_err().to_string();
    assert!(error.contains("`boot.rate_hz`"), "{error}");
}

#[test]
fn the_threads_of_the_settings_never_change_a_result() {
    let result = |threads: usize| {
        let folder = Folder::new(&boot(30, 7, threads));
        let mut run = folder.run();
        let started = run.values().threads;
        assert_eq!(run.host().sim().jobs().threads(), started);
        assert!(started == threads || threads == 0, "{started}");
        steps(&mut run, 45);
        (run.state_hash().unwrap(), run.report().unwrap())
    };
    let one = result(1);
    for threads in [2, 4, 8, 0] {
        assert_eq!(result(threads), one, "{threads} threads");
    }
}

#[test]
fn a_replay_uses_the_rate_and_seed_of_its_recording() {
    let folder = Folder::new(&boot(30, 7, 1));
    let args = |extra: &[&str]| {
        let mut all = vec![folder.path().display().to_string()];
        all.extend(extra.iter().map(|s| (*s).to_owned()));
        let mut lines = Vec::new();
        let code = run_main(&all, |_| {}, &mut || None, &mut |_| {}, &mut |line| {
            lines.push(line);
        });
        (code, lines.pop().unwrap())
    };
    let file = folder.path().join("walk.rec");
    let file = file.to_str().unwrap();
    let (code, recorded) = args(&["--frames", "45", "--record", file]);
    assert_eq!(code, 0, "{recorded}");
    assert_eq!(recorded_values(Path::new(file)).unwrap(), (7, 30));

    // The settings go back to the defaults: the recording still plays at its own values.
    folder.settings("{}");
    let (code, replayed) = args(&["--frames", "45", "--replay", file]);
    assert_eq!((code, &replayed), (0, &recorded));
    assert_ne!(args(&["--frames", "45"]).1, recorded);
    // A run already loaded at other values cannot take it.
    let error = folder.run().replay_file(Path::new(file)).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-REPLAY-0005", "{error}");

    // A recording of a project without the keys plays after they are set.
    let (_, old) = args(&["--frames", "20", "--record", file]);
    folder.settings(&boot(120, 3, 4));
    assert_eq!(args(&["--frames", "20", "--replay", file]).1, old);

    // A recording at a rate no run has is refused, not run at another.
    let bad = Recorder::new(1, 100_000).finish().to_atl().unwrap();
    folder.write("bad.rec", bad);
    let bad = folder.path().join("bad.rec");
    let (code, line) = args(&["--replay", bad.to_str().unwrap()]);
    assert_eq!(code, 1);
    assert!(line.contains("ATL-PROJECT-0048"), "{line}");
}

#[test]
fn a_controlled_run_and_a_window_run_a_second_of_ticks_a_second() {
    for rate in RATES {
        let folder = Folder::new(&boot(rate, 1, 1));
        // A wait is a 60th of a second: 60 of them are the ticks of a second.
        let mut waits = 0;
        let report = run_controlled(
            folder.run(),
            Some(u64::from(rate)),
            &mut || None,
            &mut |_| waits += 1,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!((report.ticks, waits), (u64::from(rate), 60), "{rate} Hz");

        // A window at 40 frames a second: the picture is blended between two ticks, so what
        // moves at a constant speed moves by the same way in every frame.
        let mut source = ProjectSource::new(folder.run()).unwrap();
        let frame = Duration::from_millis(25);
        let mut shown = Vec::new();
        for _ in 0..40 {
            source.next_view(frame, &InputState::default()).unwrap();
            shown.push(source.run().ticks());
        }
        let due = f64::from(rate);
        let ran = *shown.last().unwrap() as f64;
        assert!((ran - due).abs() <= 1.0, "{rate} Hz: {ran} ticks");
        for (n, ticks) in shown.iter().enumerate() {
            let wall = (n + 1) as f64 * 0.025 * due;
            assert!((*ticks as f64 - wall).abs() <= 1.0, "{rate} Hz frame {n}");
        }
    }
}

/// A save has no rate: after a change of `boot.rate_hz` the game goes on at the new one.
#[test]
fn a_saved_game_goes_on_at_the_new_rate() {
    let folder = Folder::new("{}");
    let mut run = folder.run();
    steps(&mut run, 30);
    run.save_slot("one").unwrap();
    let at = place(&mut run, "ent_platform")[0];
    for rate in [30, 120] {
        folder.settings(&boot(rate, 1, 1));
        let mut later = folder.run();
        later.load_slot("one").unwrap();
        steps(&mut later, rate);
        let moved = place(&mut later, "ent_platform")[0] - at;
        assert!((moved - 1.0).abs() < 1e-9, "{rate} Hz: {moved}");
        // Half a second of fall before the save, one after it.
        let fallen = 100.0 - place(&mut later, "ent_crate")[1];
        let expected = G * 1.5 * 1.5 / 2.0;
        let step = G * 1.5 / f64::from(rate.min(60));
        assert!((fallen - expected).abs() <= step, "{rate} Hz: {fallen}");
    }
}
