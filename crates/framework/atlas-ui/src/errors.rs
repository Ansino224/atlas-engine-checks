//! Error registry for the `UI` domain (the interface tree). Number 0002 is kept for the binding
//! path of slice UI-R11; 0006 belongs to the input router.

use atlas_core::define_errors;

define_errors! {
    REGISTRY;
    UNKNOWN_WIDGET_KIND = "UI", 1, Content, Error, "unknown widget kind `{name}`", "Use one of the node kinds: panel, container, label, rich_text, image, button, text_input, scroll, list, tree, table, split, tab_group, popup, tooltip, canvas, viewport_embed or graph_canvas.";
    DUPLICATE_KEY = "UI", 3, Content, Error, "two siblings share the key {key} under the node {parent}", "Give every child of a node its own key: the stable id of the data it shows (an entity or asset id), never a row index and never the same name twice.";
    INVALID_CONSTRAINT = "UI", 4, Usage, Error, "invalid layout input: {reason}", "Give sizes, gaps and tracks as zero or more, keep every minimum at or below its maximum, use a fixed length for padding and gaps, and give a surface a positive scale.";
    COMMAND_UNKNOWN = "UI", 7, Usage, Error, "the command `{id}` is not registered", "Register the command in the command registry before a widget or a shortcut names it, or fix the id: ids are dotted lowercase words such as `scene.create_entity`.";
    FOCUS_TARGET_MISSING = "UI", 6, Usage, Error, "the focus target {key} does not exist in the tree", "Name a widget that the last reconcile declared, by the key it has now; a node that was removed or never declared cannot take focus or open a scope.";
    LAYOUT_DOCUMENT_NEWER = "UI", 11, Content, Error, "the layout document is version {found} and this engine reads up to version {supported}", "Open it with a newer Studio, or save the layout again from the Studio that wrote it; the document was not changed.";
    LAYOUT_DOCUMENT_DAMAGED = "UI", 12, Content, Error, "the layout document is damaged at line {line}: {reason}", "Restore the layout from a backup or reset the workspace layout; the document was not changed.";
    WHEN_INVALID = "UI", 13, Content, Error, "the `when` expression `{text}` is not valid: {reason}", "Write keys, quoted strings, `==`, `!=`, `!`, `&&`, `||` and parentheses, for example `panel.focused == 'hierarchy' && !editing`.";
    CHORD_INVALID = "UI", 14, Content, Error, "the key chord `{text}` is not valid: {reason}", "Write modifiers (Ctrl, Alt, Shift, Meta) joined by `+` and one key, for example `Ctrl+Shift+P`; a sequence is at most two chords separated by a space.";
    BINDINGS_DAMAGED = "UI", 15, Content, Error, "the shortcut table is damaged at line {line}: {reason}", "Restore the shortcut file from a backup or delete it to return to the defaults; the table was not changed.";
}

#[cfg(test)]
mod tests {
    #[test]
    fn registry_is_valid() {
        atlas_core::validate_registry(super::REGISTRY).unwrap();
    }
}
