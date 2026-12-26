//! Error registry for the `ECS` domain.

use atlas_core::define_errors;

define_errors! {
    REGISTRY;
    DUPLICATE_COMPONENT = "ECS", 1, Usage, Error, "A bundle cannot contain the component type `{component}` more than once", "Remove the repeated component from the tuple.";
    NOT_EMPTY = "ECS", 3, Usage, Error, "The world already has entities; a snapshot can only be restored into an empty world", "Create a new World and restore into it.";
    BAD_ALLOCATOR_STATE = "ECS", 4, Content, Error, "The entity allocator state is inconsistent: {reason}", "The snapshot is damaged or was not produced by Atlas.";
    QUERY_ALIASING = "ECS", 2, Usage, Error, "A query cannot request the component type `{component}` more than once", "Request each component once, as `&T` or `&mut T`.";
    SPLIT_CONFLICT = "ECS", 5, Usage, Error, "Two systems cannot run at the same time: both use the component `{component}` and at least one writes it", "Order the two systems (one `before` the other), or give them different components.";
    UNDECLARED_ACCESS = "ECS", 6, Usage, Error, "The system tried to {kind} the component `{component}`, which it did not declare", "Declare it with `reads` or `writes` on the system, or stop using it there.";
    WORLD_FULL = "ECS", 7, Usage, Error, "The world cannot hold more: {what}", "Despawn entities that are no longer needed, or share the content out between several worlds.";
    PERIOD_FIXED = "ECS", 8, Usage, Error, "The update period of the level `{level}` cannot change to {period}: {reason}", "Set the periods of a new world, before an entity gets a level other than `Active`.";
}

#[cfg(test)]
mod tests {
    #[test]
    fn registry_is_valid() {
        atlas_core::validate_registry(super::REGISTRY).unwrap();
    }
}
