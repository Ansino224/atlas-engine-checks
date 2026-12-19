//! Error registry of `atlas-shader`: the composer (`ATL-SHADER-0001`), the offline validation
//! (`ATL-SHADER-0002`), the pass contract (`ATL-SHADER-0003`) and the parameter layout
//! (`ATL-SHADER-0004`) of the shader system design (SH-1 and SH-2, section 11 of
//! `docs/design/rendering/shader-system.md`).

use atlas_core::define_errors;

define_errors! {
    REGISTRY;
    COMPOSE = "SHADER", 1, Content, Error, "The shader cannot be composed at {file}:{line}: {reason}", "Every `import` names a module of the library, imports form no cycle, and every `@if` has a condition of option names, `!`, `&&`, `||` and parentheses before a declaration or statement.";
    INVALID = "SHADER", 2, Content, Error, "The shader does not validate at {file}:{line}:{column}: {reason}", "Fix the WGSL at that line of the original file; the line is the one in the module, not in the composed text.";
    CONTRACT = "SHADER", 3, Content, Error, "The shader does not fit the pass `{pass}` at {file}:{line}: {reason}", "Declare the entry points the pass calls, and use only the bindings it sets, each with the kind it sets.";
    LAYOUT = "SHADER", 4, Content, Error, "The parameter block at {binding} does not match its parameters, {file}:{line}: {reason}", "Declare the members in the order and with the types of the parameters, without padding members, `@align` or `@size`: the layout already follows the WGSL rules.";
}

#[cfg(test)]
mod tests {
    #[test]
    fn registry_is_valid() {
        assert_eq!(atlas_core::validate_registry(super::REGISTRY), Ok(()));
    }
}
