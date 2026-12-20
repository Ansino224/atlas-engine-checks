//! Animation cost on one core: 100 characters of 60 bones, each with a clip of linear
//! translation, rotation and scale tracks of 31 keys (one second at 30 keys a second), played
//! at a 60 Hz tick from a different start time per character. `sample` is the sampling part of
//! the design budget (100 characters by 60 bones under 1.0 ms); `evaluate` adds local to model
//! and the skinning palette. `blend3` is the whole design budget (100 characters by 60 bones by
//! a three-clip blend under 1.0 ms): three samples per character at different times, the
//! three-layer blend and an additive layer masked to the upper half of the chain; `blend3_only`
//! is the blend and the additive layer alone on poses already sampled. `two_bone_100_by_2` is
//! two-bone IK (IK-1) on both legs of 100 mannequin-like skeletons, the targets moving each tick.

use atlas_anim::{
    add_delta, blend, delta_pose, local_to_model, skinning_palette, two_bone, BoneDesc, BoneMask,
    BoneTransform, Channel, Clip, Cursor, Interpolation, Layer, Matrix, Pole, Pose, Skeleton, Tip,
    TrackDesc, TwoBone, TwoBoneGoal, IDENTITY_MATRIX,
};

const CHARACTERS: usize = 100; // fixed: the budget's character count
const BONES: usize = 60; // fixed: the budget's bones per character
const KEYS: u16 = 31; // fixed: one second at 30 keys a second
const TICK: f32 = 1.0 / 60.0; // fixed: the 60 Hz tick

fn main() {
    divan::main();
}

fn wave(i: usize, key: u16, phase: f32) -> f32 {
    let x = f32::from(key) * 0.37 + phase + i as f32 * 0.11;
    // A cheap bounded wiggle without trigonometry.
    let f = x - x.floor();
    f * (1.0 - f) * 4.0 - 0.5
}

fn character() -> Option<(Skeleton, Clip)> {
    let bones: Vec<BoneDesc> = (0..BONES)
        .map(|i| BoneDesc {
            name: format!("bone{i}"),
            parent: i.checked_sub(1),
            rest: BoneTransform {
                translation: [0.0, 0.1, 0.0],
                ..BoneTransform::IDENTITY
            },
            inverse_bind: IDENTITY_MATRIX,
        })
        .collect();
    let skeleton = Skeleton::new(&bones).ok()?;
    let times: Vec<f32> = (0..KEYS).map(|k| f32::from(k) / 30.0).collect();
    let mut tracks = Vec::new();
    for bone in 0..BONES {
        let mut moves = Vec::new();
        let mut turns = Vec::new();
        let mut sizes = Vec::new();
        for key in 0..KEYS {
            moves.extend([wave(bone, key, 0.0), 0.1, wave(bone, key, 0.3)]);
            let (qx, qy) = (wave(bone, key, 0.5) * 0.4, wave(bone, key, 0.9) * 0.4);
            turns.extend([qx, qy, 0.0, (1.0 - qx * qx - qy * qy).sqrt()]);
            let size = 1.0 + wave(bone, key, 0.2) * 0.1;
            sizes.extend([size, size, size]);
        }
        for (channel, values) in [
            (Channel::Translation, moves),
            (Channel::Rotation, turns),
            (Channel::Scale, sizes),
        ] {
            tracks.push(TrackDesc {
                bone,
                channel,
                interpolation: Interpolation::Linear,
                times: times.clone(),
                values,
            });
        }
    }
    let clip = Clip::new(&skeleton, tracks).ok()?;
    Some((skeleton, clip))
}

struct Crowd {
    skeleton: Skeleton,
    clip: Clip,
    cursors: Vec<Cursor>,
    poses: Vec<Pose>,
    model: Vec<Matrix>,
    palette: Vec<Matrix>,
    tick: u32,
}

fn crowd() -> Option<Crowd> {
    let (skeleton, clip) = character()?;
    Some(Crowd {
        cursors: vec![Cursor::new(); CHARACTERS],
        poses: vec![Pose::new(skeleton.len()); CHARACTERS],
        model: Vec::with_capacity(BONES),
        palette: Vec::with_capacity(BONES),
        skeleton,
        clip,
        tick: 0,
    })
}

impl Crowd {
    fn time(&self, character: usize) -> f32 {
        let t = (self.tick as f32) * TICK + character as f32 * 0.013;
        t - (t / self.clip.duration()).floor() * self.clip.duration()
    }

    fn sample(&mut self) -> usize {
        self.tick = self.tick.wrapping_add(1);
        let mut failed = 0;
        for c in 0..CHARACTERS {
            let time = self.time(c);
            if self.cursors[c]
                .sample(&self.clip, time, &mut self.poses[c])
                .is_err()
            {
                failed += 1;
            }
        }
        failed
    }

    fn evaluate(&mut self) -> usize {
        let mut failed = self.sample();
        for pose in &self.poses {
            if local_to_model(&self.skeleton, pose, &mut self.model).is_err()
                || skinning_palette(&self.skeleton, &self.model, &mut self.palette).is_err()
            {
                failed += 1;
            }
        }
        failed
    }
}

#[divan::bench]
fn sample_100_by_60(bencher: divan::Bencher<'_, '_>) {
    let Some(mut crowd) = crowd() else {
        return;
    };
    bencher.bench_local(|| divan::black_box(crowd.sample()));
}

#[divan::bench]
fn evaluate_100_by_60(bencher: divan::Bencher<'_, '_>) {
    let Some(mut crowd) = crowd() else {
        return;
    };
    bencher.bench_local(|| divan::black_box(crowd.evaluate()));
}

const LAYERS: usize = 3; // fixed: the budget's three-clip blend
const WEIGHTS: [f32; LAYERS] = [0.5, 0.3, 0.2]; // fixed: a fixed mix, the cost does not depend on it

/// Each character samples the clip at three times (three cursors), blends the three poses and
/// adds a delta masked to the upper half of the chain.
struct Mixer {
    crowd: Crowd,
    cursors: Vec<[Cursor; LAYERS]>,
    inputs: Vec<[Pose; LAYERS]>,
    mask: BoneMask,
    delta: Pose,
}

fn mixer() -> Option<Mixer> {
    let crowd = crowd()?;
    let bones = crowd.skeleton.len();
    let mask = BoneMask::branch(&crowd.skeleton, bones / 2).ok()?;
    let mut lifted = crowd.skeleton.rest_pose().clone();
    for bone in 0..bones {
        lifted.set_bone(
            bone,
            BoneTransform {
                translation: [0.0, 0.2, 0.0],
                ..BoneTransform::IDENTITY
            },
        );
    }
    let mut delta = Pose::new(bones);
    delta_pose(crowd.skeleton.rest_pose(), &lifted, &mut delta).ok()?;
    let pose = Pose::new(bones);
    Some(Mixer {
        cursors: vec![[Cursor::new(), Cursor::new(), Cursor::new()]; CHARACTERS],
        inputs: vec![[pose.clone(), pose.clone(), pose]; CHARACTERS],
        crowd,
        mask,
        delta,
    })
}

impl Mixer {
    fn sample(&mut self) -> usize {
        self.crowd.tick = self.crowd.tick.wrapping_add(1);
        let mut failed = 0;
        for c in 0..CHARACTERS {
            for layer in 0..LAYERS {
                let time = self.crowd.time(c) * (1.0 + layer as f32 * 0.25);
                let time =
                    time - (time / self.crowd.clip.duration()).floor() * self.crowd.clip.duration();
                if self.cursors[c][layer]
                    .sample(&self.crowd.clip, time, &mut self.inputs[c][layer])
                    .is_err()
                {
                    failed += 1;
                }
            }
        }
        failed
    }

    fn blend(&mut self) -> usize {
        let mut failed = 0;
        for c in 0..CHARACTERS {
            let [a, b, d] = &self.inputs[c];
            let layers = [
                Layer {
                    pose: a,
                    weight: WEIGHTS[0],
                    mask: None,
                },
                Layer {
                    pose: b,
                    weight: WEIGHTS[1],
                    mask: None,
                },
                Layer {
                    pose: d,
                    weight: WEIGHTS[2],
                    mask: None,
                },
            ];
            let out = &mut self.crowd.poses[c];
            if blend(&self.crowd.skeleton, &layers, out).is_err()
                || add_delta(out, &self.delta, 0.5, Some(&self.mask)).is_err()
            {
                failed += 1;
            }
        }
        failed
    }
}

#[divan::bench]
fn blend3_100_by_60(bencher: divan::Bencher<'_, '_>) {
    let Some(mut mixer) = mixer() else {
        return;
    };
    bencher.bench_local(|| divan::black_box(mixer.sample() + mixer.blend()));
}

#[divan::bench]
fn blend3_only_100_by_60(bencher: divan::Bencher<'_, '_>) {
    let Some(mut mixer) = mixer() else {
        return;
    };
    mixer.sample();
    bencher.bench_local(|| divan::black_box(mixer.blend()));
}

/// A hips bone, a spine and two legs of 0.45 m bones with a virtual tip, as the sample mannequin.
fn legs() -> Option<(Skeleton, [TwoBone; 2])> {
    let bone = |name: &str, parent: Option<usize>, translation: [f32; 3]| BoneDesc {
        name: name.to_owned(),
        parent,
        rest: BoneTransform {
            translation,
            ..BoneTransform::IDENTITY
        },
        inverse_bind: IDENTITY_MATRIX,
    };
    let skeleton = Skeleton::new(&[
        bone("hips", None, [0.0, 0.95, 0.0]),
        bone("spine", Some(0), [0.0, 0.1, 0.0]),
        bone("upper_l", Some(0), [0.1, -0.05, 0.0]),
        bone("lower_l", Some(2), [0.0, -0.45, 0.0]),
        bone("upper_r", Some(0), [-0.1, -0.05, 0.0]),
        bone("lower_r", Some(4), [0.0, -0.45, 0.0]),
    ])
    .ok()?;
    let tip = Tip::Offset([0.0, -0.45, 0.0]);
    Some((skeleton, [TwoBone::new(2, 3, tip), TwoBone::new(4, 5, tip)]))
}

#[divan::bench]
fn two_bone_100_by_2(bencher: divan::Bencher<'_, '_>) {
    let Some((skeleton, chains)) = legs() else {
        return;
    };
    let mut poses = vec![skeleton.rest_pose().clone(); CHARACTERS];
    let mut tick = 0_u32;
    bencher.bench_local(|| {
        tick = tick.wrapping_add(1);
        let mut failed = 0_usize;
        for (c, pose) in poses.iter_mut().enumerate() {
            let lift = wave(c, (tick % 31) as u16, 0.0) * 0.2;
            for (side, chain) in chains.iter().enumerate() {
                let x = if side == 0 { 0.1 } else { -0.1 };
                let goal = TwoBoneGoal {
                    target: [x, 0.2 + lift, 0.1 + lift * 0.5],
                    tip_rotation: None,
                    pole: Pole::Direction([0.0, 0.0, 1.0]),
                    weight: 1.0,
                };
                if two_bone(&skeleton, chain, &goal, pose).is_err() {
                    failed += 1;
                }
            }
        }
        divan::black_box(failed)
    });
}
