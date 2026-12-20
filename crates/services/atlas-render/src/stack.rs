//! The camera stack of a frame: cameras drawn over the main one, each with its layer mask and
//! what it clears first, and the render layers of the items (scene-kinds design section 5.2).

use crate::Camera;

/// What a camera of the stack clears before it draws.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CameraClear {
    /// The picture and the depth: what is below is gone.
    Colour,
    /// The depth only: it draws over the picture below.
    #[default]
    Depth,
    /// Nothing: what is below also hides what it draws.
    None,
}

/// A camera drawn over the main one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StackCamera {
    /// The camera.
    pub camera: Camera,
    /// The layers it draws, a bit each.
    pub layers: u32,
    /// What it clears first.
    pub clear: CameraClear,
}

/// The cameras of a frame after the main one, in draw order, and the layers of the items. The
/// default draws every item through the main camera alone.
///
/// A stacked camera draws the scene's lights, ambient and fog, but no sky, no sun shadow and no
/// contact shadows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraStack<'a> {
    /// The layers of each item of the draw list, a bit each; an item past the end is on layer 0.
    pub item_layers: &'a [u32],
    /// The layers the main camera draws.
    pub base_layers: u32,
    /// The main camera draws the sky when the scene has one.
    pub sky: bool,
    /// The cameras drawn after the main one, the last on top.
    pub cameras: &'a [StackCamera],
}

impl Default for CameraStack<'_> {
    fn default() -> Self {
        Self {
            item_layers: &[],
            base_layers: u32::MAX,
            sky: true,
            cameras: &[],
        }
    }
}

impl CameraStack<'_> {
    /// The layers of the item at `index` of the draw list.
    #[must_use]
    pub fn layers_of(&self, index: usize) -> u32 {
        self.item_layers.get(index).copied().unwrap_or(1)
    }

    /// How many cameras come first that clear nothing: they share the main camera's depth.
    pub(crate) fn sharing(&self) -> usize {
        self.cameras
            .iter()
            .take_while(|c| c.clear == CameraClear::None)
            .count()
    }
}
