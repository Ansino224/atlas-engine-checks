//! Sampling a clip: key values, step and cubic keys, the cursor, and random clips against a slow
//! `f64` reference.

#![expect(
    clippy::unwrap_used,
    clippy::float_cmp,
    clippy::needless_range_loop,
    clippy::many_single_char_names,
    reason = "a test unwraps its own data, compares exact key values and writes the formulas as \
              the glTF specification does"
)]

use atlas_anim::{
    sample, BoneDesc, BoneTransform, Channel, Clip, Cursor, Interpolation, Pose, Skeleton,
    TrackDesc, IDENTITY_MATRIX,
};
use proptest::prelude::*;

fn skeleton(bones: usize) -> Skeleton {
    let descs: Vec<BoneDesc> = (0..bones)
        .map(|i| BoneDesc {
            name: format!("b{i}"),
            parent: i.checked_sub(1),
            rest: BoneTransform {
                translation: [0.5, 0.25, 0.0],
                rotation: [0.0, 0.0, 0.0, 1.0],
                scale: [1.0, 1.0, 1.0],
            },
            inverse_bind: IDENTITY_MATRIX,
        })
        .collect();
    Skeleton::new(&descs).unwrap()
}

fn track(
    bone: usize,
    channel: Channel,
    interpolation: Interpolation,
    keys: &[(f32, &[f32])],
) -> TrackDesc {
    TrackDesc {
        bone,
        channel,
        interpolation,
        times: keys.iter().map(|k| k.0).collect(),
        values: keys.iter().flat_map(|k| k.1.iter().copied()).collect(),
    }
}

fn code(error: &atlas_core::AtlasError) -> String {
    error.code().to_string()
}

/// The channel's value of `bone` in `pose`.
fn read(pose: &Pose, bone: usize, channel: Channel) -> Vec<f32> {
    match channel {
        Channel::Translation => pose.translations()[bone].to_vec(),
        Channel::Rotation => pose.rotations()[bone].to_vec(),
        Channel::Scale => pose.scales()[bone].to_vec(),
    }
}

/// The slow reference: a linear search for the keys and the formulas in `f64`.
fn reference(track: &TrackDesc, time: f32) -> Vec<f64> {
    let width = track.channel.width();
    let groups = track.interpolation.groups();
    let value = |key: usize, group: usize| -> Vec<f64> {
        (0..width)
            .map(|i| f64::from(track.values[(key * groups + group) * width + i]))
            .collect()
    };
    let middle = groups / 2;
    let rotation = track.channel == Channel::Rotation;
    let normalised = |v: Vec<f64>| -> Vec<f64> {
        if !rotation {
            return v;
        }
        let norm = v.iter().map(|x| x * x).sum::<f64>().sqrt();
        v.iter().map(|x| x / norm).collect()
    };
    let t = f64::from(time);
    let times: Vec<f64> = track.times.iter().map(|&x| f64::from(x)).collect();
    let last = times.len() - 1;
    if t <= times[0] {
        return value(0, middle);
    }
    if t >= times[last] {
        return value(last, middle);
    }
    let mut k = 0;
    while times[k + 1] <= t {
        k += 1;
    }
    let dt = times[k + 1] - times[k];
    let s = (t - times[k]) / dt;
    match track.interpolation {
        Interpolation::Step => value(k, 0),
        Interpolation::Linear => {
            let a = value(k, 0);
            let mut b = value(k + 1, 0);
            if rotation && a.iter().zip(&b).map(|(x, y)| x * y).sum::<f64>() < 0.0 {
                b = b.iter().map(|x| -x).collect();
            }
            normalised(a.iter().zip(&b).map(|(x, y)| x + (y - x) * s).collect())
        }
        Interpolation::CubicSpline => {
            let (v0, out0) = (value(k, 1), value(k, 2));
            let (in1, v1) = (value(k + 1, 0), value(k + 1, 1));
            let (s2, s3) = (s * s, s * s * s);
            let h00 = 2.0 * s3 - 3.0 * s2 + 1.0;
            let h10 = s3 - 2.0 * s2 + s;
            let h01 = -2.0 * s3 + 3.0 * s2;
            let h11 = s3 - s2;
            normalised(
                (0..width)
                    .map(|i| h00 * v0[i] + h10 * dt * out0[i] + h01 * v1[i] + h11 * dt * in1[i])
                    .collect(),
            )
        }
    }
}

/// A small deterministic generator for random clips.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 33
    }

    /// A float in `[low, high)`.
    fn range(&mut self, low: f32, high: f32) -> f32 {
        let unit = self.next() as f64 / f64::from(1_u32 << 31);
        (f64::from(low) + (f64::from(high) - f64::from(low)) * unit) as f32
    }

    fn below(&mut self, n: u64) -> usize {
        usize::try_from(self.next() % n).unwrap_or(0)
    }

    fn rotation(&mut self, near: Option<[f32; 4]>) -> [f32; 4] {
        loop {
            let q = [
                self.range(-1.0, 1.0),
                self.range(-1.0, 1.0),
                self.range(-1.0, 1.0),
                self.range(-1.0, 1.0),
            ];
            let norm = q.iter().map(|x| x * x).sum::<f32>().sqrt();
            if norm < 0.2 {
                continue;
            }
            let mut q = q.map(|x| x / norm);
            if near.is_some_and(|n| n.iter().zip(&q).map(|(a, b)| a * b).sum::<f32>() < 0.0) {
                q = q.map(|x| -x);
            }
            return q;
        }
    }
}

/// A random clip on three bones: every bone and channel may get a track of any interpolation.
fn random_tracks(seed: u64) -> Vec<TrackDesc> {
    let mut rng = Rng(seed);
    let mut tracks = Vec::new();
    for bone in 0..3 {
        for channel in [Channel::Translation, Channel::Rotation, Channel::Scale] {
            if rng.below(4) == 0 {
                continue;
            }
            let interpolation = [
                Interpolation::Step,
                Interpolation::Linear,
                Interpolation::CubicSpline,
            ][rng.below(3)];
            let keys = 1 + rng.below(7);
            let mut time = rng.range(0.0, 0.5);
            let mut times = Vec::new();
            let mut values = Vec::new();
            let mut previous = None;
            for _ in 0..keys {
                times.push(time);
                time += rng.range(0.01, 1.0);
                let value: Vec<f32> = if channel == Channel::Rotation {
                    let q = rng.rotation(previous);
                    previous = Some(q);
                    q.to_vec()
                } else {
                    (0..3).map(|_| rng.range(-4.0, 4.0)).collect()
                };
                if interpolation == Interpolation::CubicSpline {
                    values.extend((0..channel.width()).map(|_| rng.range(-0.5, 0.5)));
                    values.extend(&value);
                    values.extend((0..channel.width()).map(|_| rng.range(-0.5, 0.5)));
                } else {
                    values.extend(&value);
                }
            }
            tracks.push(TrackDesc {
                bone,
                channel,
                interpolation,
                times,
                values,
            });
        }
    }
    tracks
}

#[test]
fn sample_at_a_key_equals_the_key_value() {
    let skeleton = skeleton(2);
    let q0: &[f32] = &[0.0, 0.0, 0.0, 1.0];
    // A key a few units in the last place off length one: at its time the key comes back as
    // it is, not renormalised.
    let q1: &[f32] = &[0.0, 0.6, 0.0, 0.800_001];
    let q2: &[f32] = &[0.28, 0.0, 0.0, 0.96];
    let tracks = vec![
        track(
            0,
            Channel::Translation,
            Interpolation::Linear,
            &[
                (0.0, &[1.0, 2.0, 3.0]),
                (0.4, &[0.1, 0.2, 0.3]),
                (1.3, &[-7.0, 0.5, 9.25]),
            ],
        ),
        track(
            1,
            Channel::Rotation,
            Interpolation::Linear,
            &[(0.0, q0), (0.4, q1), (1.3, q2)],
        ),
    ];
    let clip = Clip::new(&skeleton, tracks.clone()).unwrap();
    assert!((clip.duration() - 1.3).abs() < f32::EPSILON);
    let mut pose = Pose::new(2);
    for (key, &time) in tracks[0].times.iter().enumerate() {
        sample(&clip, time, &mut pose).unwrap();
        assert_eq!(
            pose.translations()[0].to_vec(),
            tracks[0].values[key * 3..key * 3 + 3]
        );
        assert_eq!(
            pose.rotations()[1].to_vec(),
            tracks[1].values[key * 4..key * 4 + 4]
        );
        // The channels without a track keep the rest pose.
        assert_eq!(pose.translations()[1], [0.5, 0.25, 0.0]);
        assert_eq!(pose.scales()[0], [1.0, 1.0, 1.0]);
    }
    sample(&clip, 0.2, &mut pose).unwrap();
    for (axis, want) in [0.55_f32, 1.1, 1.65].iter().enumerate() {
        assert!((pose.translations()[0][axis] - want).abs() < 1e-6);
    }
    sample(&clip, -5.0, &mut pose).unwrap();
    assert_eq!(pose.translations()[0], [1.0, 2.0, 3.0]);
    sample(&clip, 50.0, &mut pose).unwrap();
    assert_eq!(pose.translations()[0], [-7.0, 0.5, 9.25]);
}

#[test]
fn step_interpolation_holds_the_value() {
    let skeleton = skeleton(1);
    let keys: &[(f32, &[f32])] = &[
        (0.0, &[1.0, 1.0, 1.0]),
        (1.0, &[2.0, 3.0, 4.0]),
        (2.0, &[5.0, 5.0, 5.0]),
    ];
    let clip = Clip::new(
        &skeleton,
        vec![track(0, Channel::Scale, Interpolation::Step, keys)],
    )
    .unwrap();
    let mut pose = Pose::new(1);
    for (time, want) in [
        (0.0, [1.0, 1.0, 1.0]),
        (0.999, [1.0, 1.0, 1.0]),
        (1.0, [2.0, 3.0, 4.0]),
        (1.5, [2.0, 3.0, 4.0]),
        (1.999_9, [2.0, 3.0, 4.0]),
        (2.0, [5.0, 5.0, 5.0]),
        (9.0, [5.0, 5.0, 5.0]),
    ] {
        sample(&clip, time, &mut pose).unwrap();
        assert_eq!(pose.scales()[0], want, "at {time}");
    }
}

#[test]
fn cubic_spline_matches_reference() {
    let skeleton = skeleton(1);
    // Keys at 0 and 2: values 0 and 1 on x, out-tangent 1 at the first key, in-tangent 0 at the
    // second. At t = 1 (s = 0.5): 0.125 * 2 * 1 + 0.5 * 1 = 0.75.
    let keys: &[(f32, &[f32])] = &[
        (0.0, &[9.0, 9.0, 9.0, 0.0, 2.0, -1.0, 1.0, 0.0, 0.5]),
        (2.0, &[0.0, 0.25, 0.0, 1.0, 2.0, 3.0, 9.0, 9.0, 9.0]),
    ];
    let desc = track(0, Channel::Translation, Interpolation::CubicSpline, keys);
    let clip = Clip::new(&skeleton, vec![desc.clone()]).unwrap();
    let mut pose = Pose::new(1);
    sample(&clip, 1.0, &mut pose).unwrap();
    assert!(
        (pose.translations()[0][0] - 0.75).abs() < 1e-6,
        "{:?}",
        pose.translations()
    );
    for step in 0..=40_u8 {
        let time = f32::from(step) * 0.055;
        sample(&clip, time, &mut pose).unwrap();
        let want = reference(&desc, time);
        for axis in 0..3 {
            let got = f64::from(pose.translations()[0][axis]);
            assert!(
                (got - want[axis]).abs() < 1e-6,
                "at {time}: {got} != {}",
                want[axis]
            );
        }
    }
    sample(&clip, 0.0, &mut pose).unwrap();
    assert_eq!(pose.translations()[0], [0.0, 2.0, -1.0]);
    sample(&clip, 2.0, &mut pose).unwrap();
    assert_eq!(pose.translations()[0], [1.0, 2.0, 3.0]);
}

#[test]
fn cursor_seek_forward_and_backward_equals_fresh_sample() {
    for seed in 0..40 {
        let tracks = random_tracks(seed);
        let clip = Clip::new(&skeleton(3), tracks).unwrap();
        let mut times: Vec<f32> = (0..400_u16).map(|i| f32::from(i) * 0.013 - 0.2).collect();
        times.extend((0..400_u16).rev().map(|i| f32::from(i) * 0.017 - 0.3));
        let mut rng = Rng(seed ^ 0x5eed);
        times.extend((0..200).map(|_| rng.range(-1.0, 7.0)));
        let (mut fresh, mut kept) = (Pose::new(3), Pose::new(3));
        let mut cursor = Cursor::new();
        for &time in &times {
            sample(&clip, time, &mut fresh).unwrap();
            cursor.sample(&clip, time, &mut kept).unwrap();
            assert_eq!(fresh, kept, "seed {seed} at {time}");
        }
    }
}

#[test]
fn clip_refuses_bad_tracks_with_coded_errors() {
    let skeleton = skeleton(2);
    let ok: &[(f32, &[f32])] = &[(0.0, &[0.0; 3]), (1.0, &[1.0; 3])];
    let bad_times: &[(f32, &[f32])] = &[(0.0, &[0.0; 3]), (0.0, &[1.0; 3])];
    let backwards: &[(f32, &[f32])] = &[(1.0, &[0.0; 3]), (0.5, &[1.0; 3])];
    let nan_time: &[(f32, &[f32])] = &[(f32::NAN, &[0.0; 3])];
    let nan_value: &[(f32, &[f32])] = &[(0.0, &[f32::INFINITY, 0.0, 0.0])];
    let short: &[(f32, &[f32])] = &[(0.0, &[0.0; 2])];
    let lin = Interpolation::Linear;
    let t = Channel::Translation;
    let cases = [
        (vec![track(2, t, lin, ok)], "ATL-ANIM-0002"),
        (vec![track(0, t, lin, &[])], "ATL-ANIM-0003"),
        (vec![track(0, t, lin, bad_times)], "ATL-ANIM-0003"),
        (vec![track(0, t, lin, backwards)], "ATL-ANIM-0003"),
        (vec![track(0, t, lin, nan_time)], "ATL-ANIM-0003"),
        (vec![track(0, t, lin, nan_value)], "ATL-ANIM-0003"),
        (vec![track(0, t, lin, short)], "ATL-ANIM-0003"),
        (
            vec![track(0, t, Interpolation::CubicSpline, ok)],
            "ATL-ANIM-0003",
        ),
        (
            vec![track(1, t, lin, ok), track(1, t, Interpolation::Step, ok)],
            "ATL-ANIM-0003",
        ),
    ];
    for (tracks, want) in cases {
        let error = Clip::new(&skeleton, tracks.clone()).unwrap_err();
        assert_eq!(code(&error), want, "{tracks:?}");
    }
    let two = vec![track(1, t, lin, ok), track(1, Channel::Scale, lin, ok)];
    assert_eq!(Clip::new(&skeleton, two).unwrap().track_count(), 2);
}

#[test]
fn sample_refuses_a_wrong_pose_or_time() {
    let clip = Clip::new(&skeleton(2), Vec::new()).unwrap();
    assert_eq!(clip.duration(), 0.0);
    let mut small = Pose::new(1);
    assert_eq!(
        code(&sample(&clip, 0.0, &mut small).unwrap_err()),
        "ATL-ANIM-0004"
    );
    let mut pose = Pose::new(2);
    for time in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert_eq!(
            code(&sample(&clip, time, &mut pose).unwrap_err()),
            "ATL-ANIM-0005"
        );
        let error = Cursor::new().sample(&clip, time, &mut pose).unwrap_err();
        assert_eq!(code(&error), "ATL-ANIM-0005");
    }
    sample(&clip, 0.3, &mut pose).unwrap();
    assert_eq!(pose.translations()[1], [0.5, 0.25, 0.0]);
}

proptest! {
    #[test]
    fn sample_matches_slow_reference_within_1e5(seed in any::<u64>(), time in -1.0_f32..8.0) {
        let tracks = random_tracks(seed);
        let clip = Clip::new(&skeleton(3), tracks.clone()).unwrap();
        let mut pose = Pose::new(3);
        sample(&clip, time, &mut pose).unwrap();
        for desc in &tracks {
            let got = read(&pose, desc.bone, desc.channel);
            let want = reference(desc, time);
            for (g, w) in got.iter().zip(&want) {
                prop_assert!((f64::from(*g) - w).abs() < 1e-5, "{desc:?} at {time}: {got:?} != {want:?}");
            }
        }
    }

    #[test]
    fn rotation_norm_stays_one(seed in any::<u64>(), time in -1.0_f32..8.0) {
        let clip = Clip::new(&skeleton(3), random_tracks(seed)).unwrap();
        let mut pose = Pose::new(3);
        Cursor::new().sample(&clip, time, &mut pose).unwrap();
        for q in pose.rotations() {
            let norm = q.iter().map(|x| x * x).sum::<f32>().sqrt();
            prop_assert!((norm - 1.0).abs() < 1e-5, "{q:?}");
        }
    }
}
