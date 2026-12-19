//! The skeleton: bones ordered parents first, so one forward pass computes model-space matrices.
//!
//! The input order (a glTF skin's joint order, which the skinned mesh's joint indices refer to)
//! may list a child before its parent; the skeleton keeps both orders: the bone order (parents
//! first) for evaluation and the source order for the skinning palette.

use atlas_core::{err, Result};

use crate::errors::BAD_SKELETON;
use crate::pose::{BoneTransform, Matrix, Pose};

/// One bone as the importer gives it, in the source (skin) order.
#[derive(Clone, Debug, PartialEq)]
pub struct BoneDesc {
    /// The bone's name.
    pub name: String,
    /// The index of the parent bone in the same source list, or `None` for a root.
    pub parent: Option<usize>,
    /// The rest transform relative to the parent.
    pub rest: BoneTransform,
    /// The inverse bind matrix, column-major (the identity when the skin has none).
    pub inverse_bind: Matrix,
}

/// A validated skeleton whose bone order puts every parent before its children.
#[derive(Clone, Debug, PartialEq)]
pub struct Skeleton {
    names: Vec<String>,
    parents: Vec<Option<usize>>,
    rest: Pose,
    inverse_binds: Vec<Matrix>,
    /// For each bone, its index in the source list.
    source: Vec<usize>,
    /// For each source index, its bone.
    bone_of_source: Vec<usize>,
}

/// The source indices in an order that puts every parent before its children: each bone in
/// source order, preceded by those of its ancestors not placed yet (so a list already in order
/// is kept as it is).
fn parents_first(bones: &[BoneDesc]) -> Result<Vec<usize>> {
    let count = bones.len();
    let mut placed = vec![false; count];
    let mut in_chain = vec![false; count];
    let mut order = Vec::with_capacity(count);
    let mut chain = Vec::new();
    for start in 0..count {
        let mut at = Some(start);
        while let Some(bone) = at {
            if placed[bone] {
                break;
            }
            if in_chain[bone] {
                let reason = format!("bone {bone} is its own ancestor");
                return Err(err!(BAD_SKELETON, reason = reason));
            }
            in_chain[bone] = true;
            chain.push(bone);
            at = match bones[bone].parent {
                Some(parent) if parent < count => Some(parent),
                Some(parent) => {
                    let reason = format!("bone {bone} names parent {parent}, which is not a bone");
                    return Err(err!(BAD_SKELETON, reason = reason));
                }
                None => None,
            };
        }
        while let Some(bone) = chain.pop() {
            placed[bone] = true;
            order.push(bone);
        }
    }
    Ok(order)
}

impl Skeleton {
    /// Orders `bones` parents first (keeping the source order among bones that are already in
    /// order) and checks them.
    ///
    /// # Errors
    /// `ATL-ANIM-0001` for no bones, a parent that is not a bone of the list, a cycle, or a rest
    /// transform or inverse bind matrix that is not finite.
    pub fn new(bones: &[BoneDesc]) -> Result<Self> {
        if bones.is_empty() {
            return Err(err!(BAD_SKELETON, reason = "it has no bones"));
        }
        for (at, bone) in bones.iter().enumerate() {
            let rest = &bone.rest;
            let finite = rest
                .translation
                .iter()
                .chain(&rest.rotation)
                .chain(&rest.scale)
                .chain(&bone.inverse_bind)
                .all(|v| v.is_finite());
            if !finite {
                let reason = format!("bone {at} has a value that is not finite");
                return Err(err!(BAD_SKELETON, reason = reason));
            }
        }
        let order = parents_first(bones)?;
        let mut bone_of_source = vec![0; bones.len()];
        for (bone, &source) in order.iter().enumerate() {
            bone_of_source[source] = bone;
        }
        let mut rest = Pose::new(bones.len());
        let mut names = Vec::with_capacity(bones.len());
        let mut parents = Vec::with_capacity(bones.len());
        let mut inverse_binds = Vec::with_capacity(bones.len());
        for (bone, &source) in order.iter().enumerate() {
            let desc = &bones[source];
            names.push(desc.name.clone());
            parents.push(desc.parent.map(|p| bone_of_source[p]));
            inverse_binds.push(desc.inverse_bind);
            rest.set_bone(bone, desc.rest);
        }
        Ok(Self {
            names,
            parents,
            rest,
            inverse_binds,
            source: order,
            bone_of_source,
        })
    }

    /// The number of bones.
    #[must_use]
    pub fn len(&self) -> usize {
        self.names.len()
    }

    /// Always `false`: a skeleton has at least one bone.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }

    /// The parent of each bone, in bone order; a parent's index is below its child's.
    #[must_use]
    pub fn parents(&self) -> &[Option<usize>] {
        &self.parents
    }

    /// The name of `bone`.
    #[must_use]
    pub fn name(&self, bone: usize) -> Option<&str> {
        self.names.get(bone).map(String::as_str)
    }

    /// The first bone named `name`.
    #[must_use]
    pub fn find(&self, name: &str) -> Option<usize> {
        self.names.iter().position(|n| n == name)
    }

    /// The bone of source index `source` (a skin joint index).
    #[must_use]
    pub fn bone_of_source(&self, source: usize) -> Option<usize> {
        self.bone_of_source.get(source).copied()
    }

    /// The source index (skin joint index) of `bone`.
    #[must_use]
    pub fn source_of(&self, bone: usize) -> Option<usize> {
        self.source.get(bone).copied()
    }

    /// The rest pose, in bone order.
    #[must_use]
    pub fn rest_pose(&self) -> &Pose {
        &self.rest
    }

    /// The inverse bind matrices, in bone order.
    #[must_use]
    pub fn inverse_binds(&self) -> &[Matrix] {
        &self.inverse_binds
    }
}
