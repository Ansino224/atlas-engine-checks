//! More scene edits as functions from the text to the new text: duplicate, move among siblings
//! and the component edits. A component is a field of the entity named after its reflected type.

use std::collections::{BTreeMap, BTreeSet};

use atlas_core::{err, Result};
use atlas_format::{Editor, ElementEdit, StableId};
use atlas_reflect::Value;

use crate::components::ComponentTypes;
use crate::errors::NO_SUCH_ENTITY;
use crate::scene::{EntityRow, SceneDoc};
use crate::scene_clip::{follow_links, relation_value};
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

/// What a duplicate made.
pub(crate) struct Duplicated {
    pub(crate) text: String,
    /// Every new id: each root of the copy, then what is under it.
    pub(crate) copied: Vec<String>,
    /// The new ids with no copied entity above them, in file order.
    pub(crate) roots: Vec<String>,
    /// The originals of the roots and their parents.
    pub(crate) region: Vec<String>,
}

/// Copies the entities `ids` and everything under them as one copy with fresh ids, each root
/// right after its original; links and relations among the copied entities join the copies
/// ([`follow_links`]). An entity named twice or under another one is copied once.
pub(crate) fn duplicate(doc: &SceneDoc, ids: &[String]) -> Result<Duplicated> {
    let entities = doc.entities();
    let mut places: BTreeMap<&str, usize> = BTreeMap::new();
    let mut kids: BTreeMap<&str, Vec<&EntityRow>> = BTreeMap::new();
    for (at, row) in entities.iter().enumerate() {
        places.insert(&row.id, at);
        if let Some(parent) = row.parent.as_deref() {
            kids.entry(parent).or_default().push(row);
        }
    }
    let mut chosen: BTreeSet<usize> = BTreeSet::new();
    for id in ids {
        let at = places.get(id.as_str()).copied();
        chosen.insert(at.ok_or_else(|| err!(NO_SUCH_ENTITY, id = id))?);
    }
    if chosen.is_empty() {
        return Err(refuse("`ids` names no entity"));
    }
    let above = |at: usize| places.get(entities[at].parent.as_deref()?).copied();
    // The roots in file order, each with its rows, parents before children.
    let mut sets: Vec<(usize, Vec<&EntityRow>)> = Vec::new();
    for at in &chosen {
        if std::iter::successors(above(*at), |p| above(*p)).any(|p| chosen.contains(&p)) {
            continue;
        }
        let mut rows = vec![&entities[*at]];
        let mut next = 0;
        while let Some(row) = rows.get(next).copied() {
            next += 1;
            rows.extend(kids.get(row.id.as_str()).into_iter().flatten().copied());
        }
        sets.push((*at, rows));
    }
    let all: Vec<&EntityRow> = sets.iter().flat_map(|(_, rows)| rows).copied().collect();
    let map = fresh_ids(doc, &all)?;
    let new = |id: &str| map.get(id).map_or("", String::as_str);
    // One batch: the copies, then their relations after the existing ones (a copy only has
    // relations when the scene has the list).
    let mut edits = Vec::new();
    let mut used: BTreeMap<Option<&str>, BTreeSet<String>> = BTreeMap::new();
    for (at, rows) in &sets {
        for (k, row) in rows.iter().enumerate() {
            let mut name = row.name.clone();
            if let Some(name) = name.as_mut().filter(|_| k == 0) {
                let parent = row.parent.as_deref();
                let names = used
                    .entry(parent)
                    .or_insert_with(|| names_under(doc, parent));
                *name = free_name(name, names)?;
                names.insert(name.clone());
            }
            let mut value = row_value(row, new(&row.id), name.as_deref());
            follow_links(&mut value, &map);
            // Every copy so far is of this set or of one before it in the file.
            let index = at + 1 + edits.len();
            edits.push(ElementEdit::Insert {
                list: vec![field(ENTITIES)],
                index,
                value,
            });
        }
    }
    let mut rels: Vec<Value> = doc
        .index
        .relations
        .iter()
        .filter_map(|r| Some(relation_value(&r.kind, map.get(&r.from)?, map.get(&r.to)?)))
        .collect();
    let mut roots = Vec::new();
    let mut region = Vec::new();
    for (at, _) in &sets {
        let row = &entities[*at];
        rels.extend(row.parent.iter().map(|p| parent_relation(new(&row.id), p)));
        roots.push(new(&row.id).to_owned());
        region.push(row.id.clone());
        region.extend(row.parent.clone());
    }
    for (index, value) in (doc.index.relations.len()..).zip(rels) {
        let list = vec![field(RELATIONS)];
        edits.push(ElementEdit::Insert { list, index, value });
    }
    Ok(Duplicated {
        text: Editor::new(doc.path()).edit_elements(doc.text(), &edits)?,
        copied: all.iter().map(|r| new(&r.id).to_owned()).collect(),
        roots,
        region,
    })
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

/// Removes the component from the entity, or only the stored value of its field `inner`, which
/// then has its default.
pub(crate) fn component_remove(
    doc: &SceneDoc,
    types: &ComponentTypes,
    id: &str,
    component: &str,
    inner: Option<&str>,
) -> Result<String> {
    let at = position_of(doc, id)?;
    types.known(component)?;
    let stored = &doc.entities()[at].fields;
    let Some((_, value)) = stored.iter().find(|(n, _)| n == component) else {
        return Err(refuse(format!("`{id}` has no `{component}`")));
    };
    let mut steps = entity_steps(at);
    steps.push(field(component));
    if let Some(inner) = inner {
        if value.field(inner).is_none() {
            return Err(refuse(format!("`{id}` stores no `{component}.{inner}`")));
        }
        steps.push(field(inner));
    }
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
