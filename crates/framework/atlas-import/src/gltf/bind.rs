//! The skeleton and clip products of a model as the runtime types of `atlas-anim` (AN-4): a
//! joint becomes a bone (its source index is its place in the skin), and a clip track that moves
//! a joint's node becomes a track of that bone.

use atlas_anim::errors::{NO_CLIP, NO_SKELETON};
use atlas_anim::{BoneDesc, BoneTransform, Channel, Clip, Skeleton, TrackDesc};
use atlas_core::{err, Result};

use super::nodes::{rotated, scaled_by, turned, under, Local};
use super::skins::{single, Joint, JointFrame};
use super::{ClipProduct, ClipTrack, Interpolation, ModelAsset, SkeletonProduct, TrackPath};

/// The prefix of a clip's label inside its model.
const CLIP_PREFIX: &str = "clip/"; // fixed: the label prefix of a clip product

fn wide((translation, rotation, scale): &JointFrame) -> Local {
    (
        translation.map(f64::from),
        rotation.map(f64::from),
        scale.map(f64::from),
    )
}

/// The rest pose of `joint` from its parent joint: its node's transform inside the nodes above it.
fn rest(joint: &Joint) -> BoneTransform {
    let own = (joint.translation, joint.rotation, joint.scale);
    let (translation, rotation, scale) = joint.above.as_ref().map_or(own, |above| {
        let (t, r, s) = under(&wide(above), &wide(&own));
        (single(t), single(r), single(s))
    });
    BoneTransform {
        translation,
        rotation,
        scale,
    }
}

/// `values`, `N` numbers a key, each put through `place` with its position in the list.
fn mapped<const N: usize>(
    values: &[f32],
    place: impl Fn(usize, &[f64; N]) -> [f64; N],
) -> Vec<f32> {
    let keys = values.as_chunks::<N>().0.iter().enumerate();
    keys.flat_map(|(at, key)| single(place(at, &key.map(f64::from))))
        .collect()
}

/// The keys of `track`, which moves the node of `joint`, from the joint's parent joint.
fn placed(joint: &Joint, track: &ClipTrack) -> Vec<f32> {
    let Some(above) = &joint.above else {
        return track.values.clone();
    };
    let (at, turn, size) = wide(above);
    let curve = track.interpolation == Interpolation::CubicSpline;
    match track.path {
        TrackPath::Translation => mapped::<3>(&track.values, |key, v| {
            let moved = rotated(&turn, scaled_by(&size, v));
            // The tangents of a curve are speeds: they turn and scale, but have no place.
            if curve && key % 3 != 1 {
                return moved;
            }
            [0, 1, 2].map(|i| at[i] + moved[i])
        }),
        TrackPath::Rotation => mapped::<4>(&track.values, |_, q| turned(&turn, q)),
        TrackPath::Scale => mapped::<3>(&track.values, |_, s| scaled_by(&size, s)),
    }
}

/// One bone per joint of `product`, in the order of the skin, so a bone's source index is the
/// joint index a skinned mesh's influences name.
fn bones(product: &SkeletonProduct) -> Vec<BoneDesc> {
    product
        .joints
        .iter()
        .map(|joint| BoneDesc {
            name: joint.name.clone(),
            parent: joint.parent,
            rest: rest(joint),
            inverse_bind: joint.inverse_bind,
        })
        .collect()
}

/// The skeleton of `product`: its [`Joint`](super::Joint)s as bones, in the order of the skin.
///
/// # Errors
/// `ATL-ANIM-0001` for a skeleton `atlas-anim` refuses.
pub fn anim_skeleton(product: &SkeletonProduct) -> Result<Skeleton> {
    Skeleton::new(&bones(product))
}

/// The tracks of `clip` that move a joint of `product`: a track on a node that is not a joint of
/// the skin (a prop, the mesh node) is left out.
fn tracks(product: &SkeletonProduct, clip: &ClipProduct) -> Vec<TrackDesc> {
    clip.tracks
        .iter()
        .filter_map(|track| {
            let bone = product.joints.iter().position(|j| j.node == track.node)?;
            Some(TrackDesc {
                bone,
                channel: match track.path {
                    TrackPath::Translation => Channel::Translation,
                    TrackPath::Rotation => Channel::Rotation,
                    TrackPath::Scale => Channel::Scale,
                },
                interpolation: match track.interpolation {
                    Interpolation::Step => atlas_anim::Interpolation::Step,
                    Interpolation::Linear => atlas_anim::Interpolation::Linear,
                    Interpolation::CubicSpline => atlas_anim::Interpolation::CubicSpline,
                },
                times: track.times.clone(),
                values: placed(&product.joints[bone], track),
            })
        })
        .collect()
}

/// `clip` bound to `skeleton`, which was made from `product` by [`anim_skeleton`]: a track on
/// the node of a joint moves that joint; a track on a node that is not a joint of the skin (a
/// prop, the mesh node) is left out.
///
/// # Errors
/// The errors of `atlas_anim::Clip::new` (`ATL-ANIM-0002`, `ATL-ANIM-0003`).
pub fn anim_clip(
    product: &SkeletonProduct,
    skeleton: &Skeleton,
    clip: &ClipProduct,
) -> Result<Clip> {
    Clip::new(skeleton, tracks(product, clip))
}

/// The name of a clip as an animator names it: its label without the `clip/` prefix.
fn clip_name(label: &str) -> &str {
    label.strip_prefix(CLIP_PREFIX).unwrap_or(label)
}

/// The first skeleton of `model` (the model at the project path `name`).
fn first_skeleton<'a>(model: &'a ModelAsset, name: &str) -> Result<&'a SkeletonProduct> {
    model.skeletons.first().ok_or_else(|| {
        err!(
            NO_SKELETON,
            reason = format!("the model `{name}` has no skin")
        )
    })
}

/// The clip of `model` named `clip`.
fn named_clip<'a>(model: &'a ModelAsset, name: &str, clip: &str) -> Result<&'a ClipProduct> {
    model
        .clips
        .iter()
        .find(|c| c.label == clip || clip_name(&c.label) == clip)
        .ok_or_else(|| {
            let names: Vec<&str> = model.clips.iter().map(|c| clip_name(&c.label)).collect();
            let known = if names.is_empty() {
                "none".to_owned()
            } else {
                names.join(", ")
            };
            err!(
                NO_CLIP,
                model = format!("the model `{name}`"),
                clip = clip,
                known = known
            )
        })
}

/// The bones of the first skeleton of `model` (the model at the project path `name`), in the order
/// of its skin: what a skeleton is made of.
///
/// # Errors
/// `ATL-ANIM-0007` for a model without a skin.
pub fn model_bones(model: &ModelAsset, name: &str) -> Result<Vec<BoneDesc>> {
    first_skeleton(model, name).map(bones)
}

/// The tracks of the clip of `model` named `clip` (as [`model_animation`] finds it) on the bones of
/// [`model_bones`]: what the clip is made of.
///
/// # Errors
/// `ATL-ANIM-0007` for a model without a skin and `ATL-ANIM-0008` for a clip it does not have.
pub fn model_tracks(model: &ModelAsset, name: &str, clip: &str) -> Result<Vec<TrackDesc>> {
    let product = first_skeleton(model, name)?;
    Ok(tracks(product, named_clip(model, name, clip)?))
}

/// The first skeleton of `model` (the model at the project path `name`) and its clip named
/// `clip` (the animation's name as the file gives it, or its label `clip/<name>`), bound.
///
/// # Errors
/// `ATL-ANIM-0007` for a model without a skin, `ATL-ANIM-0008` for a clip it does not have,
/// and the errors of [`anim_skeleton`] and [`anim_clip`].
pub fn model_animation(model: &ModelAsset, name: &str, clip: &str) -> Result<(Skeleton, Clip)> {
    let product = first_skeleton(model, name)?;
    let found = named_clip(model, name, clip)?;
    let skeleton = anim_skeleton(product)?;
    let bound = anim_clip(product, &skeleton, found)?;
    Ok((skeleton, bound))
}
