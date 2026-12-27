//! A two-bone chain turned to the exact other side: whatever way it points, the half turn is
//! made, although the rounding of an `f32` never makes two skew vectors exactly opposite.

#![expect(clippy::unwrap_used, reason = "a test unwraps its own data")]

use atlas_anim::{
    local_to_model, two_bone, BoneDesc, BoneTransform, Pole, Skeleton, Tip, TwoBone, TwoBoneGoal,
    IDENTITY_MATRIX,
};

fn bone(name: &str, parent: Option<usize>, translation: [f32; 3]) -> BoneDesc {
    BoneDesc {
        name: name.to_owned(),
        parent,
        rest: BoneTransform {
            translation,
            rotation: [0.0, 0.0, 0.0, 1.0],
            scale: [1.0; 3],
        },
        inverse_bind: IDENTITY_MATRIX,
    }
}

/// Where the tip of a straight chain along `way` (0.5 and 0.4 long) ends when it reaches for
/// `target`, far out of its reach.
fn reached(way: [f32; 3], target: [f32; 3]) -> [f32; 3] {
    let skeleton = Skeleton::new(&[
        bone("root", None, [0.0; 3]),
        bone("mid", Some(0), way.map(|x| x * 0.5)),
        bone("tip", Some(1), way.map(|x| x * 0.4)),
    ])
    .unwrap();
    let mut chain = TwoBone::new(0, 1, Tip::Bone(2));
    chain.soft = 1.0;
    let goal = TwoBoneGoal {
        target,
        tip_rotation: None,
        pole: Pole::Animated,
        weight: 1.0,
    };
    let mut pose = skeleton.rest_pose().clone();
    two_bone(&skeleton, &chain, &goal, &mut pose).unwrap();
    let mut model = Vec::new();
    local_to_model(&skeleton, &pose, &mut model).unwrap();
    [model[2][12], model[2][13], model[2][14]]
}

#[test]
fn a_straight_chain_turns_to_the_exact_other_side() {
    let mut wrong = Vec::new();
    for i in 0..2000_u32 {
        // Ways all over the ball: three numbers of small co-prime steps, none of them special.
        let part = |step: u32, of: u32| ((i * step) % of) as f32 / of as f32 - 0.499;
        let v = [part(37, 101), part(53, 211), part(71, 307)];
        let long = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        if long < 0.05 {
            continue;
        }
        let way = v.map(|x| x / long);
        // Opposite, then a little off opposite, both sides of any threshold.
        for off in [0.0, 1.0e-4, 1.0e-3, 3.0e-3, 1.0e-2] {
            let aside = [off * way[1], -off * way[0], 0.0];
            let target = [0, 1, 2].map(|k| 3.0 * (aside[k] - way[k]));
            let far = target.iter().map(|x| x * x).sum::<f32>().sqrt();
            let tip = reached(way, target);
            let miss = [0, 1, 2]
                .map(|k| tip[k] - target[k] / far * 0.9)
                .iter()
                .map(|x| x * x)
                .sum::<f32>()
                .sqrt();
            if miss.is_nan() || miss > 1.0e-3 {
                wrong.push((way, off, miss));
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "{} chains missed, as {:?}",
        wrong.len(),
        &wrong[..wrong.len().min(3)]
    );
}
