//! Atlas animation core (AN-2 of the animation design, ADR 0045: own runtime): a skeleton whose
//! bones are ordered parents first, clips of translation, rotation and scale tracks, sampling of
//! a clip at any time into a pose (with a cursor that keeps the key of each track between calls),
//! the pose to model-space matrices and the skinning palette; blending of poses with weights
//! normalised per bone, bone masks and additive layers (AN-3); the pose hash (AN-4); CPU
//! skinning of a mesh by the palette, the reference of the GPU path (AN-5); the state machine v0
//! with a 1D blend: a graph document compiled to flat operations and evaluated per tick from
//! parameters (AN-6); two-bone inverse kinematics with a pole, square roots only (IK-1).
//!
//! Everything here is a pure function of its inputs: no world, no GPU, no allocation after the
//! buffers are made. Bone transforms are `f32` (local, small values; the GPU reads them as they
//! are) and the math is plain IEEE `f32` in a fixed order (add, multiply, divide, square root;
//! no fused multiply-add, no platform trigonometry), so a pose is bit-identical for the same
//! clip and time on every target.

pub mod errors;

mod blend;
mod clip;
mod compile;
mod eval;
mod graph;
mod hash;
mod ik;
mod mask;
mod palette;
mod pose;
mod root;
mod sample;
mod skeleton;
mod skin_cpu;

pub use blend::{add_delta, blend, delta_pose, Layer};
pub use clip::{Channel, Clip, Interpolation, TrackDesc};
pub use compile::{compile, CompiledGraph, Op};
pub use eval::{evaluate, pose_of, FadeSource, Fading, GraphState, Params, Playback, StateTime};
pub use graph::{
    BlendPoint, Compare, Condition, GraphDesc, Motion, ParamDesc, ParamValue, StateDesc, Test,
    TransitionDesc,
};
pub use hash::pose_hash;
pub use ik::{two_bone, Pole, Tip, TwoBone, TwoBoneGoal};
pub use mask::BoneMask;
pub use palette::{local_to_model, skinning_palette};
pub use pose::{BoneTransform, Matrix, Pose, IDENTITY_MATRIX};
pub use root::{root_in_place, root_motion, RootMotion};
pub use sample::{sample, Cursor};
pub use skeleton::{BoneDesc, Skeleton};
pub use skin_cpu::{skin, SkinVertices, Skinned};
