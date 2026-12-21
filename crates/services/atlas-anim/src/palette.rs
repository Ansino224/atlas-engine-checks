//! Local to model: the pose's bone matrices composed parent first, and the skinning palette.

use atlas_core::{err, Result};

use crate::errors::POSE_SIZE;
use crate::pose::{mul, Matrix, Pose, IDENTITY_MATRIX};
use crate::skeleton::Skeleton;

/// Writes the model-space matrix of every bone of `pose` into `model`, in bone order: a root's
/// matrix is its local one, any other bone's is its parent's times its local one. `model` keeps
/// its allocation between calls.
///
/// # Errors
/// `ATL-ANIM-0004` when `pose` is not the size of `skeleton`.
pub fn local_to_model(skeleton: &Skeleton, pose: &Pose, model: &mut Vec<Matrix>) -> Result<()> {
    if pose.len() != skeleton.len() {
        return Err(err!(POSE_SIZE, got = pose.len(), expected = skeleton.len()));
    }
    model.clear();
    for (bone, parent) in skeleton.parents().iter().enumerate() {
        let local = pose
            .bone(bone)
            .map_or(IDENTITY_MATRIX, |transform| transform.to_matrix());
        // Parents come first, so the parent's matrix is already in `model`.
        let matrix = match parent.and_then(|p| model.get(p)) {
            Some(parent) => mul(parent, &local),
            None => local,
        };
        model.push(matrix);
    }
    Ok(())
}

/// Writes the skinning matrix of every bone into `palette`, in the **source** (skin joint) order
/// the mesh's joint indices use: the bone's model matrix times its inverse bind matrix.
///
/// # Errors
/// `ATL-ANIM-0004` when `model` is not the size of `skeleton`.
pub fn skinning_palette(
    skeleton: &Skeleton,
    model: &[Matrix],
    palette: &mut Vec<Matrix>,
) -> Result<()> {
    if model.len() != skeleton.len() {
        return Err(err!(
            POSE_SIZE,
            got = model.len(),
            expected = skeleton.len()
        ));
    }
    palette.clear();
    palette.resize(skeleton.len(), IDENTITY_MATRIX);
    for ((bone, matrix), inverse_bind) in model.iter().enumerate().zip(skeleton.inverse_binds()) {
        if let Some(slot) = skeleton
            .source_of(bone)
            .and_then(|source| palette.get_mut(source))
        {
            *slot = mul(matrix, inverse_bind);
        }
    }
    Ok(())
}
