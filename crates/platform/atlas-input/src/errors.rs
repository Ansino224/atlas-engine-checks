//! Error registry for the `INPUT` domain.

use atlas_core::define_errors;

define_errors! {
    REGISTRY;
    DUPLICATE_CONTEXT = "INPUT", 1, Usage, Error, "Context `{name}` is defined twice", "Give every context of an input setup a different name.";
    UNKNOWN_CONTEXT = "INPUT", 2, Usage, Error, "There is no context named `{name}`", "Define the context with `InputBuilder::context` before activating it.";
    UNKNOWN_ACTION = "INPUT", 3, Usage, Error, "Context `{context}` has no action `{action}`", "Rebind an action the context defines; the actions are fixed when the input is built.";
    BAD_BINDING = "INPUT", 4, Content, Error, "`{text}` is not a binding: {reason}", "Write a binding as kind:name, for example key:W, keys:A/D, mouse:Left, pad:South, pad_axis:LeftX or motion:x*0.5.";
    UNKNOWN_VECTOR_ACTION = "INPUT", 5, Content, Error, "The vector `{vector}` uses the action `{action}`, which no context defines", "Define the action in a context of the input map, or name an action that exists.";
}

#[cfg(test)]
mod tests {
    #[test]
    fn registry_is_valid() {
        atlas_core::validate_registry(super::REGISTRY).unwrap();
    }
}
