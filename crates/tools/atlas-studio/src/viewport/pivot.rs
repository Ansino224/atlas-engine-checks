//! The pivot of a group (GR-4, scene-grouping 3.1 and 3.2): *Edit Pivot*, where the gizmo moves
//! and turns the pivot alone, *Pivot to Centre* and *Pivot to Primary*. All of them write
//! `scene.group.pivot`, one undo step that leaves every part where it is in the world.

use atlas_command::CommandSpec;
use atlas_math::{Mat4, Quat, Vec3};
use atlas_project::{EntityRow, SceneDoc};
use atlas_reflect::Value;

use super::bridge::{field, local_transform, parent_matrix, world_turn, TRANSFORM};
use crate::commands::{spec, PROJECT_OPEN};
use crate::project::{obj, text};
use crate::shared::Shared;

/// The gizmo of the selected group moves its pivot alone; again: the group.
pub const EDIT: &str = "studio.scene.edit_pivot"; // fixed: a command id
/// Puts the pivot at the centre of the group's bounds.
pub const CENTRE: &str = "studio.scene.pivot_centre"; // fixed: a command id
/// Puts the pivot where the group's primary part is, turned as it is.
pub const PRIMARY: &str = "studio.scene.pivot_primary"; // fixed: a command id

/// The commands of this file, which act on one selected group.
pub const ALL: [&str; 3] = [EDIT, CENTRE, PRIMARY]; // fixed: scene-grouping 3.1

/// A turn this near to the one the group has is the same one.
const SAME_TURN: f64 = 1e-12; // fixed: rounding, far below a turn made by hand

/// The commands of this file.
pub(super) fn specs() -> impl Iterator<Item = CommandSpec> {
    let summaries = [
        "Move the pivot of the selected group with the gizmo, its parts staying where they are",
        "Put the pivot of the selected group at its centre",
        "Put the pivot of the selected group at its primary part",
    ];
    ALL.into_iter().zip(summaries).map(|(id, summary)| {
        spec(id, summary)
            .title(&format!("cmd.{id}"))
            .category("scene")
            .when(PROJECT_OPEN)
    })
}

fn scene(shared: &Shared) -> Option<&SceneDoc> {
    shared.project.as_ref()?.scene()
}

/// The one selected entity, when it is a group.
fn group(shared: &Shared) -> Option<&EntityRow> {
    let [id] = shared.selection.ids() else {
        return None;
    };
    let row = scene(shared)?.entity(id)?;
    field(&row.fields, "Group").map(|_| row)
}

/// The primary part of the group `row`, when it names one.
fn primary(row: &EntityRow) -> Option<&str> {
    match field(&row.fields, "Group")?.field("primary") {
        Some(Value::Str(id)) if !id.is_empty() => Some(id),
        _ => None,
    }
}

/// Whether the command `id` of this file can act on the selection.
#[must_use]
pub fn offered(shared: &Shared, id: &str) -> bool {
    group(shared).is_some_and(|row| id != PRIMARY || primary(row).is_some())
}

/// The `transform` of the group `row` with `changes` (a part and its value) in place of what it
/// holds: what stays keeps its own text.
pub(super) fn transform_with(row: &EntityRow, changes: Vec<(&'static str, Value)>) -> Value {
    let mut parts = match field(&row.fields, TRANSFORM) {
        Some(Value::Struct(parts)) => parts.clone(),
        _ => Vec::new(),
    };
    for (name, value) in changes {
        match parts.iter_mut().find(|(n, _)| n == name) {
            Some((_, old)) => *old = value,
            None => parts.push((name.to_owned(), value)),
        }
    }
    Value::Struct(parts)
}

/// Gives the group `id` the transform `to`, its parts staying; a refusal is reported.
pub(super) fn write(shared: &mut Shared, id: &str, to: Value) {
    let args = obj(&[("id", text(id)), ("transform", to)]);
    let _ = shared.run("scene.group.pivot", args);
}

/// Puts the pivot of the selected group at the world point `at`, turned as the axes of the world
/// matrix `like`, when there is one; the scale stays.
fn put(shared: &mut Shared, at: Vec3, like: Option<Mat4>) {
    let Some((scene, row)) = scene(shared).zip(group(shared)) else {
        return;
    };
    let inverse = parent_matrix(scene, &row.id).inverse();
    let local = local_transform(field(&row.fields, TRANSFORM));
    let list = |v: &[f64]| Value::List(v.iter().map(|f| Value::Float(*f)).collect());
    let place = inverse.transform_point3(at);
    let mut changes = vec![("position", list(&place.to_array()))];
    if let Some(like) = like {
        // The scale the group keeps may mirror an axis: the turn is what is left of it.
        let sides = Mat4::from_scale(local.scale.signum());
        let turn = world_turn(&(inverse * like * sides), Quat::IDENTITY);
        if turn.dot(local.rotation).abs() < 1.0 - SAME_TURN {
            changes.push(("rotation", list(&turn.to_array())));
        }
    }
    let (id, to) = (row.id.clone(), transform_with(row, changes));
    write(shared, &id, to);
}

/// Runs the command `id`: `true` when it is of this file.
pub(super) fn on_command(shared: &mut Shared, id: &str) -> bool {
    if !ALL.contains(&id) {
        return false;
    }
    if !offered(shared, id) {
        return true;
    }
    let Some(row) = group(shared) else {
        return true;
    };
    match id {
        EDIT => {
            let of = row.id.clone();
            let on = shared.view.pivot_edit().is_none();
            shared.view.set_pivot_edit(on.then_some(of));
        }
        // Hidden parts count: the eye is of the person, the pivot of the scene.
        CENTRE => {
            if let Some(b) = shared.view.whole_bounds(&row.id) {
                put(shared, b.center(), None);
            }
        }
        _ => {
            let part = primary(row).zip(scene(shared));
            let like = part.and_then(|(part, scene)| {
                let local = local_transform(field(&scene.entity(part)?.fields, TRANSFORM));
                Some(parent_matrix(scene, part) * local.matrix())
            });
            if let Some(like) = like {
                put(shared, like.w_axis.truncate(), Some(like));
            }
        }
    }
    true
}
