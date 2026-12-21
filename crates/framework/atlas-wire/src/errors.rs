//! Error registry for the `WIRE` domain.

use atlas_core::define_errors;

define_errors! {
    REGISTRY;
    TRUNCATED = "WIRE", 1, Content, Error, "The message ends early: {needed} more byte(s) were expected", "The data was cut off or damaged; request it again.";
    BAD_TAG = "WIRE", 2, Content, Error, "Unknown value tag {tag} at byte {at}", "The message does not come from a compatible version of Atlas.";
    NON_CANONICAL = "WIRE", 3, Content, Error, "Non-canonical encoding at byte {at}: {what}", "Messages must use the shortest form; this one was not produced by Atlas or was altered.";
    TRAILING_BYTES = "WIRE", 4, Content, Error, "{count} unexpected byte(s) follow the message", "A message must be exactly one value; check the framing.";
    LIMIT_EXCEEDED = "WIRE", 5, Content, Error, "The message exceeds the limit for {what} ({limit})", "The data is larger or deeper than allowed; it was refused to protect the process.";
    INVALID_UTF8 = "WIRE", 6, Content, Error, "Invalid text at byte {at}", "Text must be valid UTF-8.";
    INVALID_SNAPSHOT = "WIRE", 8, Content, Error, "The snapshot is not valid: {reason}", "The snapshot is damaged, was made with different registered types, or was not produced by Atlas.";
    SCHEMA_MISMATCH = "WIRE", 9, Content, Error, "The data was made with a different type schema (found {found}, expected {expected})", "Both sides must register the same types and fields; update the older side or migrate the data.";
    DELTA_MISMATCH = "WIRE", 10, Content, Error, "The delta does not apply: {reason}", "A delta only applies to the snapshot it was computed from; request a full snapshot.";
    BAD_QUANTIZATION = "WIRE", 7, Usage, Error, "Cannot quantize {value} into {min}..={max} with {bits} bits", "Use a finite value, a non-empty range and 1 to 32 bits.";
}

#[cfg(test)]
mod tests {
    #[test]
    fn registry_is_valid() {
        atlas_core::validate_registry(super::REGISTRY).unwrap();
    }
}
