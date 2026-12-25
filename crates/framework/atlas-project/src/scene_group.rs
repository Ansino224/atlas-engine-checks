//! Folders and groups as scene text edits ([design](../../../../docs/design/studio/scene-grouping.md)
//! sections 2.3 and 3.1): group, ungroup, a group's pivot, a reparent that keeps the world place,
//! the descendants of an entity in tree order, and the rules every write keeps (a Folder never
//! moves; a Group's primary part is one of its descendants). Each is one new text, so a command
//! over it is one undo step that restores the text exactly.
//!
//! **Grouping is exact in rotation and scale.** A new Group's pivot has no turn and scale one;
//! each part keeps its rotation and scale text, and its position loses the pivot by one
//! subtraction, so its world place moves by at most one rounding of the larger coordinate.
//! Ungrouping an unturned, unscaled group adds the pivot back the same way.

use std::collections::{BTreeMap, BTreeSet};

use atlas_core::{err, Result};
use atlas_format::{Editor, ElementEdit, Position, StableId, Step};
use atlas_math::{Mat4, Quat, Real, Transform, Vec3};
use atlas_reflect::Value;

use crate::errors::{
    FOLDER_MOVED, GROUP_ACROSS_PARENTS, NOT_A_GROUP, NOT_GROUPED, PRIMARY_NOT_DESCENDANT,
};
use crate::scene::{EntityRow, Index, SceneDoc, PARENT};
use crate::scene_edit::{
    check_name, check_reparent, field, fresh_id, parent_relation, position_of, refuse, reparent_in,
    text, ENTITIES, RELATIONS,
};
use crate::scene_edit_more::names_under;
use crate::scene_place::{
    apply, frame_of, list, local_of, rebase, split, transform_of, world_of, writes, Write,
    TRANSFORM,
};

pub(crate) const FOLDER: &str = "Folder"; // fixed: the engine component of a folder (GR-1)
pub(crate) const GROUP: &str = "Group"; // fixed: the engine component of a group (GR-1)
const NAME_TRIES: u32 = 10_000; // fixed: bounds the search for a free default name
const ROOT: &str = "the scene root"; // fixed: names the frame of a root in an error

/// What `scene.group.create` makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// One object made of its parts, with a pivot.
    Group,
    /// Organisation only: never moves its children.
    Folder,
}

impl Kind {
    /// `group` (the default) or `folder`.
    pub(crate) fn parse(word: Option<&str>) -> Result<Self> {
        match word {
            None | Some("group") => Ok(Self::Group),
            Some("folder") => Ok(Self::Folder),
            Some(other) => Err(refuse(format!("`kind` is group or folder, not `{other}`"))),
        }
    }

    fn component(self) -> &'static str {
        match self {
            Self::Group => GROUP,
            Self::Folder => FOLDER,
        }
    }
}

/// The arguments of `scene.group.create`.
pub(crate) struct NewGroup<'a> {
    pub(crate) ids: Vec<String>,
    pub(crate) kind: Kind,
    pub(crate) name: Option<&'a str>,
    pub(crate) id: Option<&'a str>,
    /// The parent of an empty group or folder (with ids, their shared parent).
    pub(crate) parent: Option<&'a str>,
    /// The pivot in world space (else the bottom centre of the parts' places).
    pub(crate) pivot: Option<[Real; 3]>,
}

/// What a group edit made.
pub(crate) struct Made {
    pub(crate) text: String,
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) parent: Option<String>,
}

fn has(row: &EntityRow, component: &str) -> bool {
    row.fields.iter().any(|(name, _)| name == component)
}

fn row_of<'a>(doc: &'a SceneDoc, id: &str) -> Result<&'a EntityRow> {
    Ok(&doc.entities()[position_of(doc, id)?])
}

/// `Group`, else `Group 2`, `Group 3`, ... : the first not taken among the siblings.
fn default_name(doc: &SceneDoc, word: &str, parent: Option<&str>) -> Result<String> {
    let used = names_under(doc, parent);
    if !used.contains(word) {
        return Ok(word.to_owned());
    }
    (2..NAME_TRIES)
        .map(|n| format!("{word} {n}"))
        .find(|name| !used.contains(name))
        .ok_or_else(|| refuse("no free name"))
}

/// The parts in tree order and their shared parent.
fn parts_of<'a>(doc: &'a SceneDoc, new: &NewGroup<'a>) -> Result<(Vec<usize>, Option<&'a str>)> {
    let mut at = Vec::new();
    for id in &new.ids {
        let k = position_of(doc, id)?;
        if at.contains(&k) {
            return Err(refuse(format!("`{id}` is named twice in `ids`")));
        }
        at.push(k);
    }
    at.sort_unstable();
    let Some(first) = at.first().map(|k| &doc.entities()[*k]) else {
        if let Some(parent) = new.parent {
            position_of(doc, parent)?;
        }
        return Ok((at, new.parent));
    };
    let parent = first.parent.as_deref();
    for k in &at {
        let row = &doc.entities()[*k];
        if row.parent.as_deref() != parent {
            return Err(err!(GROUP_ACROSS_PARENTS, id = row.id, first = first.id));
        }
    }
    if new.parent.is_some() && new.parent != parent {
        return Err(refuse(
            "`parent` names another parent than the one of the ids",
        ));
    }
    Ok((at, parent))
}

/// The world place of every entity in the subtrees of `parts`, as the corners of a box.
fn bounds(doc: &SceneDoc, parts: &[usize]) -> Result<Option<(Vec3, Vec3)>> {
    let mut lo = Vec3::splat(Real::INFINITY);
    let mut hi = Vec3::splat(Real::NEG_INFINITY);
    for k in parts {
        for id in doc.subtree(&doc.entities()[*k].id) {
            let at = world_of(&doc.index, id)?.w_axis.truncate();
            lo = lo.min(at);
            hi = hi.max(at);
        }
    }
    Ok((!parts.is_empty()).then_some((lo, hi)))
}

/// The local place of a new group's pivot under the frame `parent`.
fn pivot_place(doc: &SceneDoc, new: &NewGroup<'_>, parts: &[usize], frame: &Mat4) -> Result<Vec3> {
    let world = match (new.pivot, bounds(doc, parts)?) {
        (Some(given), _) => Vec3::from_array(given),
        (None, Some((lo, hi))) => Vec3::new(lo.x.midpoint(hi.x), lo.y, lo.z.midpoint(hi.z)),
        (None, None) => return Ok(Vec3::ZERO),
    };
    if !world.is_finite() {
        return Err(refuse("`pivot` is three finite numbers"));
    }
    // The inverse of the identity is exact, so a root's pivot is the world place itself.
    Ok(frame.inverse().transform_point3(world))
}

fn parent_relation_at(index: &Index, id: &str) -> Option<usize> {
    index
        .relations
        .iter()
        .position(|r| r.kind == PARENT && r.from == id)
}

fn relation_to(at: usize) -> Vec<Step> {
    vec![field(RELATIONS), Step::Index(at), field("to")]
}

/// Adds the relations at the end of the list (making the list when the scene has none).
fn add_relations(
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

/// Makes a Group or a Folder of the entities `new.ids` (one parent), at the place of the first
/// of them; returns the new text and the new entity.
pub(crate) fn create(doc: &SceneDoc, new: &NewGroup<'_>) -> Result<Made> {
    let (parts, parent) = parts_of(doc, new)?;
    let name = match new.name {
        Some(name) => {
            check_name(name)?;
            name.to_owned()
        }
        None => default_name(doc, new.kind.component(), parent)?,
    };
    let id = match new.id {
        Some(given) => {
            StableId::parse(given).map_err(refuse)?;
            if doc.entity(given).is_some() {
                return Err(refuse(format!("the identifier `{given}` is taken")));
            }
            given.to_owned()
        }
        None => fresh_id(doc, &name)?,
    };
    if new.kind == Kind::Folder && new.pivot.is_some() {
        return Err(refuse("a folder has no pivot"));
    }
    let pivot = match new.kind {
        Kind::Group => pivot_place(doc, new, &parts, &frame_of(&doc.index, parent)?)?,
        Kind::Folder => Vec3::ZERO,
    };
    let mut planned: Vec<Write> = Vec::new();
    let mut added = Vec::new();
    for k in &parts {
        let row = &doc.entities()[*k];
        let old = local_of(row)?;
        let moved = Transform {
            translation: old.translation - pivot,
            ..old
        };
        if pivot != Vec3::ZERO {
            planned.extend(writes(row, *k, &old, &moved));
        }
        match parent_relation_at(&doc.index, &row.id) {
            Some(r) => planned.push(Write::Replace(relation_to(r), text(&id))),
            None => added.push(parent_relation(&row.id, &id)),
        }
    }
    if let Some(parent) = parent {
        added.push(parent_relation(&id, parent));
    }
    let mut fields = vec![
        ("id".to_owned(), text(&id)),
        ("name".to_owned(), text(&name)),
    ];
    if pivot != Vec3::ZERO {
        let place = list(&pivot.to_array());
        fields.push((
            TRANSFORM.to_owned(),
            Value::Struct(vec![("position".to_owned(), place)]),
        ));
    }
    fields.push((new.kind.component().to_owned(), Value::Struct(Vec::new())));
    let editor = Editor::new(doc.path());
    let out = apply(doc.path(), doc.text(), planned)?;
    let out = add_relations(doc, &editor, &out, added)?;
    let row = Value::Struct(fields);
    let out = if doc.index.has_entities {
        let at = parts.first().copied().unwrap_or(doc.entities().len());
        editor.insert_element(&out, &[field(ENTITIES)], &Position::Index(at), &row)?
    } else {
        editor.insert_field(&out, &[], ENTITIES, &Value::List(vec![row]))?
    };
    Ok(Made {
        text: out,
        id,
        name,
        parent: parent.map(str::to_owned),
    })
}

/// The children of `id`, in file order (the sibling order).
fn children_of<'a>(doc: &'a SceneDoc, id: &str) -> Vec<(usize, &'a EntityRow)> {
    doc.entities()
        .iter()
        .enumerate()
        .filter(|(_, e)| e.parent.as_deref() == Some(id))
        .collect()
}

/// Removes the Group or Folder `id`: its children go to its parent at its place among the
/// siblings, keeping their world place; returns the new text and the children.
pub(crate) fn ungroup(doc: &SceneDoc, id: &str) -> Result<(String, Vec<String>)> {
    let at = position_of(doc, id)?;
    let group = &doc.entities()[at];
    if !has(group, GROUP) && !has(group, FOLDER) {
        return Err(err!(NOT_GROUPED, id = id));
    }
    let pivot = local_of(group)?;
    let parent = group.parent.as_deref();
    let label = parent.unwrap_or(ROOT);
    let simple = pivot.rotation == Quat::IDENTITY && pivot.scale == Vec3::ONE;
    let children = children_of(doc, id);
    let mut planned = Vec::new();
    let mut removed = BTreeSet::new();
    for (k, row) in &children {
        let old = local_of(row)?;
        let new = if simple {
            Transform {
                translation: pivot.translation + old.translation,
                ..old
            }
        } else {
            split(&(pivot.matrix() * old.matrix()), &row.id, label)?
        };
        planned.extend(writes(row, *k, &old, &new));
        if let Some(r) = parent_relation_at(&doc.index, &row.id) {
            match parent {
                Some(parent) => planned.push(Write::Replace(relation_to(r), text(parent))),
                None => {
                    removed.insert(r);
                }
            }
        }
    }
    for (r, relation) in doc.index.relations.iter().enumerate() {
        if relation.from == id || (relation.to == id && relation.kind != PARENT) {
            removed.insert(r);
        }
    }
    let out = apply(doc.path(), doc.text(), planned)?;
    let mut edits: Vec<ElementEdit> = removed
        .iter()
        .rev()
        .map(|r| ElementEdit::Remove {
            list: vec![field(RELATIONS)],
            index: *r,
        })
        .collect();
    edits.push(ElementEdit::Remove {
        list: vec![field(ENTITIES)],
        index: at,
    });
    let editor = Editor::new(doc.path());
    let mut out = editor.edit_elements(&out, &edits)?;
    // The children take the group's place, in their order.
    let mut order: Vec<&str> = doc
        .entities()
        .iter()
        .filter(|e| e.id != id)
        .map(|e| e.id.as_str())
        .collect();
    for (target, (_, row)) in (at..).zip(&children) {
        let from = order
            .iter()
            .position(|e| *e == row.id)
            .ok_or_else(|| refuse("a child left the list"))?;
        if from != target {
            out = editor.move_element(&out, &[field(ENTITIES)], from, target)?;
            let moved = order.remove(from);
            order.insert(target, moved);
        }
    }
    let ids = children.iter().map(|(_, r)| r.id.clone()).collect();
    Ok((out, ids))
}

/// Gives the Group `id` the local transform `place` (or the world place, when `world`), and
/// each child the local transform that keeps its world place.
pub(crate) fn pivot(doc: &SceneDoc, id: &str, place: &Value, world: bool) -> Result<String> {
    let at = position_of(doc, id)?;
    let group = &doc.entities()[at];
    if !has(group, GROUP) {
        return Err(err!(NOT_A_GROUP, id = id));
    }
    let given = transform_of(id, place)?;
    let parent = group.parent.as_deref();
    let new = if world {
        let frame = frame_of(&doc.index, parent)?;
        rebase(&given, &Mat4::IDENTITY, &frame, id, parent.unwrap_or(ROOT))?
    } else {
        given
    };
    let old = local_of(group)?;
    let mut planned = writes(group, at, &old, &new);
    let (from, to) = (old.matrix(), new.matrix());
    // A pivot that only moves: each part's position takes the way back in the group's frame, and
    // its rotation and scale keep their text (the matrices would round them).
    let only_moved = new.rotation == old.rotation && new.scale == old.scale;
    let back = old.rotation.inverse() * (old.translation - new.translation) / old.scale;
    for (k, row) in children_of(doc, id) {
        let local = local_of(row)?;
        let kept = if only_moved {
            Transform {
                translation: local.translation + back,
                ..local
            }
        } else {
            rebase(&local, &from, &to, &row.id, id)?
        };
        planned.extend(writes(row, k, &local, &kept));
    }
    apply(doc.path(), doc.text(), planned)
}

/// Moves `id` under `parent` (a root when `None`) and writes the local transform that keeps
/// its world place.
pub(crate) fn reparent_keep_world(
    doc: &SceneDoc,
    id: &str,
    parent: Option<&str>,
) -> Result<String> {
    check_reparent(doc, id, parent)?;
    let row = row_of(doc, id)?;
    let local = local_of(row)?;
    let from = frame_of(&doc.index, row.parent.as_deref())?;
    let to = frame_of(&doc.index, parent)?;
    let kept = rebase(&local, &from, &to, id, parent.unwrap_or(ROOT))?;
    let at = position_of(doc, id)?;
    let out = apply(doc.path(), doc.text(), writes(row, at, &local, &kept))?;
    reparent_in(doc, &out, id, parent)
}

/// The descendants of `id`, depth first, siblings in file order.
pub(crate) fn under<'a>(doc: &'a SceneDoc, id: &str) -> Result<Vec<&'a EntityRow>> {
    position_of(doc, id)?;
    let mut kids: BTreeMap<&str, Vec<&EntityRow>> = BTreeMap::new();
    for row in doc.entities() {
        if let Some(parent) = row.parent.as_deref() {
            kids.entry(parent).or_default().push(row);
        }
    }
    let below = |id: &str| kids.get(id).into_iter().flatten().rev().copied();
    let mut out = Vec::new();
    let mut stack: Vec<&EntityRow> = below(id).collect();
    while let Some(row) = stack.pop() {
        out.push(row);
        stack.extend(below(&row.id));
    }
    Ok(out)
}

/// The part of a transform that is not the identity, for an error.
fn moved_part(t: &Transform) -> &'static str {
    if t.translation != Vec3::ZERO {
        "a translation"
    } else if t.rotation != Quat::IDENTITY {
        "a rotation"
    } else {
        "a scale"
    }
}

/// Checks the grouping rules on the rows a write touched in `next` (the new text): `touched`
/// gives each entity and the first field of the path written. A Folder's transform stays the
/// identity (when its transform or its `Folder` is written); a Group's primary is empty or a
/// descendant (when its `Group` is written). A Group whose primary a reparent moved out can still
/// be moved: only a write of `Group` checks it.
///
/// # Errors
/// `ATL-PROJECT-0043`, `ATL-PROJECT-0042`; the reading error of `next`.
pub(crate) fn check_rows(doc: &SceneDoc, next: &str, touched: &[(&str, &str)]) -> Result<()> {
    let concerns = |id: &str, name: &str| match name {
        FOLDER | GROUP => true,
        TRANSFORM => doc.entity(id).is_some_and(|r| has(r, FOLDER)),
        _ => false,
    };
    if !touched.iter().any(|(id, name)| concerns(id, name)) {
        return Ok(());
    }
    let index = Index::parse(doc.path(), next, &doc.limits)?;
    for (id, name) in touched {
        let Some(row) = index.entities.iter().find(|e| e.id == *id) else {
            continue;
        };
        if *name != GROUP && has(row, FOLDER) {
            let local = local_of(row)?;
            if !atlas_scene::is_identity(&local) {
                return Err(err!(FOLDER_MOVED, id = id, what = moved_part(&local)));
            }
        }
        if *name == GROUP {
            let primary = row
                .fields
                .iter()
                .find(|(n, _)| n == GROUP)
                .and_then(|(_, group)| group.field("primary"));
            if let Some(Value::Str(primary)) = primary {
                let inside = index.subtree(id);
                if !primary.is_empty() && (primary == id || !inside.contains(&primary.as_str())) {
                    return Err(err!(PRIMARY_NOT_DESCENDANT, id = id, primary = primary));
                }
            }
        }
    }
    Ok(())
}
