//! Blending: poses mixed with weights normalised per bone, and additive layers.
//!
//! One semantics (the design's "Animation refinements"): a layer's weight at a bone is its
//! weight times its mask's, and the weights of a bone are divided by their sum, so they add up
//! to one at every bone whatever the parameters. A bone that only one layer reaches is that
//! layer's transform bit for bit; a bone no layer reaches keeps the skeleton's rest transform.
//! Translations and scales mix linearly; rotations are summed in the hemisphere of the first
//! layer that reaches the bone (the shortest arc) and normalised, with no trigonometry.
//!
//! An additive layer is a delta pose made once from a pose and its reference (`delta_pose`) and
//! added on top of a blended pose (`add_delta`) with a weight from zero to one and a mask.
//! Everything is plain `f32` add, multiply, divide and square root in a fixed order, and nothing
//! allocates: the caller owns every pose.

use atlas_core::{err, Result};

use crate::errors::{BAD_BLEND, POSE_SIZE};
use crate::mask::BoneMask;
use crate::pose::{BoneTransform, Pose};
use crate::skeleton::Skeleton;

/// One input of [`blend`]: a pose, its weight and an optional mask that scales the weight per
/// bone.
#[derive(Clone, Copy, Debug)]
pub struct Layer<'a> {
    /// The pose, of the skeleton's size.
    pub pose: &'a Pose,
    /// The weight: finite, zero or more. Only the ratios between layers matter.
    pub weight: f32,
    /// The weight per bone, multiplied by `weight`; `None` is weight one on every bone.
    pub mask: Option<&'a BoneMask>,
}

impl Layer<'_> {
    /// The layer's weight at `bone` (sizes are checked before).
    fn at(&self, bone: usize) -> f32 {
        let mask = self
            .mask
            .map_or(1.0, |m| m.weights().get(bone).copied().unwrap_or(0.0));
        self.weight * mask
    }
}

/// Blends `layers` into `out` with the weights normalised per bone.
///
/// # Errors
/// `ATL-ANIM-0004` for a pose or mask of another size than the skeleton, `ATL-ANIM-0006` for a
/// weight that is negative or not finite, or weights whose sum is not finite.
pub fn blend(skeleton: &Skeleton, layers: &[Layer<'_>], out: &mut Pose) -> Result<()> {
    let bones = skeleton.len();
    same_size(out.len(), bones)?;
    let mut sum = 0.0_f32;
    for layer in layers {
        same_size(layer.pose.len(), bones)?;
        if let Some(mask) = layer.mask {
            same_size(mask.len(), bones)?;
        }
        if !(layer.weight.is_finite() && layer.weight >= 0.0) {
            return Err(err!(
                BAD_BLEND,
                reason = format!("a layer's weight is {}", layer.weight)
            ));
        }
        sum += layer.weight;
    }
    if !sum.is_finite() {
        return Err(err!(
            BAD_BLEND,
            reason = "the layers' weights add up past the largest number".to_owned()
        ));
    }
    let rest = skeleton.rest_pose();
    for bone in 0..bones {
        let mut total = 0.0_f32;
        let mut first = None;
        let mut reached = 0_usize;
        for layer in layers {
            let w = layer.at(bone);
            if w > 0.0 {
                total += w;
                reached += 1;
                first.get_or_insert(layer.pose);
            }
        }
        let transform = match first {
            None => rest.bone(bone),
            Some(only) if reached == 1 => only.bone(bone),
            Some(first) => first
                .bone(bone)
                .map(|reference| mix(layers, bone, total, reference.rotation)),
        };
        if let Some(transform) = transform {
            out.set_bone(bone, transform);
        }
    }
    Ok(())
}

/// The normalised mix of the layers at `bone`, rotations in the hemisphere of `reference`.
fn mix(layers: &[Layer<'_>], bone: usize, total: f32, reference: [f32; 4]) -> BoneTransform {
    let mut out = BoneTransform {
        translation: [0.0; 3],
        rotation: [0.0; 4],
        scale: [0.0; 3],
    };
    for layer in layers {
        let w = layer.at(bone);
        let Some(t) = layer.pose.bone(bone).filter(|_| w > 0.0) else {
            continue;
        };
        let f = w / total;
        let signed = if dot(&t.rotation, &reference) < 0.0 {
            -f
        } else {
            f
        };
        for i in 0..3 {
            out.translation[i] += f * t.translation[i];
            out.scale[i] += f * t.scale[i];
        }
        for i in 0..4 {
            out.rotation[i] += signed * t.rotation[i];
        }
    }
    out.rotation = normalise(out.rotation);
    out
}

/// Writes into `delta` what takes `reference` to `pose`, bone by bone: the translation
/// difference, the rotation `conjugate(reference) * pose` and the scale ratio (one where the
/// reference scale is zero), so that adding it to `reference` at weight one gives `pose` back.
///
/// # Errors
/// `ATL-ANIM-0004` when the three poses are not of one size.
pub fn delta_pose(reference: &Pose, pose: &Pose, delta: &mut Pose) -> Result<()> {
    same_size(pose.len(), reference.len())?;
    same_size(delta.len(), reference.len())?;
    for bone in 0..reference.len() {
        let (Some(r), Some(p)) = (reference.bone(bone), pose.bone(bone)) else {
            continue;
        };
        let q = r.rotation;
        let mut d = BoneTransform {
            translation: [0.0; 3],
            rotation: normalise(product([-q[0], -q[1], -q[2], q[3]], p.rotation)),
            scale: [1.0; 3],
        };
        for i in 0..3 {
            d.translation[i] = p.translation[i] - r.translation[i];
            if r.scale[i] != 0.0 {
                d.scale[i] = p.scale[i] / r.scale[i];
            }
        }
        delta.set_bone(bone, d);
    }
    Ok(())
}

/// Adds `delta` (from [`delta_pose`]) to `pose` at `weight`, scaled per bone by `mask`: the
/// translation plus the weighted difference, the rotation times the delta rotation taken that
/// far from the identity (shortest arc, normalised), the scale times the weighted ratio. A bone
/// at weight zero is left bit for bit as it was.
///
/// # Errors
/// `ATL-ANIM-0004` for a delta or mask of another size than `pose`, `ATL-ANIM-0006` for a weight
/// that is not a finite number from zero to one.
pub fn add_delta(
    pose: &mut Pose,
    delta: &Pose,
    weight: f32,
    mask: Option<&BoneMask>,
) -> Result<()> {
    same_size(delta.len(), pose.len())?;
    if let Some(mask) = mask {
        same_size(mask.len(), pose.len())?;
    }
    if !(0.0..=1.0).contains(&weight) {
        return Err(err!(
            BAD_BLEND,
            reason = format!("the additive weight {weight} is not from 0 to 1")
        ));
    }
    let layer = Layer {
        pose: delta,
        weight,
        mask,
    };
    for bone in 0..pose.len() {
        let w = layer.at(bone);
        let (Some(mut t), Some(d)) = (pose.bone(bone).filter(|_| w > 0.0), delta.bone(bone)) else {
            continue;
        };
        let mut q = d.rotation;
        if q[3] < 0.0 {
            q = q.map(|v| -v);
        }
        let partial = normalise([q[0] * w, q[1] * w, q[2] * w, (1.0 - w) + q[3] * w]);
        t.rotation = product(t.rotation, partial);
        for i in 0..3 {
            t.translation[i] += d.translation[i] * w;
            t.scale[i] *= 1.0 + (d.scale[i] - 1.0) * w;
        }
        pose.set_bone(bone, t);
    }
    Ok(())
}

fn same_size(got: usize, expected: usize) -> Result<()> {
    if got == expected {
        Ok(())
    } else {
        Err(err!(POSE_SIZE, got = got, expected = expected))
    }
}

fn dot(a: &[f32; 4], b: &[f32; 4]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2] + a[3] * b[3]
}

/// The rotation `a` then `b` applied in `a`'s frame: the quaternion product `a * b` (x, y, z, w).
/// The terms are grouped in pairs that cancel exactly for `conjugate(q) * q`, so the delta of a
/// pose against itself is exactly the identity.
fn product(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    let [ax, ay, az, aw] = a;
    let [bx, by, bz, bw] = b;
    [
        (aw * bx + ax * bw) + (ay * bz - az * by),
        (aw * by + ay * bw) + (az * bx - ax * bz),
        (aw * bz + az * bw) + (ax * by - ay * bx),
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}

/// `q` at length one (the identity when it has no length).
fn normalise(q: [f32; 4]) -> [f32; 4] {
    let length = dot(&q, &q).sqrt();
    if length > 0.0 {
        q.map(|v| v / length)
    } else {
        [0.0, 0.0, 0.0, 1.0]
    }
}
