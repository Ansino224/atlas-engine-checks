//! Error registry of `atlas-shader`: the composer (`ATL-SHADER-0001`), the offline validation
//! (`ATL-SHADER-0002`), the pass contract (`ATL-SHADER-0003`) and the parameter layout
//! (`ATL-SHADER-0004`) of the shader system design (SH-1 and SH-2, section 11 of
//! `docs/design/rendering/shader-system.md`), the variants of a type (`ATL-SHADER-0005`, `0006`,
//! `0012` and `0017`, SH-5), the pipelines a device refuses (`ATL-SHADER-0007`, SH-6), and the material documents (`ATL-MATERIAL-0001` to `0003`, SH-4).

use atlas_core::define_errors;

define_errors! {
    REGISTRY;
    COMPOSE = "SHADER", 1, Content, Error, "The shader cannot be composed at {file}:{line}: {reason}", "Every `import` names a module of the library, imports form no cycle, and every `@if` has a condition of option names, `!`, `&&`, `||` and parentheses before a declaration or statement.";
    INVALID = "SHADER", 2, Content, Error, "The shader does not validate at {file}:{line}:{column}: {reason}", "Fix the WGSL at that line of the original file; the line is the one in the module, not in the composed text.";
    CONTRACT = "SHADER", 3, Content, Error, "The shader does not fit the pass `{pass}` at {file}:{line}: {reason}", "Declare the entry points the pass calls, and use only the bindings it sets, each with the kind it sets.";
    LAYOUT = "SHADER", 4, Content, Error, "The parameter block at {binding} does not match its parameters, {file}:{line}: {reason}", "Declare the members in the order and with the types of the parameters, without padding members, `@align` or `@size`: the layout already follows the WGSL rules.";
    OVER_BUDGET = "SHADER", 5, Content, Error, "The material type `{path}` needs {shaders} shaders and {pipelines} pipelines with every option demoted, over its budget of {most_shaders} and {most_pipelines}", "Raise `render.shader.variant_budget` or `render.shader.pipeline_budget`: with no option left to demote, the budget is under what one variant needs.";
    PINNED_OPTION = "SHADER", 6, Content, Error, "The material type `{path}` needs {shaders} shaders and {pipelines} pipelines, over its budget of {most_shaders} and {most_pipelines}, and its option `{option}` is pinned", "Take `pinned` off the option, use fewer different choices of it in the materials, or raise `render.shader.variant_budget` or `render.shader.pipeline_budget`.";
    PIPELINES_FAILED = "SHADER", 7, Environment, Warning, "The pipelines of the material type `{path}` could not be made: {reason}; its materials are drawn with the pipelines the type has, or not at all", "Update the driver of the graphics card, or simplify the surface: it validates, and this device refuses it.";
    STRIPPED_FEATURE = "SHADER", 12, Content, Error, "The material `{path}` turns on `{option}`, which needs the feature `{feature}`, and `render.shader.features` leaves it out", "Add the feature to `render.shader.features` in the project settings, or turn the option off in the material.";
    VARIANTS_CHANGED = "SHADER", 17, Content, Error, "The shaders of the project are not the accepted ones: {changed} changed and {new} new (`{path}`), the first is {first}", "Look at the materials named; when the change is wanted, run `atlas shader check --accept` and commit the file.";
    INVALID_MATERIAL = "MATERIAL", 1, Content, Error, "The material document `{path}` is not valid ({field}): {reason}", "Write the field as the material documents describe it; a material says its values by the ids its type declares.";
    BAD_REFERENCE = "MATERIAL", 2, Content, Error, "The material document `{path}` names something that cannot be used ({field}): {reason}", "Name a material type, a shader module or a picture of the project, by its path from the project folder; the engine's own type is `standard`.";
    BAD_VALUE = "MATERIAL", 3, Content, Error, "The material document `{path}` has a value that does not fit ({field}): {reason}", "Give the kind and the number of values the type declares, inside its range.";
}

#[cfg(test)]
mod tests {
    #[test]
    fn registry_is_valid() {
        assert_eq!(atlas_core::validate_registry(super::REGISTRY), Ok(()));
    }
}
