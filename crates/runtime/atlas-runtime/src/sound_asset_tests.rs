//! Sound assets in a project run: picks that replay the same at any thread count and output,
//! layers and delays, limits, the scene's sources, both script languages and saves.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]
#![expect(clippy::float_cmp, reason = "the values are exact")]

use std::sync::Arc;

use atlas_audio::{
    encode_wav16, AudioDriver, Bus, Clip, DriverConfig, MixerConfig, NullOutput, OfflineOutput,
    Owner, SoundBook, SoundCommands, SoundHandle, SoundPlay,
};
use atlas_math::{Real, Vec3};
use atlas_sim::System;

use crate::audio::RunAudio;
use crate::audio_tests::{scene, Folder, LISTENER};
use crate::project::{run_project, ProjectRun, RATE_HZ};

const ASSET: &str = "sounds/steps.atl";
/// What every test asset plays: files of 6, 12 and 18 ticks.
const CLIPS: &str = "clips: [{ sound: \"sounds/0.wav\" }, { sound: \"sounds/1.wav\" }, \
                     { sound: \"sounds/2.wav\" }]";

/// A project whose asset has the three clips and `rest`, with `entities` in its scene.
fn project(entities: &str, rest: &str) -> Folder {
    let folder = Folder::new(&scene(entities));
    for i in 0..3_usize {
        let clip = Clip::new(48_000, 1, vec![0.5; 4800 * (i + 1)]).unwrap();
        let path = folder.path().join(format!("sounds/{i}.wav"));
        std::fs::write(path, encode_wav16(&clip)).unwrap();
    }
    asset(&folder, rest);
    folder
}

fn asset(folder: &Folder, rest: &str) {
    let text = format!("//! atlas sound_asset 1\n{{ {CLIPS}, {rest} }}\n");
    std::fs::write(folder.path().join(ASSET), text).unwrap();
}

/// A run of `folder` whose system calls `play` each tick.
fn played(
    folder: &Folder,
    threads: usize,
    mut play: impl FnMut(u64, &mut SoundCommands) + Send + 'static,
) -> ProjectRun {
    run_project(folder.path(), |p| {
        p.threads(threads);
        p.add(System::new("feet", move |ctx| {
            if let Some(sounds) = ctx.resources.get_mut::<SoundCommands>() {
                play(ctx.tick, sounds);
            }
            Ok(())
        }));
    })
    .unwrap()
}

fn book(run: &ProjectRun) -> &SoundBook {
    run.host.sim().resources.get::<SoundBook>().unwrap()
}

/// Everything the book knows after each tick.
fn trace(run: &mut ProjectRun, ticks: usize) -> Vec<String> {
    (0..ticks)
        .map(|_| {
            run.step().unwrap();
            format!("{:?}", book(run))
        })
        .collect()
}

fn code(handle: u64) -> Owner {
    Owner::Code(SoundHandle(handle))
}

fn steps(run: &mut ProjectRun, ticks: usize) {
    for _ in 0..ticks {
        run.step().unwrap();
    }
}

fn playing(run: &ProjectRun) -> usize {
    run.audio_stats().unwrap().mix.playing
}

/// A walk: a step each 5 ticks, further away each time, some of them quiet and slow.
fn walk(tick: u64, sounds: &mut SoundCommands) {
    if tick.is_multiple_of(5) {
        let mut play = SoundPlay::new(ASSET).at(Vec3::new(tick as Real, 0.0, 0.0));
        play.range = 500.0;
        let handle = sounds.play(play);
        if tick.is_multiple_of(3) {
            sounds.set_volume(handle, 0.25);
            sounds.set_pitch(handle, 0.5);
        }
    }
}

const FULL: &str = "mode: \"shuffle\", volume: [0.5, 1.0], pitch: [0.8, 1.25], \
                    delay_ms: [0.0, 40.0], max_instances: 2, steal: \"quietest\"";

#[test]
fn picks_replay_the_same() {
    let folder = project(LISTENER, FULL);
    let mut recorded = played(&folder, 1, walk);
    recorded.record();
    let first = trace(&mut recorded, 120);
    let recording = recorded.take_recording().unwrap();
    for threads in [1, 4] {
        let mut replayed = played(&folder, threads, walk);
        replayed.replay(&recording).unwrap();
        assert_eq!(first, trace(&mut replayed, 120), "{threads} threads");
    }
    assert!(recorded.diagnostic_lines().unwrap().is_empty());
    // The trace sees the picks: another mode makes others.
    asset(&folder, &FULL.replace("shuffle", "random"));
    assert_ne!(first, trace(&mut played(&folder, 1, walk), 120));
}

#[test]
fn picks_are_equal_with_and_without_a_device() {
    let folder = project(LISTENER, FULL);
    let without = trace(&mut played(&folder, 1, walk), 120);
    // An output on the audio thread at another rate.
    let mut run = played(&folder, 1, walk);
    let mut audio = RunAudio::empty(Arc::clone(&run.source), RATE_HZ, 0).unwrap();
    audio
        .engine
        .run_on_thread(|| Ok(Box::new(NullOutput::new(44_100))))
        .unwrap();
    assert!(audio.engine.is_threaded());
    run.audio = Some(audio);
    assert_eq!(without, trace(&mut run, 120));
    // A mixer with one voice, which drops what the book counts.
    let mut run = played(&folder, 1, walk);
    let mut audio = RunAudio::empty(Arc::clone(&run.source), RATE_HZ, 0).unwrap();
    let small = MixerConfig {
        max_real_voices: 1,
        max_voices: 1,
        ..MixerConfig::new(8000)
    };
    let config = DriverConfig::new(small, RATE_HZ);
    audio.engine = AudioDriver::new(Box::new(NullOutput::new(8000)), config).unwrap();
    run.audio = Some(audio);
    assert_eq!(without, trace(&mut run, 120));
}

#[test]
fn layers_start_together() {
    let rest = "mode: \"layer\", volume: [0.5, 0.5], bus: \"music\"";
    let folder = project(LISTENER, rest);
    let mut run = played(&folder, 1, |tick, sounds| match tick {
        0 => {
            let handle = sounds.play(SoundPlay::new(ASSET));
            sounds.set_volume(handle, 0.5);
            sounds.set_pitch(handle, 2.0);
        }
        2 => sounds.stop(SoundHandle(1)),
        _ => {}
    });
    run.step().unwrap();
    let layers = run.audio.as_ref().unwrap().layer_params(code(1));
    let heard: Vec<_> = layers.iter().map(|l| (l.gain, l.pitch, l.bus)).collect();
    assert_eq!(heard, [(0.25, 2.0, Bus::Music); 3]);
    run.step().unwrap();
    assert_eq!(playing(&run), 3);
    run.step().unwrap();
    assert_eq!(playing(&run), 0, "one stop stops all");
}

#[test]
fn a_delay_starts_on_its_sample() {
    // 25 ms are a tick and a half: 1200 frames.
    let folder = project(LISTENER, "mode: \"sequence\", delay_ms: [25.0, 25.0]");
    let mut run = played(&folder, 1, |tick, sounds| {
        if tick == 0 {
            sounds.play(SoundPlay::new(ASSET));
        }
    });
    let mut audio = RunAudio::empty(Arc::clone(&run.source), RATE_HZ, 0).unwrap();
    let config = DriverConfig::new(MixerConfig::new(48_000), RATE_HZ);
    let output = Box::new(OfflineOutput::new(48_000));
    audio.engine = AudioDriver::new(output, config).unwrap();
    run.audio = Some(audio);
    steps(&mut run, 4);
    let samples = run.audio.as_ref().unwrap().engine.output_samples().unwrap();
    let start = samples.iter().position(|s| s.abs() > 0.0).unwrap() / 2;
    // A voice fades in from its first sample, which is silent.
    assert!((1200..=1201).contains(&start), "{start}");
}

#[test]
fn a_delayed_sound_is_changed_and_stopped_while_it_waits() {
    let folder = project(LISTENER, "mode: \"sequence\", delay_ms: [25.0, 25.0]");
    let mut run = played(&folder, 1, |tick, sounds| match tick {
        0 => {
            let at = Vec3::new(1.0, 0.0, 0.0);
            sounds.play(SoundPlay::new(ASSET).at(at));
            sounds.play(SoundPlay::new(ASSET));
            sounds.set_volume(SoundHandle(1), 0.5);
        }
        1 => {
            sounds.set_pitch(SoundHandle(1), 2.0);
            sounds.set_bus(SoundHandle(1), Bus::Master);
            sounds.set_position(SoundHandle(1), Vec3::new(2.0, 0.0, 0.0));
            sounds.stop(SoundHandle(2));
        }
        _ => {}
    });
    run.step().unwrap();
    let audio = run.audio.as_ref().unwrap();
    assert!(audio.layer_params(code(1)).is_empty(), "it waits");
    assert!(book(&run).is_live(code(2)));
    run.step().unwrap();
    let audio = run.audio.as_ref().unwrap();
    let voice = audio.layer_params(code(1)).pop().unwrap();
    let heard = (voice.gain, voice.pitch, voice.bus);
    assert_eq!(heard, (0.5, 2.0, Bus::Master));
    let place = voice.emitter.unwrap().position;
    assert_eq!(place, Vec3::new(2.0, 0.0, 0.0));
    assert!(!book(&run).is_live(code(2)));
    run.step().unwrap();
    assert_eq!(playing(&run), 1);
}

/// A looping play in each of the first three ticks.
fn three(tick: u64, sounds: &mut SoundCommands) {
    if tick < 3 {
        sounds.play(SoundPlay::new(ASSET).looping(true));
    }
}

#[test]
fn a_stolen_sound_is_silent_and_a_refused_one_never_plays() {
    let folder = project(LISTENER, "mode: \"sequence\", max_instances: 2");
    let mut run = played(&folder, 1, three);
    steps(&mut run, 4);
    let live: Vec<u64> = (1..=3).filter(|h| book(&run).is_live(code(*h))).collect();
    assert_eq!(live, [2, 3]);
    assert_eq!(playing(&run), 2);
    let audio = run.audio.as_ref().unwrap();
    assert!(audio.layer_params(code(1)).is_empty());

    asset(&folder, "cooldown_ms: 50.0");
    let mut run = played(&folder, 1, three);
    steps(&mut run, 4);
    assert_eq!(playing(&run), 1);
    assert!(run.diagnostic_lines().unwrap().is_empty(), "not an error");

    // A clip that cannot be read refuses the play whole, before anything is chosen.
    std::fs::remove_file(folder.path().join("sounds/2.wav")).unwrap();
    let mut run = played(&folder, 1, three);
    run.step().unwrap();
    let lines = run.diagnostic_lines().unwrap();
    assert!(lines.iter().any(|l| l.contains("ATL-AUDIO-0007")));
    assert!(book(&run).memory().is_empty());
}

#[test]
fn a_pitch_moves_the_end_and_the_listener_is_the_scenes() {
    let folder = project(LISTENER, "mode: \"sequence\"");
    let mut run = played(&folder, 1, |tick, sounds| match tick {
        0 => {
            sounds.play(SoundPlay::new(ASSET));
        }
        1 => sounds.set_pitch(SoundHandle(1), 2.0),
        _ => {}
    });
    steps(&mut run, 3);
    assert!(
        book(&run).is_live(code(1)),
        "one tick and 2.5 at twice the rate"
    );
    run.step().unwrap();
    assert!(!book(&run).is_live(code(1)), "six ticks without the pitch");

    // Heard from x = 10, the sound at 0 is further than the one at 12.
    let ears = LISTENER.replace("[0.0, 0.0, 0.0]", "[10.0, 0.0, 0.0]");
    let folder = project(&ears, "max_instances: 2, steal: \"furthest\"");
    let mut run = played(&folder, 1, |tick, sounds| {
        if tick < 3 {
            let at = Vec3::new([0.0, 12.0, 10.0][tick as usize], 0.0, 0.0);
            sounds.play(SoundPlay::new(ASSET).at(at).looping(true));
        }
    });
    steps(&mut run, 3);
    assert!(!book(&run).is_live(code(1)));
    assert!(book(&run).is_live(code(2)));
}

#[test]
fn the_quietest_source_is_the_one_turned_down() {
    let entities = format!(
        "{}{}{LISTENER}",
        source("ent_first1", ASSET),
        source("ent_second1", ASSET)
    );
    let folder = project(&entities, "max_instances: 2, steal: \"quietest\"");
    let mut run = played(&folder, 1, |tick, sounds| {
        if tick == 2 {
            sounds.play(SoundPlay::new(ASSET).looping(true));
        }
    });
    run.step().unwrap();
    let mut owners = [None; 2];
    run.host
        .sim_mut()
        .world
        .for_each::<(&crate::project::SceneId, &mut atlas_scene::AudioSource)>(|e, (id, s)| {
            let second = id.0 == "ent_second1";
            owners[usize::from(second)] = Some(crate::audio::owner_of(e));
            if second {
                s.volume = 0.25;
            }
        })
        .unwrap();
    steps(&mut run, 2);
    let live = owners.map(|o| book(&run).is_live(o.unwrap()));
    assert_eq!(live, [true, false]);
    assert!(book(&run).is_live(code(1)));
}

fn source(id: &str, sound: &str) -> String {
    format!(
        "    {{ id: \"{id}\", transform: {{ position: [3.0, 0.0, -1.0] }}, AudioSource: {{ \
         sound: \"{sound}\", volume: 0.5, looping: true }} }},\n"
    )
}

#[test]
fn an_audio_source_plays_a_sound_asset() {
    let entities = format!(
        "{}{}{}{}{LISTENER}",
        source("ent_speaker1", ASSET),
        source("ent_speaker2", ASSET),
        source("ent_plain1", "sounds/2.wav"),
        source("ent_quiet1", "")
    );
    let rest = "mode: \"layer\", volume: [0.5, 0.5], bus: \"music\", max_instances: 2";
    let folder = project(&entities, rest);
    let mut run = run_project(folder.path(), |_| {}).unwrap();
    steps(&mut run, 3);
    assert_eq!(playing(&run), 7, "two of three layers and the plain file");
    let mut speaker = None;
    run.host
        .sim_mut()
        .world
        .for_each::<(&crate::project::SceneId, &mut atlas_scene::AudioSource)>(|e, (id, s)| {
            if id.0 == "ent_speaker1" {
                speaker = Some(e);
                s.volume = 0.25;
            }
        })
        .unwrap();
    let speaker = speaker.unwrap();
    let owner = crate::audio::owner_of(speaker);
    run.step().unwrap();
    let layers = run.audio.as_ref().unwrap().layer_params(owner);
    let heard: Vec<_> = layers.iter().map(|l| (l.gain, l.bus)).collect();
    assert_eq!(heard, [(0.125, Bus::Music); 3], "the volume follows");
    // A despawned source gives its place back and is silent.
    assert!(book(&run).is_live(owner));
    assert!(run.host.sim_mut().world.despawn(speaker));
    run.step().unwrap();
    assert!(!book(&run).is_live(owner));
    assert_eq!(playing(&run), 4);

    // A bad asset stops the load with its code, and so does a clip that is not there.
    asset(&folder, "mode: \"first\"");
    let error = run_project(folder.path(), |_| {}).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-AUDIO-0013");
    asset(&folder, "mode: \"layer\"");
    std::fs::remove_file(folder.path().join("sounds/1.wav")).unwrap();
    let error = run_project(folder.path(), |_| {}).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-AUDIO-0007");
}

const PROBE: &str = "    { id: \"ent_probe1\", transform: { position: [0.0, 0.0, 0.0] } },\n";

/// Each language plays the asset in its first tick, then writes the clip and whether it plays.
const IN_AS: &str = "uint64 step = 0;
void tick(LocalTransform& t) {
    if (step == 0) { step = sound_play(\"sounds/steps.atl\"); }
    t.translation.x = sound_clip(step);
    t.translation.y = sound_playing(step) ? 1.0 : 0.0;
}
";
const IN_LUA: &str = r#"access = { writes = { "LocalTransform" } }
step = 0
function tick(e)
    if step == 0 then step = sound_play("sounds/steps.atl") end
    e.LocalTransform.translation.x = sound_clip(step)
    e.LocalTransform.translation.y = sound_playing(step) and 1.0 or 0.0
end
"#;

/// What the script wrote: the clip and whether it plays.
fn probe(run: &mut ProjectRun) -> [f64; 2] {
    let places = run.places().unwrap();
    let place = places.iter().find(|(id, _)| id == "ent_probe1").unwrap().1;
    [place[0], place[1]]
}

fn a_script_plays_an_asset(file: &str, text: &str) {
    let folder = project(PROBE, "mode: \"layer\", cooldown_ms: 1000.0");
    let scripts = folder.path().join("scripts");
    std::fs::create_dir_all(&scripts).unwrap();
    std::fs::write(scripts.join(file), text).unwrap();
    let mut run = run_project(folder.path(), |_| {}).unwrap();
    run.step().unwrap();
    assert_eq!(probe(&mut run), [-1.0, 1.0], "asked for, not decided");
    // The longest layer is 18 ticks: it plays in the ticks 0 to 17.
    for tick in 1..18 {
        run.step().unwrap();
        assert_eq!(probe(&mut run), [0.0, 1.0], "tick {tick}");
    }
    run.step().unwrap();
    assert_eq!(probe(&mut run), [0.0, 0.0], "ended");
    run.step().unwrap();
    assert_eq!(probe(&mut run), [-1.0, 0.0]);
    assert!(run.diagnostic_lines().unwrap().is_empty());
}

#[test]
fn script_plays_a_sound_asset_and_sees_it_end() {
    a_script_plays_an_asset("step.as", IN_AS);
}

#[test]
fn lua_plays_a_sound_asset_and_sees_it_end() {
    a_script_plays_an_asset("step.lua", IN_LUA);
}

/// The clips of one play a tick, for `ticks` ticks.
fn picked(run: &mut ProjectRun, ticks: usize) -> Vec<u32> {
    (0..ticks)
        .map(|_| {
            run.step().unwrap();
            let resources = &run.host.sim().resources;
            let last = resources.get::<SoundCommands>().unwrap().last();
            book(run).clip(last).unwrap()
        })
        .collect()
}

#[test]
fn a_save_in_the_middle_of_a_shuffle_goes_on_after_the_load() {
    let folder = project(PROBE, "mode: \"shuffle\", pitch: [0.5, 2.0]");
    let every = |_: u64, sounds: &mut SoundCommands| {
        sounds.play(SoundPlay::new(ASSET));
    };
    let mut run = played(&folder, 1, every);
    let before = picked(&mut run, 4);
    let memory = book(&run).memory();
    assert_eq!(memory[ASSET].picks.order.len(), 2, "one of three played");
    run.save_slot("middle").unwrap();
    let on = picked(&mut run, 20);
    run.load_slot("middle").unwrap();
    assert_eq!(book(&run).memory(), memory);
    assert_eq!(picked(&mut run, 20), on, "the same run goes on the same");
    let mut fresh = played(&folder, 1, every);
    fresh.load_slot("middle").unwrap();
    assert_eq!(picked(&mut fresh, 20), on, "and so does a new one");
    assert_ne!(before, on[..4], "a shuffle begun again would not pass");
}

#[test]
fn a_save_without_a_sounds_section_starts_the_assets_again() {
    let folder = project(PROBE, "mode: \"shuffle\"");
    let every = |_: u64, sounds: &mut SoundCommands| {
        sounds.play(SoundPlay::new(ASSET));
    };
    let mut run = played(&folder, 1, every);
    // A run without a book is what a save of an older engine, or without sound, looks like.
    let book_of = |run: &mut ProjectRun| run.host.sim_mut().resources.remove::<SoundBook>();
    let book = book_of(&mut run).unwrap();
    run.save_slot("old").unwrap();
    run.host.sim_mut().resources.insert(book);
    steps(&mut run, 4);
    run.load_slot("old").unwrap();
    assert!(self::book(&run).memory().is_empty());
}
