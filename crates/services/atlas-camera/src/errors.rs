//! Error registry for the `CAMERA` domain.

use atlas_core::define_errors;

define_errors! {
    REGISTRY;
    BAD_LENS = "CAMERA", 1, Content, Error, "The lens is invalid: {reason}", "Give a perspective lens a field of view between 0 and pi radians and 0 < near < far, and an orthographic lens a height above 0 and 0 <= near < far.";
    NOT_FINITE = "CAMERA", 2, Usage, Error, "The camera input `{what}` is not a finite number", "Pass finite positions and time steps; the camera kept its previous state.";
}

#[cfg(test)]
mod tests {
    #[test]
    fn registry_is_valid() {
        atlas_core::validate_registry(super::REGISTRY).unwrap();
    }
}
