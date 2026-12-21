//! Error registry for the `DETERM` domain.

use atlas_core::define_errors;

define_errors! {
    REGISTRY;
    INVALID_GOLDEN = "DETERM", 1, Content, Error, "Invalid golden file: {reason}", "A golden file is a `.atl` document of type `golden` written by `Golden::to_atl`; regenerate it with ATLAS_UPDATE_GOLDEN=1 and review the change.";
    GOLDEN_IO = "DETERM", 2, Environment, Error, "Cannot read or write the golden file `{path}`: {reason}", "Check that the path exists and can be written.";
    MISSING_GOLDEN = "DETERM", 3, Usage, Error, "There is no golden file at `{path}`", "Create it by running the check once with ATLAS_UPDATE_GOLDEN=1, then review it and commit it; a check never creates its own reference.";
}

#[cfg(test)]
mod tests {
    #[test]
    fn registry_is_valid() {
        atlas_core::validate_registry(super::REGISTRY).unwrap();
    }
}
