//! Error registry for the `UIR` domain (game interface documents, their bindings and screens).

use atlas_core::define_errors;

define_errors! {
    REGISTRY;
    DOCUMENT_INVALID = "UIR", 1, Content, Error, "the interface document `{file}` is not valid at `{at}`: {reason}", "Fix the document: every element has a `kind` (panel, label, image, button, bar, list or scroll) and a `key` unique among its siblings, a list has a `bind` to a list field and a `template`, sizes and gaps are zero or more, colours are `#rrggbb` or `#rrggbbaa`, and only the fields of the interface document format are used.";
    BINDING_UNRESOLVED = "UIR", 2, Content, Error, "the binding `{binding}` in `{file}` does not resolve: {reason}", "Bind to an entity of the scene by its id and to a component it has, or to a resource the project registers for the interface, and name a field path that exists, such as `current` or `stats.progress`; a list binds a `Vec` field whose item type is registered, and its rows name fields of that type.";
    SCREEN_CONFLICT = "UIR", 3, Content, Error, "the interface documents `{first}` and `{second}` cannot be shown together: {reason}", "Give every interface document its own `name`, and the same `reference` resolution to every document of a project.";
}

#[cfg(test)]
mod tests {
    #[test]
    fn registry_is_valid() {
        atlas_core::validate_registry(super::REGISTRY).unwrap();
    }
}
