//! Error registry for the `HIST` domain.

use atlas_core::define_errors;

define_errors! {
    REGISTRY;
    OBJECT_MISSING = "HIST", 1, Content, Error, "Object {hash} is not in the store", "The history store is incomplete; restore it from a backup or start a new history.";
    HASH_MISMATCH = "HIST", 2, Content, Error, "Object {hash} is corrupt: its content hashes to {actual}", "The object was changed or damaged on disk and is refused; other versions are not affected.";
    UNSAFE_PATH = "HIST", 3, Content, Error, "The path '{path}' is not allowed in a version", "Paths must be relative, inside the project and free of '..', backslashes, drive letters and control characters.";
    OBJECT_TOO_LARGE = "HIST", 4, Content, Error, "An object of {size} bytes exceeds the limit of {limit}", "Exclude the file from the history or raise the object size limit.";
    BAD_RECORD = "HIST", 5, Content, Error, "Cannot read {what}: {reason}", "The history record is damaged; older versions are still readable.";
    IO = "HIST", 6, Environment, Error, "I/O error on {path}: {reason}", "Check permissions and free disk space.";
    NOT_IN_VERSION = "HIST", 7, Usage, Error, "The version has no file '{path}'", "List the version's files with its tree first.";
}

#[cfg(test)]
mod tests {
    #[test]
    fn registry_is_valid() {
        atlas_core::validate_registry(super::REGISTRY).unwrap();
    }
}
