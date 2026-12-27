//! Error registry for the `COLLISION` domain.

use atlas_core::define_errors;

define_errors! {
    REGISTRY;
    INVALID_COLLIDER = "COLL", 2, Usage, Error, "Collider {id} has a non-finite position or size", "Positions and sizes must be finite numbers; check for a division by zero or an uninitialised value.";
    DUPLICATE_ID = "COLL", 1, Usage, Error, "A collider with id {id} already exists in this world", "Collider ids must be unique; remove the old one first or pick another id.";
    UNKNOWN_LAYER = "COLL", 3, Usage, Error, "The collision response matrix names the layer {name}, which is not in collision.layer_names", "Add the name to collision.layer_names or use a layer number from 0 to 31.";
    BAD_LAYER_SETTING = "COLL", 4, Usage, Error, "The collision layer setting {entry} is malformed", "Layer names are up to 32 distinct names of lowercase letters, digits, _ or -, separated by commas; a response entry is layer:layer=collide, sense or ignore.";
    INVALID_ROTATION = "COLL", 5, Usage, Error, "Collider {id} has a rotation that is not orthonormal", "Build it with Rotation::from_angle, from_quaternion or from_axis_angle; beyond 3D only the identity is allowed.";
    INVALID_HULL = "COLL", 6, Usage, Error, "A convex hull {problem}", "Give at least four points that are not all on one plane; a flat solid is a box with a small half extent.";
    INVALID_MESH = "COLL", 7, Usage, Error, "A triangle mesh {problem}", "Each triangle names three places of the list of points, counted from 0; leave out the triangles whose corners are on one line.";
    INVALID_HEIGHTFIELD = "COLL", 8, Usage, Error, "A heightfield {problem}", "Give one finite height for each column of each row, row after row, and a positive cell size on x and on z.";
    INVALID_SIZE = "COLL", 9, Usage, Error, "A {shape} has a {name} of {size}", "Sizes are finite numbers up to 1e12; the half height and the radius of a cylinder are at least a micrometre.";
    INVALID_POLYGON = "COLL", 10, Usage, Error, "A polygon {problem}", "Give one to eight corners in order around a convex outline, counted from 0, up to 1e9 from the origin; one or two corners need a radius of at least a micrometre. Cut any other outline into convex pieces.";
    INVALID_CLOUD = "COLL", 11, Usage, Error, "A cloud of points {problem}", "Give at least one point; each is three finite numbers up to 1e12 from the origin.";
}

#[cfg(test)]
mod tests {
    #[test]
    fn registry_is_valid() {
        atlas_core::validate_registry(super::REGISTRY).unwrap();
    }
}
