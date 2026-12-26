//! Import settings, load types, preloading and reloads of the sounds of a run, from a folder and
//! from a pack (AU-P5b).

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use atlas_assets::{encode_sound_product, EntryKind, PackManifest, PackWriter};
use atlas_audio::{
    decode, encode_qoa, encode_wav16, Clip, LoadType, SoundCommands, SoundPlay, SoundSettings,
};
use atlas_history::Hash;
use atlas_import::{sound_of, SoundCache};
use atlas_sim::System;

use crate::audio_tests::{scene, Folder, LISTENER};
use crate::content::{ContentSource, FolderSource, PackSource, Writes};
use crate::project::{run_project, run_source, ProjectRun};
#[cfg(feature = "live-reload")]
use crate::sound_files::reload_file;
use crate::sound_files::{Kept, SoundFiles};

const SOUND: &str = "sounds/tone.wav";
const PRODUCT: &str = "sounds/tone.wav.sound";
const SETTINGS: &str = "sounds/tone.wav.atl";

/// A mono sound of `frames` frames at 48 kHz.
fn tone(frames: usize) -> Clip {
    let samples = (0..frames).map(|n| if n / 24 % 2 == 0 { 0.5 } else { -0.5 });
    Clip::new(48_000, 1, samples.collect()).unwrap()
}

fn write(folder: &Folder, path: &str, bytes: impl AsRef<[u8]>) {
    let full = folder.path().join(path);
    std::fs::create_dir_all(full.parent().unwrap()).unwrap();
    std::fs::write(full, bytes).unwrap();
}

/// A project with the sound `clip` and its settings `sound: { <settings> }`.
fn project(entities: &str, clip: &Clip, settings: &str) -> Folder {
    let folder = Folder::new(&scene(entities));
    write(&folder, SOUND, encode_wav16(clip));
    if !settings.is_empty() {
        write(&folder, SETTINGS, sidecar(settings));
    }
    folder
}

fn sidecar(settings: &str) -> String {
    format!("//! atlas import 1\n{{ sound: {{ {settings} }} }}\n")
}

/// The pack of `folder` with the products of `sounds` and `other` files, which is not their
/// sources.
fn packed(folder: &Folder, sounds: &[&str], other: &[(&str, EntryKind)]) -> Arc<dyn ContentSource> {
    let source = FolderSource::new(folder.path());
    let mut writer = PackWriter::new(PackManifest {
        engine_version: "0.1.0".to_owned(),
        entry_scene: "scenes/main.atl".to_owned(),
        seed: 1,
        tick_rate: 60,
        features: vec!["audio".to_owned()],
    });
    let documents = [
        ("project.atl", EntryKind::Document),
        ("settings.atl", EntryKind::Document),
        ("scenes/main.atl", EntryKind::Scene),
    ];
    for (path, kind) in documents.iter().chain(other) {
        writer.add(path, *kind, source.read(path).unwrap()).unwrap();
    }
    for sound in sounds {
        let settings = source.read(&format!("{sound}.atl")).ok();
        let settings = settings.map(|text| String::from_utf8(text).unwrap());
        let cooked = sound_of(sound, &source.read(sound).unwrap(), settings.as_deref()).unwrap();
        let bytes = encode_sound_product(&cooked.product());
        let entry = format!("{sound}.sound");
        writer.add(&entry, EntryKind::CookedSound, bytes).unwrap();
    }
    Arc::new(PackSource::open("game", writer.finish().unwrap()).unwrap())
}

/// A run of `source` whose system calls `play` each tick, into an offline output.
fn run_of(
    folder: &Folder,
    source: Arc<dyn ContentSource>,
    threads: usize,
    mut play: impl FnMut(u64, &mut SoundCommands) + Send + 'static,
) -> ProjectRun {
    let writes = Writes::User(folder.path().join("user"));
    let mut run = run_source(source, &writes, |p| {
        p.threads(threads);
        p.add(System::new("plays", move |ctx| {
            if let Some(sounds) = ctx.resources.get_mut::<SoundCommands>() {
                play(ctx.tick, sounds);
            }
            Ok(())
        }));
    })
    .unwrap();
    run.hear_offline().unwrap();
    run
}

fn in_folder(folder: &Folder) -> Arc<dyn ContentSource> {
    Arc::new(FolderSource::new(folder.path()))
}

/// Plays the sound in tick 0, looping or not.
fn once(looping: bool) -> impl FnMut(u64, &mut SoundCommands) + Send + 'static {
    move |tick, sounds| {
        if tick == 0 {
            sounds.play(SoundPlay::new(SOUND).looping(looping));
        }
    }
}

/// What a run mixed in `ticks` ticks.
fn mix(run: &mut ProjectRun, ticks: usize) -> Vec<f32> {
    for _ in 0..ticks {
        run.step().unwrap();
    }
    assert!(run.diagnostic_lines().unwrap().is_empty());
    run.heard().unwrap().to_vec()
}

fn peak(samples: &[f32]) -> f32 {
    samples.iter().fold(0.0, |peak, s| peak.max(s.abs()))
}

fn files(source: &Arc<dyn ContentSource>) -> SoundFiles {
    SoundFiles::new(Arc::clone(source))
}

#[test]
fn import_settings_are_cooked_once() {
    let clip = tone(9_600);
    let text = "gain_db: -12.0, trim: [0.05, 0.15], fade_out: 0.05, loop: [4800, 6000]";
    let folder = project(LISTENER, &clip, text);
    let source = in_folder(&folder);
    let pack = packed(&folder, &[SOUND], &[]);
    let settings = SoundSettings {
        gain_db: -12.0,
        trim: Some([0.05, 0.15]),
        fade_out: 0.05,
        loop_points: Some([4_800, 6_000]),
        ..SoundSettings::default()
    };
    // What both runs hold is the cooked sound: the settings applied once, then stored once.
    let applied = settings.apply(SOUND, &clip).unwrap();
    let stored = decode(SOUND, &encode_qoa(&applied).unwrap()).unwrap();
    let stored = stored.with_loop([2_400, 3_600]).unwrap();
    for source in [&source, &pack] {
        let mut files = files(source);
        let sound = files.load(SOUND).unwrap();
        assert_eq!(
            (sound.times[0].frames, sound.times[0].rate),
            (4_800, 48_000)
        );
        assert_eq!(**files.clip(SOUND).unwrap(), stored);
        let held = Arc::clone(files.clip(SOUND).unwrap());
        files.load(SOUND).unwrap();
        assert!(Arc::ptr_eq(&held, files.clip(SOUND).unwrap()), "kept");
    }
    for looping in [false, true] {
        let heard = mix(
            &mut run_of(&folder, Arc::clone(&source), 1, once(looping)),
            12,
        );
        let exported = mix(
            &mut run_of(&folder, Arc::clone(&pack), 1, once(looping)),
            12,
        );
        assert_eq!(heard, exported);
        assert!(peak(&heard) > 0.02, "{}", peak(&heard));
        let last = &heard[heard.len() - 800..];
        assert_eq!(peak(last) > 0.01, looping, "only the loop still plays");
    }
    // The simulated end is the one of the cooked frames: 4 800 of them are 6 ticks.
    let mut run = run_of(&folder, source, 1, once(false));
    let owner = atlas_audio::Owner::Code(atlas_audio::SoundHandle(1));
    for tick in 0..7 {
        run.step().unwrap();
        let book = run.host.sim().resources.get::<atlas_audio::SoundBook>();
        assert_eq!(book.unwrap().is_live(owner), tick < 5, "tick {tick}");
    }
}

#[test]
fn settings_that_are_not_valid_stop_the_play_with_their_code() {
    for (settings, code) in [
        ("gain_db: 25.0", "ATL-IMPORT-0005"),
        ("trim: [0.0, 60.0]", "ATL-AUDIO-0014"),
    ] {
        let folder = project(LISTENER, &tone(4_800), settings);
        let error = files(&in_folder(&folder)).load(SOUND).unwrap_err();
        assert_eq!(error.code().to_string(), code, "{error}");
    }
}

fn kept(files: &SoundFiles) -> &'static str {
    match files.file(SOUND).map(|f| &f.kept) {
        Some(Kept::Clip(_)) => "clip",
        Some(Kept::Coded(_)) => "coded",
        Some(Kept::Wav(_)) => "wav",
        Some(Kept::File) => "file",
        None => "none",
    }
}

#[test]
fn load_type_auto_streams_over_one_mib() {
    // The header is 44 bytes: a file of exactly one MiB, and one of a frame more.
    let frames = ((1 << 20) - 44) / 2;
    for (frames, folder_holds, pack_holds) in
        [(frames, "clip", "clip"), (frames + 1, "file", "wav")]
    {
        let folder = project(LISTENER, &tone(frames), "");
        let source = in_folder(&folder);
        let mut here = files(&source);
        here.load(SOUND).unwrap();
        assert_eq!(kept(&here), folder_holds);
        let pack = packed(&folder, &[SOUND], &[]);
        let mut there = files(&pack);
        let time = there.load(SOUND).unwrap().times[0];
        assert_eq!(kept(&there), pack_holds);
        assert_eq!(time, here.load(SOUND).unwrap().times[0]);
        assert_eq!(time.frames, frames as u64);
        let heard = mix(&mut run_of(&folder, source, 1, once(true)), 10);
        assert_eq!(heard, mix(&mut run_of(&folder, pack, 1, once(true)), 10));
        assert!(peak(&heard) > 0.3);
    }
}

#[test]
fn each_load_type_plays_the_same_samples() {
    let clip = tone(6_000);
    let mut heard = Vec::new();
    for (settings, folder_holds, pack_holds) in [
        ("load: \"decoded\"", "clip", "clip"),
        ("load: \"compressed\"", "coded", "coded"),
        ("load: \"streamed\", encoding: \"qoa\"", "coded", "coded"),
        ("load: \"decoded\", encoding: \"pcm16\"", "clip", "clip"),
        ("load: \"streamed\"", "file", "wav"),
        ("load: \"streamed\", encoding: \"pcm16\"", "wav", "wav"),
    ] {
        let settings = format!("{settings}, loop: [1000, 5000]");
        let folder = project(LISTENER, &clip, &settings);
        let source = in_folder(&folder);
        let pack = packed(&folder, &[SOUND], &[]);
        for (source, holds) in [(source, folder_holds), (pack, pack_holds)] {
            let mut files = files(&source);
            files.load(SOUND).unwrap();
            assert_eq!(kept(&files), holds, "{settings}");
            heard.push(mix(&mut run_of(&folder, source, 1, once(true)), 20));
        }
    }
    let (qoa, pcm) = heard.split_at(6);
    for (n, other) in qoa.iter().enumerate() {
        assert_eq!(&qoa[0], other, "QOA {n}");
    }
    for (n, other) in pcm.iter().enumerate() {
        assert_eq!(&pcm[0], other, "16-bit {n}");
    }
    assert_ne!(qoa[0], pcm[0]);
}

const ASSET: &str = "//! atlas sound_asset 1\n{ clips: [{ sound: \"sounds/tone.wav\" }, { sound: \"sounds/beep.wav\" }] }\n";
const STEPS: &str = "sounds/steps.atl";
const PRELOAD: &str = "//! atlas settings 1\n{ audio: { preload: [\"sounds/steps.atl\"] } }\n";

#[test]
fn script_sounds_are_preloaded_with_the_scene() {
    let folder = project(LISTENER, &tone(4_800), "");
    write(&folder, STEPS, ASSET);
    let run = run_project(folder.path(), |_| {}).unwrap();
    assert!(run.audio.is_none(), "nothing names a sound");
    write(&folder, "settings.atl", PRELOAD);
    let run = run_project(folder.path(), |_| {}).unwrap();
    let files = &run.audio.as_ref().unwrap().files;
    for sound in [SOUND, "sounds/beep.wav"] {
        assert!(
            files.clip(sound).is_some(),
            "{sound} is there before a tick"
        );
    }
    // A play from code reads nothing more: the files may be gone.
    let mut run = run_project(folder.path(), |p| {
        p.add(System::new("plays", move |ctx| {
            if let Some(sounds) = ctx.resources.get_mut::<SoundCommands>() {
                sounds.play(SoundPlay::new(STEPS));
            }
            Ok(())
        }));
    })
    .unwrap();
    std::fs::remove_dir_all(folder.path().join("sounds")).unwrap();
    run.step().unwrap();
    assert!(run.diagnostic_lines().unwrap().is_empty());
    assert_eq!(run.audio_stats().unwrap().mix.playing, 1);
    // A declared sound that cannot be read stops the load, as one of the scene does.
    let error = run_project(folder.path(), |_| {}).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-AUDIO-0007");
}

#[test]
fn a_pack_without_a_product_plays_its_sounds_as_before() {
    let folder = project(LISTENER, &tone(4_800), "");
    let pack = packed(&folder, &[], &[(SOUND, EntryKind::Sound)]);
    let mut files = files(&pack);
    files.load(SOUND).unwrap();
    assert_eq!(**files.clip(SOUND).unwrap(), tone(4_800), "not cooked");
}

/// A sound the pack does not hold (code built its name at run time, L-assets-16) is a coded error
/// that names the file and the setting that packs it; a folder run keeps its own error.
#[test]
fn a_sound_the_pack_lacks_names_the_setting_that_packs_it() {
    let folder = project(LISTENER, &tone(4_800), "");
    write(&folder, STEPS, ASSET);
    let pack = packed(&folder, &[SOUND], &[]);
    let mut read = files(&pack);
    read.load(SOUND).unwrap();
    for (name, missing) in [
        ("sounds/voice.wav", "sounds/voice.wav"),
        (STEPS, STEPS),
        ("sounds/voice.atl", "sounds/voice.atl"),
    ] {
        let error = read.load(name).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-PACK-0014", "{name}: {error}");
        let text = error.to_string();
        assert!(text.contains(&format!("`{missing}`")), "{text}");
        assert!(text.contains("pack.include"), "{text}");
    }
    // An asset the pack holds whose file it lacks names the file.
    let pack = packed(&folder, &[SOUND], &[(STEPS, EntryKind::Document)]);
    let error = files(&pack).load(STEPS).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-PACK-0014");
    assert!(error.to_string().contains("`sounds/beep.wav`"), "{error}");
    let hint = atlas_assets::errors::NOT_PACKED.hint;
    assert!(hint.contains("pack.include") && hint.contains("settings.atl"));
    let folder: Arc<dyn ContentSource> = Arc::new(FolderSource::new(folder.path()));
    for name in ["sounds/voice.wav", "sounds/voice.atl"] {
        let error = files(&folder).load(name).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-AUDIO-0007", "{name}");
    }
}

#[test]
fn a_damaged_product_is_a_coded_error() {
    let folder = project(LISTENER, &tone(4_800), "");
    for bytes in [&b"ATLSOUND"[..], b"RIFF"] {
        let mut writer = PackWriter::new(PackManifest {
            engine_version: "0.1.0".to_owned(),
            entry_scene: PRODUCT.to_owned(),
            seed: 1,
            tick_rate: 60,
            features: Vec::new(),
        });
        let kind = EntryKind::CookedSound;
        writer.add(PRODUCT, kind, bytes.to_vec()).unwrap();
        let pack = PackSource::open("game", writer.finish().unwrap()).unwrap();
        let pack: Arc<dyn ContentSource> = Arc::new(pack);
        let error = files(&pack).load(SOUND).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-PACK-0013");
    }
    // Compressed sounds are checked by the header when they load.
    let mut cooked = sound_of(SOUND, &encode_wav16(&tone(4_800)), None).unwrap();
    cooked.load = LoadType::Compressed;
    assert_eq!(cooked.product().load, LoadType::Compressed);
    drop(folder);
}

#[cfg(feature = "live-reload")]
mod reload {
    use std::time::Duration;

    use atlas_assets::WatchOptions;
    use atlas_audio::{Owner, SoundBook, SoundHandle};

    use super::*;

    fn watched(
        folder: &Folder,
        threads: usize,
        play: impl FnMut(u64, &mut SoundCommands) + Send + 'static,
    ) -> ProjectRun {
        let mut run = run_of(folder, in_folder(folder), threads, play);
        run.watch_with(WatchOptions {
            interval: Duration::from_millis(100),
            debounce: Duration::from_millis(50),
        })
        .unwrap();
        run
    }

    /// Polls until what was written is queued; the worker may still be at it.
    fn queue(run: &mut ProjectRun, from: u64) -> usize {
        let ms = Duration::from_millis;
        run.poll_files(ms(from)).unwrap() + run.poll_files(ms(from + 50)).unwrap()
    }

    fn every_ten(tick: u64, sounds: &mut SoundCommands) {
        if tick.is_multiple_of(10) {
            sounds.play(SoundPlay::new(SOUND));
        }
    }

    fn live(run: &ProjectRun, handle: u64) -> bool {
        let book = run.host.sim().resources.get::<SoundBook>().unwrap();
        book.is_live(Owner::Code(SoundHandle(handle)))
    }

    fn held(run: &ProjectRun) -> Arc<Clip> {
        Arc::clone(run.audio.as_ref().unwrap().files.clip(SOUND).unwrap())
    }

    fn lines(run: &mut ProjectRun) -> Vec<String> {
        run.diagnostic_lines().unwrap()
    }

    #[test]
    fn reloaded_sound_keeps_old_until_ready() {
        // 20 ticks, then 3.
        let folder = project(LISTENER, &tone(16_000), "encoding: \"pcm16\"");
        let mut run = watched(&folder, 1, every_ten);
        for _ in 0..10 {
            run.step().unwrap();
        }
        let old = held(&run);
        write(&folder, SOUND, encode_wav16(&tone(2_400)));
        assert_eq!(queue(&mut run, 1_000), 1);
        assert!(Arc::ptr_eq(&old, &held(&run)), "queued, not swapped");
        run.wait_reloads();
        assert!(Arc::ptr_eq(&old, &held(&run)), "ready, and between ticks");
        run.step().unwrap();
        assert_eq!(held(&run).frames(), 2_400, "swapped at the boundary");
        let line = lines(&mut run);
        assert!(
            line.iter().any(|l| l.contains("reloaded sounds/tone.wav")),
            "{line:?}"
        );
        // The play of tick 10 has the new end, and the one of tick 0 plays on with the old.
        for tick in 11..25 {
            run.step().unwrap();
            assert_eq!(live(&run, 1), tick < 19, "tick {tick}");
            assert_eq!(live(&run, 2), tick < 12, "tick {tick}");
        }
        let heard = run.heard().unwrap();
        let at = |tick: usize| peak(&heard[tick * 1600..(tick + 1) * 1600]);
        assert!(at(18) > 0.3, "the old one is heard to its end");
        assert!(at(22) > 0.3, "and the new one after it");
        assert!(at(24) < 0.01, "which is over");
    }

    #[test]
    fn the_settings_and_the_asset_of_a_sound_reload_too() {
        let folder = project(LISTENER, &tone(16_000), "");
        write(
            &folder,
            STEPS,
            ASSET.replace(", { sound: \"sounds/beep.wav\" }", ""),
        );
        let play = |tick: u64, sounds: &mut SoundCommands| {
            if tick.is_multiple_of(10) {
                sounds.play(SoundPlay::new(STEPS));
            }
        };
        let mut run = watched(&folder, 1, play);
        run.step().unwrap();
        write(&folder, SETTINGS, sidecar("trim: [0.0, 0.05]"));
        assert_eq!(queue(&mut run, 1_000), 1);
        run.wait_reloads();
        run.step().unwrap();
        assert_eq!(held(&run).frames(), 2_400);
        // The asset chooses another file, which nothing played yet.
        write(
            &folder,
            STEPS,
            ASSET.replace("{ sound: \"sounds/tone.wav\" }, ", ""),
        );
        assert_eq!(queue(&mut run, 2_000), 1);
        run.wait_reloads();
        run.step().unwrap();
        let files = &run.audio.as_ref().unwrap().files;
        assert!(files.clip("sounds/beep.wav").is_some());
        let sound = run.audio.as_mut().unwrap().files.load(STEPS).unwrap();
        assert_eq!(sound.asset.clips.len(), 1);
        assert_eq!(sound.times[0].frames, 4_800);
        // Settings that are gone are the defaults.
        std::fs::remove_file(folder.path().join(SETTINGS)).unwrap();
        assert_eq!(queue(&mut run, 3_000), 1);
        run.wait_reloads();
        run.step().unwrap();
        assert_eq!(held(&run).frames(), 16_000);
        assert!(!lines(&mut run).iter().any(|l| l.contains("ATL-")));
    }

    #[test]
    fn a_bad_reload_keeps_the_old_sound() {
        let folder = project(LISTENER, &tone(16_000), "");
        write(&folder, STEPS, ASSET);
        let play = |tick: u64, sounds: &mut SoundCommands| {
            if tick.is_multiple_of(10) {
                sounds.play(SoundPlay::new(STEPS));
            }
        };
        let mut run = watched(&folder, 1, play);
        run.step().unwrap();
        let old = held(&run);
        let wav = encode_wav16(&tone(2_400));
        for (n, (path, bytes, code)) in [
            (SOUND, &wav[..30], "ATL-AUDIO-0001"),
            (
                SETTINGS,
                sidecar("gain_db: 99.0").as_bytes(),
                "ATL-IMPORT-0005",
            ),
            (STEPS, b"//! atlas sound_asset 1\n{ }\n", "ATL-AUDIO-0013"),
            (
                STEPS,
                b"//! atlas sound_asset 1\n{ clips: [{ sound: \"sounds/none.wav\" }] }\n",
                "ATL-AUDIO-0007",
            ),
        ]
        .into_iter()
        .enumerate()
        {
            write(&folder, path, bytes);
            assert_eq!(queue(&mut run, 1_000 * (n as u64 + 1)), 1, "{path}");
            run.wait_reloads();
            run.step().unwrap();
            let line = lines(&mut run).join("\n");
            assert!(
                line.contains("ATL-ASSET-0010") && line.contains(code),
                "{line}"
            );
            assert!(line.contains(path), "{line}");
            assert!(Arc::ptr_eq(&old, &held(&run)), "{path}");
            let sound = run.audio.as_mut().unwrap().files.load(STEPS).unwrap();
            assert_eq!(sound.asset.clips.len(), 2);
            assert_eq!(sound.times[0].frames, 16_000);
        }
    }

    /// What was recorded is what is cooked, whatever the disk holds by then.
    #[test]
    fn a_reload_cooks_the_bytes_it_was_given() {
        let folder = project(LISTENER, &tone(2_400), "trim: [0.0, 0.01]");
        let source = FolderSource::new(folder.path());
        let frames = |given| {
            let mut files = SoundFiles::new(Arc::new(FolderSource::new(folder.path())));
            files
                .swap(reload_file(&source, SOUND, given).unwrap())
                .unwrap();
            files.load(SOUND).unwrap().times[0].frames
        };
        let given = encode_wav16(&tone(9_600));
        assert_eq!(frames((SOUND, Some(&given))), 480);
        assert_eq!(frames((SETTINGS, None)), 2_400);
        let longer = sidecar("trim: [0.0, 0.1]");
        write(&folder, SETTINGS, &longer);
        assert_eq!(frames((SOUND, Some(&given))), 4_800);
        write(&folder, SOUND, &given);
        let shorter = sidecar("trim: [0.0, 0.02]");
        assert_eq!(frames((SETTINGS, Some(shorter.as_bytes()))), 960);
    }

    /// A layer that waits for its delay plays what the book took its end from.
    #[test]
    fn a_waiting_layer_plays_the_sound_it_was_started_with() {
        let folder = project(LISTENER, &tone(16_000), "");
        let late = "//! atlas sound_asset 1
{ clips: [{ sound: \"sounds/tone.wav\", delay_ms: 200.0 }] }
";
        write(&folder, STEPS, late);
        let play = |tick: u64, sounds: &mut SoundCommands| {
            if tick == 0 {
                sounds.play(SoundPlay::new(STEPS));
            }
        };
        let mut run = watched(&folder, 1, play);
        run.step().unwrap();
        write(&folder, SOUND, encode_wav16(&tone(2_400)));
        assert_eq!(queue(&mut run, 1_000), 1);
        run.wait_reloads();
        for _ in 0..40 {
            run.step().unwrap();
        }
        assert_eq!(held(&run).frames(), 2_400);
        // The delay is 12 ticks and the old sound 20.
        let heard = run.heard().unwrap();
        let at = |tick: usize| peak(&heard[tick * 1600..(tick + 1) * 1600]);
        assert!(at(10) < 0.01 && at(30) > 0.3 && at(34) < 0.01);
    }

    /// The book after each tick and the whole mix.
    fn trace(run: &mut ProjectRun, ticks: usize) -> (Vec<String>, Vec<f32>) {
        let books = (0..ticks).map(|_| {
            run.step().unwrap();
            let book = run.host.sim().resources.get::<SoundBook>().unwrap();
            format!("{book:?}")
        });
        let books = books.collect();
        (books, run.heard().unwrap().to_vec())
    }

    #[test]
    fn a_reload_is_equal_at_1_and_4_threads() {
        let first = encode_wav16(&tone(16_000));
        let second = encode_wav16(&tone(2_400));
        let mut traces = Vec::new();
        let mut recordings = Vec::new();
        for threads in [1, 4] {
            let folder = project(LISTENER, &tone(16_000), "");
            let mut run = watched(&folder, threads, every_ten);
            run.record();
            let mut all = trace(&mut run, 15).0;
            write(&folder, SOUND, &second);
            assert_eq!(queue(&mut run, 1_000), 1);
            run.wait_reloads();
            let (books, heard) = trace(&mut run, 30);
            all.extend(books);
            recordings.push(run.take_recording().unwrap());
            traces.push((all, heard));
        }
        assert!(traces[0] == traces[1], "1 and 4 threads");
        // A replay makes the reload at the same tick, at both thread counts.
        for (recording, threads) in recordings.iter().zip([4, 1]) {
            let folder = project(LISTENER, &tone(16_000), "");
            assert_eq!(std::fs::read(folder.path().join(SOUND)).unwrap(), first);
            let mut run = watched(&folder, threads, every_ten);
            run.replay(recording).unwrap();
            let mut all = trace(&mut run, 1).0;
            write(&folder, SOUND, &second);
            let (books, heard) = trace(&mut run, 44);
            all.extend(books);
            assert!(traces[0] == (all, heard), "a replay at {threads} threads");
        }
    }
}

/// Cooked sounds in memory.
#[derive(Debug, Default)]
struct Memory(Mutex<BTreeMap<Hash, Vec<u8>>>);

impl SoundCache for Memory {
    fn get(&self, key: &Hash) -> Option<Vec<u8>> {
        self.0.lock().unwrap().get(key).cloned()
    }

    fn put(&self, key: &Hash, entry: &[u8]) {
        self.0.lock().unwrap().insert(*key, entry.to_vec());
    }
}

#[test]
fn a_run_mixes_the_same_samples_with_any_cache() {
    for settings in [
        "gain_db: -6.0, loop: [100, 4000]",
        "gain_db: -6.0, load: \"streamed\"",
        "load: \"compressed\"",
    ] {
        let folder = project("", &tone(9_600), settings);
        let heard = |source: FolderSource| {
            let mut run = run_of(&folder, Arc::new(source), 1, once(true));
            mix(&mut run, 20)
        };
        let source = || FolderSource::new(folder.path());
        let plain = heard(source());
        assert!(peak(&plain) > 0.05);
        let cache = Arc::new(Memory::default());
        let cached = || source().with_sounds(Arc::clone(&cache) as Arc<dyn SoundCache>);
        assert!(heard(cached()) == plain, "cold, {settings}");
        assert_eq!(cache.0.lock().unwrap().len(), 1, "{settings}");
        assert!(heard(cached()) == plain, "warm, {settings}");
        for entry in cache.0.lock().unwrap().values_mut() {
            entry.truncate(60);
        }
        assert!(heard(cached()) == plain, "damaged, {settings}");
    }
}
