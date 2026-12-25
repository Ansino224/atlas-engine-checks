//! Sound in a running project: `AudioSource` entities played on start through the null output,
//! heard from the `AudioListener`, with coded errors for a bad sound at load.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use atlas_ecs::{Entity, World};
use atlas_math::Vec3;
use atlas_scene::{LocalTransform, Parent};

use crate::project::{run_project, SceneId};

/// A temporary project folder with a scene and a short sound, removed on drop.
pub(crate) struct Folder(PathBuf);

impl Folder {
    pub(crate) fn new(scene: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("atlas-runtime-audio-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("scenes")).unwrap();
        std::fs::create_dir_all(dir.join("sounds")).unwrap();
        std::fs::write(
            dir.join("project.atl"),
            "//! atlas project 1\n{ name: \"level\", engine_api: \"0.1..0.2\", trust: \"full\", \
             entry_scene: \"scenes/main.atl\", settings: \"settings.atl\" }\n",
        )
        .unwrap();
        std::fs::write(dir.join("settings.atl"), "//! atlas settings 1\n{}\n").unwrap();
        std::fs::write(dir.join("scenes/main.atl"), scene).unwrap();
        std::fs::write(dir.join("sounds/beep.wav"), beep()).unwrap();
        std::fs::write(dir.join("sounds/broken.wav"), &beep()[..30]).unwrap();
        Self(dir)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A 16-bit mono WAV at 48 kHz: 0.1 s of a square wave at half scale.
pub(crate) fn beep() -> Vec<u8> {
    let data: Vec<u8> = (0..4800)
        .flat_map(|n| (if n / 24 % 2 == 0 { 16_384i16 } else { -16_384 }).to_le_bytes())
        .collect();
    let mut out = b"RIFF".to_vec();
    out.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    for (v, n) in [
        (16u32, 4),
        (1, 2),
        (1, 2),
        (48_000, 4),
        (96_000, 4),
        (2, 2),
        (16, 2),
    ] {
        out.extend_from_slice(&v.to_le_bytes()[..n]);
    }
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&data);
    out
}

fn source(id: &str, sound: &str, play_on_start: bool, bus: &str) -> String {
    format!(
        "    {{ id: \"{id}\", transform: {{ position: [3.0, 0.0, -1.0] }}, AudioSource: {{ \
         sound: \"{sound}\", volume: 1.0, looping: true, spatial: true, \
         play_on_start: {play_on_start}, bus: \"{bus}\", range: 20.0 }} }},\n"
    )
}

pub(crate) const LISTENER: &str =
    "    { id: \"ent_ears1\", transform: { position: [0.0, 0.0, 0.0] }, \
                        AudioListener: { volume: 1.0 } },\n";

pub(crate) fn scene(entities: &str) -> String {
    format!("//! atlas scene 1\n{{\n  entities: [\n{entities}  ],\n}}\n")
}

#[test]
fn runtime_plays_audio_source_on_start_with_null_backend() {
    let folder = Folder::new(&scene(&format!(
        "{}{}{LISTENER}",
        source("ent_speaker1", "sounds/beep.wav", true, "effects"),
        source("ent_later1", "sounds/beep.wav", false, "music"),
    )));
    let mut run = run_project(folder.path(), |_| {}).unwrap();
    let stats = run.audio_stats().unwrap();
    assert_eq!((stats.frames, stats.mix.playing), (0, 0));
    run.step().unwrap();
    let stats = run.audio_stats().unwrap();
    assert_eq!(stats.frames, 800, "one tick of 48 kHz at 60 Hz");
    assert_eq!(stats.mix.playing, 1, "only the source played on start");
    assert!(stats.peak > 0.05, "it is heard: peak {}", stats.peak);
    for _ in 0..59 {
        run.step().unwrap();
    }
    let stats = run.audio_stats().unwrap();
    assert_eq!((stats.frames, stats.mix.playing), (48_000, 1));
    // Audio stays out of the simulation: no system was added for it.
    assert!(!run
        .system_order()
        .unwrap()
        .iter()
        .any(|s| s.contains("audio")));

    // A scene without a source has no audio at all.
    let quiet = Folder::new(&scene(LISTENER));
    let run = run_project(quiet.path(), |_| {}).unwrap();
    assert!(run.audio_stats().is_none());

    // A bad sound stops the load with its code.
    for (sound, bus, code) in [
        ("sounds/broken.wav", "effects", "ATL-AUDIO-0001"),
        ("../outside.wav", "effects", "ATL-AUDIO-0006"),
        ("sounds/beep.wav", "voices", "ATL-AUDIO-0005"),
    ] {
        let bad = Folder::new(&scene(&source("ent_broken1", sound, true, bus)));
        let error = run_project(bad.path(), |_| {}).unwrap_err();
        assert_eq!(error.code().to_string(), code, "{sound} {bus}: {error}");
    }
}

#[test]
fn unchanged_sources_do_not_allocate_per_tick() {
    let folder = Folder::new(&scene(&format!(
        "{}{}{LISTENER}",
        source("ent_speaker1", "sounds/beep.wav", true, "effects"),
        source("ent_speaker2", "sounds/beep.wav", true, "music"),
    )));
    let mut run = run_project(folder.path(), |_| {}).unwrap();
    for _ in 0..60 {
        run.step().unwrap();
    }
    // Each source is prepared once, when it is first seen; a tick that changes nothing copies
    // none (the per-tick path keeps a record per entity instead of a list of copies).
    assert_eq!(run.audio.as_ref().unwrap().prepared(), 2);
    assert_eq!(run.audio_stats().unwrap().mix.playing, 2);

    // A despawned source stops its voice; the other keeps playing.
    let world = &mut run.host.sim_mut().world;
    let mut speaker = None;
    world
        .for_each::<(&SceneId,)>(|e, (id,)| {
            if id.0 == "ent_speaker1" {
                speaker = Some(e);
            }
        })
        .unwrap();
    assert!(world.despawn(speaker.unwrap()));
    run.step().unwrap();
    assert_eq!(run.audio_stats().unwrap().mix.playing, 1);
    for _ in 0..10 {
        run.step().unwrap();
    }
    assert_eq!(run.audio_stats().unwrap().mix.playing, 1);
    assert_eq!(run.audio.as_ref().unwrap().prepared(), 2);
}

/// Ears on an entity the game shrinks to nothing keep their turn: a sound at their right is still
/// heard at the right. (A scene cannot give a scale of zero; a run can.)
#[test]
fn ears_on_an_entity_with_no_size_still_hear_the_side() {
    let (left, right) = heard_under("", |world, holder, _| {
        world.get_mut::<LocalTransform>(holder).unwrap().0.scale = Vec3::ZERO;
    });
    // The ears look along -X, so the sound, 3 m along -Z, is at their right.
    assert!(right > 10.0 * left && right > 1.0, "{left} {right}");
}

/// A parent that is off turns no ears: under one turned around, the sound would be at the left.
#[test]
fn a_parent_turned_off_turns_no_ears() {
    let (left, right) = heard_under("rotation: [0.0, 1.0, 0.0, 0.0]", |world, _, ears| {
        world.get_mut::<LocalTransform>(ears).unwrap().0.scale = Vec3::ZERO;
        assert!(world.set_enabled::<Parent>(ears, false));
    });
    // The ears are at the origin and look along -X; the sound is at (3, 0, -1).
    assert!(right > 1.1 * left && right > 1.0, "{left} {right}");
}

/// What the left and the right ear hear in five ticks. The ears look along -X under a holder at
/// (3, 0, 2) with the fields `turned`, after `change` to the world, the holder and the ears.
fn heard_under(turned: &str, change: impl Fn(&mut World, Entity, Entity)) -> (f32, f32) {
    let turn = 0.5_f64.sqrt();
    let ears = format!(
        "    {{ id: \"ent_holder\", transform: {{ position: [3.0, 0.0, 2.0], \
         {turned} }} }},\n    {{ id: \"ent_ears1\", transform: {{ position: [0.0, 0.0, 0.0], rotation: \
         [0.0, {turn}, 0.0, {turn}] }}, AudioListener: {{ volume: 1.0 }} }},\n"
    );
    let speaker = source("ent_speaker1", "sounds/beep.wav", true, "effects");
    let text = scene(&format!("{speaker}{ears}")).replace(
        "  ],\n}\n",
        "  ],\n  relations: [\n    { kind: \"parent\", from: \"ent_ears1\", to: \"ent_holder\" },\n  ],\n}\n",
    );
    let folder = Folder::new(&text);
    let mut run = run_project(folder.path(), |_| {}).unwrap();
    run.hear_offline().unwrap();
    let world = &mut run.host.sim_mut().world;
    let (mut holder, mut ears) = (None, None);
    world
        .for_each::<(&SceneId,)>(|e, (id,)| match id.0.as_str() {
            "ent_holder" => holder = Some(e),
            "ent_ears1" => ears = Some(e),
            _ => {}
        })
        .unwrap();
    change(world, holder.unwrap(), ears.unwrap());
    for _ in 0..5 {
        run.step().unwrap();
    }
    let heard = run.heard().unwrap();
    let side = |first: usize| -> f32 { heard.iter().skip(first).step_by(2).map(|s| s.abs()).sum() };
    (side(0), side(1))
}

/// With a sound card or without one, the run hands its sound to the audio thread, which finds a
/// device that comes later (RR-9); without one it says so once.
#[cfg(feature = "window")]
#[test]
fn a_silent_start_leaves_the_sound_to_the_audio_thread() {
    let folder = Folder::new(&scene(LISTENER));
    let mut run = run_project(folder.path(), |_| {}).unwrap();
    if let Err(missing) = run.open_audio_device() {
        assert_eq!(missing.code().to_string(), "ATL-AUDIO-0008");
    }
    assert!(run.audio.as_ref().unwrap().engine.is_threaded());
    for _ in 0..10 {
        run.step().unwrap();
    }
}
