//! Two-bone inverse kinematics (IK-1 of the IK and rigging design): a root, a middle bone and a
//! tip (a bone or a virtual point on the middle bone) turned so the tip reaches a target, the
//! middle joint bending toward a pole.
//!
//! Square roots only: the middle joint lies at distance `a = (l1^2 - l2^2 + d^2) / 2d` along
//! the root-target line and at height `sqrt(l1^2 - a^2)` toward the pole; each bone then turns
//! by the shortest-arc quaternion between its old and new direction (`normalise(cross, |a||b| +
//! dot)`). Soft reach eases the distance past `soft` of the full length with the rational curve
//! `da + ds * e / (e + ds)` (slope one where it starts, the full length as its limit), so a leg
//! never snaps straight and no exponential is needed. Everything is plain `f32` add, multiply,
//! divide and square root in a fixed order, so a solve is bit-identical on every target.
//!
//! The solve works in model space: the chain's model transforms are composed parent first as
//! `local_to_model` does, and model rotations are the products of the local rotations, which is
//! exact when the scales above and in the chain are uniform (the usual case; see the module's
//! limitations).

use atlas_core::errors::INVALID_ARGUMENT;
use atlas_core::{err, Result};

use crate::errors::POSE_SIZE;
use crate::pose::{mul, BoneTransform, Matrix, Pose};
use crate::skeleton::Skeleton;

type Vec3 = [f32; 3];
type Quat = [f32; 4];

const IDENTITY: Quat = [0.0, 0.0, 0.0, 1.0]; // fixed: the identity rotation

/// Squared lengths at or below this (square metres) are no direction: one micrometre squared.
const MIN_SQUARED: f32 = 1e-12; // fixed: far below any bone or target distance a rig uses

/// A side is no side when its squared part across the axis is below this fraction of its
/// squared length (about 1e-4 radians from the axis).
const MIN_SIDE: f32 = 1e-8; // fixed: below it the bend plane is rounding noise

/// Two directions are opposite when their half-way sum is below this fraction of their lengths
/// (about 1e-3 radians from half a turn).
const OPPOSITE: f32 = 1e-6; // fixed: some rounding steps of an f32; below it the sum is noise

/// Distances past this many full lengths are eased as this many: the soft curve is then the
/// full length to the last bit, and a far target cannot overflow it.
const FAR: f32 = 1e6; // fixed: the soft curve's limit is reached long before

/// The end of a two-bone chain.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tip {
    /// A bone whose parent is the chain's middle bone; its local rotation is kept unless the
    /// goal gives a tip rotation.
    Bone(usize),
    /// A virtual tip: a point in the middle bone's local space (a foot the skeleton lacks).
    Offset([f32; 3]),
}

/// Which side the middle joint bends toward.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pole {
    /// The animated middle joint's own bend (ozz's rule); a straight chain then bends to a
    /// fixed side across the root-target line.
    Animated,
    /// A point in model space.
    Point([f32; 3]),
    /// A direction in model space.
    Direction([f32; 3]),
}

/// A two-bone chain and its settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TwoBone {
    /// The first bone (a hip or a shoulder).
    pub root: usize,
    /// The middle bone (a knee or an elbow), a child of `root`.
    pub mid: usize,
    /// The end of the chain.
    pub tip: Tip,
    /// The reach fraction, above zero and at most one, from which the chain eases toward its
    /// full length; one turns soft reach off.
    pub soft: f32,
    /// The largest length factor, one or more: past the full length the two bones lengthen up to
    /// this factor (both alike; with a virtual tip the root bone takes it all); one is no stretch.
    pub stretch: f32,
}

impl TwoBone {
    /// The default soft reach.
    pub const DEFAULT_SOFT: f32 = 0.98; // fixed: the design's default soft reach (section 2.3)

    /// A chain with the default settings: soft reach from 0.98 of the full length, no stretch.
    #[must_use]
    pub fn new(root: usize, mid: usize, tip: Tip) -> Self {
        Self {
            root,
            mid,
            tip,
            soft: Self::DEFAULT_SOFT,
            stretch: 1.0,
        }
    }
}

/// What a two-bone solve reaches for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TwoBoneGoal {
    /// The target of the tip, in model space.
    pub target: [f32; 3],
    /// The model-space rotation (x, y, z, w) a tip bone takes; ignored for a virtual tip.
    pub tip_rotation: Option<[f32; 4]>,
    /// The bend side.
    pub pole: Pole,
    /// From zero (the input pose bit for bit) to one (the solved pose).
    pub weight: f32,
}

/// Turns the bones of `chain` in `pose` so its tip reaches `goal.target` (as far as it can),
/// the middle joint bending toward the pole, and takes each touched bone `goal.weight` of the
/// way from its input transform (shortest arc, normalised lerp, as `blend`). Only the root and
/// middle bones change, and the tip bone when the goal gives a tip rotation; a stretch also
/// lengthens the middle and tip bones' translations. A target out of reach is no error: the
/// chain points at it. A bone of no length leaves the pose as it was.
///
/// # Errors
/// `ATL-ANIM-0004` when `pose` is not the size of `skeleton`; `ATL-CORE-0001` for a chain whose
/// middle bone is not a child of its root or whose tip bone is not a child of its middle bone,
/// a bone past the skeleton, a value that is not finite, `soft` outside (0, 1], `stretch` below
/// one or a weight outside [0, 1]. A refused solve changes nothing.
pub fn two_bone(
    skeleton: &Skeleton,
    chain: &TwoBone,
    goal: &TwoBoneGoal,
    pose: &mut Pose,
) -> Result<()> {
    check(skeleton, chain, goal, pose)?;
    if goal.weight == 0.0 {
        return Ok(());
    }
    let (Some(root), Some(mid)) = (pose.bone(chain.root), pose.bone(chain.mid)) else {
        return Err(invalid("the chain's bones are not in the pose"));
    };
    let tip_bone = match chain.tip {
        Tip::Bone(bone) => pose.bone(bone).map(|t| (bone, t)),
        Tip::Offset(_) => None,
    };
    let tip_local = match (chain.tip, tip_bone) {
        (Tip::Offset(offset), _) => offset,
        (Tip::Bone(_), Some((_, t))) => t.translation,
        (Tip::Bone(_), None) => return Err(invalid("the chain's tip is not in the pose")),
    };
    let measured = measure(skeleton.parents(), pose, chain.root, root, mid, tip_local);
    let Some(solved) = solve(&measured, chain, goal) else {
        return Ok(());
    };

    let solved_root = BoneTransform {
        rotation: normalise(product(
            conjugate(measured.parent_rotation),
            solved.root_rotation,
        )),
        ..root
    };
    let solved_mid = BoneTransform {
        translation: solved
            .stretch
            .map_or(mid.translation, |(s1, _)| scale(mid.translation, s1)),
        rotation: normalise(product(
            conjugate(solved.root_rotation),
            solved.mid_rotation,
        )),
        ..mid
    };
    let w = goal.weight;
    pose.set_bone(chain.root, mix(root, solved_root, w));
    pose.set_bone(chain.mid, mix(mid, solved_mid, w));
    if let Some((bone, tip)) = tip_bone {
        let mut solved_tip = tip;
        if let Some((_, s2)) = solved.stretch {
            solved_tip.translation = scale(tip.translation, s2);
        }
        if let Some(rotation) = goal.tip_rotation {
            solved_tip.rotation =
                normalise(product(conjugate(solved.mid_rotation), normalise(rotation)));
        }
        if solved_tip != tip {
            pose.set_bone(bone, mix(tip, solved_tip, w));
        }
    }
    Ok(())
}

/// The chain in model space before the solve.
struct Measured {
    /// The model rotation of the root's parent (the identity for a root bone).
    parent_rotation: Quat,
    root_rotation: Quat,
    mid_rotation: Quat,
    root_at: Vec3,
    tip_at: Vec3,
    /// Root to middle joint, and middle joint to tip.
    upper: Vec3,
    lower: Vec3,
}

/// The chain's model transforms, composed parent first as `local_to_model` does.
fn measure(
    parents: &[Option<usize>],
    pose: &Pose,
    root_bone: usize,
    root: BoneTransform,
    mid: BoneTransform,
    tip_local: Vec3,
) -> Measured {
    let (root_matrix, parent_rotation) = match parents.get(root_bone).copied().flatten() {
        Some(parent) => {
            let (matrix, rotation) = model_of(parents, pose, parent);
            (mul(&matrix, &root.to_matrix()), rotation)
        }
        None => (root.to_matrix(), IDENTITY),
    };
    let mid_matrix = mul(&root_matrix, &mid.to_matrix());
    let root_at = origin(&root_matrix);
    let mid_at = origin(&mid_matrix);
    let tip_at = apply(&mid_matrix, tip_local);
    let root_rotation = product(parent_rotation, root.rotation);
    Measured {
        parent_rotation,
        root_rotation,
        mid_rotation: product(root_rotation, mid.rotation),
        root_at,
        tip_at,
        upper: sub(mid_at, root_at),
        lower: sub(tip_at, mid_at),
    }
}

/// The solve's result in model space.
struct Solved {
    root_rotation: Quat,
    mid_rotation: Quat,
    /// The length factors of the middle and tip bones' translations, when the chain stretches.
    stretch: Option<(f32, f32)>,
}

/// Solves the measured chain; `None` when a bone has no length.
fn solve(m: &Measured, chain: &TwoBone, goal: &TwoBoneGoal) -> Option<Solved> {
    let (l1, l2) = (dot(m.upper, m.upper).sqrt(), dot(m.lower, m.lower).sqrt());
    if l1 * l1 <= MIN_SQUARED || l2 * l2 <= MIN_SQUARED {
        return None;
    }

    // The reach: soft, then stretched past the full length up to the stretch factor.
    let full = l1 + l2;
    let to_target = sub(goal.target, m.root_at);
    let eased = ease(length(to_target), full * chain.stretch, chain.soft);
    let stretch = (eased > full).then(|| match chain.tip {
        Tip::Bone(_) => (eased / full, eased / full),
        Tip::Offset(_) => ((eased - l2) / l1, 1.0),
    });
    let (s1, s2) = stretch.unwrap_or((1.0, 1.0));
    let (a1, a2) = (l1 * s1, l2 * s2);
    // The eased reach is at most `a1 + a2` (the soft curve stays under the full length and a
    // stretch makes the lengths add up to it; a rounding past it gives a height of zero). Nearer
    // than `|a1 - a2|` needs no floor either: `along` then passes `a1`, the height is zero and
    // both bones lie on the axis, the tip at `|a1 - a2|`.
    let reach = eased;

    // The root-target axis, and the bend side across it.
    let axis = unit(to_target)
        .or_else(|| unit(sub(m.tip_at, m.root_at)))
        .or_else(|| unit(m.upper))
        .unwrap_or([0.0, -1.0, 0.0]);
    let hint = match goal.pole {
        Pole::Animated => None,
        Pole::Point(point) => Some(sub(point, m.root_at)),
        Pole::Direction(direction) => Some(direction),
    };
    let side = hint
        .and_then(|h| across(h, axis))
        .or_else(|| across(m.upper, axis))
        .unwrap_or_else(|| any_perpendicular(axis));

    // The middle joint: `a` along the axis, `h` toward the side.
    // A reach too short for a direction folds the chain across the axis (`along` zero), which
    // also keeps the division from overflowing.
    let along = if reach * reach > MIN_SQUARED {
        (a1 * a1 - a2 * a2 + reach * reach) / (2.0 * reach)
    } else {
        0.0
    };
    let height = (a1 * a1 - along * along).max(0.0).sqrt();
    let knee = add(m.root_at, add(scale(axis, along), scale(side, height)));
    let end = add(m.root_at, scale(axis, reach));

    // Each bone turns by the shortest arc from its old direction to its new one.
    let turn_root = arc(m.upper, sub(knee, m.root_at));
    let turn_mid = arc(rotate(turn_root, m.lower), sub(end, knee));
    Some(Solved {
        root_rotation: product(turn_root, m.root_rotation),
        mid_rotation: product(turn_mid, product(turn_root, m.mid_rotation)),
        stretch,
    })
}

/// Checks the chain against the skeleton and every number of the request.
fn check(skeleton: &Skeleton, chain: &TwoBone, goal: &TwoBoneGoal, pose: &Pose) -> Result<()> {
    let parents = skeleton.parents();
    let child_of = |bone: usize, parent: usize| parents.get(bone) == Some(&Some(parent));
    if !child_of(chain.mid, chain.root) {
        return Err(invalid(&format!(
            "bone {} is not a child of bone {} in a skeleton of {} bones",
            chain.mid,
            chain.root,
            skeleton.len()
        )));
    }
    match chain.tip {
        Tip::Bone(tip) if !child_of(tip, chain.mid) => {
            return Err(invalid(&format!(
                "the tip bone {tip} is not a child of bone {} in a skeleton of {} bones",
                chain.mid,
                skeleton.len()
            )));
        }
        Tip::Offset(offset) if !finite(&offset) => {
            return Err(invalid("the tip offset is not finite"));
        }
        _ => {}
    }
    if !(chain.soft > 0.0 && chain.soft <= 1.0) {
        return Err(invalid(&format!("soft {} is not in (0, 1]", chain.soft)));
    }
    if !(chain.stretch >= 1.0 && chain.stretch.is_finite()) {
        return Err(invalid(&format!(
            "stretch {} is not a finite factor of one or more",
            chain.stretch
        )));
    }
    if !(0.0..=1.0).contains(&goal.weight) {
        return Err(invalid(&format!("weight {} is not in [0, 1]", goal.weight)));
    }
    let pole_finite = match goal.pole {
        Pole::Animated => true,
        Pole::Point(v) | Pole::Direction(v) => finite(&v),
    };
    let rotation_finite = goal.tip_rotation.is_none_or(|q| finite(&q));
    if !(finite(&goal.target) && pole_finite && rotation_finite) {
        return Err(invalid("a target, pole or tip rotation is not finite"));
    }
    if pose.len() != skeleton.len() {
        return Err(err!(POSE_SIZE, got = pose.len(), expected = skeleton.len()));
    }
    Ok(())
}

fn invalid(detail: &str) -> atlas_core::AtlasError {
    err!(INVALID_ARGUMENT, detail = format!("two-bone IK: {detail}"))
}

fn finite(values: &[f32]) -> bool {
    values.iter().all(|v| v.is_finite())
}

/// The model matrix and rotation of `bone`, composed from its topmost ancestor down, each step
/// `parent * local` as `local_to_model` does (so the matrix is the same bits).
fn model_of(parents: &[Option<usize>], pose: &Pose, bone: usize) -> (Matrix, Quat) {
    let up = |b: usize| parents.get(b).copied().flatten();
    let mut depth = 0;
    let mut at = bone;
    while let Some(parent) = up(at) {
        depth += 1;
        at = parent;
    }
    let local = |b: usize| pose.bone(b).unwrap_or(BoneTransform::IDENTITY);
    let mut matrix = local(at).to_matrix();
    let mut rotation = local(at).rotation;
    for level in (0..depth).rev() {
        // The ancestor `level` steps above `bone`.
        let mut b = bone;
        for _ in 0..level {
            b = up(b).unwrap_or(b);
        }
        let t = local(b);
        matrix = mul(&matrix, &t.to_matrix());
        rotation = product(rotation, t.rotation);
    }
    (matrix, rotation)
}

/// The soft reach of a target `distance` away from a chain of length `full`: the distance
/// itself up to `soft * full`, then `da + ds * e / (e + ds)`, which leaves with slope one and
/// tends to `full` without reaching it.
fn ease(distance: f32, full: f32, soft: f32) -> f32 {
    let x = distance.min(full * FAR);
    if soft >= 1.0 {
        return x.min(full);
    }
    let start = soft * full;
    if x <= start {
        return x;
    }
    let span = full - start;
    let over = x - start;
    start + span * (over / (over + span))
}

/// The part of `v` across the unit `axis`, at length one, or `None` when `v` lies along it.
fn across(v: Vec3, axis: Vec3) -> Option<Vec3> {
    let side = sub(v, scale(axis, dot(v, axis)));
    if dot(side, side) <= MIN_SIDE * dot(v, v) {
        return None;
    }
    unit(side)
}

/// A unit vector across the unit `v`: `v` crossed with the world axis it is least along.
fn any_perpendicular(v: Vec3) -> Vec3 {
    let [x, y, z] = v.map(f32::abs);
    let other = if x <= y && x <= z {
        [1.0, 0.0, 0.0]
    } else if y <= z {
        [0.0, 1.0, 0.0]
    } else {
        [0.0, 0.0, 1.0]
    };
    unit(cross(v, other)).unwrap_or([1.0, 0.0, 0.0])
}

/// The shortest-arc rotation that turns the direction of `from` onto that of `to`. When they are
/// opposite, half a turn about a perpendicular axis, then the small rest: their sum is rounding
/// noise there, and noise above zero would leave `from` where it is.
fn arc(from: Vec3, to: Vec3) -> Quat {
    let norms = (dot(from, from) * dot(to, to)).sqrt();
    let short = |from: Vec3| {
        let [x, y, z] = cross(from, to);
        normalise([x, y, z, norms + dot(from, to)])
    };
    if norms + dot(from, to) <= OPPOSITE * norms {
        let [x, y, z] = any_perpendicular(unit(from).unwrap_or([0.0, -1.0, 0.0]));
        return normalise(product(short(scale(from, -1.0)), [x, y, z, 0.0]));
    }
    short(from)
}

/// `from` taken `w` of the way to `to`: rotations by the shortest arc, normalised; translations
/// linearly; at one, `to` exactly.
fn mix(from: BoneTransform, to: BoneTransform, w: f32) -> BoneTransform {
    if w >= 1.0 {
        return to;
    }
    let sign = if dot4(from.rotation, to.rotation) < 0.0 {
        -1.0
    } else {
        1.0
    };
    let mut rotation = [0.0; 4];
    for (i, r) in rotation.iter_mut().enumerate() {
        *r = from.rotation[i] * (1.0 - w) + sign * to.rotation[i] * w;
    }
    let mut translation = from.translation;
    for (i, t) in translation.iter_mut().enumerate() {
        *t += (to.translation[i] - from.translation[i]) * w;
    }
    BoneTransform {
        translation,
        rotation: normalise(rotation),
        scale: from.scale,
    }
}

fn origin(m: &Matrix) -> Vec3 {
    [m[12], m[13], m[14]]
}

fn apply(m: &Matrix, p: Vec3) -> Vec3 {
    [
        m[0] * p[0] + m[4] * p[1] + m[8] * p[2] + m[12],
        m[1] * p[0] + m[5] * p[1] + m[9] * p[2] + m[13],
        m[2] * p[0] + m[6] * p[1] + m[10] * p[2] + m[14],
    ]
}

fn add(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn scale(a: Vec3, s: f32) -> Vec3 {
    [a[0] * s, a[1] * s, a[2] * s]
}

fn dot(a: Vec3, b: Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// The length of `v`, divided first by its largest part so a huge vector does not overflow (a
/// division, not a reciprocal: the reciprocal of a subnormal part is infinite).
fn length(v: Vec3) -> f32 {
    let big = v[0].abs().max(v[1].abs()).max(v[2].abs());
    if big == 0.0 || !big.is_finite() {
        return big;
    }
    let s = v.map(|c| c / big);
    dot(s, s).sqrt() * big
}

/// `v` at length one, or `None` when it is too short to have a direction.
fn unit(v: Vec3) -> Option<Vec3> {
    let big = v[0].abs().max(v[1].abs()).max(v[2].abs());
    if big * big <= MIN_SQUARED || !big.is_finite() {
        return None;
    }
    let s = scale(v, 1.0 / big);
    Some(scale(s, 1.0 / dot(s, s).sqrt()))
}

fn dot4(a: Quat, b: Quat) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2] + a[3] * b[3]
}

/// The quaternion product `a * b` (x, y, z, w): `b` then `a`.
fn product(a: Quat, b: Quat) -> Quat {
    let [ax, ay, az, aw] = a;
    let [bx, by, bz, bw] = b;
    [
        (aw * bx + ax * bw) + (ay * bz - az * by),
        (aw * by + ay * bw) + (az * bx - ax * bz),
        (aw * bz + az * bw) + (ax * by - ay * bx),
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}

fn conjugate(q: Quat) -> Quat {
    [-q[0], -q[1], -q[2], q[3]]
}

/// `v` turned by the unit rotation `q`: `v + 2w (q x v) + 2 q x (q x v)`.
fn rotate(q: Quat, v: Vec3) -> Vec3 {
    let axis = [q[0], q[1], q[2]];
    let t = scale(cross(axis, v), 2.0);
    add(add(v, scale(t, q[3])), cross(axis, t))
}

/// `q` at length one (the identity when it has no length).
fn normalise(q: Quat) -> Quat {
    let length = dot4(q, q).sqrt();
    if length > 0.0 {
        q.map(|v| v / length)
    } else {
        IDENTITY
    }
}
