//! More scene edits as functions from the text to the new text: duplicate, move among siblings
//! and the component edits. A component is a field of the entity named after its reflected type.

use std::collections::{BTreeMap, BTreeSet};

use atlas_core::Result;
use atlas_format::{Editor, ElementEdit, StableId};
use atlas_reflect::Value;

use crate::components::ComponentTypes;
use crate::scene::{EntityRow, SceneDoc};
use crate::scene_edit::{
    check_name, check_value, entity_steps, field, parent_relation, position_of, refuse, set, text,
    ENTITIES, ID_PREFIX, RELATIONS,
};

const FRESH_TRIES: u64 = 10_000; // fixed: bounds the search for a free identifier
const COPY_NAME_TRIES: u32 = 10_000; // fixed: bounds the search for a free copy number

pub(crate) fn row_value(row: &EntityRow, id: &str, name: Option<&str>) -> Value {
    let mut fields = vec![("id".to_owned(), text(id))];
    if let Some(name) = name {
        fields.push(("name".to_owned(), text(name)));
    }
    fields.extend(row.fields.iter().cloned());
    Value::Struct(fields)
}

pub(crate) fn fresh_ids(doc: &SceneDoc, rows: &[&EntityRow]) -> Result<BTreeMap<String, String>> {
    let mut taken: BTreeSet<String> = doc.entities().iter().map(|e| e.id.clone()).collect();
    let mut map = BTreeMap::new();
    for row in rows {
        let name = row.name.as_deref().unwrap_or_default();
        let mut found = false;
        for attempt in 0..FRESH_TRIES {
            let seed = format!(
                "{}\u{1f}{name}\u{1f}{}",
                doc.path(),
                doc.entities().len() as u64 + map.len() as u64 + attempt
            );
            let id = StableId::derive(ID_PREFIX, seed.as_bytes()).map_err(refuse)?;
            if taken.insert(id.as_str().to_owned()) {
                map.insert(row.id.clone(), id.as_str().to_owned());
                found = true;
                break;
            }
        }
        if !found {
            return Err(refuse("no free identifier"));
        }
    }
    Ok(map)
}

/// The name of a copy of `row` among its siblings ([`free_name`]).
fn copy_name(doc: &SceneDoc, row: &EntityRow) -> Result<Option<String>> {
    let Some(name) = row.name.as_deref() else {
        return Ok(None);
    };
    free_name(name, &names_under(doc, row.parent.as_deref())).map(Some)
}

/// The names of the entities under `parent`.
pub(crate) fn names_under(doc: &SceneDoc, parent: Option<&str>) -> BTreeSet<String> {
    doc.entities()
        .iter()
        .filter(|e| e.parent.as_deref() == parent)
        .filter_map(|e| e.name.clone())
        .collect()
}

/// `Name` becomes `Name (2)`, the first number not in `used`; `Name (2)` counts on from `Name`.
pub(crate) fn free_name(name: &str, used: &BTreeSet<String>) -> Result<String> {
    let base = name
        .strip_suffix(')')
        .and_then(|head| head.rsplit_once(" ("))
        .filter(|(_, n)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        .map_or(name, |(base, _)| base);
    for n in 2_u32..COPY_NAME_TRIES {
        let candidate = format!("{base} ({n})");
        if !used.contains(candidate.as_str()) {
            check_name(&candidate)?;
            return Ok(candidate);
        }
    }
    Err(refuse("no free name"))
}

/// Copies the entity and everything under it with fresh ids, right after the original; returns
/// the new text and the copied ids, the root of the copy first.
pub(crate) fn duplicate(doc: &SceneDoc, id: &str) -> Result<(String, Vec<String>)> {
    let at = position_of(doc, id)?;
    let rows: Vec<&EntityRow> = doc
        .subtree(id)
        .into_iter()
        .filter_map(|s| doc.entity(s))
        .collect();
    let map = fresh_ids(doc, &rows)?;
    // One batch: the copies right after the original, then their relations after the existing
    // ones (a copy only has relations when the scene has the list).
    let mut edits = Vec::new();
    for (k, row) in rows.iter().enumerate() {
        let name = if k == 0 {
            copy_name(doc, row)?
        } else {
            row.name.clone()
        };
        let new_id = map.get(&row.id).map_or("", String::as_str);
        edits.push(ElementEdit::Insert {
            list: vec![field(ENTITIES)],
            index: at + 1 + k,
            value: row_value(row, new_id, name.as_deref()),
        });
    }
    let mut rels = Vec::new();
    for relation in &doc.index.relations {
        if let (Some(from), Some(to)) = (map.get(&relation.from), map.get(&relation.to)) {
            rels.push(Value::Struct(vec![
                ("kind".to_owned(), text(&relation.kind)),
                ("from".to_owned(), text(from)),
                ("to".to_owned(), text(to)),
            ]));
        }
    }
    if let (Some(parent), Some(root)) = (doc.entities()[at].parent.as_deref(), map.get(id)) {
        rels.push(parent_relation(root, parent));
    }
    for (index, value) in (doc.index.relations.len()..).zip(rels) {
        let list = vec![field(RELATIONS)];
        edits.push(ElementEdit::Insert { list, index, value });
    }
    let out = Editor::new(doc.path()).edit_elements(doc.text(), &edits)?;
    let ids = rows
        .iter()
        .filter_map(|r| map.get(&r.id).cloned())
        .collect();
    Ok((out, ids))
}

/// Where an entity goes among its siblings.
pub(crate) enum Place<'a> {
    Index(usize),
    Before(&'a str),
    After(&'a str),
}

/// Moves the entity to a place among the entities with the same parent (file order is sibling
/// order). The element is moved as text, so the comments in it and next to it go with it.
pub(crate) fn move_entity(doc: &SceneDoc, id: &str, place: &Place<'_>) -> Result<String> {
    let i = position_of(doc, id)?;
    let parent = &doc.entities()[i].parent;
    let sibs: Vec<usize> = (0..doc.entities().len())
        .filter(|k| doc.entities()[*k].parent == *parent)
        .collect();
    let rest: Vec<usize> = sibs.iter().copied().filter(|k| *k != i).collect();
    let current = sibs.iter().position(|k| *k == i).unwrap_or(0);
    let among = |other: &str| -> Result<usize> {
        let at = position_of(doc, other)?;
        if at == i {
            return Err(refuse("an entity cannot be placed relative to itself"));
        }
        rest.iter()
            .position(|k| *k == at)
            .ok_or_else(|| refuse(format!("`{other}` is not a sibling of `{id}`")))
    };
    let target = match place {
        Place::Index(n) if *n < sibs.len() => *n,
        Place::Index(n) => {
            return Err(refuse(format!(
                "index {n} is past the last of {} siblings",
                sibs.len()
            )))
        }
        Place::Before(other) => among(other)?,
        Place::After(other) => among(other)? + 1,
    };
    if target == current {
        return Ok(doc.text().to_owned());
    }
    // The place in the list once the entity is taken out.
    let others: Vec<usize> = (0..doc.entities().len()).filter(|k| *k != i).collect();
    let shifted = |k: usize| others.iter().position(|o| *o == k).unwrap_or(0);
    let to = match (rest.get(target), rest.last()) {
        (Some(k), _) => shifted(*k),
        (None, Some(last)) => shifted(*last) + 1,
        (None, None) => i,
    };
    Editor::new(doc.path()).move_element(doc.text(), &[field(ENTITIES)], i, to)
}

fn has_component(doc: &SceneDoc, at: usize, component: &str) -> bool {
    doc.entities()[at]
        .fields
        .iter()
        .any(|(n, _)| n == component)
}

/// Adds the component to the entity.
pub(crate) fn component_add(
    doc: &SceneDoc,
    types: &ComponentTypes,
    id: &str,
    component: &str,
    value: Option<&Value>,
) -> Result<String> {
    let at = position_of(doc, id)?;
    types.known(component)?;
    if has_component(doc, at, component) {
        return Err(refuse(format!("`{id}` has `{component}` already")));
    }
    let value = value.cloned().unwrap_or_else(|| Value::Struct(Vec::new()));
    check_value(&value)?;
    types.check(&[component], &value).map_err(refuse)?;
    Editor::new(doc.path()).insert_field(doc.text(), &entity_steps(at), component, &value)
}

/// Removes the component from the entity.
pub(crate) fn component_remove(
    doc: &SceneDoc,
    types: &ComponentTypes,
    id: &str,
    component: &str,
) -> Result<String> {
    let at = position_of(doc, id)?;
    types.known(component)?;
    if !has_component(doc, at, component) {
        return Err(refuse(format!("`{id}` has no `{component}`")));
    }
    let mut steps = entity_steps(at);
    steps.push(field(component));
    Editor::new(doc.path()).remove_field(doc.text(), &steps)
}

/// Sets a field of the component (the field may be a path such as `pos.x`).
pub(crate) fn component_set(
    doc: &SceneDoc,
    types: &ComponentTypes,
    id: &str,
    component: &str,
    path: &str,
    value: &Value,
) -> Result<String> {
    let at = position_of(doc, id)?;
    types.known(component)?;
    if !has_component(doc, at, component) {
        return Err(refuse(format!("`{id}` has no `{component}`; add it first")));
    }
    set(doc, types, id, &format!("{component}.{path}"), value)
}

/// The value of the component of the entity.
pub(crate) fn component_get(
    doc: &SceneDoc,
    types: &ComponentTypes,
    id: &str,
    component: &str,
) -> Result<Value> {
    let at = position_of(doc, id)?;
    types.known(component)?;
    doc.entities()[at]
        .fields
        .iter()
        .find(|(n, _)| n == component)
        .map(|(_, v)| v.clone())
        .ok_or_else(|| refuse(format!("`{id}` has no `{component}`")))
}
