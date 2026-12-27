//! Behaviour scripts as components of the entities of a run (IN-3, inspector-scripts sections 3 and
//! 5): `Mover: { speed: 3.0 }` in an entity of the scene or of a prefab makes the entity carry the
//! script `Mover`, with these values for its exported fields ([`atlas_script::Behaviours`]).
//!
//! The scripts load after the scene is spawned, so its entities get theirs in a step of their own
//! ([`attach`]), from the document, which is the same for a scene read as text and a cooked one. A
//! spawned prefab gets them as it is made ([`crate::spawns`]). A value the script cannot take is one
//! warning, `ATL-PROJECT-0060`, and the entity has the default of the script; an entity without a
//! component its script uses is another, `ATL-PROJECT-0061`, and the script does not run for it.

use std::collections::BTreeMap;
use std::sync::Arc;

use atlas_core::{err, Diagnostic, Result};
use atlas_ecs::Entity;
use atlas_project::errors::{SCRIPT_NEEDS_COMPONENT, SCRIPT_VALUE_UNUSED};
use atlas_reflect::{TypeRegistration, TypeRegistry, Value};
use atlas_scene::errors::BAD_COMPONENT;
use atlas_script::{Behaviours, Exports, ScriptHost};
use atlas_sim::Simulation;

use crate::project::SceneId;

/// The component that the `transform` of an entity of a scene is.
const PLACE: &str = "LocalTransform"; // fixed: the engine's component, atlas-scene

/// The names a behaviour cannot have: the components of `types` and those the scene draws, which
/// are no components of a run.
pub(crate) fn component_names(types: &TypeRegistry) -> Vec<&str> {
    let mut names = atlas_scene::ComponentNames::default();
    atlas_scene::drawn_components(&mut names);
    let is_component = |name: &&str| types.get(name).is_some_and(TypeRegistration::is_component);
    let mut all: Vec<&str> = names.0;
    all.extend(types.names().filter(is_component));
    all
}

/// The behaviour scripts of a run by the name of their component, a resource of the simulation
/// while the run is built.
#[derive(Clone, Debug, Default)]
pub(crate) struct ScriptComponents(BTreeMap<String, Arc<Exports>>);

impl ScriptComponents {
    /// Checks the names of the behaviours among `loaded` against `scripts`, every script of the
    /// project, and the components of `types`, and keeps them in `sim`.
    ///
    /// # Errors
    /// As `atlas_project::check_behaviour_names`.
    pub(crate) fn hold<'a>(
        sim: &mut Simulation,
        loaded: impl Iterator<Item = &'a dyn ScriptHost>,
        scripts: &[String],
        types: &TypeRegistry,
    ) -> Result<()> {
        let loaded: Vec<(&str, &Arc<Exports>)> = loaded
            .flat_map(|script| script.behaviours().into_iter().map(|b| (script.file(), b)))
            .collect();
        if loaded.is_empty() {
            return Ok(());
        }
        let named: Vec<(&str, &str)> = loaded.iter().map(|(f, b)| (*f, b.component())).collect();
        let scripts: Vec<&str> = scripts.iter().map(String::as_str).collect();
        atlas_project::check_behaviour_names(&named, &scripts, &component_names(types))?;
        let mut all = sim.resources.remove::<Self>().unwrap_or_default();
        for (_, exports) in loaded {
            all.0
                .insert(exports.component().to_owned(), Arc::clone(exports));
        }
        sim.resources.insert(all);
        Ok(())
    }

    /// What the entity `id` carries, of the fields of its row; `None` when it is nothing. A value
    /// no script takes is added to `warnings`, and so is a component a script
    /// uses and the row lacks.
    ///
    /// # Errors
    /// `ATL-SCENE-0013` for a behaviour that is not a struct of values.
    pub(crate) fn of_row(
        &self,
        id: &str,
        row: &[(String, Value)],
        warnings: &mut Vec<Diagnostic>,
    ) -> Result<Option<Behaviours>> {
        let mut carried = None;
        for (name, value) in row {
            let Some(exports) = self.0.get(name) else {
                continue;
            };
            let Value::Struct(fields) = value else {
                return Err(err!(
                    BAD_COMPONENT,
                    entity = id,
                    component = name,
                    reason = "it is a script, which takes a struct of values"
                ));
            };
            let has = |used: &str| {
                let place = used == PLACE;
                let same =
                    |(name, _): &(String, Value)| name == used || place && name == "transform";
                row.iter().any(same)
            };
            for missing in exports.uses().filter(|used| !has(used)) {
                let warning = err!(
                    SCRIPT_NEEDS_COMPONENT,
                    component = name,
                    entity = id,
                    missing = missing
                );
                let subject = format!("entity:{id}/{name}/{missing}");
                warnings.push(warning.to_diagnostic().with_subject(subject));
            }
            let refused = exports.refused(fields);
            let mut fields = fields.clone();
            fields.retain(|(field, _)| !refused.iter().any(|(name, _)| name == field));
            for (field, reason) in refused {
                let warning = err!(
                    SCRIPT_VALUE_UNUSED,
                    component = name,
                    field = field,
                    entity = id,
                    reason = reason
                );
                let subject = format!("entity:{id}/{name}.{field}");
                warnings.push(warning.to_diagnostic().with_subject(subject));
            }
            let all = carried.get_or_insert_with(Behaviours::default);
            all.carry(name, fields);
        }
        Ok(carried)
    }
}

/// Gives the entities of the scene `document`, spawned in the world of `sim`, the behaviours they
/// carry. A run without a behaviour script reads nothing.
///
/// # Errors
/// As [`ScriptComponents::of_row`].
pub(crate) fn attach(document: &Value, sim: &mut Simulation) -> Result<()> {
    let Some(components) = sim.resources.get::<ScriptComponents>() else {
        return Ok(());
    };
    let Some(Value::List(rows)) = document.field("entities") else {
        return Ok(());
    };
    let mut entities: BTreeMap<String, Entity> = BTreeMap::new();
    sim.world.for_each::<(&SceneId,)>(|entity, (id,)| {
        entities.insert(id.0.clone(), entity);
    })?;
    let mut warnings = Vec::new();
    for row in rows {
        let (Value::Struct(fields), Some(Value::Str(id))) = (row, row.field("id")) else {
            continue;
        };
        let carried = components.of_row(id, fields, &mut warnings)?;
        if let (Some(carried), Some(entity)) = (carried, entities.get(id)) {
            sim.world.insert(*entity, carried);
        }
    }
    for warning in warnings {
        sim.diagnostics.report(warning);
    }
    Ok(())
}
