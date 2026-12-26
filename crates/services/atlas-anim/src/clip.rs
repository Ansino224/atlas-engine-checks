//! Clips: tracks of keys that move one bone's translation, rotation or scale, checked once when
//! the clip is built against its skeleton so sampling never fails on the data.

use atlas_core::{err, Result};

use crate::errors::{TRACK_BONE, TRACK_KEYS};
use crate::pose::Pose;
use crate::skeleton::Skeleton;

/// What a track moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Channel {
    /// The bone's translation (three values per key).
    Translation,
    /// The bone's rotation (four values per key: x, y, z, w).
    Rotation,
    /// The bone's scale (three values per key).
    Scale,
}

impl Channel {
    /// Values per key (per element for a cubic spline).
    #[must_use]
    pub fn width(self) -> usize {
        match self {
            Self::Translation | Self::Scale => 3,
            Self::Rotation => 4,
        }
    }
}

/// How a track goes from one key to the next.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Interpolation {
    /// The value holds until the next key.
    Step,
    /// Linear; normalised linear on the shortest arc for a rotation.
    Linear,
    /// The cubic Hermite spline of glTF: each key holds an in-tangent, the value and an
    /// out-tangent; a rotation is normalised after it.
    CubicSpline,
}

impl Interpolation {
    /// Groups of `width` values per key: three for a cubic spline.
    #[must_use]
    pub fn groups(self) -> usize {
        if self == Self::CubicSpline {
            3
        } else {
            1
        }
    }
}

/// One track as the importer gives it.
#[derive(Clone, Debug, PartialEq)]
pub struct TrackDesc {
    /// The bone it moves, by its source (skin joint) index.
    pub bone: usize,
    /// What it moves.
    pub channel: Channel,
    /// How keys are joined.
    pub interpolation: Interpolation,
    /// Key times in seconds, strictly increasing.
    pub times: Vec<f32>,
    /// `channel.width() * interpolation.groups()` values per key.
    pub values: Vec<f32>,
}

/// A checked track: its bone is in the skeleton's bone order.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Track {
    pub(crate) bone: usize,
    pub(crate) channel: Channel,
    pub(crate) interpolation: Interpolation,
    pub(crate) times: Vec<f32>,
    pub(crate) values: Vec<f32>,
}

/// Why the keys of `desc` cannot be sampled, if they cannot.
fn check_keys(desc: &TrackDesc) -> std::result::Result<(), String> {
    if desc.times.is_empty() {
        return Err("it has no keys".to_owned());
    }
    if let Some(at) = desc.times.iter().position(|t| !t.is_finite()) {
        return Err(format!("the time of key {at} is not finite"));
    }
    if let Some(at) = desc.times.windows(2).position(|w| w[0] >= w[1]) {
        return Err(format!("key {} does not come after key {at}", at + 1));
    }
    let want = desc.times.len() * desc.channel.width() * desc.interpolation.groups();
    if desc.values.len() != want {
        return Err(format!(
            "it has {} values where its keys need {want}",
            desc.values.len()
        ));
    }
    if let Some(at) = desc.values.iter().position(|v| !v.is_finite()) {
        return Err(format!("value {at} is not finite"));
    }
    Ok(())
}

/// A clip bound to a skeleton: its tracks and the rest pose of the bones it does not move.
#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    rest: Pose,
    duration: f32,
    tracks: Vec<Track>,
}

impl Clip {
    /// Checks `tracks` against `skeleton` and binds them to its bone order.
    ///
    /// # Errors
    /// `ATL-ANIM-0002` for a track on a bone the skeleton does not have, `ATL-ANIM-0003` for
    /// a track with no keys, times that are not finite or not strictly increasing, values that
    /// are not finite or not as many as the keys need, or a second track on the same bone and
    /// channel.
    pub fn new(skeleton: &Skeleton, tracks: Vec<TrackDesc>) -> Result<Self> {
        let mut bound = Vec::with_capacity(tracks.len());
        let mut duration = 0.0_f32;
        for (at, desc) in tracks.into_iter().enumerate() {
            let bone = skeleton.bone_of_source(desc.bone).ok_or_else(|| {
                err!(
                    TRACK_BONE,
                    track = at,
                    bone = desc.bone,
                    count = skeleton.len()
                )
            })?;
            check_keys(&desc).map_err(|reason| err!(TRACK_KEYS, track = at, reason = reason))?;
            if bound
                .iter()
                .any(|t: &Track| t.bone == bone && t.channel == desc.channel)
            {
                let reason = format!("bone {} already has a {:?} track", desc.bone, desc.channel);
                return Err(err!(TRACK_KEYS, track = at, reason = reason));
            }
            if let Some(&last) = desc.times.last() {
                duration = duration.max(last);
            }
            bound.push(Track {
                bone,
                channel: desc.channel,
                interpolation: desc.interpolation,
                times: desc.times,
                values: desc.values,
            });
        }
        Ok(Self {
            rest: skeleton.rest_pose().clone(),
            duration,
            tracks: bound,
        })
    }

    /// The last key time of any track, in seconds (zero for a clip without tracks).
    #[must_use]
    pub fn duration(&self) -> f32 {
        self.duration
    }

    /// The number of bones of the skeleton the clip is bound to.
    #[must_use]
    pub fn bone_count(&self) -> usize {
        self.rest.len()
    }

    /// The number of tracks.
    #[must_use]
    pub fn track_count(&self) -> usize {
        self.tracks.len()
    }

    pub(crate) fn rest(&self) -> &Pose {
        &self.rest
    }

    pub(crate) fn tracks(&self) -> &[Track] {
        &self.tracks
    }
}
