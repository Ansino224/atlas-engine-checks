//! Error registry for the `SCENE` domain.

use atlas_core::define_errors;

define_errors! {
    REGISTRY;
    PARENT_CYCLE = "SCENE", 1, Usage, Error, "Entity {entity} is its own ancestor: the parent links form a cycle", "Break the cycle by removing the `Parent` component of one entity on it.";
    BAD_PREFAB = "SCENE", 2, Content, Error, "`{file}` is not a valid prefab at `{path}`: {reason}", "Fix the document at that place; a prefab has the fields `sealed`, `entities`, `instances`, `relations` and `marks` and nothing else.";
    UNKNOWN_PREFAB = "SCENE", 3, Content, Error, "Instance `{instance}` in `{host}` names the prefab `{prefab}`, which is not in the library", "Add the prefab to the library under that name, or fix the name of the instance.";
    PREFAB_CYCLE = "SCENE", 4, Content, Error, "Prefabs contain themselves: {cycle}", "Remove one of the instances on the cycle; a prefab cannot contain an instance of itself, directly or through other prefabs.";
    FLATTEN_LIMIT = "SCENE", 5, Content, Error, "Flattening `{host}` exceeds the limit of {limit}: {detail}", "Split the scene, or raise the limit if the source is trusted.";
    OVERRIDE_TARGET = "SCENE", 6, Content, Error, "Instance `{instance}` overrides `{target}`, which `{prefab}` does not contain (its base may have removed or renamed it)", "Re-target the override to an entity the prefab has now, or drop it.";
    OVERRIDE_LOCKED = "SCENE", 7, Content, Error, "Instance `{instance}` cannot override `{path}` of `{target}`: {why}", "Remove the override, or ask the author of `{prefab}` to open that path with an `open` mark.";
    RELATION_ENDPOINT = "SCENE", 8, Content, Error, "The relation `{kind}` in `{host}` names `{endpoint}`, which no entity of that prefab has", "Fix the endpoint, or add the entity it names; an endpoint inside an instance is written `instance/entity`.";
    DUPLICATE_FLAT_ID = "SCENE", 9, Content, Error, "Flattening `{host}` gives two entities the identifier `{id}`", "Rename one of the entities or instances so the identifiers differ.";
    BAD_MARK = "SCENE", 10, Content, Error, "The mark `{mark}` in `{host}` names `{entity}`, which that prefab does not contain", "Fix the entity of the mark; an entity inside an instance is written `instance/entity`.";
    BAD_OVERRIDE = "SCENE", 11, Content, Error, "Instance `{instance}` has an override of `{target}` that cannot apply: {reason}", "Fix the path of the override; the identity of an entity (`id`) cannot change.";
    UNKNOWN_COMPONENT = "SCENE", 12, Content, Error, "Entity `{entity}` has the field `{component}`, which is not a registered component", "Register the component under that name, or fix the field name in the document.";
    BAD_COMPONENT = "SCENE", 13, Content, Error, "Entity `{entity}`: the component `{component}` must be a struct of fields: {reason}", "Write the component as a struct, for example `Name: { field: value }`.";
    BAD_COMPONENT_FIELD = "SCENE", 14, Content, Error, "Entity `{entity}`, component `{component}`, field `{field}`: {reason}", "Fix the value of that field so it has the type the component declares.";
    MISSING_COMPONENT_FIELD = "SCENE", 15, Content, Error, "Entity `{entity}`, component `{component}`: the required field `{field}` is missing", "Add the field: it declares no default, so the scene must give it.";
    COMPONENT_REGISTERED = "SCENE", 16, Usage, Error, "The component `{component}` is already registered", "Register each component name once.";
    BAD_PARENT = "SCENE", 17, Content, Error, "Entity `{entity}` has a bad parent link: {reason}", "An entity has at most one `parent` relation, and its target must be an entity of the same table.";
    NON_FINITE_TRANSFORM = "SCENE", 18, Usage, Warning, "Entity {entity} was given a local transform that is not finite ({what}): it is refused and the entity stays where it was", "Find the script or system that wrote the transform and keep its numbers finite (a division by zero, an overflow or a NaN read from data); the entity moves again once its local transform is finite.";
}

#[cfg(test)]
mod tests {
    #[test]
    fn registry_is_valid() {
        atlas_core::validate_registry(super::REGISTRY).unwrap();
    }
}
