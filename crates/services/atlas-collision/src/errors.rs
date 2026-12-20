//! Error registry for the `COLLISION` domain.

use atlas_core::define_errors;

define_errors! {
    REGISTRY;
    INVALID_COLLIDER = "COLL", 2, Usage, Error, "Collider {id} has a non-finite position or size", "Positions and sizes must be finite numbers; check for a division by zero or an uninitialised value.";
    DUPLICATE_ID = "COLL", 1, Usage, Error, "A collider with id {id} already exists in this world", "Collider ids must be unique; remove the old one first or pick another id.";
    UNKNOWN_LAYER = "COLL", 3, Usage, Error, "The collision response matrix names the layer {name}, which is not in collision.layer_names", "Add the name to collision.layer_names or use a layer number from 0 to 31.";
    BAD_LAYER_SETTING = "COLL", 4, Usage, Error, "The collision layer setting {entry} is malformed", "Layer names are up to 32 distinct names of lowercase letters, digits, _ or -, separated by commas; a response entry is layer:layer=collide, sense or ignore.";
    INVALID_ROTATION = "COLL", 5, Usage, Error, "Collider {id} has a rotation that is not orthonormal", "Build it with Rotation::from_angle, from_quaternion or from_axis_angle; beyond 3D only the identity is allowed.";
}

#[cfg(test)]
mod tests {
    #[test]
    fn registry_is_valid() {
        atlas_core::validate_registry(super::REGISTRY).unwrap();
    }
}
