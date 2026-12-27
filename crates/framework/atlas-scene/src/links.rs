//! Who places whom: the parent link and the transform of an entity as the transform pass counts
//! them. Every reader that walks up the parents asks here, so it agrees with the world matrices.

use atlas_ecs::{Entity, World};

use crate::hierarchy::{LocalTransform, Parent};

/// The parent links and the transforms of a world. A component that is turned off
/// ([`World::set_enabled`]) counts as none. Make one per walk or per pass, not per entity:
/// making it asks whether any is off, and when none is, a read is a plain look-up.
#[derive(Clone, Copy)]
pub struct Links<'w> {
    world: &'w World,
    parents_off: bool,
    transforms_off: bool,
}

impl<'w> Links<'w> {
    /// The links of `world`.
    #[must_use]
    pub fn new(world: &'w World) -> Self {
        Self {
            world,
            parents_off: world.has_disabled::<Parent>(),
            transforms_off: world.has_disabled::<LocalTransform>(),
        }
    }

    /// The parent `entity` names, unless its `Parent` is off. It may be gone or have no
    /// transform; [`transform`](Self::transform) tells whether it places anything.
    #[must_use]
    pub fn parent(self, entity: Entity) -> Option<Entity> {
        let parent = self.world.get::<Parent>(entity)?;
        let on = !self.parents_off || self.world.is_enabled::<Parent>(entity) == Some(true);
        on.then_some(parent.0)
    }

    /// The local transform of `entity`, unless it is off.
    #[must_use]
    pub fn transform(self, entity: Entity) -> Option<&'w LocalTransform> {
        let local = self.world.get::<LocalTransform>(entity)?;
        let on =
            !self.transforms_off || self.world.is_enabled::<LocalTransform>(entity) == Some(true);
        on.then_some(local)
    }
}
