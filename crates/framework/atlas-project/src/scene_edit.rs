//! The scene edits as functions from the current text to the new text. Each one changes only the
//! bytes its command is about (`atlas_format::Editor`), so comments, layout and every other
//! entity stay as they were; the caller keeps the result only if it reads as a valid scene.

use std::collections::BTreeSet;

use atlas_core::{err, AtlasError, Result};
use atlas_format::{Editor, ElementEdit, Position, StableId, Step};
use atlas_reflect::Value;

use crate::components::ComponentTypes;
use crate::errors::{BAD_SCENE_EDIT, NO_SUCH_ENTITY, REPARENT_CYCLE};
use crate::scene::{SceneDoc, PARENT};

pub(crate) const NAME_MAX: usize = 128; // fixed: an entity name is a label, not a document
const PATH_MAX: usize = 256; // fixed: the longest property path
pub(crate) const ID_PREFIX: &str = "ent"; // fixed: the prefix of entity identifiers
pub(crate) const ENTITIES: &str = "entities"; // fixed: the field of the scene that lists entities
pub(crate) const RELATIONS: &str = "relations"; // fixed: the field of the scene that lists relations

pub(crate) fn refuse(reason: impl std::fmt::Display) -> AtlasError {
    err!(BAD_SCENE_EDIT, reason = reason)
}

pub(crate) fn field(name: &str) -> Step {
    Step::Field(name.to_owned())
}

pub(crate) fn text(s: &str) -> Value {
    Value::Str(s.to_owned())
}

pub(crate) fn entity_steps(at: usize) -> Vec<Step> {
    vec![field(ENTITIES), Step::Index(at)]
}

pub(crate) fn position_of(doc: &SceneDoc, id: &str) -> Result<usize> {
    doc.entities()
        .iter()
        .position(|e| e.id == id)
        .ok_or_else(|| err!(NO_SUCH_ENTITY, id = id))
}

pub(crate) fn check_value(value: &Value) -> Result<()> {
    match value {
        Value::Null => Err(refuse("a scene does not store null; leave the field out")),
        Value::List(items) => items.iter().try_for_each(check_value),
        Value::Struct(fields) => fields.iter().try_for_each(|(_, v)| check_value(v)),
        _ => Ok(()),
    }
}

pub(crate) fn check_name(name: &str) -> Result<()> {
    let length = name.chars().count();
    if length == 0 || length > NAME_MAX {
        return Err(refuse(format!("a name has 1 to {NAME_MAX} characters")));
    }
    if name.chars().any(char::is_control) {
        return Err(refuse("a name has no line breaks or control characters"));
    }
    Ok(())
}

fn is_field_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

pub(crate) fn parent_relation(child: &str, parent: &str) -> Value {
    Value::Struct(vec![
        ("kind".into(), text(PARENT)),
        ("from".into(), text(child)),
        ("to".into(), text(parent)),
    ])
}

pub(crate) fn add_relation(
    doc: &SceneDoc,
    editor: &Editor<'_>,
    source: &str,
    relation: &Value,
) -> Result<String> {
    if doc.index.has_relations {
        let at = Position::Index(doc.index.relations.len());
        editor.insert_element(source, &[field(RELATIONS)], &at, relation)
    } else {
        let list = Value::List(vec![relation.clone()]);
        editor.insert_field(source, &[], RELATIONS, &list)
    }
}

/// Adds the relations at the end of the list (making the list when the scene has none).
pub(crate) fn add_relations(
    doc: &SceneDoc,
    editor: &Editor<'_>,
    source: &str,
    added: Vec<Value>,
) -> Result<String> {
    if added.is_empty() {
        return Ok(source.to_owned());
    }
    if !doc.index.has_relations {
        return editor.insert_field(source, &[], RELATIONS, &Value::List(added));
    }
    let edits: Vec<ElementEdit> = (doc.index.relations.len()..)
        .zip(added)
        .map(|(index, value)| ElementEdit::Insert {
            list: vec![field(RELATIONS)],
            index,
            value,
        })
        .collect();
    editor.edit_elements(source, &edits)
}

/// Adds the entity rows at the end of the list (making the list when the scene has none).
pub(crate) fn add_rows(
    doc: &SceneDoc,
    editor: &Editor<'_>,
    source: &str,
    rows: Vec<Value>,
) -> Result<String> {
    if rows.is_empty() {
        return Ok(source.to_owned());
    }
    if !doc.index.has_entities {
        return editor.insert_field(source, &[], ENTITIES, &Value::List(rows));
    }
    let mut out = source.to_owned();
    for (index, row) in (doc.entities().len()..).zip(&rows) {
        out = editor.insert_element(&out, &[field(ENTITIES)], &Position::Index(index), row)?;
    }
    Ok(out)
}

/// The arguments of `scene.entity.create`.
#[derive(Clone)]
pub(crate) struct NewEntity<'a> {
    pub(crate) id: Option<&'a str>,
    pub(crate) parent: Option<&'a str>,
    pub(crate) name: &'a str,
    pub(crate) fields: Vec<(String, Value)>,
}

/// A root row made in the same edit as a new entity, before it: the section it goes into.
pub(crate) struct Ahead<'a> {
    pub(crate) id: &'a str,
    pub(crate) row: Value,
}

pub(crate) fn fresh_id(doc: &SceneDoc, name: &str) -> Result<String> {
    fresh_id_except(doc, name, &[])
}

/// A free identifier that is none of `also` either (rows made in the same edit).
pub(crate) fn fresh_id_except(doc: &SceneDoc, name: &str, also: &[&str]) -> Result<String> {
    let mut taken: BTreeSet<&str> = doc.entities().iter().map(|e| e.id.as_str()).collect();
    taken.extend(also);
    for attempt in 0_u64.. {
        let seed = format!(
            "{}\u{1f}{name}\u{1f}{}",
            doc.path(),
            doc.entities().len() as u64 + attempt
        );
        let id = StableId::derive(ID_PREFIX, seed.as_bytes()).map_err(refuse)?;
        if !taken.contains(id.as_str()) {
            return Ok(id.as_str().to_owned());
        }
    }
    Err(refuse("no free identifier"))
}

/// Adds the entity (and its parent relation), after `ahead` when given: a root row made in the
/// same edit, which may be the entity's parent. Returns the new text and the identifier.
pub(crate) fn create_after(
    doc: &SceneDoc,
    types: &ComponentTypes,
    new: &NewEntity<'_>,
    ahead: Option<Ahead<'_>>,
) -> Result<(String, String)> {
    check_name(new.name)?;
    let ahead_id: Vec<&str> = ahead.iter().map(|a| a.id).collect();
    if let Some(parent) = new.parent {
        if !ahead_id.contains(&parent) {
            position_of(doc, parent)?;
        }
    }
    for (name, value) in &new.fields {
        if !is_field_name(name) || name == "id" || name == "name" {
            return Err(refuse(format!("`{name}` cannot be a field of an entity")));
        }
        check_value(value)?;
        types.check(&[name.as_str()], value).map_err(refuse)?;
    }
    let id = match new.id {
        Some(given) => {
            StableId::parse(given).map_err(refuse)?;
            if doc.entity(given).is_some() || ahead_id.contains(&given) {
                return Err(refuse(format!("the identifier `{given}` is taken")));
            }
            given.to_owned()
        }
        None => fresh_id_except(doc, new.name, &ahead_id)?,
    };
    let mut row = vec![
        ("id".to_owned(), text(&id)),
        ("name".to_owned(), text(new.name)),
    ];
    row.extend(new.fields.iter().cloned());
    let mut rows: Vec<Value> = ahead.into_iter().map(|a| a.row).collect();
    rows.push(Value::Struct(row));
    let editor = Editor::new(doc.path());
    let mut out = add_rows(doc, &editor, doc.text(), rows)?;
    if let Some(parent) = new.parent {
        out = add_relation(doc, &editor, &out, &parent_relation(&id, parent))?;
    }
    Ok((out, id))
}

/// Removes the entity, everything under it and every relation that touches one of them; returns
/// the new text and the removed identifiers.
pub(crate) fn delete(doc: &SceneDoc, id: &str) -> Result<(String, Vec<String>)> {
    position_of(doc, id)?;
    let doomed: BTreeSet<&str> = doc.subtree(id).into_iter().collect();
    // One batch, highest index first, so the indexes of the elements still to remove do not
    // move.
    let mut edits = Vec::new();
    for (index, relation) in doc.index.relations.iter().enumerate().rev() {
        if doomed.contains(relation.from.as_str()) || doomed.contains(relation.to.as_str()) {
            let list = vec![field(RELATIONS)];
            edits.push(ElementEdit::Remove { list, index });
        }
    }
    for (index, entity) in doc.entities().iter().enumerate().rev() {
        if doomed.contains(entity.id.as_str()) {
            let list = vec![field(ENTITIES)];
            edits.push(ElementEdit::Remove { list, index });
        }
    }
    let out = Editor::new(doc.path()).edit_elements(doc.text(), &edits)?;
    let removed = doc
        .entities()
        .iter()
        .filter(|e| doomed.contains(e.id.as_str()))
        .map(|e| e.id.clone())
        .collect();
    Ok((out, removed))
}

/// Sets the `name` of the entity.
pub(crate) fn rename(doc: &SceneDoc, id: &str, name: &str) -> Result<String> {
    let at = position_of(doc, id)?;
    check_name(name)?;
    let editor = Editor::new(doc.path());
    let mut steps = entity_steps(at);
    if doc.entities()[at].name.is_some() {
        steps.push(field("name"));
        editor.set(doc.text(), &steps, &text(name))
    } else {
        editor.insert_field(doc.text(), &steps, "name", &text(name))
    }
}

/// Checks that `id` can go under `parent`: both exist and no cycle forms.
pub(crate) fn check_reparent(doc: &SceneDoc, id: &str, parent: Option<&str>) -> Result<()> {
    position_of(doc, id)?;
    if let Some(parent) = parent {
        position_of(doc, parent)?;
        if doc.subtree(id).contains(&parent) {
            return Err(err!(REPARENT_CYCLE, id = id, parent = parent));
        }
    }
    Ok(())
}

/// Moves the entity under `parent`, or makes it a root when `parent` is `None`; its local
/// transform is kept as it is.
pub(crate) fn reparent(doc: &SceneDoc, id: &str, parent: Option<&str>) -> Result<String> {
    reparent_in(doc, doc.text(), id, parent)
}

/// [`reparent`] applied to `source`, a text of `doc` whose relations are those of `doc` (values
/// may differ).
pub(crate) fn reparent_in(
    doc: &SceneDoc,
    source: &str,
    id: &str,
    parent: Option<&str>,
) -> Result<String> {
    check_reparent(doc, id, parent)?;
    let editor = Editor::new(doc.path());
    let existing = doc
        .index
        .relations
        .iter()
        .position(|r| r.kind == PARENT && r.from == id);
    match (existing, parent) {
        (Some(at), Some(parent)) => {
            let steps = [field(RELATIONS), Step::Index(at), field("to")];
            editor.set(source, &steps, &text(parent))
        }
        (Some(at), None) => editor.remove_element(source, &[field(RELATIONS), Step::Index(at)]),
        (None, Some(parent)) => add_relation(doc, &editor, source, &parent_relation(id, parent)),
        (None, None) => Ok(source.to_owned()),
    }
}

/// One step of a property path as the person wrote it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PathStep {
    Field(String),
    Index(usize),
}

/// Reads `name`, `a.b` and `a.b[2].c`.
pub(crate) fn parse_path(path: &str) -> Result<Vec<PathStep>> {
    let bad = |why: &str| refuse(format!("the property path `{path}` {why}"));
    if path.is_empty() || path.len() > PATH_MAX {
        return Err(bad("must have 1 to 256 characters"));
    }
    let mut steps = Vec::new();
    for part in path.split('.') {
        let (name, mut rest) = part.find('[').map_or((part, ""), |at| part.split_at(at));
        if !is_field_name(name) {
            return Err(bad("has a part that is not a field name"));
        }
        steps.push(PathStep::Field(name.to_owned()));
        while let Some(tail) = rest.strip_prefix('[') {
            let (digits, after) = tail.split_once(']').ok_or_else(|| bad("has an open ["))?;
            let index = digits
                .parse::<usize>()
                .map_err(|_| bad("has an index that is not a number"))?;
            steps.push(PathStep::Index(index));
            rest = after;
        }
        if !rest.is_empty() {
            return Err(bad("has text after an index"));
        }
    }
    Ok(steps)
}

fn walk<'a>(mut at: &'a Value, steps: &[PathStep]) -> Option<&'a Value> {
    for step in steps {
        at = match (step, at) {
            (PathStep::Field(name), Value::Struct(_)) => at.field(name)?,
            (PathStep::Index(n), Value::List(items)) => items.get(*n)?,
            _ => return None,
        };
    }
    Some(at)
}

fn to_steps(entity: usize, path: &[PathStep]) -> Vec<Step> {
    let mut out = entity_steps(entity);
    out.extend(path.iter().map(|s| match s {
        PathStep::Field(name) => Step::Field(name.clone()),
        PathStep::Index(n) => Step::Index(*n),
    }));
    out
}

/// What one set does to the text: replace a value, or add a field to a struct.
enum Planned {
    /// Replace the value at these steps.
    Replace(Vec<Step>),
    /// Add the field `name` to the struct at these steps.
    Insert(Vec<Step>, String),
}

/// Sets the field at `path` (a new field of an existing struct is added).
pub(crate) fn set(
    doc: &SceneDoc,
    types: &ComponentTypes,
    id: &str,
    path: &str,
    value: &Value,
) -> Result<String> {
    let editor = Editor::new(doc.path());
    match plan_set(doc, types, id, path, value)? {
        Planned::Replace(steps) => editor.set(doc.text(), &steps, value),
        Planned::Insert(parent, name) => editor.insert_field(doc.text(), &parent, &name, value),
    }
}

/// Sets several fields (`(id, path, value)`) as one edit: every set is checked as [`set`]
/// checks one, the values replaced in one pass of the text, then the new fields added.
pub(crate) fn set_many(
    doc: &SceneDoc,
    types: &ComponentTypes,
    sets: &[(String, String, Value)],
) -> Result<String> {
    let mut replace = Vec::new();
    let mut insert = Vec::new();
    for (id, path, value) in sets {
        match plan_set(doc, types, id, path, value)? {
            Planned::Replace(steps) => replace.push((steps, value.clone())),
            Planned::Insert(parent, name) => insert.push((parent, name, value)),
        }
    }
    let editor = Editor::new(doc.path());
    let mut out = editor.set_many(doc.text(), &replace)?;
    for (parent, name, value) in insert {
        out = editor.insert_field(&out, &parent, &name, value)?;
    }
    Ok(out)
}

/// Checks one set and says what it does to the text.
fn plan_set(
    doc: &SceneDoc,
    types: &ComponentTypes,
    id: &str,
    path: &str,
    value: &Value,
) -> Result<Planned> {
    let at = position_of(doc, id)?;
    let steps = parse_path(path)?;
    match steps.first() {
        Some(PathStep::Field(first)) if first == "id" => {
            return Err(refuse("the id of an entity cannot be changed"));
        }
        Some(PathStep::Field(first)) if first == "name" => {
            return Err(refuse("use scene.entity.rename to change the name"));
        }
        Some(PathStep::Field(_)) => {}
        _ => return Err(refuse("a property path starts with a field name")),
    }
    let names: Vec<&str> = steps
        .iter()
        .map_while(|s| match s {
            PathStep::Field(name) => Some(name.as_str()),
            PathStep::Index(_) => None,
        })
        .collect();
    check_value(value)?;
    types.check(&names, value).map_err(refuse)?;
    let row = Value::Struct(doc.entities()[at].fields.clone());
    let (last, parent_steps) = steps.split_last().ok_or_else(|| refuse("empty path"))?;
    let Some(parent) = walk(&row, parent_steps) else {
        return Err(refuse(format!(
            "the entity has nothing at the parent of `{path}`"
        )));
    };
    match (last, parent) {
        (PathStep::Field(name), Value::Struct(_)) if parent.field(name).is_none() => Ok(
            Planned::Insert(to_steps(at, parent_steps), name.clone()),
        ),
        (PathStep::Field(_), Value::Struct(_)) => Ok(Planned::Replace(to_steps(at, &steps))),
        (PathStep::Index(n), Value::List(items)) if *n < items.len() => {
            Ok(Planned::Replace(to_steps(at, &steps)))
        }
        _ => Err(refuse(format!("`{path}` cannot be set: its parent is not a struct with that field or a list with that index"))),
    }
}
