//! The pose hash: FNV-1a of the pose's `f32` bytes in bone order.

use atlas_anim::{pose_hash, BoneTransform, Pose};

/// FNV-1a 64 of `bytes`, written out here as the reference.
fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn two_bones() -> Pose {
    let mut pose = Pose::new(2);
    pose.set_bone(
        0,
        BoneTransform {
            translation: [0.0, 1.0, 0.0],
            rotation: [0.0, 0.0, 0.6, 0.8],
            scale: [1.0, 2.0, 1.0],
        },
    );
    pose.set_bone(
        1,
        BoneTransform {
            translation: [0.25, -0.5, 3.0],
            ..BoneTransform::IDENTITY
        },
    );
    pose
}

#[test]
fn pose_hash_of_no_bones_is_the_fnv_offset() {
    assert_eq!(pose_hash(&Pose::new(0)), 0xcbf2_9ce4_8422_2325);
}

#[test]
fn pose_hash_is_fnv1a_of_the_le_bytes_in_bone_order() {
    let pose = two_bones();
    let mut bytes = Vec::new();
    for bone in 0..pose.len() {
        let Some(b) = pose.bone(bone) else {
            panic!("bone {bone}")
        };
        for v in b.translation.iter().chain(&b.rotation).chain(&b.scale) {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
    }
    assert_eq!(bytes.len(), 2 * 10 * 4);
    assert_eq!(pose_hash(&pose), fnv1a(&bytes));
}

#[test]
fn pose_hash_changes_with_one_bit_and_with_bone_order() {
    let pose = two_bones();
    let base = pose_hash(&pose);
    let mut zero = pose.clone();
    let mut negative = pose.clone();
    let (Some(a), Some(b)) = (pose.bone(0), pose.bone(1)) else {
        panic!("two bones")
    };
    zero.set_bone(
        1,
        BoneTransform {
            translation: [0.0, -0.5, 3.0],
            ..b
        },
    );
    negative.set_bone(
        1,
        BoneTransform {
            translation: [-0.0, -0.5, 3.0],
            ..b
        },
    );
    assert_ne!(pose_hash(&zero), pose_hash(&negative), "-0.0 is not 0.0");
    let mut swapped = pose.clone();
    swapped.set_bone(0, b);
    swapped.set_bone(1, a);
    assert_ne!(pose_hash(&swapped), base, "the bone order counts");
    assert_eq!(pose_hash(&pose.clone()), base, "equal poses hash the same");
}
