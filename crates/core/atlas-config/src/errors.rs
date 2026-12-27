//! Error registry for the `CFG` domain.

use atlas_core::define_errors;

define_errors! {
    REGISTRY;
    UNKNOWN_KEY = "CFG", 1, Usage, Error, "Unknown parameter '{key}'", "Check the spelling; `atlas config list` shows every parameter.";
    TYPE_MISMATCH = "CFG", 2, Usage, Error, "Parameter '{key}' expects {expected} but got {got}", "Use a value of the declared type.";
    OUT_OF_RANGE = "CFG", 3, Usage, Error, "Value {value} for '{key}' is outside {min}..={max}", "Use a value inside the declared range.";
    NOT_A_CHOICE = "CFG", 4, Usage, Error, "Value '{value}' for '{key}' is not one of: {choices}", "Use one of the listed values.";
    DUPLICATE_KEY = "CFG", 5, Usage, Error, "Parameter '{key}' is declared twice", "Each parameter is declared once, next to the code that uses it.";
    UNREADABLE = "CFG", 6, Usage, Error, "Cannot read '{text}' for '{key}': expected {expected}", "Write the value in the declared type.";
    LAYER_FORBIDDEN = "CFG", 7, Usage, Error, "The {layer} layer cannot set the security parameter '{key}'", "Security parameters are set by the project or the platform, never by packages or mods.";
    READ_ONLY = "CFG", 11, Usage, Error, "The parameter '{key}' is read-only", "Its declared value is the value; remove the assignment.";
    NOT_FOR_USERS = "CFG", 12, Usage, Error, "The {layer} layer cannot set '{key}' in a protected build", "This parameter changes the simulation or gives an advantage, so only the project and the platform may set it; remove it from the user file, the environment or the command line.";
    INVALID_TAG = "CFG", 10, Usage, Error, "The tag '{tag}' is not valid", "A tag is 1 to 64 characters: lowercase letters, digits, `_` and `-` (`mobile`, `low_end`).";
    BAD_DEFAULT = "CFG", 8, Usage, Error, "The default of '{key}' is not valid: {reason}", "Fix the declaration so the default fits its own range or choices.";
}

#[cfg(test)]
mod tests {
    #[test]
    fn registry_is_valid() {
        atlas_core::validate_registry(super::REGISTRY).unwrap();
    }
}
