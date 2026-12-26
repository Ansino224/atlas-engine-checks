//! The choices of a sound asset: modes, weights, ranges, the seed, and the refused values.

#![expect(clippy::float_cmp, reason = "the values are exact")]

use crate::{choose, Layer, PickMode, PickState, SoundAsset, SoundClip, Span, StealRule};

fn asset(clips: usize, mode: PickMode) -> SoundAsset {
    let clips = (0..clips).map(|i| SoundClip::new(format!("{i}.wav")));
    SoundAsset {
        mode,
        ..SoundAsset::new(clips.collect())
    }
}

/// The plays of `asset` from a fresh state.
fn plays(asset: &SoundAsset, seed: u64, count: usize) -> Vec<Vec<Layer>> {
    let mut state = PickState::default();
    (0..count)
        .map(|_| choose(asset, "sounds/a.atl", seed, &mut state))
        .collect()
}

fn picks(asset: &SoundAsset, seed: u64, count: usize) -> Vec<u32> {
    let plays = plays(asset, seed, count);
    assert!(plays.iter().all(|p| p.len() == 1), "one clip a play");
    plays.iter().map(|p| p[0].clip).collect()
}

#[test]
fn picks_replay_the_same() {
    for mode in [PickMode::Random, PickMode::Shuffle, PickMode::Layer] {
        let mut asset = asset(5, mode);
        asset.pitch = Span { min: 0.5, max: 2.0 };
        assert_eq!(plays(&asset, 7, 200), plays(&asset, 7, 200));
        assert_ne!(plays(&asset, 7, 200), plays(&asset, 8, 200), "{mode:?}");
        // Another asset has another sequence of the same seed.
        let mut state = PickState::default();
        let other: Vec<_> = (0..200)
            .map(|_| choose(&asset, "sounds/b.atl", 7, &mut state))
            .collect();
        assert_ne!(other, plays(&asset, 7, 200), "{mode:?}");
    }
    // The sequences of a seed, pinned: a change breaks the recordings of every project.
    let random = picks(&asset(4, PickMode::Random), 1, 16);
    let shuffle = picks(&asset(4, PickMode::Shuffle), 1, 12);
    assert_eq!(random, PINNED_RANDOM);
    assert_eq!(shuffle, PINNED_SHUFFLE);
}

/// 16 picks of four clips from the seed 1.
const PINNED_RANDOM: [u32; 16] = [1, 3, 1, 3, 0, 2, 1, 0, 2, 1, 2, 1, 3, 1, 0, 3];
/// Three shuffles of four clips from the seed 1.
const PINNED_SHUFFLE: [u32; 12] = [2, 0, 3, 1, 2, 0, 3, 1, 2, 3, 0, 1];

#[test]
fn shuffle_plays_all_before_repeating() {
    let picks = picks(&asset(5, PickMode::Shuffle), 3, 500);
    let mut orders = std::collections::BTreeSet::new();
    for cycle in picks.chunks(5) {
        let mut seen = cycle.to_vec();
        seen.sort_unstable();
        assert_eq!(seen, [0, 1, 2, 3, 4], "{cycle:?}");
        orders.insert(cycle.to_vec());
    }
    assert!(orders.len() > 40, "the order changes: {}", orders.len());
    assert!(
        picks.windows(2).all(|w| w[0] != w[1]),
        "never twice in a row"
    );
}

/// A law of the shuffle over many sizes and seeds: each cycle is a permutation, two in a row
/// are never equal (but for one clip), and a state taken anywhere goes on the same.
#[test]
fn prop_shuffle_is_a_permutation_per_cycle_and_resumes() {
    for n in 1..=12_usize {
        for seed in 0..60 {
            let asset = asset(n, PickMode::Shuffle);
            let all = picks(&asset, seed, n * 4);
            for cycle in all.chunks(n) {
                let mut seen = cycle.to_vec();
                seen.sort_unstable();
                assert_eq!(seen, (0..n as u32).collect::<Vec<_>>(), "{n} {seed}");
            }
            assert!(n == 1 || all.windows(2).all(|w| w[0] != w[1]), "{n} {seed}");
            let cut = seed as usize % (n * 4);
            let mut state = PickState::default();
            for _ in 0..cut {
                let _ = choose(&asset, "sounds/a.atl", seed, &mut state);
            }
            let mut kept = state.clone();
            let rest: Vec<u32> = (cut..n * 4)
                .map(|_| choose(&asset, "sounds/a.atl", seed, &mut kept)[0].clip)
                .collect();
            assert_eq!(rest, all[cut..], "{n} {seed} {cut}");
        }
    }
}

#[test]
fn a_shuffle_kept_for_other_clips_starts_again() {
    let asset = asset(2, PickMode::Shuffle);
    let mut state = PickState {
        plays: 3,
        last: Some(9),
        order: vec![0, 2],
    };
    let first = choose(&asset, "a", 1, &mut state)[0].clip;
    let second = choose(&asset, "a", 1, &mut state)[0].clip;
    assert!(first < 2 && second < 2 && first != second);
}

#[test]
fn random_avoids_the_last_and_follows_weights() {
    let mut weighted = asset(3, PickMode::Random);
    weighted.avoid_repeat = false;
    for (clip, weight) in weighted.clips.iter_mut().zip([1.0, 0.0, 3.0]) {
        clip.weight = weight;
    }
    let picked = picks(&weighted, 11, 4000);
    let count = |c| picked.iter().filter(|&&p| p == c).count();
    assert_eq!(count(1), 0, "a weight of 0 is never chosen");
    assert!((900..1100).contains(&count(0)), "{}", count(0));
    assert!(picked.windows(2).any(|w| w[0] == w[1]), "repeats allowed");
    // Without the last one, two clips of any weight take turns.
    weighted.avoid_repeat = true;
    let turns = picks(&weighted, 11, 100);
    assert!(turns.windows(2).all(|w| w[0] != w[1]), "{turns:?}");
    let spread = picks(&asset(4, PickMode::Random), 5, 4000);
    assert!(spread.windows(2).all(|w| w[0] != w[1]));
    for c in 0..4 {
        let n = spread.iter().filter(|&&p| p == c).count();
        assert!((900..1100).contains(&n), "clip {c}: {n}");
    }
    // The only clip with a weight repeats.
    weighted.clips[2].weight = 0.0;
    assert_eq!(picks(&weighted, 11, 5), [0; 5]);
}

#[test]
fn sequence_goes_round_and_layers_start_together() {
    assert_eq!(
        picks(&asset(3, PickMode::Sequence), 1, 7),
        [0, 1, 2, 0, 1, 2, 0]
    );
    let mut layers = asset(3, PickMode::Layer);
    layers.clips[1].gain = 0.5;
    layers.clips[2].pitch = 2.0;
    layers.clips[2].delay_ms = 40.0;
    layers.delay_ms = Span::only(10.0);
    layers.volume = Span::only(0.5);
    let play = &plays(&layers, 1, 1)[0];
    let values: Vec<_> = play
        .iter()
        .map(|l| (l.clip, l.gain, l.pitch, l.delay_ms))
        .collect();
    assert_eq!(
        values,
        [
            (0, 0.5, 1.0, 10.0),
            (1, 0.25, 1.0, 10.0),
            (2, 0.5, 2.0, 50.0)
        ],
        "one draw of the ranges for all the layers"
    );
}

#[test]
fn ranges_stay_inside_and_use_the_run_seed() {
    let mut one = asset(1, PickMode::Random);
    one.volume = Span {
        min: 0.5,
        max: 0.75,
    };
    one.pitch = Span { min: 0.9, max: 1.1 };
    one.delay_ms = Span {
        min: 5.0,
        max: 45.0,
    };
    let drawn = plays(&one, 1, 2000);
    let values = |f: fn(&Layer) -> f32| -> Vec<f32> { drawn.iter().map(|p| f(&p[0])).collect() };
    for (got, span) in [
        (values(|l| l.gain), one.volume),
        (values(|l| l.pitch), one.pitch),
        (values(|l| l.delay_ms), one.delay_ms),
    ] {
        let low = got.iter().copied().fold(f32::MAX, f32::min);
        let high = got.iter().copied().fold(f32::MIN, f32::max);
        let width = span.max - span.min;
        assert!(low >= span.min && high <= span.max, "{low} {high} {span:?}");
        assert!(low < span.min + width * 0.01 && high > span.max - width * 0.01);
    }
    // The three are drawn apart, and by the seed of the run.
    let share = |v: f32, s: Span| (v - s.min) / (s.max - s.min);
    assert!(drawn
        .iter()
        .any(|p| { (share(p[0].gain, one.volume) - share(p[0].pitch, one.pitch)).abs() > 0.5 }));
    assert!(drawn.iter().any(|p| {
        (share(p[0].delay_ms, one.delay_ms) - share(p[0].pitch, one.pitch)).abs() > 0.5
    }));
    assert_ne!(drawn, plays(&one, 2, 2000));
    // A range of one value is that value, and both ends are never passed.
    assert_eq!(Span::only(0.3).at(0.7), 0.3);
    let span = Span { min: 0.1, max: 0.7 };
    assert_eq!((span.at(0.0), span.at(1.0)), (0.1, 0.7));
    // The pitch of a voice never passes what the resampler reads.
    one.pitch = Span::only(16.0);
    one.clips[0].pitch = 16.0;
    assert_eq!(plays(&one, 1, 1)[0][0].pitch, 16.0);
}

/// A change made to a good asset.
type Change = fn(&mut SoundAsset);

#[test]
fn a_sound_asset_with_a_bad_field_is_a_coded_error() {
    let good = asset(2, PickMode::Random);
    good.check("sounds/a.atl").unwrap();
    let mut edges = asset(64, PickMode::Random);
    edges.volume = Span {
        min: 0.0,
        max: 16.0,
    };
    edges.pitch = Span {
        min: 0.0625,
        max: 16.0,
    };
    edges.delay_ms = Span {
        min: 0.0,
        max: 60_000.0,
    };
    edges.cooldown_ms = 600_000.0;
    edges.max_instances = Some(4096);
    edges.steal = StealRule::None;
    edges.check("sounds/a.atl").unwrap();
    edges.max_instances = Some(1);
    edges.check("sounds/a.atl").unwrap();
    let bad: [(&str, Change); 25] = [
        ("clips", |a| a.clips.clear()),
        ("clips", |a| {
            a.clips = vec![SoundClip::new("x.wav"); 65];
        }),
        ("clips[0].sound", |a| a.clips[0].sound.clear()),
        ("clips[1].sound", |a| a.clips[1].sound = "b.atl".into()),
        ("clips[1].gain", |a| a.clips[1].gain = -0.1),
        ("clips[1].gain", |a| a.clips[1].gain = 16.1),
        ("clips[0].gain", |a| a.clips[0].gain = f32::NAN),
        ("clips[0].pitch", |a| a.clips[0].pitch = 0.0),
        ("clips[0].pitch", |a| a.clips[0].pitch = 16.5),
        ("clips[0].delay_ms", |a| a.clips[0].delay_ms = -1.0),
        ("clips[0].delay_ms", |a| a.clips[0].delay_ms = 60_001.0),
        ("clips[0].weight", |a| a.clips[0].weight = -1.0),
        ("clips[0].weight", |a| a.clips[0].weight = f32::INFINITY),
        ("clips", |a| {
            a.clips[0].weight = 0.0;
            a.clips[1].weight = 0.0;
        }),
        ("volume", |a| a.volume = Span::only(-1.0)),
        ("volume", |a| a.volume = Span::only(17.0)),
        ("volume", |a| a.volume = Span { min: 1.0, max: 0.5 }),
        ("volume", |a| a.volume = Span::only(f32::NAN)),
        ("pitch", |a| a.pitch = Span { min: 0.0, max: 1.0 }),
        ("pitch", |a| a.pitch = Span::only(17.0)),
        ("delay_ms", |a| a.delay_ms = Span::only(60_001.0)),
        ("cooldown_ms", |a| a.cooldown_ms = -1.0),
        ("cooldown_ms", |a| a.cooldown_ms = 600_001.0),
        ("max_instances", |a| a.max_instances = Some(0)),
        ("max_instances", |a| a.max_instances = Some(4097)),
    ];
    for (field, change) in bad {
        let mut asset = good.clone();
        change(&mut asset);
        let error = asset.check("sounds/a.atl").unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-AUDIO-0013", "{field}");
        let text = error.to_string();
        assert!(
            text.contains("sounds/a.atl") && text.contains(&format!("at {field}:")),
            "{field}: {text}"
        );
    }
}
