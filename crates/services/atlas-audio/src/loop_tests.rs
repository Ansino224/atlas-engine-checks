//! Loop points and coded streams: a clip, a WAV stream and a coded stream with the same loop give
//! the same frames, skipped or read.

use std::io::Cursor;
use std::sync::Arc;

use crate::at_rate::{source_at, AtRate};
use crate::stream::Source;
use crate::{encode_qoa, encode_wav16, Clip, CodedStream, Sound, WavStream};

/// A mono clip of 16-bit samples, each another one.
fn clip(frames: usize) -> Clip {
    let samples = (0..frames).map(|n| n as f32 / 32_768.0).collect();
    Clip::new(48_000, 1, samples).unwrap()
}

/// The three sources of `clip`, the streams with small chunks.
fn sources(clip: &Clip, points: Option<[u64; 2]>) -> Vec<(&'static str, Source)> {
    let file: Arc<[u8]> = encode_wav16(clip).into();
    let held = match points {
        Some(points) => clip.clone().with_loop(points).unwrap(),
        None => clip.clone(),
    };
    let wav = WavStream::open("a.wav", Cursor::new(Arc::clone(&file))).unwrap();
    let wav = wav.with_chunk_frames(7).with_loop(points).unwrap();
    let coded = CodedStream::open("a.wav", file, clip.frames(), points).unwrap();
    vec![
        (
            "clip",
            Source::Clip {
                clip: Arc::new(held),
                pos: 0,
            },
        ),
        ("wav", Source::Stream(Box::new(wav))),
        ("coded", Source::Coded(Box::new(coded))),
    ]
}

/// The next `count` frames, as whole numbers; `None` at the end.
fn next(source: &mut Source, count: usize, looping: bool) -> Vec<Option<u32>> {
    (0..count)
        .map(|_| {
            let frame = source.next_frame(looping).unwrap();
            frame.map(|[left, _]| (left * 32_768.0) as u32)
        })
        .collect()
}

#[test]
fn loop_points_play_the_head_once_then_the_loop() {
    let clip = clip(40);
    for (name, mut source) in sources(&clip, Some([10, 25])) {
        let expected: Vec<_> = (0..25)
            .chain(10..25)
            .chain(10..25)
            .chain(10..12)
            .map(Some)
            .collect();
        assert_eq!(next(&mut source, 57, true), expected, "{name}");
    }
    // A play that does not loop hears all of it, and ends.
    for (name, mut source) in sources(&clip, Some([10, 25])) {
        let expected: Vec<_> = (0..40).map(Some).chain([None, None]).collect();
        assert_eq!(next(&mut source, 42, false), expected, "{name}");
    }
    for (name, mut source) in sources(&clip, None) {
        let expected: Vec<_> = (0..40).chain(0..5).map(Some).collect();
        assert_eq!(next(&mut source, 45, true), expected, "{name}");
    }
}

#[test]
fn a_skip_past_the_end_ends_a_sound_that_does_not_loop() {
    for (name, mut source) in sources(&clip(40), Some([10, 25])) {
        assert!(source.skip(39, false), "{name}");
        assert_eq!(next(&mut source, 2, false), [Some(39), None], "{name}");
    }
    for (name, mut source) in sources(&clip(40), None) {
        assert!(!source.skip(40, false), "{name}");
        assert_eq!(next(&mut source, 1, false), [None], "{name}");
    }
}

#[test]
fn a_coded_stream_gives_the_frames_of_its_file() {
    let clip = clip(12_000);
    let file = encode_qoa(&clip).unwrap();
    let decoded = crate::decode("a.qoa", &file).unwrap();
    let file: Arc<[u8]> = file.into();
    let stream = CodedStream::open("a.qoa", file, 12_000, None).unwrap();
    let mut coded = Source::Coded(Box::new(stream));
    let mut held = Source::Clip {
        clip: Arc::new(decoded),
        pos: 0,
    };
    for n in 0..12_001 {
        let frames = (
            coded.next_frame(false).unwrap(),
            held.next_frame(false).unwrap(),
        );
        assert_eq!(frames.0, frames.1, "frame {n}");
    }
}

#[test]
fn a_damaged_coded_stream_is_an_error_and_never_a_panic() {
    let file = encode_qoa(&clip(6_000)).unwrap();
    let cut: Arc<[u8]> = file[..file.len() - 100].into();
    let stream = CodedStream::open("a.qoa", cut, 6_000, None).unwrap();
    let mut source = Source::Coded(Box::new(stream));
    let mut failed = 0;
    for _ in 0..7_000 {
        match source.next_frame(true) {
            Ok(_) => {}
            Err(error) => {
                assert_eq!(error.code().to_string(), "ATL-AUDIO-0009");
                failed += 1;
                break;
            }
        }
    }
    assert_eq!(failed, 1);
    for points in [[3, 3], [0, 6_001]] {
        let bytes: Arc<[u8]> = file.clone().into();
        let error = CodedStream::open("a.qoa", bytes, 6_000, Some(points)).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-AUDIO-0003");
    }
    // A file with fewer frames than it was said to have ends, and a loop it has not stops.
    let short: Arc<[u8]> = encode_wav16(&clip(20)).into();
    let stream = CodedStream::open("a.wav", short, 100, Some([50, 80])).unwrap();
    let mut source = Source::Coded(Box::new(stream));
    assert_eq!(next(&mut source, 21, true).last(), Some(&None));
    assert!(source.skip(60, true));
    assert_eq!(next(&mut source, 1, true), [None]);
}

/// A clip with loop points keeps its rate: the voice resamples it, so the joint is the loop's.
#[test]
fn a_loop_at_another_rate_is_not_resampled_whole() {
    let mut at_rate = AtRate::new();
    let plain = Arc::new(clip(400));
    let looped = Arc::new(clip(400).with_loop([100, 300]).unwrap());
    let rate = |at_rate: &mut AtRate, clip: &Arc<Clip>, looping| {
        source_at(at_rate, Sound::Clip(Arc::clone(clip)), 44_100, looping).rate()
    };
    assert_eq!(rate(&mut at_rate, &plain, true), 44_100);
    assert_eq!(rate(&mut at_rate, &looped, false), 44_100);
    assert_eq!(rate(&mut at_rate, &looped, true), 48_000);
    assert_eq!(at_rate.count, 2);
}

/// The three sources agree after any reads and skips.
#[test]
fn sources_agree_on_reads_and_skips() {
    let mut state = 1_u64;
    let mut draw = |below: u64| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state % below
    };
    for case in 0..200 {
        let frames = 2 + draw(198);
        let end = 1 + draw(frames);
        let points = (case % 4 != 0).then(|| [draw(end), end]);
        let steps: Vec<_> = (0..8).map(|_| (draw(300), draw(40) as usize)).collect();
        let clip = clip(frames as usize);
        let heard = sources(&clip, points)
            .into_iter()
            .map(|(name, mut source)| {
                let mut all = Vec::new();
                for &(skip, read) in &steps {
                    assert!(source.skip(skip, true), "{name}");
                    all.extend(next(&mut source, read, true));
                }
                all
            });
        let heard: Vec<_> = heard.collect();
        assert!(heard[0].iter().all(Option::is_some));
        assert_eq!(heard[0], heard[1], "{frames} {points:?} {steps:?}");
        assert_eq!(heard[0], heard[2], "{frames} {points:?} {steps:?}");
    }
}
