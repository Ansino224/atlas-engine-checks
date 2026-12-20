//! Sounds played from code: the `SoundCommands` resource a system writes, the sound calls of the
//! `.as` and Lua scripts, applied in tick order after the tick and the same in a replay.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]
#![expect(clippy::float_cmp, reason = "the values are exact")]

use std::sync::{Arc, Mutex};

use atlas_audio::{Bus, EngineStats, Owner, PlayParams, SoundCommands, SoundHandle, SoundPlay};
use atlas_math::Vec3;
use atlas_sim::System;

use crate::audio_tests::{scene, Folder, LISTENER};
use crate::content::{ContentSource, ReadSeek};
use crate::project::{run_project, ProjectRun};
use crate::watchdog::Heartbeat;

/// A system that starts a looping sound on its first run, changes it on the fourth, stops it on
/// the sixth and asks for a missing file on the seventh.
fn beeper() -> System {
    let mut runs = 0_u32;
    let mut handle = None;
    System::new("beeper", move |ctx| {
        runs += 1;
        let Some(sounds) = ctx.resources.get_mut::<SoundCommands>() else {
            return Ok(());
        };
        match (runs, handle) {
            (1, _) => handle = Some(sounds.play(SoundPlay::new("sounds/beep.wav").looping(true))),
            (4, Some(h)) => {
                sounds.set_volume(h, 0.25);
                sounds.set_pitch(h, 2.0);
                sounds.set_bus(h, Bus::Music);
            }
            (6, Some(h)) => sounds.stop(h),
            (7, _) => {
                sounds.play(SoundPlay::new("sounds/missing.wav"));
            }
            _ => {}
        }
        Ok(())
    })
}

/// How the run's mixer plays the sound with this handle; `None` when it does not play.
fn params(run: &ProjectRun, handle: u64) -> Option<PlayParams> {
    run.audio
        .as_ref()?
        .layer_params(Owner::Code(SoundHandle(handle)))
        .pop()
}

fn with_script(folder: &Folder, file: &str, text: &str) {
    std::fs::create_dir_all(folder.path().join("scripts")).unwrap();
    std::fs::write(folder.path().join("scripts").join(file), text).unwrap();
}

#[test]
fn system_starts_and_stops_a_sound() {
    let folder = Folder::new(&scene(LISTENER));
    let mut run = run_project(folder.path(), |p| {
        p.add(beeper());
    })
    .unwrap();
    // A scene without a source has no audio until code plays a sound.
    assert!(run.audio_stats().is_none());
    run.step().unwrap();
    let stats = run.audio_stats().unwrap();
    assert_eq!((stats.frames, stats.mix.playing), (800, 1));
    assert!(stats.peak > 0.05, "it is heard: peak {}", stats.peak);
    let started = params(&run, 1).unwrap();
    assert_eq!(
        (started.gain, started.pitch, started.bus),
        (1.0, 1.0, Bus::Effects)
    );
    assert!(started.looping && started.emitter.is_none());
    for _ in 0..3 {
        run.step().unwrap();
    }
    let changed = params(&run, 1).unwrap();
    assert_eq!(
        (changed.gain, changed.pitch, changed.bus),
        (0.25, 2.0, Bus::Music)
    );
    for _ in 0..2 {
        run.step().unwrap();
    }
    assert!(params(&run, 1).is_none(), "stopped");
    assert_eq!(run.audio_stats().unwrap().mix.playing, 0);
    // A sound that cannot be read is a diagnostic; the run goes on.
    run.step().unwrap();
    let lines = run.diagnostic_lines().unwrap();
    assert!(
        lines.iter().any(|l| l.contains("ATL-AUDIO-0007")),
        "{lines:?}"
    );
    run.step().unwrap();
}

#[test]
fn script_plays_a_sound_at_a_position() {
    let folder = Folder::new(&scene(LISTENER));
    with_script(
        &folder,
        "beep.as",
        "uint64 shot = 0;
int runs = 0;
void tick() {
    runs += 1;
    if (runs == 1) {
        shot = sound_play_at(\"sounds/beep.wav\", 3.0, 0.0, -1.0);
        sound_volume(shot, 0.5);
    }
    if (runs == 2) {
        sound_position(shot, 1.0, 2.0, 3.0);
        sound_bus(shot, \"music\");
        sound_bus(shot, \"voices\");
    }
}
",
    );
    let mut run = run_project(folder.path(), |_| {}).unwrap();
    run.step().unwrap();
    let played = params(&run, 1).unwrap();
    assert_eq!(played.gain, 0.5);
    assert_eq!(played.emitter.unwrap().position, Vec3::new(3.0, 0.0, -1.0));
    run.step().unwrap();
    let moved = params(&run, 1).unwrap();
    assert_eq!(moved.emitter.unwrap().position, Vec3::new(1.0, 2.0, 3.0));
    assert_eq!(moved.bus, Bus::Music);
    let lines = run.diagnostic_lines().unwrap();
    assert!(
        lines.iter().any(|l| l.contains("ATL-AUDIO-0005")),
        "an unknown bus is a diagnostic: {lines:?}"
    );
}

#[test]
fn lua_plays_a_sound() {
    let folder = Folder::new(&scene(LISTENER));
    with_script(
        &folder,
        "beep.lua",
        r#"access = {}
local shot = nil
local runs = 0
function tick(e)
    runs = runs + 1
    if runs == 1 then
        shot = sound_play("sounds/beep.wav")
        sound_pitch(shot, 0.5)
        sound_volume(shot, 0.75)
    end
    if runs == 3 then sound_stop(shot) end
end
"#,
    );
    let mut run = run_project(folder.path(), |_| {}).unwrap();
    run.step().unwrap();
    let played = params(&run, 1).unwrap();
    assert_eq!((played.pitch, played.gain), (0.5, 0.75));
    assert!(played.emitter.is_none());
    run.step().unwrap();
    run.step().unwrap();
    assert!(params(&run, 1).is_none(), "stopped");
}

/// A system that plays two sounds and moves, turns and stops them, by the tick.
fn mover() -> System {
    let mut runs = 0_u32;
    let mut handles = Vec::new();
    System::new("mover", move |ctx| {
        runs += 1;
        let Some(sounds) = ctx.resources.get_mut::<SoundCommands>() else {
            return Ok(());
        };
        if runs == 1 || runs == 10 {
            let at = Vec3::new(f64::from(runs), 0.0, 0.0);
            let play = SoundPlay::new("sounds/beep.wav").looping(true).at(at);
            handles.push(sounds.play(play));
        }
        for (i, h) in handles.iter().enumerate() {
            let step = f64::from(runs) * 0.25 + i as f64;
            sounds.set_position(*h, Vec3::new(step, 0.0, -step));
            sounds.set_volume(*h, 1.0 / (1.0 + step as f32));
        }
        if runs == 30 {
            if let Some(h) = handles.first() {
                sounds.stop(*h);
            }
        }
        Ok(())
    })
}

fn states(run: &mut ProjectRun, ticks: usize) -> Vec<EngineStats> {
    (0..ticks)
        .map(|_| {
            run.step().unwrap();
            run.audio_stats().unwrap_or_default()
        })
        .collect()
}

#[test]
fn sound_commands_replay_the_same() {
    let folder = Folder::new(&scene(LISTENER));
    let mut recorded = run_project(folder.path(), |p| {
        p.add(mover());
    })
    .unwrap();
    recorded.record();
    let first = states(&mut recorded, 40);
    let recording = recorded.take_recording().unwrap();
    let mut replayed = run_project(folder.path(), |p| {
        p.add(mover());
    })
    .unwrap();
    replayed.replay(&recording).unwrap();
    let second = states(&mut replayed, 40);
    assert_eq!(first, second);
    assert_eq!(first[20].mix.playing, 2, "both sounds play");
    assert_eq!(first[39].mix.playing, 1, "the first was stopped");
    assert!(first[39].peak > 0.0);
}

/// The files of a run, and where the watched main thread is when a sound is read.
struct Watched {
    files: Arc<dyn ContentSource>,
    heart: Arc<Heartbeat>,
    reads: Mutex<Vec<(bool, String)>>,
}

impl ContentSource for Watched {
    fn name(&self) -> String {
        self.files.name()
    }

    fn describe(&self, path: &str) -> String {
        self.files.describe(path)
    }

    fn read(&self, path: &str) -> std::io::Result<Vec<u8>> {
        let place = (self.heart.working(), self.heart.place());
        self.reads.lock().unwrap().push(place);
        self.files.read(path)
    }

    fn size(&self, path: &str) -> std::io::Result<u64> {
        self.files.size(path)
    }

    fn open(&self, path: &str) -> std::io::Result<Box<dyn ReadSeek>> {
        self.files.open(path)
    }

    fn files_under(&self, folder: &str) -> std::io::Result<Vec<String>> {
        self.files.files_under(folder)
    }

    fn folder(&self) -> Option<&std::path::Path> {
        self.files.folder()
    }

    fn imports(&self) -> Option<crate::Imports> {
        self.files.imports()
    }

    fn run_at(&self) -> Option<(u64, u32)> {
        self.files.run_at()
    }

    fn sounds(&self) -> Option<&dyn atlas_import::SoundCache> {
        self.files.sounds()
    }
}

/// A long sound read at its first play is work the watchdog waits for longer, and nothing else
/// of the tick is.
#[test]
fn a_sound_read_at_its_first_play_is_known_work() {
    let folder = Folder::new(&scene(LISTENER));
    let mut run = run_project(folder.path(), |p| {
        p.add(beeper());
    })
    .unwrap();
    let heart = Arc::new(Heartbeat::new(run.system_order().unwrap()));
    let source = Arc::new(Watched {
        files: Arc::clone(&run.source),
        heart: Arc::clone(&heart),
        reads: Mutex::default(),
    });
    run.source = Arc::clone(&source) as Arc<dyn ContentSource>;
    run.heart = Some(Arc::clone(&heart));
    for _ in 0..7 {
        run.step().unwrap();
        assert!(!heart.working() && heart.place().starts_with("runtime.step"));
    }
    let reads = source.reads.lock().unwrap();
    assert!(reads.len() >= 2, "the sound and the missing one");
    assert!(
        reads
            .iter()
            .all(|(working, place)| *working && place.starts_with("audio.load at tick ")),
        "{reads:?}"
    );
}
