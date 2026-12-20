//! Error registry for the `HANDLE` domain.

use atlas_core::define_errors;

define_errors! {
    REGISTRY;
    STALE_HANDLE = "HANDLE", 1, Usage, Error, "Stale or invalid handle (index {index}, generation {generation}) in table `{table}`", "The object was already released, or the handle comes from another table. Do not keep handles after releasing them.";
    NOT_RESERVED = "HANDLE", 2, Usage, Error, "Handle (index {index}, generation {generation}) in table `{table}` is not reserved", "`insert` only initialises a handle obtained from `reserve`, once.";
    LEAKED = "HANDLE", 3, Usage, Error, "Table `{table}` leaked {live} live and {reserved} reserved handles at teardown", "Release every handle before the table is finished, or the owner forgot to free a resource.";
}

#[cfg(test)]
mod tests {
    #[test]
    fn registry_is_valid() {
        atlas_core::validate_registry(super::REGISTRY).unwrap();
    }
}
