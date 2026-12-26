//! Sampling: a clip at a time into a pose.
//!
//! A track at time `t` gives the value of key `k`, where `k` is the last key at or before `t`
//! (the first key before the first time, the last key after the last time): exactly the key's
//! value when `t` is at or outside the key, otherwise the step, linear or cubic value between
//! `k` and `k + 1`. Rotations take the shortest arc and are normalised (no trigonometry).

use atlas_core::{err, Result};

use crate::clip::{Channel, Clip, Interpolation, Track};
use crate::errors::{BAD_TIME, POSE_SIZE};
use crate::pose::{BoneTransform, Pose};

/// The key each track was last sampled at, kept between calls so playback finds the next key
/// without a search. A cursor only holds hints: any cursor gives the same pose as [`sample`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cursor {
    keys: Vec<usize>,
}

impl Cursor {
    /// An empty cursor; it grows to the clip's track count on its first use.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The tracks the cursor holds hints for without growing.
    pub(crate) fn capacity(&self) -> usize {
        self.keys.capacity()
    }

    /// Grows the cursor to `clip`'s tracks now, so its first sample does not allocate.
    pub(crate) fn prepare(&mut self, clip: &Clip) {
        self.keys.resize(clip.track_count(), 0);
    }

    /// Samples `clip` at `time` (seconds, clamped to each track's keys) into `pose`.
    ///
    /// # Errors
    /// `ATL-ANIM-0004` when `pose` is not the size of the clip's skeleton, `ATL-ANIM-0005` for a
    /// time that is not finite.
    pub fn sample(&mut self, clip: &Clip, time: f32, pose: &mut Pose) -> Result<()> {
        check(clip, time, pose)?;
        self.keys.resize(clip.track_count(), 0);
        for (track, hint) in clip.tracks().iter().zip(&mut self.keys) {
            *hint = locate_from(&track.times, time, *hint);
            write(track, *hint, time, pose);
        }
        Ok(())
    }
}

/// Samples `clip` at `time` into `pose`, searching each track's keys from scratch.
///
/// # Errors
/// As [`Cursor::sample`].
pub fn sample(clip: &Clip, time: f32, pose: &mut Pose) -> Result<()> {
    check(clip, time, pose)?;
    for track in clip.tracks() {
        write(track, locate(&track.times, time), time, pose);
    }
    Ok(())
}

/// The translation and rotation of the first bone of `clip` at `time`, as [`sample`] gives them
/// (its scale is left at one), without the other bones.
pub(crate) fn root_of(clip: &Clip, time: f32) -> BoneTransform {
    let mut root = BoneTransform {
        scale: BoneTransform::IDENTITY.scale,
        ..clip.rest().bone(0).unwrap_or(BoneTransform::IDENTITY)
    };
    for track in clip.tracks().iter().filter(|t| t.bone == 0) {
        let k = locate(&track.times, time);
        match track.channel {
            Channel::Translation => root.translation = value(track, k, time, false),
            Channel::Rotation => root.rotation = value(track, k, time, true),
            Channel::Scale => {}
        }
    }
    root
}

/// Checks the arguments and resets `pose` to the rest pose of the bones without tracks.
fn check(clip: &Clip, time: f32, pose: &mut Pose) -> Result<()> {
    if !time.is_finite() {
        return Err(err!(BAD_TIME, time = time));
    }
    if pose.len() != clip.bone_count() {
        return Err(err!(
            POSE_SIZE,
            got = pose.len(),
            expected = clip.bone_count()
        ));
    }
    pose.copy_from(clip.rest());
    Ok(())
}

/// The last key at or before `time`, or 0 before the first key.
fn locate(times: &[f32], time: f32) -> usize {
    times.partition_point(|&t| t <= time).saturating_sub(1)
}

/// As [`locate`], trying the key of the last call and its neighbours first.
fn locate_from(times: &[f32], time: f32, hint: usize) -> usize {
    let last = times.len().saturating_sub(1);
    let k = hint.min(last);
    let at_or_after = |key: usize| times.get(key).is_some_and(|&t| t <= time);
    let before = |key: usize| times.get(key).is_none_or(|&t| time < t);
    if at_or_after(k) {
        if before(k + 1) {
            return k;
        }
        if before(k + 2) {
            return k + 1;
        }
    } else if k > 0 && at_or_after(k - 1) {
        return k - 1;
    }
    locate(times, time)
}

/// Samples `track` between key `k` and the next one into its bone of `pose`.
fn write(track: &Track, k: usize, time: f32, pose: &mut Pose) {
    let bone = track.bone;
    match track.channel {
        Channel::Translation => {
            if let Some(slot) = pose.translations_mut().get_mut(bone) {
                *slot = value(track, k, time, false);
            }
        }
        Channel::Rotation => {
            if let Some(slot) = pose.rotations_mut().get_mut(bone) {
                *slot = value(track, k, time, true);
            }
        }
        Channel::Scale => {
            if let Some(slot) = pose.scales_mut().get_mut(bone) {
                *slot = value(track, k, time, false);
            }
        }
    }
}

/// The `N` values of `group` of key `key` (zeros past the end, which a checked track never
/// reaches).
fn key<const N: usize>(track: &Track, key: usize, group: usize) -> [f32; N] {
    let start = (key * track.interpolation.groups() + group) * N;
    let mut out = [0.0; N];
    if let Some(values) = track.values.get(start..start + N) {
        out.copy_from_slice(values);
    }
    out
}

/// The track's value at `time`, where `k` is the last key at or before it.
fn value<const N: usize>(track: &Track, k: usize, time: f32, rotation: bool) -> [f32; N] {
    let middle = track.interpolation.groups() / 2;
    let (Some(&t0), Some(&t1)) = (track.times.get(k), track.times.get(k + 1)) else {
        return key(track, k, middle);
    };
    if time <= t0 {
        return key(track, k, middle);
    }
    let dt = t1 - t0;
    let s = (time - t0) / dt;
    match track.interpolation {
        Interpolation::Step => key(track, k, 0),
        Interpolation::Linear => {
            let a: [f32; N] = key(track, k, 0);
            let mut b: [f32; N] = key(track, k + 1, 0);
            if rotation && dot(&a, &b) < 0.0 {
                b = b.map(|v| -v);
            }
            let mut out = [0.0; N];
            for i in 0..N {
                out[i] = a[i] + (b[i] - a[i]) * s;
            }
            finish(out, rotation)
        }
        Interpolation::CubicSpline => {
            let v0: [f32; N] = key(track, k, 1);
            let out0: [f32; N] = key(track, k, 2);
            let in1: [f32; N] = key(track, k + 1, 0);
            let v1: [f32; N] = key(track, k + 1, 1);
            let (s2, s3) = (s * s, s * s * s);
            let h00 = 2.0 * s3 - 3.0 * s2 + 1.0;
            let h10 = (s3 - 2.0 * s2 + s) * dt;
            let h01 = -2.0 * s3 + 3.0 * s2;
            let h11 = (s3 - s2) * dt;
            let mut out = [0.0; N];
            for i in 0..N {
                out[i] = h00 * v0[i] + h10 * out0[i] + h01 * v1[i] + h11 * in1[i];
            }
            finish(out, rotation)
        }
    }
}

fn dot<const N: usize>(a: &[f32; N], b: &[f32; N]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

/// Normalises a rotation (the identity when it has no length); other values pass through.
fn finish<const N: usize>(mut out: [f32; N], rotation: bool) -> [f32; N] {
    if !rotation {
        return out;
    }
    let length = dot(&out, &out).sqrt();
    if length > 0.0 {
        for v in &mut out {
            *v /= length;
        }
    } else {
        out = [0.0; N];
        if let Some(w) = out.last_mut() {
            *w = 1.0;
        }
    }
    out
}
