//! The registry is valid.

#[test]
fn registry_is_valid() {
    atlas_core::validate_registry(crate::errors::REGISTRY).unwrap();
}
