//! Bone masks: a weight from zero to one per bone that limits a layer to some bones.
//!
//! A mask is made once (at load) and read per evaluation: a layer's weight at a bone is its
//! weight times the mask's. A bone at zero takes nothing from the layer, so it stays bit for bit
//! what the other layers make it.

use atlas_core::{err, Result};

use crate::errors::BAD_BLEND;
use crate::skeleton::Skeleton;

/// A weight from zero to one per bone, in the skeleton's bone order.
#[derive(Clone, Debug, PartialEq)]
pub struct BoneMask {
    weights: Vec<f32>,
}

impl BoneMask {
    /// Every bone at weight one.
    #[must_use]
    pub fn all(bones: usize) -> Self {
        Self {
            weights: vec![1.0; bones],
        }
    }

    /// Every bone at weight zero.
    #[must_use]
    pub fn none(bones: usize) -> Self {
        Self {
            weights: vec![0.0; bones],
        }
    }

    /// `bone` and every bone below it at weight one, the others at zero (for example the upper
    /// body from the spine).
    ///
    /// # Errors
    /// `ATL-ANIM-0006` when `bone` is not a bone of `skeleton`.
    pub fn branch(skeleton: &Skeleton, bone: usize) -> Result<Self> {
        if bone >= skeleton.len() {
            return Err(err!(
                BAD_BLEND,
                reason = format!(
                    "the mask's bone {bone} is not one of the skeleton's {} bones",
                    skeleton.len()
                )
            ));
        }
        let mut weights = vec![0.0; skeleton.len()];
        // Parents come before children, so one forward pass reaches the whole branch.
        for (b, parent) in skeleton.parents().iter().enumerate().skip(bone) {
            let under = parent.is_some_and(|p| weights.get(p).is_some_and(|&w| w > 0.0));
            if b == bone || under {
                if let Some(w) = weights.get_mut(b) {
                    *w = 1.0;
                }
            }
        }
        Ok(Self { weights })
    }

    /// A mask of the given weights, one per bone in bone order.
    ///
    /// # Errors
    /// `ATL-ANIM-0006` when a weight is not a finite number from zero to one.
    pub fn from_weights(weights: Vec<f32>) -> Result<Self> {
        if let Some((bone, weight)) = weights
            .iter()
            .enumerate()
            .find(|(_, w)| !(0.0..=1.0).contains(*w))
        {
            return Err(err!(
                BAD_BLEND,
                reason = format!("the mask's weight {weight} of bone {bone} is not from 0 to 1")
            ));
        }
        Ok(Self { weights })
    }

    /// The mask that keeps what this one leaves out: one minus each weight.
    #[must_use]
    pub fn inverse(&self) -> Self {
        Self {
            weights: self.weights.iter().map(|w| 1.0 - w).collect(),
        }
    }

    /// The number of bones.
    #[must_use]
    pub fn len(&self) -> usize {
        self.weights.len()
    }

    /// Whether the mask has no bones.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.weights.is_empty()
    }

    /// The weights, in bone order.
    #[must_use]
    pub fn weights(&self) -> &[f32] {
        &self.weights
    }
}
