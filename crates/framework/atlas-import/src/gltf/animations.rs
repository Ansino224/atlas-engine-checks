//! Animations: each glTF animation becomes a clip product whose tracks keep the keys of the file
//! as they are (times, values and the interpolation), one track per channel that moves a node's
//! translation, rotation or scale.

use atlas_core::{err, Result};
use atlas_history::Hash;

use super::accessors::Accessors;
use super::doc::{array, index_in, opt_text, GltfDoc, Shape};
use super::json::Json;
use super::nodes::Node;
use super::report::{Cause, ElementKind, Notes, GAP};
use super::skins::number;
use super::{damaged, scaled, Digest, GltfLimits};
use crate::errors::ANIMATION_TARGET;

const HASH_TAG: &str = "atlas.clip.v1"; // fixed: versions the content hash; change it when the layout changes

/// What a track moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum TrackPath {
    /// The node's translation (three values per key, times the unit factor).
    Translation,
    /// The node's rotation (four values per key: x, y, z, w).
    Rotation,
    /// The node's scale (three values per key).
    Scale,
}

impl TrackPath {
    /// Values per key (per element for a cubic spline).
    #[must_use]
    pub fn width(self) -> usize {
        match self {
            Self::Translation | Self::Scale => 3,
            Self::Rotation => 4,
        }
    }

    fn code(self) -> u64 {
        match self {
            Self::Translation => 0,
            Self::Rotation => 1,
            Self::Scale => 2,
        }
    }
}

/// How a track goes from one key to the next.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Interpolation {
    /// The value holds until the next key.
    Step,
    /// Linear (normalised linear on the shortest arc for a rotation).
    Linear,
    /// A cubic Hermite spline: each key holds an in-tangent, the value and an out-tangent.
    CubicSpline,
}

impl Interpolation {
    fn code(self) -> u64 {
        match self {
            Self::Step => 0,
            Self::Linear => 1,
            Self::CubicSpline => 2,
        }
    }

    /// Groups of values per key: three for a cubic spline (in-tangent, value, out-tangent).
    fn groups(self) -> usize {
        if self == Self::CubicSpline {
            3
        } else {
            1
        }
    }
}

/// One channel of an animation: the keys of one node's translation, rotation or scale.
#[derive(Clone, Debug, PartialEq)]
pub struct ClipTrack {
    /// The index of the node in the file (a joint's `node`).
    pub node: usize,
    /// The name of the node, or `node<index>` when it has none.
    pub target: String,
    /// What the track moves.
    pub path: TrackPath,
    /// How keys are joined.
    pub interpolation: Interpolation,
    /// Key times in seconds, strictly increasing.
    pub times: Vec<f32>,
    /// `path.width()` values per key, three times that per key for a cubic spline (in-tangent,
    /// value, out-tangent).
    pub values: Vec<f32>,
}

/// A clip: the tracks of one glTF animation.
#[derive(Clone, Debug, PartialEq)]
pub struct ClipProduct {
    /// The label inside the model, such as `clip/Walk`.
    pub label: String,
    /// The last key time of any track, in seconds.
    pub duration: f32,
    /// The tracks, in channel order.
    pub tracks: Vec<ClipTrack>,
    /// Hash of everything above.
    pub content_hash: Hash,
}

/// A sampler of an animation: its key times, its values and how they are joined.
pub(super) struct SamplerDef {
    input: usize,
    output: usize,
    interpolation: Interpolation,
}

/// A channel of an animation: a sampler and the node and property it moves.
pub(super) struct ChannelDef {
    sampler: usize,
    pub(super) node: Option<usize>,
    path: String,
}

/// An animation of the file with its indices checked.
pub(super) struct AnimationDef {
    pub(super) name: Option<String>,
    samplers: Vec<SamplerDef>,
    pub(super) channels: Vec<ChannelDef>,
}

fn parse_sampler(item: &Json, what: &str, accessors: usize) -> Result<SamplerDef> {
    let accessor = |key: &str| {
        index_in(item, key, what, accessors)?
            .ok_or_else(|| damaged(format!("{what} has no `{key}`")))
    };
    let interpolation = match item.get("interpolation").map(Json::as_str) {
        None | Some(Some("LINEAR")) => Interpolation::Linear,
        Some(Some("STEP")) => Interpolation::Step,
        Some(Some("CUBICSPLINE")) => Interpolation::CubicSpline,
        Some(_) => {
            return Err(damaged(format!(
                "{what} has an interpolation glTF does not have"
            )))
        }
    };
    Ok(SamplerDef {
        input: accessor("input")?,
        output: accessor("output")?,
        interpolation,
    })
}

/// Reads the animations of the document.
///
/// # Errors
/// `ATL-IMPORT-0020` for a channel that targets a node the model does not have, `0007` for an
/// animation that is not valid.
pub(super) fn parse_animations(
    root: &Json,
    nodes: usize,
    accessors: usize,
) -> Result<Vec<AnimationDef>> {
    let mut animations = Vec::new();
    for (at, item) in array(root, "animations")?.iter().enumerate() {
        let what = format!("animation {at}");
        let mut samplers = Vec::new();
        for (s, sampler) in array(item, "samplers")?.iter().enumerate() {
            samplers.push(parse_sampler(
                sampler,
                &format!("sampler {s} of {what}"),
                accessors,
            )?);
        }
        let mut channels = Vec::new();
        for (c, channel) in array(item, "channels")?.iter().enumerate() {
            let named = format!("channel {c} of {what}");
            let sampler = index_in(channel, "sampler", &named, samplers.len())?
                .ok_or_else(|| damaged(format!("{named} has no `sampler`")))?;
            let target = channel
                .get("target")
                .filter(|t| t.as_obj().is_some())
                .ok_or_else(|| damaged(format!("{named} has no `target`")))?;
            let node = match target.get("node") {
                None => None,
                Some(value) => Some(value.as_usize().filter(|n| *n < nodes).ok_or_else(|| {
                    err!(
                        ANIMATION_TARGET,
                        channel = c,
                        animation = at,
                        node = number(value)
                    )
                })?),
            };
            let path = opt_text(target, "path", &named)?
                .ok_or_else(|| damaged(format!("{named} has no `path`")))?;
            channels.push(ChannelDef {
                sampler,
                node,
                path,
            });
        }
        animations.push(AnimationDef {
            name: opt_text(item, "name", &what)?,
            samplers,
            channels,
        });
    }
    Ok(animations)
}

/// The path and the node of channel `c` of animation `at` (`what`), or none with a note when
/// the importer leaves it out.
fn imported(
    channel: &ChannelDef,
    what: &str,
    (at, c): (usize, usize),
    notes: &mut Notes,
) -> Option<(TrackPath, usize)> {
    let place = (
        format!("/animations/{at}/channels/{c}"),
        ElementKind::Channel,
    );
    let (what, detail) = match (channel.path.as_str(), channel.node) {
        ("translation", Some(node)) => return Some((TrackPath::Translation, node)),
        ("rotation", Some(node)) => return Some((TrackPath::Rotation, node)),
        ("scale", Some(node)) => return Some((TrackPath::Scale, node)),
        ("weights", _) => (
            format!("the morph weights of {what}"),
            "morph targets are not imported yet",
        ),
        ("translation" | "rotation" | "scale", None) => (what.to_owned(), "it moves no node"),
        (other, _) => (
            format!("{what} (path `{other}`)"),
            "only translation, rotation and scale are imported",
        ),
    };
    notes.add(place, Cause::Gap(GAP), what, detail);
    None
}

/// The clip of animation `at`, or none (with a note) when it moves no node's translation,
/// rotation or scale.
///
/// # Errors
/// `ATL-IMPORT-0007` for key times that do not increase or values of the wrong count or type,
/// `0008` for a channel over `key_count`, and the errors of the accessors.
pub(super) fn clip(
    (doc, accessors): (&GltfDoc, &Accessors<'_>),
    at: usize,
    label: String,
    tree: &[Node],
    (unit, limits): (f64, &GltfLimits),
    notes: &mut Notes,
) -> Result<Option<ClipProduct>> {
    let animation = &doc.animations[at];
    let mut tracks = Vec::new();
    let mut duration = 0.0_f32;
    for (c, channel) in animation.channels.iter().enumerate() {
        let what = format!("channel {c} of {label}");
        let Some((path, node)) = imported(channel, &what, (at, c), notes) else {
            continue;
        };
        let sampler = &animation.samplers[channel.sampler];
        let times = accessors.floats(
            sampler.input,
            Shape::Scalar,
            false,
            &format!("the key times of {what}"),
            ("key_count", limits.key_count),
        )?;
        if times.windows(2).any(|pair| pair[0] >= pair[1]) {
            return Err(damaged(format!("the key times of {what} do not increase")));
        }
        let expected = times.len() * sampler.interpolation.groups();
        if doc.accessors[sampler.output].count != expected {
            return Err(damaged(format!(
                "the values of {what} are not {expected}, one group per key"
            )));
        }
        let shape = if path == TrackPath::Rotation {
            Shape::Vec4
        } else {
            Shape::Vec3
        };
        let mut values = accessors.floats(
            sampler.output,
            shape,
            path == TrackPath::Rotation,
            &format!("the values of {what}"),
            ("key_count", expected),
        )?;
        if path == TrackPath::Translation {
            for value in &mut values {
                *value = scaled(*value, unit);
            }
            if values.iter().any(|v| !v.is_finite()) {
                return Err(damaged(format!(
                    "the values of {what} are not finite after the unit factor"
                )));
            }
        }
        if let Some(last) = times.last() {
            duration = duration.max(*last);
        }
        tracks.push(ClipTrack {
            node,
            target: tree[node].label(node),
            path,
            interpolation: sampler.interpolation,
            times,
            values,
        });
    }
    if tracks.is_empty() {
        notes.add(
            (format!("/animations/{at}"), ElementKind::Animation),
            Cause::Gap(GAP),
            label,
            "it moves no translation, rotation or scale, so the clip is left out",
        );
        return Ok(None);
    }
    let content_hash = digest(&label, duration, &tracks);
    Ok(Some(ClipProduct {
        label,
        duration,
        tracks,
        content_hash,
    }))
}

fn digest(label: &str, duration: f32, tracks: &[ClipTrack]) -> Hash {
    let mut digest = Digest::new(HASH_TAG);
    digest
        .text(label)
        .floats(&[duration])
        .u64(tracks.len() as u64);
    for track in tracks {
        digest
            .u64(track.node as u64)
            .text(&track.target)
            .u64(track.path.code())
            .u64(track.interpolation.code());
        digest.floats(&track.times).floats(&track.values);
    }
    digest.finish()
}
