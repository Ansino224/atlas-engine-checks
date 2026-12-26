//! Error registry for the `UIS` domain (theme documents).

use atlas_core::define_errors;

define_errors! {
    REGISTRY;
    WRONG_DOCUMENT_TYPE = "UIS", 1, Content, Error, "expected a `theme` document, found `{found}`", "Change the document type in the first line to `//! atlas theme 1`, or load the file with the reader of its own type.";
    UNSUPPORTED_VERSION = "UIS", 2, Content, Error, "theme version {found} is not supported (expected {expected})", "Change the version in the first line to the one named in the message, or migrate the theme to it.";
    NOT_A_STRUCT = "UIS", 3, Content, Error, "a theme document must hold a struct", "Write the content as a struct in braces: { name: \"...\", base: \"dark\", colors: { ... } }.";
    UNKNOWN_FIELD = "UIS", 4, Content, Error, "unknown field `{name}` (expected name, base, colors)", "Remove the field or fix its spelling; a theme has only `name`, `base` and `colors` at the top level.";
    MISSING_FIELD = "UIS", 5, Content, Error, "missing field `{name}`", "Add the field named in the message; `name` and `base` are required, `colors` may be left out.";
    WRONG_FIELD_TYPE = "UIS", 6, Content, Error, "field `{name}` has the wrong kind of value", "Use a string for `name` and `base`, and a struct of colour strings for `colors`.";
    UNKNOWN_BASE = "UIS", 7, Content, Error, "unknown base `{name}` (expected dark, light or high-contrast)", "Set `base` to dark, light or high-contrast; it names the built-in theme that fills every colour the document leaves out.";
    BAD_NAME = "UIS", 8, Usage, Error, "bad theme name `{name}`: use 1 to {max} characters without control characters", "Give the theme a non-empty name within the length limit named in the message, without control characters such as line breaks or tabs.";
    UNKNOWN_TOKEN = "UIS", 9, Content, Error, "unknown colour token `{name}`", "Fix the spelling of the key in `colors` or remove it; the valid tokens are the colour role names of the theme.";
    INVALID_COLOUR = "UIS", 10, Content, Error, "invalid colour `{text}` for `{token}`: use #rrggbb", "Write the colour as a string #rrggbb; only `scrim` may be translucent (#rrggbbaa).";
}

#[cfg(test)]
mod tests {
    #[test]
    fn registry_is_valid() {
        atlas_core::validate_registry(super::REGISTRY).unwrap();
    }
}
