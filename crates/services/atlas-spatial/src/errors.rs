//! Error registry for the `SPATIAL` domain.

use atlas_core::define_errors;

define_errors! {
    REGISTRY;
    GRID_TOO_LARGE = "SPATIAL", 2, Usage, Error, "A grid of that size needs {cells} cells (the limit is {limit})", "Use a larger cell size or a smaller domain, or use a SpatialHash for unbounded data.";
    INVALID_CELL_SIZE = "SPATIAL", 1, Usage, Error, "The cell size {size} must be positive and finite", "Use a cell size close to the typical query radius.";
}

#[cfg(test)]
mod tests {
    #[test]
    fn registry_is_valid() {
        atlas_core::validate_registry(super::REGISTRY).unwrap();
    }
}
