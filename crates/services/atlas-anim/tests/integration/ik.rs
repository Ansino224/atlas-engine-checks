//! Two-bone inverse kinematics (IK-1): reach, the pole's half-plane, soft reach and stretch,
//! weights, the sample mannequin's virtual tip, and the pinned pose hash.

#![expect(clippy::unwrap_used, reason = "a test unwraps its own data")]

use atlas_anim::{
    local_to_model, pose_hash, two_bone, BoneDesc, BoneTransform, Matrix, Pole, Pose, Skeleton,
    Tip, TwoBone, TwoBoneGoal, IDENTITY_MATRIX,
};
use proptest::prelude::*;

const PELVIS: usize = 0;
const THIGH: usize = 1;
const SHIN: usize = 2;
const FOOT: usize = 3;
const OTHER: usize = 4;

fn quat(axis: [f32; 3], s: f32) -> [f32; 4] {
    // A unit quaternion from an axis and the sine of the half angle (no trigonometry needed).
    let n = (axis[0] * axis[0] + axis[1] * axis[1] + axis[2] * axis[2]).sqrt();
    let c = (1.0 - s * s).sqrt();
    [axis[0] / n * s, axis[1] / n * s, axis[2] / n * s, c]
}

fn bone(name: &str, parent: Option<usize>, translation: [f32; 3], rotation: [f32; 4]) -> BoneDesc {
    BoneDesc {
        name: name.to_owned(),
        parent,
        rest: BoneTransform {
            translation,
            rotation,
            scale: [1.0; 3],
        },
        inverse_bind: IDENTITY_MATRIX,
    }
}

/// A pelvis turned and moved off the origin, a thigh (0.5 m), a shin (0.42 m) and a foot, and
/// one more bone under the pelvis that the solver must not touch.
fn leg() -> Skeleton {
    Skeleton::new(&[
        bone(
            "pelvis",
            None,
            [0.3, 1.0, -0.2],
            quat([0.0, 1.0, 0.0], 0.26),
        ),
        bone(
            "thigh",
            Some(0),
            [0.2, -0.1, 0.05],
            quat([0.0, 0.0, 1.0], 0.05),
        ),
        bone(
            "shin",
            Some(1),
            [0.0, -0.5, 0.02],
            quat([1.0, 0.0, 0.0], -0.1),
        ),
        bone(
            "foot",
            Some(2),
            [0.0, -0.42, 0.03],
            quat([1.0, 0.0, 0.0], 0.3),
        ),
        bone("other", Some(0), [-0.2, -0.1, 0.0], [0.0, 0.0, 0.0, 1.0]),
    ])
    .unwrap()
}

fn chain() -> TwoBone {
    TwoBone::new(THIGH, SHIN, Tip::Bone(FOOT))
}

fn goal(target: [f32; 3], pole: Pole) -> TwoBoneGoal {
    TwoBoneGoal {
        target,
        tip_rotation: None,
        pole,
        weight: 1.0,
    }
}

fn model(skeleton: &Skeleton, pose: &Pose) -> Vec<Matrix> {
    let mut out = Vec::new();
    local_to_model(skeleton, pose, &mut out).unwrap();
    out
}

fn origin(m: &Matrix) -> [f32; 3] {
    [m[12], m[13], m[14]]
}

fn apply(m: &Matrix, p: [f32; 3]) -> [f32; 3] {
    [
        m[0] * p[0] + m[4] * p[1] + m[8] * p[2] + m[12],
        m[1] * p[0] + m[5] * p[1] + m[9] * p[2] + m[13],
        m[2] * p[0] + m[6] * p[1] + m[10] * p[2] + m[14],
    ]
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn scale(a: [f32; 3], s: f32) -> [f32; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn length(a: [f32; 3]) -> f32 {
    dot(a, a).sqrt()
}

fn unit(a: [f32; 3]) -> [f32; 3] {
    scale(a, 1.0 / length(a))
}

/// `a` without its part along the unit vector `u`.
fn perpendicular(a: [f32; 3], u: [f32; 3]) -> [f32; 3] {
    sub(a, scale(u, dot(a, u)))
}

fn point_of(skeleton: &Skeleton, pose: &Pose, bone: usize) -> [f32; 3] {
    origin(&model(skeleton, pose)[bone])
}

/// The animated pose: the rest pose with the knee bent forward and the hip turned a little.
fn animated(skeleton: &Skeleton) -> Pose {
    let mut pose = skeleton.rest_pose().clone();
    let mut shin = pose.bone(SHIN).unwrap();
    shin.rotation = quat([1.0, 0.0, 0.0], -0.35);
    pose.set_bone(SHIN, shin);
    let mut thigh = pose.bone(THIGH).unwrap();
    thigh.rotation = quat([1.0, 0.2, 0.0], 0.2);
    pose.set_bone(THIGH, thigh);
    pose
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn range(&mut self, low: f32, high: f32) -> f32 {
        let unit = (self.next() >> 40) as f32 / (1_u64 << 24) as f32;
        low + (high - low) * unit
    }

    fn direction(&mut self) -> [f32; 3] {
        loop {
            let v = [
                self.range(-1.0, 1.0),
                self.range(-1.0, 1.0),
                self.range(-1.0, 1.0),
            ];
            let l = length(v);
            if l > 0.1 && l <= 1.0 {
                return scale(v, 1.0 / l);
            }
        }
    }
}

fn bits(pose: &Pose) -> Vec<u32> {
    let mut out = Vec::new();
    for b in 0..pose.len() {
        let t = pose.bone(b).unwrap();
        for v in t.translation.iter().chain(&t.rotation).chain(&t.scale) {
            out.push(v.to_bits());
        }
    }
    out
}

fn bone_bits(pose: &Pose, bone: usize) -> Vec<u32> {
    let t = pose.bone(bone).unwrap();
    t.translation
        .iter()
        .chain(&t.rotation)
        .chain(&t.scale)
        .map(|v| v.to_bits())
        .collect()
}

fn norms_are_one(pose: &Pose) -> bool {
    pose.rotations().iter().all(|r| {
        let n = (r[0] * r[0] + r[1] * r[1] + r[2] * r[2] + r[3] * r[3]).sqrt();
        r.iter().all(|v| v.is_finite()) && (n - 1.0).abs() < 1e-5
    }) && pose.translations().iter().flatten().all(|v| v.is_finite())
}

/// The chain's lengths in model space: hip to knee and knee to foot.
fn lengths(skeleton: &Skeleton, pose: &Pose) -> (f32, f32) {
    let m = model(skeleton, pose);
    let (hip, knee, foot) = (origin(&m[THIGH]), origin(&m[SHIN]), origin(&m[FOOT]));
    (length(sub(knee, hip)), length(sub(foot, knee)))
}

#[test]
fn two_bone_reaches_a_reachable_target_within_1e4() {
    let skeleton = leg();
    let input = animated(&skeleton);
    let hip = point_of(&skeleton, &input, THIGH);
    let (l1, l2) = lengths(&skeleton, &input);
    let reach = TwoBone::DEFAULT_SOFT * (l1 + l2);
    let mut rng = Rng(11);
    for case in 0..200 {
        let distance = rng.range((l1 - l2).abs() + 0.02, reach - 0.01);
        let target = add(hip, scale(rng.direction(), distance));
        let hint = match case % 3 {
            0 => Pole::Animated,
            1 => Pole::Point(add(hip, scale(rng.direction(), 2.0))),
            _ => Pole::Direction(rng.direction()),
        };
        let mut pose = input.clone();
        two_bone(&skeleton, &chain(), &goal(target, hint), &mut pose).unwrap();
        let tip = point_of(&skeleton, &pose, FOOT);
        assert!(
            length(sub(tip, target)) < 1e-4,
            "case {case}: tip {tip:?} target {target:?}"
        );
        // The chain keeps its lengths and the hip stays where it was.
        let (a, b) = lengths(&skeleton, &pose);
        assert!(
            (a - l1).abs() < 1e-5 && (b - l2).abs() < 1e-5,
            "case {case}"
        );
        assert!(length(sub(point_of(&skeleton, &pose, THIGH), hip)) < 1e-6);
        assert_eq!(bone_bits(&pose, OTHER), bone_bits(&input, OTHER));
        assert_eq!(bone_bits(&pose, PELVIS), bone_bits(&input, PELVIS));
    }
}

#[test]
fn two_bone_knee_bends_toward_the_pole() {
    let skeleton = leg();
    let input = animated(&skeleton);
    let hip = point_of(&skeleton, &input, THIGH);
    let target = add(hip, [0.1, -0.6, 0.15]);
    let axis = unit(sub(target, hip));
    let mut rng = Rng(3);
    for case in 0..64 {
        let side = perpendicular(rng.direction(), axis);
        if length(side) < 0.2 {
            continue;
        }
        let side = unit(side);
        // A point pole and the same side as a direction, each with some part along the axis.
        let along = rng.range(-0.5, 0.5);
        for pole in [
            Pole::Point(add(hip, add(scale(side, 0.8), scale(axis, along)))),
            Pole::Direction(add(side, scale(axis, along))),
        ] {
            let mut pose = input.clone();
            two_bone(&skeleton, &chain(), &goal(target, pole), &mut pose).unwrap();
            let knee = point_of(&skeleton, &pose, SHIN);
            let bend = unit(perpendicular(sub(knee, hip), axis));
            assert!(
                dot(bend, side) > 1.0 - 1e-4,
                "case {case}: the knee bends {bend:?}, the pole is {side:?}"
            );
            assert!(length(sub(point_of(&skeleton, &pose, FOOT), target)) < 1e-4);
        }
    }
    // With no pole the knee keeps the animated bend's side.
    let animated_bend = perpendicular(sub(point_of(&skeleton, &input, SHIN), hip), axis);
    let mut pose = input.clone();
    two_bone(
        &skeleton,
        &chain(),
        &goal(target, Pole::Animated),
        &mut pose,
    )
    .unwrap();
    let bend = perpendicular(sub(point_of(&skeleton, &pose, SHIN), hip), axis);
    assert!(dot(unit(bend), unit(animated_bend)) > 1.0 - 1e-4);
}

#[test]
fn two_bone_unreachable_target_extends_toward_it_without_nan() {
    let skeleton = leg();
    let input = animated(&skeleton);
    let hip = point_of(&skeleton, &input, THIGH);
    let (l1, l2) = lengths(&skeleton, &input);
    let full = l1 + l2;
    let mut rng = Rng(5);
    for case in 0..64 {
        let direction = rng.direction();
        let distance = [full * 1.01, full * 3.0, 1e4][case % 3];
        let target = add(hip, scale(direction, distance));
        let mut pose = input.clone();
        two_bone(
            &skeleton,
            &chain(),
            &goal(target, Pole::Direction([0.0, 0.0, 1.0])),
            &mut pose,
        )
        .unwrap();
        assert!(norms_are_one(&pose), "case {case}");
        let reach = sub(point_of(&skeleton, &pose, FOOT), hip);
        assert!(
            dot(unit(reach), direction) > 1.0 - 1e-5,
            "case {case}: points away"
        );
        // Soft reach: past `soft` of the full length the chain eases toward it, never past it.
        let got = length(reach);
        assert!(got <= full + 1e-5, "case {case}: {got} past {full}");
        assert!(
            got >= TwoBone::DEFAULT_SOFT * full - 1e-5,
            "case {case}: {got}"
        );
    }
    // Soft reach is continuous and grows with the distance.
    let mut last = 0.845;
    for step in 0..40 {
        let target = add(hip, [0.0, -(0.85 + step as f32 * 0.005), 0.0]);
        let mut pose = input.clone();
        two_bone(
            &skeleton,
            &chain(),
            &goal(target, Pole::Animated),
            &mut pose,
        )
        .unwrap();
        let got = length(sub(point_of(&skeleton, &pose, FOOT), hip));
        assert!(
            got > last && got - last < 0.0051,
            "step {step}: {last} to {got}"
        );
        last = got;
    }
}

#[test]
fn two_bone_stretch_reaches_up_to_its_factor() {
    let skeleton = leg();
    let input = animated(&skeleton);
    let hip = point_of(&skeleton, &input, THIGH);
    let (l1, l2) = lengths(&skeleton, &input);
    let full = l1 + l2;
    let mut stretchy = chain();
    stretchy.soft = 1.0;
    stretchy.stretch = 1.5;
    let target = add(hip, scale(unit([0.2, -1.0, 0.1]), full * 1.2));
    let mut pose = input.clone();
    two_bone(
        &skeleton,
        &stretchy,
        &goal(target, Pole::Animated),
        &mut pose,
    )
    .unwrap();
    assert!(length(sub(point_of(&skeleton, &pose, FOOT), target)) < 1e-4);
    let (a, b) = lengths(&skeleton, &pose);
    assert!((a / l1 - 1.2).abs() < 1e-4 && (b / l2 - 1.2).abs() < 1e-4);
    // Past the factor it holds at the longest length, pointing at the target.
    let far = add(hip, scale(unit([0.2, -1.0, 0.1]), full * 2.0));
    let mut pose = input.clone();
    two_bone(&skeleton, &stretchy, &goal(far, Pole::Animated), &mut pose).unwrap();
    let got = length(sub(point_of(&skeleton, &pose, FOOT), hip));
    assert!((got - full * 1.5).abs() < 1e-4, "{got}");
    // No stretch (the default) never lengthens a bone.
    let mut pose = input.clone();
    two_bone(&skeleton, &chain(), &goal(far, Pole::Animated), &mut pose).unwrap();
    assert_eq!(pose.translations(), input.translations());
}

#[test]
fn two_bone_target_at_the_root_is_a_controlled_result() {
    let skeleton = leg();
    let input = animated(&skeleton);
    let hip = point_of(&skeleton, &input, THIGH);
    let (l1, l2) = lengths(&skeleton, &input);
    for pole in [
        Pole::Animated,
        Pole::Point(hip),
        Pole::Direction([0.0, 0.0, 1.0]),
    ] {
        let mut pose = input.clone();
        two_bone(&skeleton, &chain(), &goal(hip, pole), &mut pose).unwrap();
        assert!(norms_are_one(&pose), "{pole:?}");
        // As close as the chain folds: the difference of the two lengths.
        let got = length(sub(point_of(&skeleton, &pose, FOOT), hip));
        assert!((got - (l1 - l2).abs()).abs() < 1e-4, "{pole:?}: {got}");
    }
    // A chain rooted at the origin and a target a hair off it (down to a subnormal distance):
    // the same fold, with no overflow.
    let id = [0.0, 0.0, 0.0, 1.0];
    let small = Skeleton::new(&[
        bone("upper", None, [0.0; 3], id),
        bone("lower", Some(0), [0.0, -0.5, 0.0], id),
        bone("end", Some(1), [0.0, -0.42, 0.0], id),
    ])
    .unwrap();
    for tiny in [1e-20, 1e-30, 1e-38, 1e-44] {
        let mut pose = small.rest_pose().clone();
        let chain = TwoBone::new(0, 1, Tip::Bone(2));
        two_bone(
            &small,
            &chain,
            &goal([tiny, 0.0, 0.0], Pole::Animated),
            &mut pose,
        )
        .unwrap();
        assert!(norms_are_one(&pose), "{tiny}");
        let got = length(point_of(&small, &pose, 2));
        assert!((got - 0.08).abs() < 1e-4, "{tiny}: {got}");
    }
    // Equal lengths fold the tip onto the root.
    let mut even = leg();
    let mut descs = Vec::new();
    for b in 0..even.len() {
        let mut rest = even.rest_pose().bone(b).unwrap();
        if b == FOOT {
            rest.translation = [0.0, -0.5, 0.0];
        }
        if b == SHIN {
            rest.translation = [0.0, -0.5, 0.0];
        }
        descs.push(BoneDesc {
            name: even.name(b).unwrap().to_owned(),
            parent: even.parents()[b],
            rest,
            inverse_bind: IDENTITY_MATRIX,
        });
    }
    even = Skeleton::new(&descs).unwrap();
    let mut pose = even.rest_pose().clone();
    let hip = point_of(&even, &pose, THIGH);
    two_bone(&even, &chain(), &goal(hip, Pole::Animated), &mut pose).unwrap();
    assert!(norms_are_one(&pose));
    assert!(length(sub(point_of(&even, &pose, FOOT), hip)) < 1e-4);
}

#[test]
fn two_bone_weight_zero_is_the_input_bitwise() {
    let skeleton = leg();
    let input = animated(&skeleton);
    let hip = point_of(&skeleton, &input, THIGH);
    let target = add(hip, [0.3, -0.4, 0.2]);
    let mut pose = input.clone();
    let mut zero = goal(target, Pole::Direction([0.0, 0.0, 1.0]));
    zero.weight = 0.0;
    zero.tip_rotation = Some([0.0, 0.0, 0.0, 1.0]);
    two_bone(&skeleton, &chain(), &zero, &mut pose).unwrap();
    assert_eq!(bits(&pose), bits(&input));
    assert_eq!(pose_hash(&pose), pose_hash(&input));
    // A weight between: the tip lies between the input's and the solved one's distances.
    let before = length(sub(point_of(&skeleton, &input, FOOT), target));
    let mut last = before;
    for step in 1..=10 {
        let mut part = zero;
        part.weight = step as f32 / 10.0;
        let mut pose = input.clone();
        two_bone(&skeleton, &chain(), &part, &mut pose).unwrap();
        let now = length(sub(point_of(&skeleton, &pose, FOOT), target));
        assert!(now < last, "weight {}: {now} not below {last}", part.weight);
        assert!(norms_are_one(&pose));
        last = now;
    }
    assert!(last < 1e-4);
    // An input rotation stored with its sign turned is the same rotation: a part weight takes
    // the shortest arc either way, so the tip lands at the same place.
    let mut half = zero;
    half.weight = 0.5;
    let mut plain = input.clone();
    two_bone(&skeleton, &chain(), &half, &mut plain).unwrap();
    let mut flipped = input.clone();
    for b in [THIGH, SHIN] {
        let mut t = flipped.bone(b).unwrap();
        t.rotation = t.rotation.map(|v| -v);
        flipped.set_bone(b, t);
    }
    two_bone(&skeleton, &chain(), &half, &mut flipped).unwrap();
    let (a, b) = (
        point_of(&skeleton, &plain, FOOT),
        point_of(&skeleton, &flipped, FOOT),
    );
    assert!(length(sub(a, b)) < 1e-5, "{a:?} {b:?}");
}

#[test]
fn two_bone_tip_rotation_sets_the_tip_bone_in_model_space() {
    let skeleton = leg();
    let input = animated(&skeleton);
    let hip = point_of(&skeleton, &input, THIGH);
    let wanted = quat([0.3, 1.0, -0.2], 0.4);
    let mut with = goal(add(hip, [0.1, -0.7, 0.2]), Pole::Animated);
    with.tip_rotation = Some(wanted);
    let mut pose = input.clone();
    two_bone(&skeleton, &chain(), &with, &mut pose).unwrap();
    let m = model(&skeleton, &pose)[FOOT];
    let mut rotated = Pose::new(1);
    rotated.set_bone(
        0,
        BoneTransform {
            rotation: wanted,
            ..BoneTransform::IDENTITY
        },
    );
    let w = rotated.bone(0).unwrap().to_matrix();
    for i in [0, 1, 2, 4, 5, 6, 8, 9, 10] {
        assert!((m[i] - w[i]).abs() < 1e-5, "{i}: {} {}", m[i], w[i]);
    }
    // The same rotation with its sign turned gives the same part-weight result (shortest arc).
    let half = |rotation: [f32; 4]| {
        let mut pose = input.clone();
        let g = TwoBoneGoal {
            tip_rotation: Some(rotation),
            weight: 0.5,
            ..with
        };
        two_bone(&skeleton, &chain(), &g, &mut pose).unwrap();
        model(&skeleton, &pose)[FOOT]
    };
    let (plus, minus) = (half(wanted), half(wanted.map(|v| -v)));
    for i in 0..16 {
        assert!(
            (plus[i] - minus[i]).abs() < 1e-5,
            "{i}: {} {}",
            plus[i],
            minus[i]
        );
    }
    // Without one, the tip bone keeps its local rotation.
    let mut pose = input.clone();
    with.tip_rotation = None;
    two_bone(&skeleton, &chain(), &with, &mut pose).unwrap();
    assert_eq!(bone_bits(&pose, FOOT), bone_bits(&input, FOOT));
}

/// The sample mannequin's bones as `samples/third-person/models/mannequin.glb` holds them (its
/// skin's joint order): no rotations, the hips 0.95 m up, upper and lower legs 0.45 m.
fn mannequin() -> Skeleton {
    let id = [0.0, 0.0, 0.0, 1.0];
    Skeleton::new(&[
        bone("Hips", None, [0.0, 0.95, 0.0], id),
        bone("Spine", Some(0), [0.0, 0.1, 0.0], id),
        bone("Head", Some(1), [0.0, 0.45, 0.0], id),
        bone("UpperArm.L", Some(1), [0.22, 0.4, 0.0], id),
        bone("LowerArm.L", Some(3), [0.0, -0.28, 0.0], id),
        bone("UpperArm.R", Some(1), [-0.22, 0.4, 0.0], id),
        bone("LowerArm.R", Some(5), [0.0, -0.28, 0.0], id),
        bone("UpperLeg.L", Some(0), [0.1, -0.05, 0.0], id),
        bone("LowerLeg.L", Some(7), [0.0, -0.45, 0.0], id),
        bone("UpperLeg.R", Some(0), [-0.1, -0.05, 0.0], id),
        bone("LowerLeg.R", Some(9), [0.0, -0.45, 0.0], id),
    ])
    .unwrap()
}

#[test]
fn two_bone_virtual_tip_on_the_mannequin_lower_leg() {
    let skeleton = mannequin();
    let upper = skeleton.find("UpperLeg.L").unwrap();
    let lower = skeleton.find("LowerLeg.L").unwrap();
    let offset = [0.0, -0.45, 0.0];
    let left = TwoBone::new(upper, lower, Tip::Offset(offset));
    let input = skeleton.rest_pose().clone();
    let hip = point_of(&skeleton, &input, upper);
    assert!(length(sub(hip, [0.1, 0.9, 0.0])) < 1e-6);
    // A step 0.2 m up and forward: the leg is straight in the rest pose, so the pole decides.
    for target in [[0.1, 0.2, 0.1], [0.15, 0.25, 0.0], [0.05, 0.4, 0.3]] {
        let mut pose = input.clone();
        let forward = Pole::Point([0.1, 0.5, 1.0]);
        two_bone(&skeleton, &left, &goal(target, forward), &mut pose).unwrap();
        let m = model(&skeleton, &pose);
        let tip = apply(&m[lower], offset);
        assert!(length(sub(tip, target)) < 1e-4, "{target:?}: {tip:?}");
        assert!(origin(&m[lower])[2] > 0.0, "the knee bends forward");
        assert!(norms_are_one(&pose));
        for b in (0..skeleton.len()).filter(|&b| b != upper && b != lower) {
            assert_eq!(bone_bits(&pose, b), bone_bits(&input, b), "bone {b}");
        }
    }
    // A straight leg with no pole still bends somewhere and reaches.
    let mut pose = input.clone();
    two_bone(
        &skeleton,
        &left,
        &goal([0.1, 0.3, 0.0], Pole::Animated),
        &mut pose,
    )
    .unwrap();
    let tip = apply(&model(&skeleton, &pose)[lower], offset);
    assert!(length(sub(tip, [0.1, 0.3, 0.0])) < 1e-4);
    // Equal lengths and a target at the hip: the straight leg folds onto itself (the lower bone
    // turns half a turn).
    let mut pose = input.clone();
    two_bone(&skeleton, &left, &goal(hip, Pole::Animated), &mut pose).unwrap();
    let tip = apply(&model(&skeleton, &pose)[lower], offset);
    assert!(length(sub(tip, hip)) < 1e-4, "{tip:?}");
    assert!(norms_are_one(&pose));
    // A stretch with a virtual tip lengthens the upper leg alone, and the tip reaches.
    let stretchy = TwoBone {
        soft: 1.0,
        stretch: 1.5,
        ..left
    };
    let far = add(hip, [0.0, -1.08, 0.0]);
    let mut pose = input.clone();
    two_bone(&skeleton, &stretchy, &goal(far, Pole::Animated), &mut pose).unwrap();
    let m = model(&skeleton, &pose);
    assert!(length(sub(apply(&m[lower], offset), far)) < 1e-4);
    assert!((length(sub(origin(&m[lower]), hip)) - 0.63).abs() < 1e-4);
}

#[test]
fn two_bone_refuses_bad_input_with_coded_errors() {
    let skeleton = leg();
    let pose = animated(&skeleton);
    let fine = goal([0.0, 0.5, 0.0], Pole::Animated);
    let code = |chain: TwoBone, goal: TwoBoneGoal, pose: &Pose| {
        let mut pose = pose.clone();
        let before = bits(&pose);
        let error = two_bone(&skeleton, &chain, &goal, &mut pose).unwrap_err();
        assert_eq!(bits(&pose), before, "a refused solve changes nothing");
        error.code().to_string()
    };
    let bad_chains = [
        TwoBone::new(PELVIS, SHIN, Tip::Bone(FOOT)),
        TwoBone::new(THIGH, SHIN, Tip::Bone(OTHER)),
        TwoBone::new(THIGH, 9, Tip::Bone(FOOT)),
        TwoBone::new(THIGH, SHIN, Tip::Bone(9)),
        TwoBone::new(THIGH, SHIN, Tip::Offset([f32::NAN, 0.0, 0.0])),
        TwoBone {
            soft: 0.0,
            ..chain()
        },
        TwoBone {
            soft: 1.5,
            ..chain()
        },
        TwoBone {
            stretch: 0.5,
            ..chain()
        },
        TwoBone {
            stretch: f32::INFINITY,
            ..chain()
        },
    ];
    for bad in bad_chains {
        assert_eq!(code(bad, fine, &pose), "ATL-CORE-0001", "{bad:?}");
    }
    let bad_goals = [
        TwoBoneGoal {
            weight: -0.1,
            ..fine
        },
        TwoBoneGoal {
            weight: 1.5,
            ..fine
        },
        TwoBoneGoal {
            weight: f32::NAN,
            ..fine
        },
        TwoBoneGoal {
            target: [f32::NAN, 0.0, 0.0],
            ..fine
        },
        TwoBoneGoal {
            pole: Pole::Point([0.0, f32::INFINITY, 0.0]),
            ..fine
        },
        TwoBoneGoal {
            tip_rotation: Some([0.0, 0.0, 0.0, f32::NAN]),
            ..fine
        },
    ];
    for bad in bad_goals {
        assert_eq!(code(chain(), bad, &pose), "ATL-CORE-0001", "{bad:?}");
    }
    assert_eq!(code(chain(), fine, &Pose::new(3)), "ATL-ANIM-0004");
    assert_eq!(code(chain(), fine, &Pose::new(6)), "ATL-ANIM-0004");
}

/// One fixed solve of every pole kind with soft reach, stretch, a tip rotation and a weight.
fn fixed_solve() -> Pose {
    let skeleton = leg();
    let mut pose = animated(&skeleton);
    let hip = point_of(&skeleton, &pose, THIGH);
    let mut stretchy = chain();
    stretchy.stretch = 1.25;
    let goals = [
        goal(add(hip, [0.1, -0.6, 0.15]), Pole::Animated),
        goal(add(hip, [0.0, -1.0, 0.1]), Pole::Point([0.3, 0.6, 1.0])),
        TwoBoneGoal {
            tip_rotation: Some(quat([0.0, 1.0, 0.5], 0.2)),
            weight: 0.6,
            ..goal(
                add(hip, [-0.2, -0.5, 0.3]),
                Pole::Direction([0.2, 0.0, 1.0]),
            )
        },
    ];
    for g in goals {
        two_bone(&skeleton, &stretchy, &g, &mut pose).unwrap();
    }
    pose
}

#[test]
fn two_bone_pose_hash_is_pinned() {
    // A change of formula, of the order of operations or a fused multiply-add changes it.
    assert_eq!(pose_hash(&fixed_solve()), 0xbfd0_3f82_db4d_975c);
}

#[test]
fn two_bone_pose_hash_same_at_1_and_n_threads() {
    let skeleton = leg();
    let input = animated(&skeleton);
    let hip = point_of(&skeleton, &input, THIGH);
    let solve = |i: usize| {
        let f = i as f32;
        let target = add(hip, [0.01 * f - 0.3, -0.4 - 0.005 * f, 0.2]);
        let mut pose = input.clone();
        two_bone(
            &skeleton,
            &chain(),
            &goal(target, Pole::Direction([0.0, 0.0, 1.0])),
            &mut pose,
        )
        .unwrap();
        pose_hash(&pose)
    };
    let one: Vec<u64> = (0..64).map(solve).collect();
    for threads in [2, 4, 8] {
        let mut many = vec![0; 64];
        std::thread::scope(|scope| {
            for (part, out) in many.chunks_mut(64 / threads).enumerate() {
                let solve = &solve;
                scope.spawn(move || {
                    for (i, slot) in out.iter_mut().enumerate() {
                        *slot = solve(part * (64 / threads) + i);
                    }
                });
            }
        });
        assert_eq!(many, one, "{threads} threads");
    }
}

#[test]
fn two_bone_keeps_buffer_capacity() {
    let skeleton = leg();
    let mut pose = animated(&skeleton);
    let hip = point_of(&skeleton, &pose, THIGH);
    let pointers = |p: &Pose| {
        (
            p.translations().as_ptr() as usize,
            p.rotations().as_ptr() as usize,
            p.scales().as_ptr() as usize,
        )
    };
    let before = pointers(&pose);
    let mut stretchy = chain();
    stretchy.stretch = 2.0;
    for i in 0..10 {
        let target = add(hip, [0.0, -0.3 - 0.1 * i as f32, 0.1]);
        two_bone(
            &skeleton,
            &stretchy,
            &goal(target, Pole::Animated),
            &mut pose,
        )
        .unwrap();
    }
    assert_eq!(pointers(&pose), before);
    assert_eq!(pose.len(), skeleton.len());
}

proptest! {
    #[test]
    fn two_bone_keeps_rotation_norm_one(seed in any::<u64>()) {
        let skeleton = leg();
        let mut rng = Rng(seed);
        let mut pose = animated(&skeleton);
        let hip = point_of(&skeleton, &pose, THIGH);
        let mut solver = chain();
        solver.soft = rng.range(0.5, 1.0);
        solver.stretch = rng.range(1.0, 2.0);
        for _ in 0..4 {
            let target = add(hip, scale(rng.direction(), rng.range(0.0, 3.0)));
            let pole = match rng.next() % 3 {
                0 => Pole::Animated,
                1 => Pole::Point(add(hip, scale(rng.direction(), rng.range(0.0, 2.0)))),
                _ => Pole::Direction(scale(rng.direction(), rng.range(0.0, 2.0))),
            };
            let tip_rotation = rng.next().is_multiple_of(2).then(|| quat(rng.direction(), rng.range(-1.0, 1.0)));
            let g = TwoBoneGoal { target, tip_rotation, pole, weight: rng.range(0.0, 1.0) };
            two_bone(&skeleton, &solver, &g, &mut pose).unwrap();
            prop_assert!(norms_are_one(&pose), "{g:?}");
        }
    }
}
