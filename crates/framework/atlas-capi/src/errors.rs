//! Error registry of the shell: what keeps the library of a module from opening. The other codes
//! of the domain `CAPI` are in `atlas_script_native::errors`.

use atlas_core::define_errors;

define_errors! {
    REGISTRY;
    NOT_OPENED = "CAPI", 12, Environment, Error, "The library {library} does not open: {reason}", "Build the scripts of the project again on this machine; a library of another system or processor does not open.";
    NOT_A_MODULE = "CAPI", 13, Content, Error, "The library {library} has no function {entry}", "Export the entry of the module: ATLAS_EXPORT of atlas.h in front of it.";
}

#[cfg(test)]
mod tests {
    #[test]
    fn registry_is_valid() {
        atlas_core::validate_registry(super::REGISTRY).unwrap();
    }
}
