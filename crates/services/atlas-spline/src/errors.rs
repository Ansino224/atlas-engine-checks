//! Error registry of `atlas-spline`: the spline code `ATL-LEVEL-0006` that the level-building
//! design reserves (section 9 of `docs/design/studio/level-building-tools.md`); the other
//! `LEVEL` codes belong to `atlas-level`.

use atlas_core::define_errors;

define_errors! {
    REGISTRY;
    BAD_SPLINE = "LEVEL", 6, Content, Error, "The spline is not valid: {reason}", "A spline has at least two knots; its positions, tangents and tilts are finite; its length is above zero; and its sampling interval is a finite number above zero, large enough that the spline needs at most 1 048 576 samples.";
}

#[cfg(test)]
mod tests {
    #[test]
    fn registry_is_valid() {
        assert_eq!(atlas_core::validate_registry(super::REGISTRY), Ok(()));
    }
}
