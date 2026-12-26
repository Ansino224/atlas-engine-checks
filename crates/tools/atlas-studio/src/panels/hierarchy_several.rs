//! What the hierarchy does with several entities at once (package SA-11): delete, duplicate and
//! reparent as one undo step over the topmost selected entities, the clipboard of entities
//! (`scene.entity.copy` and `scene.entity.paste` text) and *Select All*.

use std::collections::BTreeSet;

use atlas_command::{CommandSpec, Step};
use atlas_math::Transform;
use atlas_project::SceneDoc;
use atlas_reflect::Value;

use super::super::hierarchy_drop::Drop;
use super::{Hierarchy, LIST};
use crate::commands::{spec, PROJECT_OPEN};
use crate::panel::{arg_text, PanelCx, Shared};
use crate::project::{obj, text};

/// Puts the selected entities on the clipboard and deletes them.
pub const CUT: &str = "hierarchy.cut";
/// Selects every entity of the scene, or the rows the filter shows.
pub const SELECT_ALL: &str = "hierarchy.select_all";
/// Puts the selected entities on the clipboard (the project command, over the selection).
pub const COPY: &str = "scene.entity.copy";
/// Puts the clipboard's entities beside the selection (`{text}`; the shell gives the clipboard's
/// text when the call has none).
pub const PASTE: &str = "scene.entity.paste";
/// Adds a model file under the row at a point, or as a root off the rows (`{path, at}`: window
/// pixels).
pub const DROP_MODEL: &str = "hierarchy.drop";
/// The project commands the hierarchy runs over the whole selection.
pub const DELETE: &str = "scene.entity.delete";
/// See [`DELETE`].
pub const DUPLICATE: &str = "scene.entity.duplicate";

/// Whether the key of `id` acts only while the hierarchy or the view has the focus.
#[must_use]
pub fn is_entity_key(id: &str) -> bool {
    [CUT, COPY, PASTE, SELECT_ALL].contains(&id)
}

/// When the entity clipboard keys act: a text field takes them first, and another panel's are
/// not the hierarchy's.
pub const ENTITY_KEYS_WHEN: &str =
    "panel.focused == 'atlas.hierarchy' || panel.focused == 'atlas.viewport'"; // fixed: the two panels that show entities

/// Whether the key of `id` edits the selected entities and acts only while no other panel has
/// the focus ([`SELECTION_KEYS_WHEN`]): the console's `Ctrl+D` or `Delete` is not the scene's.
#[must_use]
pub fn is_selection_key(id: &str) -> bool {
    [DUPLICATE, DELETE, "scene.entity.rename"].contains(&id)
        || super::group::OVER_SELECTION.contains(&id)
}

/// When the keys that edit the selection act: in the panels that show entities, or with no panel
/// focused (a selection made from the palette).
pub const SELECTION_KEYS_WHEN: &str =
    "!panel.focused || panel.focused == 'atlas.hierarchy' || panel.focused == 'atlas.viewport'"; // fixed: the two panels that show entities, or none

/// The commands of this file that are the Studio's own.
pub(super) fn specs() -> [CommandSpec; 3] {
    [
        spec(CUT, "Copy the selected entities and delete them")
            .title("cmd.hierarchy.cut")
            .shortcut("Ctrl+X")
            .category("scene")
            .when(PROJECT_OPEN),
        spec(
            SELECT_ALL,
            "Select every entity, or the rows the filter shows",
        )
        .title("cmd.hierarchy.select_all")
        .shortcut("Ctrl+A")
        .category("scene")
        .when(PROJECT_OPEN),
        spec(
            DROP_MODEL,
            "Add a model file under the row at a point (path, at)",
        )
        .title("cmd.hierarchy.drop")
        .category("scene")
        .when(PROJECT_OPEN),
    ]
}

/// The entities `ids` with none of the others above them, in file order.
#[must_use]
pub fn tops(scene: &SceneDoc, ids: &[String]) -> Vec<String> {
    let set: BTreeSet<&str> = ids.iter().map(String::as_str).collect();
    let mut under: BTreeSet<&str> = BTreeSet::new();
    // Each round marks the children of what is marked: as many rounds as the tree is deep.
    let mut grew = true;
    while grew {
        grew = false;
        for e in scene.entities() {
            let below = e
                .parent
                .as_deref()
                .is_some_and(|p| set.contains(p) || under.contains(p));
            grew |= below && under.insert(&e.id);
        }
    }
    let top = |id: &str| set.contains(id) && !under.contains(id);
    scene
        .entities()
        .iter()
        .map(|e| &e.id)
        .filter(|id| top(id))
        .cloned()
        .collect()
}

/// The topmost selected entities.
pub(crate) fn selected(shared: &Shared) -> Vec<String> {
    let scene = shared.project.as_ref().and_then(|p| p.scene());
    scene.map_or_else(Vec::new, |s| tops(s, shared.selection.ids()))
}

/// Selects exactly `ids`, the last of them the primary one, whose row the hierarchy shows.
pub fn select(shared: &mut Shared, ids: &[String]) {
    shared.selection.clear();
    for id in ids {
        shared.selection.add(id);
    }
    if let Some(last) = ids.last() {
        shared.reveal(last);
    }
}

/// The ids of every entity of the open scene.
#[must_use]
pub fn entity_ids(shared: &Shared) -> BTreeSet<String> {
    let scene = shared.project.as_ref().and_then(|p| p.scene());
    scene.map_or_else(BTreeSet::new, |s| {
        s.entities().iter().map(|e| e.id.clone()).collect()
    })
}

/// After an undo: selects what it brought back (the topmost entities that are not in `before`),
/// when it brought some.
pub fn select_restored(shared: &mut Shared, before: &BTreeSet<String>) {
    let back: Vec<String> = entity_ids(shared).difference(before).cloned().collect();
    let scene = shared.project.as_ref().and_then(|p| p.scene());
    let back = scene.map_or_else(Vec::new, |s| tops(s, &back));
    if !back.is_empty() {
        select(shared, &back);
    }
}

/// The texts of the list `name` of a result.
pub(super) fn texts(value: &Value, name: &str) -> Vec<String> {
    match value.field(name) {
        Some(Value::List(items)) => items
            .iter()
            .filter_map(|i| match i {
                Value::Str(s) => Some(s.clone()),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// The arguments `{ids}` of a command over several entities.
fn ids_args(ids: &[String]) -> Value {
    obj(&[("ids", Value::List(ids.iter().map(|i| text(i)).collect()))])
}

/// Runs `command` on each of `ids` as one undo step, with `more` arguments; the results, or
/// `None` when it was refused (reported).
pub(crate) fn run_each(
    shared: &mut Shared,
    command: &str,
    ids: &[String],
    more: &[(&str, Value)],
) -> Option<Vec<Value>> {
    let steps: Vec<Step> = ids
        .iter()
        .map(|id| {
            let mut args = vec![("id", text(id))];
            args.extend(more.iter().cloned());
            Step::new(command, obj(&args))
        })
        .collect();
    shared.run_batch(&steps).ok()
}

impl Hierarchy {
    /// The commands over the whole selection: `true` when it took the call.
    pub(super) fn several(&mut self, cx: &mut PanelCx<'_>, id: &str, args: &Value) -> bool {
        match id {
            DELETE | DUPLICATE => {
                let ids = selected(cx.shared);
                if ids.is_empty() {
                    return false;
                }
                if id == DELETE {
                    run_each(cx.shared, DELETE, &ids, &[]);
                } else if let Ok(done) = cx.shared.run(DUPLICATE, ids_args(&ids)) {
                    // One copy of all of them, so the links among them name the copies.
                    select(cx.shared, &texts(&done, "roots"));
                }
            }
            COPY => {
                Self::copy(cx);
            }
            // A handle being dragged has `X` for its axis.
            CUT if cx.shared.view.hud().is_none() => {
                if let Some(ids) = Self::copy(cx) {
                    run_each(cx.shared, DELETE, &ids, &[]);
                }
            }
            PASTE if cx.shared.view.hud().is_none() => Self::paste(cx.shared, args),
            CUT | PASTE => {}
            SELECT_ALL => self.select_all(cx.shared),
            DROP_MODEL => self.drop_model(cx, args),
            _ => return false,
        }
        true
    }

    /// Puts the topmost selected entities on the clipboard; which, when there are some.
    fn copy(cx: &mut PanelCx<'_>) -> Option<Vec<String>> {
        let ids = selected(cx.shared);
        if ids.is_empty() {
            return None;
        }
        let done = cx.shared.run(COPY, ids_args(&ids)).ok()?;
        cx.copy = Some(arg_text(&done, "text")?);
        Some(ids)
    }

    /// Pastes the text of `args` beside the primary selected entity, as one undo step; the
    /// pasted entities are selected.
    fn paste(shared: &mut Shared, args: &Value) {
        let pasted = arg_text(args, "text").unwrap_or_default();
        let mut run = vec![("text", text(&pasted))];
        if let Some(id) = shared.selection.primary() {
            run.push(("beside", text(id)));
        }
        if let Ok(done) = shared.run(PASTE, obj(&run)) {
            select(shared, &texts(&done, "roots"));
        }
    }

    /// A model file dropped on the panel: under the row there, between two rows at that place, else
    /// where a new entity goes; it stands where the view looks.
    fn drop_model(&mut self, cx: &mut PanelCx<'_>, args: &Value) {
        let Some((path, at)) = crate::viewport::place::dropped(args) else {
            return;
        };
        let stands = Transform {
            translation: cx.shared.view.camera().target,
            ..Transform::default()
        };
        let list = cx
            .node
            .and_then(|n| crate::panel::path_from(cx.tree, n, &[LIST.to_owned()]));
        let at = at.map(|v| v as f32);
        let drop = list.and_then(|list| self.drop_at(cx.shared, cx.tree, list, at, &[]));
        let (parent, index) = match drop {
            Some(Err(refusal)) => return refusal.say(cx.shared, cx.time_ms),
            Some(Ok(Drop::Onto(id))) => (Some(id), None),
            Some(Ok(drop)) => match self.place_of(cx.shared, &drop) {
                Some((parent, index)) => (parent, Some(index)),
                None => return,
            },
            None => (None, None),
        };
        if let Some(parent) = &parent {
            self.expand(parent);
        }
        crate::panels::add::model(cx.shared, &path, stands, parent.as_deref(), index);
    }

    /// Selects every entity, or the rows the filter shows; the primary one stays.
    fn select_all(&self, shared: &mut Shared) {
        let ids: Vec<String> = if self.filtering() {
            self.rows.ids().map(str::to_owned).collect()
        } else {
            let scene = shared.project.as_ref().and_then(|p| p.scene());
            scene.map_or_else(Vec::new, |s| {
                s.entities().iter().map(|e| e.id.clone()).collect()
            })
        };
        let primary = shared.selection.primary().map(str::to_owned);
        shared.selection.clear();
        for id in &ids {
            shared.selection.add(id);
        }
        if let Some(p) = primary.filter(|p| ids.contains(p)) {
            shared.selection.add(&p);
        }
    }
}
