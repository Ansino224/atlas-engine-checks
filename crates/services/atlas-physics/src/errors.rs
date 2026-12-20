//! Error registry for the `PHYS` domain.

use atlas_core::define_errors;

define_errors! {
    REGISTRY;
    UNKNOWN_BODY = "PHYS", 1, Usage, Error, "Body {id} does not exist in this physics world", "The body was removed, or the id comes from another world; keep ids per world and drop them when the body is removed.";
    INVALID_VALUE = "PHYS", 2, Usage, Error, "The physics value {what} is not finite or out of range", "Sizes, masses, inertias and the time step must be finite and positive; positions, velocities and gravity must be finite; rotations must be unit quaternions.";
    UNSUPPORTED = "PHYS", 3, Usage, Error, "The {backend} physics backend does not support {feature}", "Check the capability set of the backend before asking for the feature, or choose a backend that has it in the project settings.";
    FOREIGN_STATE = "PHYS", 4, Usage, Error, "A physics state saved by {from} cannot be restored into {to}", "Restore a saved state only into a world of the backend that saved it.";
    UNKNOWN_JOINT = "PHYS", 5, Usage, Error, "Joint {id} does not exist in this physics world", "The joint was removed with one of its bodies, or the id comes from another world.";
    UNKNOWN_NAME = "PHYS", 6, Content, Error, "`{name}` is not a {what}; the known ones are: {known}", "Write one of the listed names: a RigidBody kind is static, dynamic or kinematic, a Collider shape is box, sphere, capsule or boxes, a ColliderPart shape box, sphere or capsule, and a collision layer one of collision.layer_names or a number from 0 to 31.";
    NON_FINITE_BODY = "PHYS", 7, Content, Warning, "The body of {entity} is no longer finite after step {tick} ({what}): it was taken out of the physics world", "Something gave the body a value too large for the simulation (a velocity, force or impulse that overflows); keep velocities and forces bounded; to bring the body back, remove its `RigidBody` and add it again at a finite place.";
}

#[cfg(test)]
mod tests {
    #[test]
    fn registry_is_valid() {
        atlas_core::validate_registry(super::REGISTRY).unwrap();
    }
}
