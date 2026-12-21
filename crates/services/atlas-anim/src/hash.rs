//! The pose hash (AN-4): a stable 64-bit FNV-1a of a pose's values, so a golden replay, the
//! world hash and a scenario can compare poses without comparing every float.

use crate::pose::Pose;

const OFFSET: u64 = 0xcbf2_9ce4_8422_2325; // fixed: the FNV-1a 64-bit offset basis
const PRIME: u64 = 0x0000_0100_0000_01b3; // fixed: the FNV-1a 64-bit prime

/// The hash of `pose`: FNV-1a (64 bits) of its `f32` values as little-endian bytes, bone by
/// bone in bone order, each bone's translation, rotation and scale in that order. Two poses hash
/// the same when their values are bit-identical (`-0.0` and `0.0` differ).
#[must_use]
pub fn pose_hash(pose: &Pose) -> u64 {
    let mut hash = OFFSET;
    let bones = pose
        .translations()
        .iter()
        .zip(pose.rotations())
        .zip(pose.scales());
    for ((t, r), s) in bones {
        for value in t.iter().chain(r).chain(s) {
            for byte in value.to_le_bytes() {
                hash ^= u64::from(byte);
                hash = hash.wrapping_mul(PRIME);
            }
        }
    }
    hash
}
