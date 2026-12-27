//! Chosen saves in a run (chosen-saves design; SV-5): a save that keeps only what a save kind of
//! the project's `saves.atl` lists, and its load, which starts the run again and puts the save in.
//!
//! - **At the end of the project's load** ([`add_kinds`]) every name of the document is checked
//!   against the entry scene and the types (`ATL-PROJECT-0054` at its place), the declared game
//!   values get their start, and a run with kinds keeps one copy of its state. The copy leaves out
//!   the scripts, which start as at the start of a run when a load has nothing for them, and holds
//!   the physics world while it is still empty: so a load gives the same bodies, bit for bit, in
//!   the run in progress and in a new process. A project without the document pays nothing.
//! - **A save** ([`capture`]) looks up the entities the kind names by the identifiers found at the
//!   start and never walks the world; nothing it does not list is written.
//! - **A load** ([`restart`]) puts the copy back with the save written over the new world before it
//!   takes the place of the old one. Everything is read and checked first, so a refused load
//!   changes nothing. What differs between the save and the list is in one `ATL-SAVE-0016`.
//!
//! A component kept whole that its entity does not have when the game saves is kept as absent, and
//! a load takes it off. An entity the kind names that is gone by then is not in the save: a load
//! brings it back as at the start, and the warning names it.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use atlas_core::{err, AtlasError, Diagnostic, Result};
use atlas_ecs::{Entity, World};
use atlas_project::{bad_save_kinds, SaveKind, SaveKinds};
use atlas_reflect::{get_path, set_path, Path, Segment, TypeRegistry, Value};
use atlas_save::errors::{BAD_KIND, KIND_DIFFERS};
use atlas_save::{Chosen, ChosenEntity};
use atlas_sim::Simulation;

use crate::project::SceneId;
use crate::resource_state::check;
use crate::run_state::{restore, RunState};
use crate::saves::{no_saves, SaveService};

/// How many differences the warning of a load names; the rest is a count.
const NAMED_DIFFERENCES: usize = 12; // fixed: a line a person can still read
/// The characters of a name of a save that a message shows.
const NAME_SHOWN: usize = 120; // fixed: as the other parts of a save in a message

/// What a save holds for a component kept whole that its entity did not have.
const ABSENT: Value = Value::Null; // fixed: a component is a struct, never null
/// The section of the scripts, which the copy of the start leaves out.
const SCRIPTS: &str = "scripts"; // fixed: the section name of `script_state`

/// The save kinds of a run, ready to use.
pub(crate) struct Kinds {
    list: Vec<Kind>,
    /// The entry scene.
    scene: String,
    /// The entities the kinds name, as the scene made them.
    places: BTreeMap<String, Entity>,
    /// The state of the run before its first tick, without the scripts.
    start: Arc<RunState>,
}

impl Kinds {
    /// The state of the run before its first tick, without the scripts.
    #[cfg(any(feature = "ats", feature = "lua"))]
    pub(crate) fn start(&self) -> &Arc<RunState> {
        &self.start
    }
}

/// A save kind with its rules summed.
pub(crate) struct Kind {
    listed: SaveKind,
    /// What it keeps, by scene id: components, and fields of the components not kept whole.
    entities: BTreeMap<String, BTreeSet<String>>,
}

/// The error of a kind that cannot be used with `slot`.
fn bad_kind(kind: &str, slot: &str, reason: &str) -> AtlasError {
    err!(BAD_KIND, kind = shown(kind), slot = slot, reason = reason)
}

/// `name` as a message shows it: it may come from a file.
fn shown(name: &str) -> String {
    name.chars().take(NAME_SHOWN).collect()
}

/// The component and the field path of what a rule keeps (`Health.now`), without a field for a
/// whole component.
fn split(kept: &str) -> (&str, Option<&str>) {
    match kept.split_once('.') {
        Some((component, field)) => (component, Some(field)),
        None => (kept, None),
    }
}

/// The kinds of the run and the one called `name`, for `slot`.
///
/// # Errors
/// `ATL-SAVE-0015` naming the kinds there are.
pub(crate) fn find<'a>(
    kinds: Option<&'a Arc<Kinds>>,
    name: &str,
    slot: &str,
) -> Result<(&'a Kinds, &'a Kind)> {
    let all = kinds.map_or(&[][..], |k| k.list.as_slice());
    if let (Some(kinds), Some(kind)) = (kinds, all.iter().find(|k| k.listed.name == name)) {
        return Ok((&**kinds, kind));
    }
    let names: Vec<&str> = all.iter().map(|k| k.listed.name.as_str()).collect();
    let reason = if names.is_empty() {
        "the project has no save kinds".to_owned()
    } else {
        format!("the project has no such kind; it has {}", names.join(", "))
    };
    Err(bad_kind(name, slot, &reason))
}

/// Why a save cannot keep `kept` of an entity; `None` when it can.
fn refusal(types: &TypeRegistry, kept: &str) -> Option<String> {
    let (component, field) = split(kept);
    if component == "Parent" {
        return Some("the parent of an entity cannot be kept yet; it comes with SV-12".to_owned());
    }
    if component == "SceneId" {
        return Some("the scene id is how a save finds the entity, so it is never kept".to_owned());
    }
    let Some(known) = types.get(component).filter(|r| r.is_component()) else {
        return Some(format!("the game has no component `{component}`"));
    };
    if !known.persistence.is_saved() {
        return Some(format!(
            "`{component}` is made again from the other components and is never saved"
        ));
    }
    let field = field?;
    let named = |path: &Path| {
        path.segments()
            .iter()
            .all(|s| matches!(s, Segment::Field(_)))
    };
    let there = Path::parse(field).is_ok_and(|p| named(&p))
        && types
            .create_default(component)
            .is_some_and(|c| get_path(c.as_ref(), field).is_ok());
    (!there).then(|| format!("`{component}` has no field `{field}`"))
}

/// The entities of `world` with a scene id in `ids`, the first of each.
fn places(world: &mut World, ids: &BTreeSet<&str>) -> Result<BTreeMap<String, Entity>> {
    let mut found = BTreeMap::new();
    if !ids.is_empty() {
        world.for_each::<(&SceneId,)>(|entity, (id,)| {
            if ids.contains(id.0.as_str()) {
                found.entry(id.0.clone()).or_insert(entity);
            }
        })?;
    }
    Ok(found)
}

/// Checks the rules of `kind`, the `at`-th of the document `file`, and sums them; without
/// `places` its entities are not looked for.
fn ready(
    types: &TypeRegistry,
    places: Option<&BTreeMap<String, Entity>>,
    file: &str,
    at: usize,
    kind: SaveKind,
) -> Result<Kind> {
    let mut entities: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (r, rule) in kind.entities.iter().enumerate() {
        let place = format!("kinds[{at}].entities[{r}]");
        if places.is_some_and(|places| !places.contains_key(&rule.id)) {
            let reason = format!("the entry scene has no entity `{}`", rule.id);
            return Err(bad_save_kinds(file, &format!("{place}.id"), &reason));
        }
        for (i, kept) in rule.keep.iter().enumerate() {
            if let Some(reason) = refusal(types, kept) {
                return Err(bad_save_kinds(file, &format!("{place}.keep[{i}]"), &reason));
            }
        }
        let sum = entities.entry(rule.id.clone()).or_default();
        sum.extend(rule.keep.iter().cloned());
    }
    for keep in entities.values_mut() {
        // A component kept whole holds its fields, and a field the fields under it.
        let all = keep.clone();
        keep.retain(|kept| {
            let mut above = kept.match_indices('.').map(|(end, _)| &kept[..end]);
            !above.any(|whole| all.contains(whole))
        });
    }
    Ok(Kind {
        listed: kind,
        entities,
    })
}

/// The save kinds `document` (read from `file`) in the run of `sim`, which has every part of its
/// project and has not ticked: its values get their start, and with a kind the run keeps the copy
/// of its state that a load starts from. The entities a kind lists are of the entry scene; the
/// run of an`other` scene keeps those it has too.
///
/// # Errors
/// `ATL-PROJECT-0054` at the place of a value, an entity, a component or a field the game does not
/// have; those of a save, `ATL-SAVE-0011` for a native resource the project does not declare: a
/// load could not say what its start is.
pub(crate) fn add_kinds(
    sim: &mut Simulation,
    file: &str,
    document: SaveKinds,
    (scene, other): (&str, bool),
) -> Result<()> {
    declare_values(sim, file, &document)?;
    if document.kinds.is_empty() {
        return Ok(());
    }
    let ids = document.kinds.iter().flat_map(|k| &k.entities);
    let places = places(&mut sim.world, &ids.map(|rule| rule.id.as_str()).collect())?;
    let service = sim.resources.get::<SaveService>().ok_or_else(no_saves)?;
    let list = document
        .kinds
        .into_iter()
        .enumerate()
        .map(|(at, kind)| {
            let places = (!other).then_some(&places);
            ready(&service.types, places, file, at, kind)
        })
        .collect::<Result<Vec<_>>>()?;
    let kinds = Kinds {
        list,
        scene: scene.to_owned(),
        places,
        start: Arc::new(RunState::capture_without(sim, Some(SCRIPTS))?),
    };
    let service = sim.resources.get_mut::<SaveService>();
    service.ok_or_else(no_saves)?.kinds = Some(Arc::new(kinds));
    Ok(())
}

/// The entity with the scene id `id` now: where the scene made it, or found by walking the world
/// when a load brought other identifiers.
fn entity(world: &World, kinds: &Kinds, id: &str) -> Option<Entity> {
    let named = |entity: &Entity| world.get::<SceneId>(*entity).is_some_and(|s| s.0 == id);
    let place = kinds.places.get(id).copied();
    place
        .filter(named)
        .or_else(|| world.iter_entities().find(named))
}

/// The bytes of the section `chosen` for a save of `sim` to `slot` with the kind `kind`.
///
/// # Errors
/// `ATL-SAVE-0015` for a kind the project does not have; `ATL-SAVE-0011` for a native resource it
/// does not declare, which its load would refuse; a value that does not encode.
pub(crate) fn capture(sim: &Simulation, slot: &str, kind: &str) -> Result<Vec<u8>> {
    let service = sim.resources.get::<SaveService>().ok_or_else(no_saves)?;
    let (kinds, kind) = find(service.kinds.as_ref(), kind, slot)?;
    check(sim)?;
    let (world, types) = (&sim.world, &service.types);
    let mut entities = BTreeMap::new();
    for (id, listed) in &kind.entities {
        let Some(entity) = entity(world, kinds, id) else {
            continue;
        };
        let mut out = ChosenEntity::default();
        for kept in listed {
            let (component, field) = split(kept);
            let value = match (types.component(world, entity, component), field) {
                (Ok(value), Some(field)) => get_path(value, field)?,
                (Err(_), Some(_)) => continue,
                (Err(_), None) => ABSENT,
                (Ok(value), None) => {
                    if !types.is_component_enabled(world, entity, component)? {
                        out.disabled.insert(kept.clone());
                    }
                    value.to_value()
                }
            };
            out.keep.insert(kept.clone(), value);
        }
        entities.insert(id.clone(), out);
    }
    Chosen {
        kind: kind.listed.name.clone(),
        scene: kinds.scene.clone(),
        entities,
        values: kept_values(sim, &kind.listed),
    }
    .encode()
}

/// Starts the run of `sim` again with the section `bytes` of the save `slot` put in. The warning
/// names what the save and the list of the game do not share.
///
/// # Errors
/// `ATL-SAVE-0010` and `0004` for a section that does not read; `ATL-SAVE-0015` for a kind the
/// project no longer has, and for entities of another entry scene; `ATL-SAVE-0011` for a native
/// resource it does not declare. The run is as it was.
pub(crate) fn restart(sim: &mut Simulation, slot: &str, bytes: &[u8]) -> Result<Vec<Diagnostic>> {
    let chosen = Chosen::decode(slot, bytes)?;
    let service = sim.resources.get::<SaveService>().ok_or_else(no_saves)?;
    let kinds = service.kinds.clone();
    let (kinds, kind) = find(kinds.as_ref(), &chosen.kind, slot)?;
    if !chosen.entities.is_empty() && chosen.scene != kinds.scene {
        let reason = format!(
            "it holds entities of the scene `{}`, and this run plays `{}`",
            shown(&chosen.scene),
            kinds.scene
        );
        return Err(bad_kind(&chosen.kind, slot, &reason));
    }
    check(sim)?;
    let mut differ = Vec::new();
    let game = start_values(kinds, kind, &chosen, slot, &mut differ)?;
    let differ = RefCell::new(differ);
    let over = |world: &mut World, types: &TypeRegistry| -> Result<()> {
        put(world, types, kinds, kind, &chosen, &mut differ.borrow_mut());
        Ok(())
    };
    let section = |name: &str| match name {
        "game" => game.as_deref(),
        other => kinds.start.section(other),
    };
    let mut warnings = restore(sim, slot, section, Some(&over))?;
    let differ = differ.into_inner();
    if !differ.is_empty() {
        let mut parts = differ[..differ.len().min(NAMED_DIFFERENCES)].join(", ");
        if differ.len() > NAMED_DIFFERENCES {
            parts = format!("{parts} and {} more", differ.len() - NAMED_DIFFERENCES);
        }
        let kind = &kind.listed.name;
        let warning = err!(KIND_DIFFERS, file = slot, kind = kind, parts = parts);
        warnings.push(warning.to_diagnostic().with_subject(format!("save:{slot}")));
    }
    Ok(warnings)
}

/// Writes the entities of `chosen` over `world`, the start of the run: what `kind` still lists and
/// still fits. `differ` gets the rest.
fn put(
    world: &mut World,
    types: &TypeRegistry,
    kinds: &Kinds,
    kind: &Kind,
    chosen: &Chosen,
    differ: &mut Vec<String>,
) {
    for (id, saved) in &chosen.entities {
        let listed = kind.entities.get(id);
        let extra = saved
            .keep
            .keys()
            .filter(|kept| !listed.is_some_and(|l| l.contains(*kept)));
        differ.extend(extra.map(|kept| dropped(&format!("{id}: {kept}"))));
    }
    for (id, listed) in &kind.entities {
        let Some(entity) = kinds.places.get(id).copied() else {
            continue;
        };
        let saved = chosen.entities.get(id);
        for kept in listed {
            let Some((saved, value)) = saved.and_then(|s| Some((s, s.keep.get(kept)?))) else {
                differ.push(lacking(&format!("{id}: {kept}")));
                continue;
            };
            let enabled = !saved.disabled.contains(kept);
            if let Err(error) = put_one(world, types, entity, kept, value, enabled) {
                let error = shown(&error.to_string());
                differ.push(format!("`{id}: {kept}` (its value does not fit: {error})"));
            }
        }
    }
}

/// Writes `value` over the component or the field `kept` of `entity`. It is tried on a copy, so a
/// value that does not fit leaves the start of the run in place.
fn put_one(
    world: &mut World,
    types: &TypeRegistry,
    entity: Entity,
    kept: &str,
    value: &Value,
    enabled: bool,
) -> Result<()> {
    let (component, field) = split(kept);
    let start = types.component_value(world, entity, component).ok();
    if field.is_none() && *value == ABSENT {
        return match start {
            Some(_) => types.remove_component(world, entity, component),
            None => Ok(()),
        };
    }
    let none = || AtlasError::NotFound(format!("the entity has no `{component}`"));
    let mut next = types.create_default(component).ok_or_else(none)?;
    match field {
        None => next.apply(value)?,
        Some(field) => {
            next.apply(start.as_ref().ok_or_else(none)?)?;
            set_path(next.as_mut(), field, value)?;
        }
    }
    if start.is_none() {
        types.add_component_default(world, entity, component)?;
    }
    types.apply_component(world, entity, component, &next.to_value())?;
    if field.is_none() {
        types.set_component_enabled(world, entity, component, enabled)?;
    }
    Ok(())
}

/// How the warning names something the save holds and the list does not.
fn dropped(name: &str) -> String {
    format!("`{}` (not on the list)", shown(name))
}

/// How the warning names something on the list that the save does not hold.
fn lacking(name: &str) -> String {
    format!("`{name}` (not in the save)")
}

#[cfg(any(feature = "ats", feature = "lua"))]
use values::{declare_values, kept_values, start_values};
#[cfg(not(any(feature = "ats", feature = "lua")))]
use without_values::{declare_values, kept_values, start_values};

/// The game values of a chosen save, which the scripts set and read.
#[cfg(any(feature = "ats", feature = "lua"))]
mod values {
    use std::collections::BTreeMap;
    use std::mem::discriminant;

    use atlas_core::Result;
    use atlas_project::{bad_save_kinds, SaveKind, SaveKinds, Start};
    use atlas_reflect::Value;
    use atlas_save::Chosen;
    use atlas_script::GameValue;
    use atlas_sim::Simulation;

    use super::{dropped, lacking, shown, Kind, Kinds};
    use crate::game_state::{game_state_of, game_state_text};
    use crate::GameState;

    fn started(start: Start) -> GameValue {
        match start {
            Start::Number(n) => GameValue::Number(n),
            Start::Flag(flag) => GameValue::Bool(flag),
        }
    }

    /// Gives the run of `sim` the declared values of `document`, before its first tick.
    pub(super) fn declare_values(
        sim: &mut Simulation,
        file: &str,
        document: &SaveKinds,
    ) -> Result<()> {
        if document.values.is_empty() {
            return Ok(());
        }
        let mut state = sim.resources.remove::<GameState>().unwrap_or_default();
        for (i, value) in document.values.iter().enumerate() {
            if !state.set(&value.name, started(value.start)) {
                let reason = format!(
                    "a game value has a name of 1 to {} letters, digits, `_` and `.`, and a \
                     finite number or a flag; a game has at most {} of them",
                    atlas_script::MAX_VALUE_NAME,
                    atlas_script::MAX_VALUES
                );
                return Err(bad_save_kinds(file, &format!("values[{i}]"), &reason));
            }
        }
        sim.resources.insert(state);
        Ok(())
    }

    /// The values the run of `sim` holds that `kind` keeps.
    pub(super) fn kept_values(sim: &Simulation, kind: &SaveKind) -> BTreeMap<String, Value> {
        let state = sim.resources.get::<GameState>();
        let kept = state.into_iter().flat_map(GameState::values);
        kept.filter(|(name, _)| kind.keeps_value(name))
            .map(|(name, value)| {
                let value = match value {
                    GameValue::Number(n) => Value::Float(n),
                    GameValue::Bool(flag) => Value::Bool(flag),
                };
                (name.to_owned(), value)
            })
            .collect()
    }

    /// The bytes of the section `game` for a load: the start of the run with the values of
    /// `chosen` that `kind` still keeps and that have the type of their start.
    pub(super) fn start_values(
        kinds: &Kinds,
        kind: &Kind,
        chosen: &Chosen,
        slot: &str,
        differ: &mut Vec<String>,
    ) -> Result<Option<Vec<u8>>> {
        let start = kinds.start.section("game");
        let start = start.map(|bytes| game_state_of(slot, bytes)).transpose()?;
        let start = start.unwrap_or_default();
        let mut state = start.clone();
        for (name, value) in &chosen.values {
            if !kind.listed.keeps_value(name) {
                differ.push(dropped(name));
                continue;
            }
            let value = match value {
                Value::Float(n) => GameValue::Number(*n),
                other => GameValue::Bool(matches!(other, Value::Bool(true))),
            };
            let same = |start: GameValue| discriminant(&start) == discriminant(&value);
            if !start.value(name).is_none_or(same) || !state.set(name, value) {
                differ.push(format!("`{}` (its value does not fit)", shown(name)));
            }
        }
        let declared = start.values().map(|(name, _)| name);
        let lost =
            declared.filter(|n| kind.listed.keeps_value(n) && !chosen.values.contains_key(*n));
        differ.extend(lost.map(lacking));
        if state.is_empty() {
            return Ok(None);
        }
        Ok(Some(game_state_text(&state)?.into_bytes()))
    }
}

/// A build without scripts has no game values: a save keeps none, and a load names those it finds.
#[cfg(not(any(feature = "ats", feature = "lua")))]
mod without_values {
    use std::collections::BTreeMap;

    use atlas_core::Result;
    use atlas_project::{SaveKind, SaveKinds};
    use atlas_reflect::Value;
    use atlas_save::Chosen;
    use atlas_sim::Simulation;

    use super::{dropped, Kind, Kinds};

    #[expect(
        clippy::unnecessary_wraps,
        reason = "the signature of the build with values"
    )]
    pub(super) fn declare_values(_: &mut Simulation, _: &str, _: &SaveKinds) -> Result<()> {
        Ok(())
    }

    pub(super) fn kept_values(_: &Simulation, _: &SaveKind) -> BTreeMap<String, Value> {
        BTreeMap::new()
    }

    #[expect(
        clippy::unnecessary_wraps,
        reason = "the signature of the build with values"
    )]
    pub(super) fn start_values(
        _: &Kinds,
        _: &Kind,
        chosen: &Chosen,
        _: &str,
        differ: &mut Vec<String>,
    ) -> Result<Option<Vec<u8>>> {
        differ.extend(chosen.values.keys().map(|name| dropped(name)));
        Ok(None)
    }
}
