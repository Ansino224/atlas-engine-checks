//! Error registry for the `PHYS` domain.

use atlas_core::define_errors;

define_errors! {
    REGISTRY;
    UNKNOWN_BODY = "PHYS", 1, Usage, Error, "Body {id} does not exist in this physics world", "The body was removed, or the id comes from another world; keep ids per world and drop them when the body is removed.";
    INVALID_VALUE = "PHYS", 2, Usage, Error, "The physics value {what} is not finite or out of range", "Sizes, masses, inertias and the time step must be finite and positive; positions, velocities and gravity must be finite; rotations must be unit quaternions.";
    UNSUPPORTED = "PHYS", 3, Usage, Error, "The {backend} physics backend does not support {feature}", "Check the capability set of the backend before asking for the feature, or choose a backend that has it in the project settings.";
    FOREIGN_STATE = "PHYS", 4, Usage, Error, "A physics state saved by {from} cannot be restored into {to}", "Restore a saved state only into a world of the backend that saved it.";
    UNKNOWN_JOINT = "PHYS", 5, Usage, Error, "Joint {id} does not exist in this physics world", "The joint was removed with one of its bodies, or the id comes from another world.";
    UNKNOWN_NAME = "PHYS", 6, Content, Error, "`{name}` is not a {what}; the known ones are: {known}", "Write one of the listed names: a RigidBody kind is static, dynamic or kinematic, a Joint kind is fixed, hinge, slider, ball, distance or spring, a Collider shape is box, sphere, capsule or boxes, a ColliderPart shape box, sphere or capsule, a collision layer one of collision.layer_names or a number from 0 to 31, and a RigidBody's lock_position and lock_rotation list x, y or z.";
    NON_FINITE_BODY = "PHYS", 7, Content, Warning, "The body of {entity} is no longer finite after step {tick} ({what}): it was taken out of the physics world", "Something gave the body a value too large for the simulation (a velocity, force or impulse that overflows); keep velocities and forces bounded; to bring the body back, remove its `RigidBody` and add it again at a finite place.";
    BAD_STATE = "PHYS", 19, Content, Error, "The saved physics state cannot be read: {reason}", "The bytes were cut or changed after the save; load an older save, or save again.";
    BAD_MATERIAL = "PHYS", 15, Content, Error, "The physics material {path} cannot be used ({field}): {reason}", "Name a physics_material document of the project in the collider's `material`, or leave it empty for the collider's own values; the document's keys are friction (0 to 10), restitution (0 to 1), density (0.01 to 100000) and friction_combine and restitution_combine (average, min, multiply or max).";
    JOINT = "PHYS", 20, Content, Error, "The joint of {entity} cannot be made: {reason}", "Name in the Joint's `other` the id of another entity that has a body (a RigidBody with a Collider, or a CharacterController), and give the Joint's own entity one; the joint is made as soon as both have theirs.";
    SCALE_IN_PART = "PHYS", 18, Content, Warning, "The colliders of {entity} follow its scale only in part: {reason}", "Give the entity and its parents the same scale on every axis, or use box colliders with no turn under a parent whose scale is not uniform; for an exact shape set the collider's own sizes instead of the scale.";
}

#[cfg(test)]
mod tests {
    #[test]
    fn registry_is_valid() {
        atlas_core::validate_registry(super::REGISTRY).unwrap();
    }
}
