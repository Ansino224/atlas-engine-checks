//! The plays of a run: cooldown, instance limits and steal rules in the order of the calls, the
//! simulated end of a sound, and what a save keeps.

use atlas_math::{Real, Vec3};

use crate::{
    Bus, ClipTime, Emitter, Owner, PickMode, PlayParams, SoundAsset, SoundBook, SoundClip,
    SoundCommand, SoundCommands, SoundHandle, SoundPlay, SoundStart, Span, Started, StealRule,
    Verdict,
};

const HZ: u32 = 60;
/// Half a second: 30 ticks.
const HALF: ClipTime = ClipTime {
    frames: 24_000,
    rate: 48_000,
};

fn asset(clips: usize) -> SoundAsset {
    let clips = (0..clips).map(|i| SoundClip::new(format!("{i}.wav")));
    SoundAsset::new(clips.collect())
}

fn code(handle: u64) -> Owner {
    Owner::Code(SoundHandle(handle))
}

/// Plays `asset` with `params` as `owner`.
fn play_with(
    book: &mut SoundBook,
    owner: Owner,
    asset: &SoundAsset,
    params: &PlayParams,
) -> Verdict {
    book.start(&SoundStart {
        owner,
        path: "sounds/a.atl",
        asset,
        times: &vec![HALF; asset.clips.len()],
        params,
    })
    .unwrap()
}

fn play(book: &mut SoundBook, owner: Owner, asset: &SoundAsset) -> Verdict {
    play_with(book, owner, asset, &PlayParams::default())
}

fn started(verdict: Verdict) -> Started {
    let Verdict::Started(started) = verdict else {
        panic!("{verdict:?}");
    };
    started
}

fn at(x: Real, gain: f32) -> PlayParams {
    PlayParams {
        gain,
        emitter: Some(Emitter {
            position: Vec3::new(x, 0.0, 0.0),
            min_distance: 1.0,
            range: 100.0,
        }),
        ..PlayParams::default()
    }
}

fn book() -> SoundBook {
    let mut book = SoundBook::new(1, HZ);
    book.begin(0, Vec3::ZERO);
    book
}

#[test]
fn cooldown_and_instance_limit_apply_in_order() {
    let mut book = book();
    let mut limited = asset(3);
    limited.cooldown_ms = 100.0;
    // The first of a tick plays, the second is refused; 100 ms are six ticks.
    started(play(&mut book, code(1), &limited));
    assert_eq!(play(&mut book, code(2), &limited), Verdict::Cooldown);
    book.begin(5, Vec3::ZERO);
    assert_eq!(play(&mut book, code(3), &limited), Verdict::Cooldown);
    book.begin(6, Vec3::ZERO);
    let second = started(play(&mut book, code(4), &limited));
    // A refused play took nothing of the sequence: the same two picks without it.
    let mut plain = SoundBook::new(1, HZ);
    plain.begin(0, Vec3::ZERO);
    started(play(&mut plain, code(1), &limited));
    plain.begin(6, Vec3::ZERO);
    assert_eq!(second, started(play(&mut plain, code(2), &limited)));
    // A part of a tick waits for the whole tick.
    limited.cooldown_ms = 101.0;
    book.begin(20, Vec3::ZERO);
    started(play(&mut book, code(5), &limited));
    book.begin(26, Vec3::ZERO);
    assert_eq!(play(&mut book, code(6), &limited), Verdict::Cooldown);
    book.begin(27, Vec3::ZERO);
    started(play(&mut book, code(6), &limited));

    // The limit counts what plays now, and a refused play starts no cooldown.
    let mut book = self::book();
    let mut two = asset(1);
    two.max_instances = Some(2);
    two.steal = StealRule::None;
    two.cooldown_ms = 1.0;
    started(play(&mut book, code(1), &two));
    book.begin(1, Vec3::ZERO);
    started(play(&mut book, code(2), &two));
    book.begin(2, Vec3::ZERO);
    assert_eq!(play(&mut book, code(3), &two), Verdict::Full);
    book.stop(code(1));
    let free = started(play(&mut book, code(4), &two));
    assert!(free.stolen.is_empty());
    // The cooldown is looked at before the limit: nothing is stolen for a refused play.
    two.steal = StealRule::Oldest;
    assert_eq!(play(&mut book, code(5), &two), Verdict::Cooldown);
    assert!(book.is_live(code(2)) && book.is_live(code(4)));
    // Another asset has its own limit.
    let other = SoundStart {
        owner: code(6),
        path: "sounds/b.atl",
        asset: &two,
        times: &[HALF],
        params: &PlayParams::default(),
    };
    assert!(started(book.start(&other).unwrap()).stolen.is_empty());
}

#[test]
fn each_steal_rule_takes_the_named_voice() {
    // Started in this order: near and quiet, far and loud, middle.
    let places = [(2.0, 0.1), (50.0, 1.0), (10.0, 1.0)];
    for (rule, taken) in [
        (StealRule::Oldest, 1),
        (StealRule::Quietest, 2),
        (StealRule::Furthest, 2),
    ] {
        let mut book = book();
        let mut three = asset(1);
        three.max_instances = Some(3);
        three.steal = rule;
        for (i, (x, gain)) in places.iter().enumerate() {
            started(play_with(
                &mut book,
                code(i as u64 + 1),
                &three,
                &at(*x, *gain),
            ));
        }
        let fourth = started(play_with(&mut book, code(4), &three, &at(1.0, 1.0)));
        assert_eq!(fourth.stolen, [code(taken)], "{rule:?}");
        assert!(!book.is_live(code(taken)) && book.is_live(code(4)));
        // Then the rest, after the listener and the volumes changed: the rules read the facts
        // of the tick they decide in.
        book.begin(1, Vec3::new(50.0, 0.0, 0.0));
        book.set_volume(code(4), 0.001).unwrap();
        book.set_position(code(3), Vec3::new(-40.0, 0.0, 0.0))
            .unwrap();
        let fifth = started(play_with(&mut book, code(5), &three, &at(50.0, 1.0)));
        let expected = match rule {
            StealRule::Oldest => 2,
            StealRule::Quietest => 4,
            _ => 3,
        };
        assert_eq!(fifth.stolen, [code(expected)], "{rule:?}");
    }
    // Equals: the oldest, whatever the order of the owners. A sound that is not spatial is at
    // the listener and at its full loudness.
    for rule in [StealRule::Quietest, StealRule::Furthest] {
        let mut book = book();
        let mut two = asset(1);
        two.max_instances = Some(2);
        two.steal = rule;
        started(play(&mut book, code(9), &two));
        started(play(&mut book, code(2), &two));
        let third = started(play(&mut book, code(1), &two));
        assert_eq!(third.stolen, [code(9)], "{rule:?}");
        let mut book = self::book();
        started(play(&mut book, code(1), &two));
        started(play_with(&mut book, code(2), &two, &at(60.0, 1.0)));
        let third = started(play(&mut book, code(3), &two));
        assert_eq!(third.stolen, [code(2)], "{rule:?}");
    }
    // The clip's gain counts in the loudness: the second play has the quiet clip.
    let mut book = book();
    let mut turns = asset(2);
    turns.mode = PickMode::Sequence;
    turns.clips[1].gain = 0.25;
    turns.max_instances = Some(2);
    turns.steal = StealRule::Quietest;
    started(play(&mut book, code(1), &turns));
    started(play(&mut book, code(2), &turns));
    assert_eq!(started(play(&mut book, code(3), &turns)).stolen, [code(2)]);
}

/// The ticks in which the sound `handle` plays, from 0 until it ended, with `change` called
/// after the plays of each tick.
fn life(
    asset: &SoundAsset,
    params: &PlayParams,
    mut change: impl FnMut(u64, &mut SoundBook),
) -> u64 {
    let mut book = SoundBook::new(1, HZ);
    let mut commands = SoundCommands::default();
    let handle = commands.play(SoundPlay::new("sounds/a.atl"));
    assert!(book.is_playing(&commands, handle), "asked for in this tick");
    for tick in 0..1000 {
        book.begin(tick, Vec3::ZERO);
        if tick == 0 {
            started(play_with(&mut book, Owner::Code(handle), asset, params));
        }
        change(tick, &mut book);
        book.settle(&commands);
        if !book.is_playing(&commands, handle) {
            assert_eq!(book.clip(handle), Some(0), "read one tick after the end");
            book.begin(tick + 1, Vec3::ZERO);
            book.settle(&commands);
            assert_eq!(book.clip(handle), None);
            return tick + 1;
        }
        assert_eq!(book.clip(handle), Some(0));
    }
    1000
}

#[test]
fn a_sound_ends_after_its_simulated_length() {
    let pitched = |pitch| PlayParams {
        pitch,
        ..PlayParams::default()
    };
    let one = asset(1);
    let none = |_: u64, _: &mut SoundBook| {};
    assert_eq!(life(&one, &pitched(1.0), none), 30);
    assert_eq!(life(&one, &pitched(2.0), none), 15);
    assert_eq!(life(&one, &pitched(16.0), none), 2, "1.9 ticks");
    let mut slow = asset(1);
    slow.clips[0].pitch = 0.5;
    slow.clips[0].delay_ms = 100.0;
    slow.delay_ms = Span::only(50.0);
    assert_eq!(life(&slow, &pitched(1.0), none), 69, "9 of delay and 60");
    assert_eq!(life(&slow, &pitched(2.0), none), 39);
    // The longest layer ends it.
    let mut layers = asset(2);
    layers.mode = PickMode::Layer;
    layers.clips[1].delay_ms = 200.0;
    assert_eq!(life(&layers, &pitched(1.0), none), 42);
    // A change of pitch counts from its tick: 10 ticks at 1, the other 20 at 2; in a delay
    // only the sound that is left runs faster.
    let faster = |at: u64, pitch: f32| {
        move |tick: u64, book: &mut SoundBook| {
            if tick == at {
                book.set_pitch(code(1), pitch).unwrap();
            }
        }
    };
    assert_eq!(life(&one, &pitched(1.0), faster(10, 2.0)), 20);
    assert_eq!(life(&one, &pitched(1.0), faster(10, 0.5)), 50);
    assert_eq!(life(&slow, &pitched(1.0), faster(3, 2.0)), 39);
    assert_eq!(life(&slow, &pitched(1.0), faster(19, 2.0)), 44);
    // Looping, it ends when it is stopped.
    let mut endless = pitched(1.0);
    endless.looping = true;
    assert_eq!(life(&one, &endless, none), 1000);
}

#[test]
fn a_handle_says_when_its_sound_ended() {
    let mut book = SoundBook::new(1, HZ);
    let mut commands = SoundCommands::default();
    let mut limited = asset(1);
    limited.max_instances = Some(1);
    limited.steal = StealRule::None;
    let (first, refused) = (commands.reserve(), commands.reserve());
    book.begin(0, Vec3::ZERO);
    started(play(&mut book, Owner::Code(first), &limited));
    assert_eq!(
        play(&mut book, Owner::Code(refused), &limited),
        Verdict::Full
    );
    assert!(book.is_playing(&commands, refused), "not decided yet");
    book.settle(&commands);
    assert!(book.is_playing(&commands, first) && !book.is_playing(&commands, refused));
    assert_eq!((book.clip(first), book.clip(refused)), (Some(0), None));
    assert!(
        !book.is_playing(&commands, SoundHandle(99)),
        "a handle never given"
    );
    let waiting = commands.reserve();
    assert!(book.is_playing(&commands, waiting));
    assert_eq!(book.clip(waiting), None);
    book.begin(1, Vec3::ZERO);
    book.stop(Owner::Code(first));
    book.settle(&commands);
    assert!(!book.is_playing(&commands, first) && !book.is_playing(&commands, waiting));
}

#[test]
fn the_parameters_of_a_voice_join_the_play_and_the_asset() {
    let mut book = book();
    let mut asset = asset(1);
    asset.clips[0].gain = 0.5;
    asset.clips[0].pitch = 2.0;
    let params = PlayParams {
        gain: 0.5,
        pitch: 1.5,
        bus: Bus::Music,
        ..at(3.0, 1.0)
    };
    let (_, voice) = started(play_with(&mut book, code(1), &asset, &params)).layers[0].clone();
    assert_eq!((voice.gain, voice.pitch), (0.25, 3.0));
    assert_eq!((voice.bus, voice.emitter), (Bus::Music, params.emitter));
    asset.bus = Some(Bus::Master);
    let (_, voice) = started(play_with(&mut book, code(2), &asset, &params)).layers[0].clone();
    assert_eq!(voice.bus, Bus::Master, "the asset's bus is the one");
}

#[test]
fn a_play_with_a_bad_value_changes_nothing() {
    let mut book = book();
    let mut limited = asset(2);
    limited.max_instances = Some(1);
    started(play(&mut book, code(1), &limited));
    let before = format!("{book:?}");
    for params in [
        PlayParams {
            gain: -1.0,
            ..PlayParams::default()
        },
        PlayParams {
            pitch: 0.0,
            ..PlayParams::default()
        },
        at(Real::NAN, 1.0),
    ] {
        let error = book
            .start(&SoundStart {
                owner: code(2),
                path: "sounds/a.atl",
                asset: &limited,
                times: &[HALF; 2],
                params: &params,
            })
            .unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-AUDIO-0003");
    }
    let bad = [
        book.set_volume(code(1), f32::NAN),
        book.set_volume(code(1), -0.5),
        book.set_pitch(code(1), 0.0),
        book.set_pitch(code(1), 16.5),
        book.set_position(code(1), Vec3::splat(Real::INFINITY)),
    ];
    for result in bad {
        assert_eq!(result.unwrap_err().code().to_string(), "ATL-AUDIO-0003");
    }
    assert_eq!(format!("{book:?}"), before);
}

#[test]
fn the_memory_of_a_book_goes_on_in_another() {
    let mut shuffled = asset(6);
    shuffled.mode = PickMode::Shuffle;
    shuffled.pitch = Span { min: 0.5, max: 2.0 };
    shuffled.cooldown_ms = 100.0;
    let mut first = SoundBook::new(1, HZ);
    // Ten plays, six ticks apart, the memory taken two ticks after the fourth.
    let step = |book: &mut SoundBook, from: u64, plays: u64| -> Vec<Started> {
        (0..plays)
            .map(|i| {
                book.begin(from + i * 6, Vec3::ZERO);
                started(play(book, code(i + 1), &shuffled))
            })
            .collect()
    };
    let _ = step(&mut first, 0, 4);
    first.begin(20, Vec3::ZERO);
    let memory = first.memory();
    assert_eq!(memory["sounds/a.atl"].wait, 4);
    assert_eq!(memory["sounds/a.atl"].picks.plays, 4);
    let mut other = SoundBook::new(1, HZ);
    other.begin(100, Vec3::ZERO);
    started(play(&mut other, code(50), &shuffled));
    other.restore(memory);
    // What plays goes on; the cooldown left counts from the tick of the load.
    assert!(other.is_live(code(50)));
    other.begin(103, Vec3::ZERO);
    assert_eq!(play(&mut other, code(51), &shuffled), Verdict::Cooldown);
    let layers = |s: &[Started]| -> Vec<_> { s.iter().map(|s| s.layers.clone()).collect() };
    let on = step(&mut first, 24, 6);
    let restored = step(&mut other, 104, 6);
    assert_eq!(layers(&on), layers(&restored), "the shuffle goes on");
    // A save without the asset starts it again.
    other.restore(std::collections::BTreeMap::new());
    other.begin(141, Vec3::ZERO);
    let fresh = step(&mut other, 141, 6);
    let mut new = SoundBook::new(1, HZ);
    assert_eq!(layers(&fresh), layers(&step(&mut new, 0, 6)));
}

#[test]
fn an_empty_file_plays_one_tick() {
    let mut book = book();
    let empty = SoundStart {
        owner: code(1),
        path: "sounds/a.atl",
        asset: &asset(1),
        times: &[ClipTime {
            frames: 0,
            rate: 48_000,
        }],
        params: &PlayParams::default(),
    };
    started(book.start(&empty).unwrap());
    assert!(book.is_live(code(1)));
    book.settle(&SoundCommands::default());
    assert!(!book.is_live(code(1)));
}

#[test]
fn a_load_ends_what_code_started_and_counts_on_from_the_saved_handle() {
    let (mut book, mut commands) = (book(), SoundCommands::default());
    let plain = asset(1);
    let source = Owner::Source(7);
    started(play(&mut book, source, &plain));
    for handle in 1..=3 {
        assert_eq!(commands.play(SoundPlay::new("a.wav")), SoundHandle(handle));
        started(play(&mut book, code(handle), &plain));
    }
    commands.take();
    book.settle(&commands);
    commands.play(SoundPlay::new("b.wav"));
    // The save was made after the second sound.
    book.rewind(&mut commands, 2);
    let stops: Vec<SoundCommand> = (1..=3)
        .map(|h| SoundCommand::Stop(SoundHandle(h)))
        .collect();
    assert_eq!(commands.take(), stops, "the one that waited is forgotten");
    for handle in 1..=4 {
        assert!(!book.is_playing(&commands, SoundHandle(handle)), "{handle}");
        assert_eq!(book.clip(SoundHandle(handle)), None);
    }
    assert!(book.is_live(source), "the scene's own sounds play on");
    // The next one is the third again, and the kept handles 1 and 2 never name it.
    assert_eq!(commands.play(SoundPlay::new("a.wav")), SoundHandle(3));
    assert!(book.is_playing(&commands, SoundHandle(3)));
    assert!(!book.is_playing(&commands, SoundHandle(2)));
}
