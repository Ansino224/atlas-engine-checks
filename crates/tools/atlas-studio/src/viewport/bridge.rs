//! The scene-to-draw bridge: the entities of the open scene document as draw items of the
//! viewport, with no GPU. The items of one entity come from `atlas-scene-render` (the path the
//! runtime draws with): a `Look` is a cuboid or a sphere, a `Mesh` the model file it names (read
//! through a [`ModelSource`]), a model that cannot be shown a marker and a reported problem. An
//! entity with a transform and nothing to draw, itself or under it, is an icon here ([`SceneDraw::icons`]), so whatever
//! stands somewhere is visible and can be picked; one with no transform (a group, the scene's
//! `Environment`) stands nowhere and is picked in the hierarchy. World
//! matrices follow the `parent` relations as products of matrices in `f64` (a non-uniform
//! parent scale under a rotated child keeps its shear, as in the runtime). Items are kept per entity, ordered by entity id; a sync after an edit rebuilds
//! only the entities the change stream names (and their subtrees), the rest stay as they were.
//! A preview rebuilds one entity and its subtree from a changed copy of its row (a value being
//! dragged in the inspector), with nothing written. An entity the person hid with the
//! hierarchy's eye (and everything under it) gives no items: it is neither drawn nor picked. One
//! the person locked (and everything under it) is drawn and not picked.

use std::collections::{BTreeMap, BTreeSet};

use atlas_core::{err, AtlasError};
use atlas_math::{Mat3, Mat4, Quat, Transform, Vec3};
use atlas_project::{EntityRow, SceneDoc};
use atlas_reflect::Value;
use atlas_render::LocalLight;
use atlas_ui_host::{Input, Model, Watched};
use atlas_ui_style::StudioIcon;

pub use atlas_scene_render::{
    field, local_transform, ModelSource, Shape, ViewItem, ENVIRONMENT, LOOK, MARKER_COLOR,
    MARKER_SIZE, MESH, TRANSFORM,
};

use super::grouping::Groups;
use super::icons::{icon_of, shape_lines};
use super::overlay::OverlayLine;
use crate::errors::MODEL_LOAD;

/// The deepest parent chain followed; deeper (or a cycle) is placed as a root.
const MAX_DEPTH: usize = 256; // fixed: far deeper than any authored hierarchy

/// No models: every `Mesh` is a problem (a sync with no project folder).
#[derive(Clone, Copy, Debug, Default)]
pub struct NoModels;

impl ModelSource for NoModels {
    fn items(
        &mut self,
        entity: &str,
        mesh: &Value,
        _world: Mat4,
    ) -> atlas_core::Result<Vec<ViewItem>> {
        let path = match mesh.field("path") {
            Some(Value::Str(p)) => p.as_str(),
            _ => "",
        };
        Err(err!(
            MODEL_LOAD,
            entity = entity,
            path = path,
            reason = "no project folder is open"
        ))
    }
}

/// What a sync did.
#[derive(Debug, Default)]
pub struct SyncReport {
    /// Everything was read again (first sync, another scene, a reset log).
    pub full: bool,
    /// Entities whose items were built again.
    pub updated: usize,
    /// Entities whose items were dropped.
    pub removed: usize,
    /// Entities whose model could not be shown (each drawn as a marker), with the error.
    pub problems: Vec<(String, AtlasError)>,
}

/// The draw items of one scene.
#[derive(Clone, Debug, Default)]
pub struct SceneDraw {
    scene: Watched<String>,
    revision: Option<u64>,
    items: Watched<BTreeMap<String, Vec<ViewItem>>>,
    /// The icon and the place of each entity that stands somewhere and draws nothing.
    icons: Watched<BTreeMap<String, (StudioIcon, Vec3)>>,
    /// The shape of each light and camera, drawn while it is selected.
    shapes: Watched<BTreeMap<String, Vec<OverlayLine>>>,
    /// The entities the person hid with the hierarchy's eye, by scene path: an editor state of
    /// the person (studio-ux-v2 CG-3), kept across scenes and never written in one.
    hidden: Watched<BTreeMap<String, BTreeSet<String>>>,
    /// The entities not drawn now: the hidden ones of this scene and everything under them.
    unseen: Watched<BTreeSet<String>>,
    /// The entities the person locked in the hierarchy, by scene path, kept like `hidden`.
    locked: Watched<BTreeMap<String, BTreeSet<String>>>,
    /// The entities not picked now: the locked ones of this scene and everything under them.
    held: Watched<BTreeSet<String>>,
    /// The folders and groups of the scene.
    groups: Watched<Groups>,
    /// The entities something under them is drawn for: they need no icon.
    shown_by: Watched<BTreeSet<String>>,
    /// The entities whose files are still loading ([`ModelSource::ready`]).
    waiting: Watched<BTreeSet<String>>,
}

impl Model for SceneDraw {
    fn inputs(&self, each: &mut dyn FnMut(&dyn Input)) {
        let Self {
            scene,
            items,
            icons,
            shapes,
            hidden,
            unseen,
            locked,
            held,
            groups,
            shown_by,
            waiting,
            // Which changes are still to read.
            revision: _,
        } = self;
        let cells: [&dyn Input; 11] = [
            scene, items, icons, shapes, hidden, unseen, locked, held, groups, shown_by, waiting,
        ];
        for cell in cells {
            each(cell);
        }
    }
}

impl SceneDraw {
    /// Brings the items in line with `scene`; only the entities changed since the last sync
    /// (and everything under them) are built again.
    pub fn sync(&mut self, scene: &SceneDoc) -> SyncReport {
        self.sync_with(scene, &mut NoModels)
    }

    /// [`SceneDraw::sync`] with the models of `Mesh` components read through `models`.
    pub fn sync_with(&mut self, scene: &SceneDoc, models: &mut dyn ModelSource) -> SyncReport {
        let head = scene.revision();
        let same_scene = self.scene.as_str() == scene.path();
        let Some(seen) = self.revision.filter(|r| same_scene && *r <= head) else {
            return self.rebuild(scene, models);
        };
        if seen == head {
            return SyncReport::default();
        }
        let mut dirty: BTreeSet<&str> = BTreeSet::new();
        for e in scene.entities() {
            if scene.changed_in(&e.id) > seen {
                dirty.extend(scene.subtree(&e.id));
            }
        }
        let mut report = SyncReport::default();
        for id in scene.removed_since(seen) {
            if self.items.remove(id).is_some() {
                report.removed += 1;
            }
            self.icons.remove(id);
            self.shapes.remove(id);
            self.waiting.remove(id);
        }
        let rows = rows_by_id(scene);
        for id in dirty {
            if let Some(row) = rows.get(id) {
                self.place(row, world_matrix(&rows, row), models, &mut report.problems);
                report.updated += 1;
            }
        }
        self.revision = Some(head);
        self.mark(scene);
        report
    }

    fn rebuild(&mut self, scene: &SceneDoc, models: &mut dyn ModelSource) -> SyncReport {
        let rows = rows_by_id(scene);
        let mut problems = Vec::new();
        self.items.clear();
        self.icons.clear();
        self.shapes.clear();
        self.waiting.clear();
        for row in rows.values() {
            self.place(row, world_matrix(&rows, row), models, &mut problems);
        }
        self.scene.assign(scene.path().to_owned());
        self.revision = Some(scene.revision());
        self.mark(scene);
        SyncReport {
            full: true,
            updated: self.items.len(),
            removed: 0,
            problems,
        }
    }

    /// Finds the entities that are not shown and those shown by what is under them.
    fn mark(&mut self, scene: &SceneDoc) {
        self.unseen.assign(with_parts(scene, &self.hidden));
        self.held.assign(with_parts(scene, &self.locked));
        self.groups.assign(Groups::of(scene));
        self.mark_shown(scene);
    }

    fn mark_shown(&mut self, scene: &SceneDoc) {
        let mut shown_by = BTreeSet::new();
        for row in scene.entities() {
            let nothing = self.items.get(&row.id).is_none_or(Vec::is_empty);
            if nothing && !self.waiting.contains(&row.id) {
                continue;
            }
            let mut up = row.parent.as_deref();
            while let Some(p) = up.filter(|p| !shown_by.contains(*p)) {
                shown_by.insert(p.to_owned());
                up = scene.entity(p).and_then(|e| e.parent.as_deref());
            }
        }
        self.shown_by.assign(shown_by);
    }

    /// Builds the waiting entities whose files arrived, whole, with the files they had no need of
    /// asked for; the others stay as they are.
    pub fn arrived(&mut self, scene: &SceneDoc, models: &mut dyn ModelSource) -> SyncReport {
        let mut report = SyncReport::default();
        if self.waiting.is_empty() {
            return report;
        }
        let rows = rows_by_id(scene);
        for id in self.waiting.iter().cloned().collect::<Vec<_>>() {
            let Some(row) = rows.get(id.as_str()) else {
                self.waiting.remove(&id);
                continue;
            };
            if row_field(row, MESH).is_none_or(|mesh| models.ready(mesh)) {
                self.place(row, world_matrix(&rows, row), models, &mut report.problems);
                report.updated += 1;
            }
        }
        if report.updated > 0 {
            self.mark_shown(scene);
        }
        report
    }

    /// Builds the entities `ids` again from new versions of their files. One whose new version is
    /// not ready keeps the items it has until [`SceneDraw::arrived`] finds it is.
    pub fn renew(&mut self, scene: &SceneDoc, ids: &[String], models: &mut dyn ModelSource) {
        let rows = rows_by_id(scene);
        let mut problems = Vec::new();
        for id in ids {
            let Some(row) = rows.get(id.as_str()) else {
                continue;
            };
            if row_field(row, MESH).is_none_or(|mesh| models.ready(mesh)) {
                self.place(row, world_matrix(&rows, row), models, &mut problems);
            } else {
                self.waiting.insert(id.clone());
            }
        }
    }

    /// The entities whose files are still loading.
    #[must_use]
    pub fn waiting(&self) -> &BTreeSet<String> {
        &self.waiting
    }

    /// The library names the items use, the ones of hidden entities too.
    #[must_use]
    pub fn names(&self) -> BTreeSet<String> {
        let mut names = BTreeSet::new();
        for item in self.items.values().flatten() {
            if let Shape::Model { model, .. } = &item.shape {
                names.insert(model.clone());
            }
            names.extend(item.texture.clone());
            names.extend(item.material.clone());
        }
        names
    }

    /// Builds what is shown of one entity: its items as `atlas-scene-render` draws them, else its
    /// icon when it has a transform, and the shape of a light or a camera. While its files load it
    /// draws nothing and its icon is a spinner, which no error looks like.
    fn place(
        &mut self,
        row: &EntityRow,
        world: Mat4,
        models: &mut dyn ModelSource,
        problems: &mut Vec<(String, AtlasError)>,
    ) {
        let ready = row_field(row, MESH).is_none_or(|mesh| models.ready(mesh));
        let items = if ready {
            atlas_scene_render::entity_items(&row.id, &row.fields, world, models, problems)
        } else {
            Vec::new()
        };
        let at = world.w_axis.truncate();
        if !ready {
            self.waiting.insert(row.id.clone());
            self.icons.insert(row.id.clone(), (StudioIcon::Spinner, at));
        } else {
            self.waiting.remove(&row.id);
            if items.is_empty() && row_field(row, TRANSFORM).is_some() {
                let icon = icon_of(&row.fields);
                self.icons.insert(row.id.clone(), (icon, at));
            } else {
                self.icons.remove(&row.id);
            }
        }
        self.shapes.insert(row.id.clone(), shape_lines(row, &world));
        self.items.insert(row.id.clone(), items);
    }

    /// The icon and the place of `entity` when it draws nothing; none while it is hidden.
    #[must_use]
    pub fn icon(&self, entity: &str) -> Option<(StudioIcon, Vec3)> {
        self.icons
            .get(entity)
            .filter(|_| self.is_shown(entity) && !self.shown_by.contains(entity))
            .copied()
    }

    /// The shown entities that draw nothing, and nothing under them does, by id, each with its icon and its place.
    pub fn icons(&self) -> impl Iterator<Item = (&str, StudioIcon, Vec3)> {
        self.icons
            .iter()
            .filter(|(id, _)| !self.unseen.contains(*id) && !self.shown_by.contains(*id))
            .map(|(id, (icon, at))| (id.as_str(), *icon, *at))
    }

    /// The shape of a light or a camera as lines (empty for another entity).
    #[must_use]
    pub fn shape(&self, entity: &str) -> Option<&[OverlayLine]> {
        self.shapes.get(entity).map(Vec::as_slice)
    }

    /// Forgets the scene: the next sync reads it whole. What the person hid and locked stays.
    pub fn clear(&mut self) {
        *self = Self {
            hidden: std::mem::take(&mut self.hidden),
            locked: std::mem::take(&mut self.locked),
            ..Self::default()
        };
    }

    /// Every item shown, by entity id, then in the entity's own order (a hidden entity's items
    /// are left out: they are neither drawn nor picked).
    pub fn items(&self) -> impl Iterator<Item = &ViewItem> {
        self.items
            .iter()
            .filter(|(id, _)| !self.unseen.contains(*id))
            .flat_map(|(_, items)| items)
    }

    /// The items a pick can meet: those shown that are not locked.
    pub fn pickable(&self) -> impl Iterator<Item = &ViewItem> {
        self.items()
            .filter(|item| !self.held.contains(&item.entity))
    }

    /// Whether `entity` or something above it is locked: no pick in the view meets it.
    #[must_use]
    pub fn is_held(&self, entity: &str) -> bool {
        self.held.contains(entity)
    }

    /// The folders and groups of the scene.
    #[must_use]
    pub fn groups(&self) -> &Groups {
        &self.groups
    }

    /// The items of `entity`, and of everything under it when it is a group or a folder; none of
    /// a hidden one.
    pub fn with_under<'a>(&'a self, entity: &'a str) -> impl Iterator<Item = &'a ViewItem> {
        let parts = self.groups.parts(entity).into_iter();
        parts.flat_map(|part| self.of(part))
    }

    /// [`SceneDraw::with_under`], the hidden ones too.
    pub fn whole<'a>(&'a self, entity: &'a str) -> impl Iterator<Item = &'a ViewItem> {
        let parts = self.groups.parts(entity).into_iter();
        parts.filter_map(|part| self.items.get(part)).flatten()
    }

    /// The items of one entity; none while it is hidden.
    #[must_use]
    pub fn of(&self, entity: &str) -> &[ViewItem] {
        if self.unseen.contains(entity) {
            return &[];
        }
        self.items.get(entity).map_or(&[], Vec::as_slice)
    }

    /// The number of items.
    #[must_use]
    pub fn len(&self) -> usize {
        self.items.values().map(Vec::len).sum()
    }

    /// Whether there is nothing to show.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0 && self.icons.is_empty()
    }

    /// Builds the items of `changed` (a copy of a scene row with a value not yet written) and of
    /// everything under it, as if the scene held it.
    pub fn preview(&mut self, scene: &SceneDoc, changed: &EntityRow, models: &mut dyn ModelSource) {
        let mut rows = rows_by_id(scene);
        rows.insert(changed.id.as_str(), changed);
        self.rebuild_subtree(scene, &rows, &changed.id, models);
    }

    /// Builds the items of `entity` and everything under it from the scene again (the end of a
    /// preview).
    pub fn restore(&mut self, scene: &SceneDoc, entity: &str, models: &mut dyn ModelSource) {
        let rows = rows_by_id(scene);
        self.rebuild_subtree(scene, &rows, entity, models);
    }

    fn rebuild_subtree(
        &mut self,
        scene: &SceneDoc,
        rows: &BTreeMap<&str, &EntityRow>,
        entity: &str,
        models: &mut dyn ModelSource,
    ) {
        let mut problems = Vec::new();
        for id in scene.subtree(entity) {
            if let Some(row) = rows.get(id) {
                self.place(row, world_matrix(rows, row), models, &mut problems);
            }
        }
    }

    /// Replaces the items of an entity (a model placed by code, a test scene).
    pub fn set_entity(&mut self, entity: &str, items: Vec<ViewItem>) {
        self.items.insert(entity.to_owned(), items);
    }

    /// Whether the person hid `entity` of the current scene with its eye.
    #[must_use]
    pub fn is_hidden(&self, entity: &str) -> bool {
        self.hidden
            .get(self.scene.as_str())
            .is_some_and(|ids| ids.contains(entity))
    }

    /// Whether `entity` is drawn: not hidden, and under no hidden entity.
    #[must_use]
    pub fn is_shown(&self, entity: &str) -> bool {
        !self.unseen.contains(entity)
    }

    /// Hides `entity` of `scene` in the view, or shows it again; the scene is not touched.
    pub fn set_hidden(&mut self, scene: &SceneDoc, entity: &str, hidden: bool) {
        keep(&mut self.hidden, scene, entity, hidden);
        self.unseen.assign(with_parts(scene, &self.hidden));
    }

    /// Whether the person locked `entity` of the current scene.
    #[must_use]
    pub fn is_locked(&self, entity: &str) -> bool {
        let ids = self.locked.get(self.scene.as_str());
        ids.is_some_and(|ids| ids.contains(entity))
    }

    /// Locks `entity` of `scene` in the view, or frees it; the scene is not touched.
    pub fn set_locked(&mut self, scene: &SceneDoc, entity: &str, locked: bool) {
        keep(&mut self.locked, scene, entity, locked);
        self.held.assign(with_parts(scene, &self.locked));
    }

    /// Everything the person locked, by scene path (what the person's file saves).
    #[must_use]
    pub fn locked(&self) -> &BTreeMap<String, BTreeSet<String>> {
        &self.locked
    }

    /// Everything the person hid, by scene path (what the person's file saves).
    #[must_use]
    pub fn hidden(&self) -> &BTreeMap<String, BTreeSet<String>> {
        &self.hidden
    }

    /// Replaces what the person hid and locked (read from the person's files); it applies from
    /// the next full read of the scene ([`SceneDraw::clear`]).
    pub fn load_person(
        &mut self,
        hidden: BTreeMap<String, BTreeSet<String>>,
        locked: BTreeMap<String, BTreeSet<String>>,
    ) {
        self.hidden.assign(hidden);
        self.locked.assign(locked);
    }
}

/// Adds `entity` of `scene` to `sets`, or takes it out.
fn keep(sets: &mut BTreeMap<String, BTreeSet<String>>, scene: &SceneDoc, entity: &str, with: bool) {
    let ids = sets.entry(scene.path().to_owned()).or_default();
    if with {
        ids.insert(entity.to_owned());
    } else {
        ids.remove(entity);
    }
    if ids.is_empty() {
        sets.remove(scene.path());
    }
}

/// The entities of `scene` in `sets` and everything under them.
fn with_parts(scene: &SceneDoc, sets: &BTreeMap<String, BTreeSet<String>>) -> BTreeSet<String> {
    sets.get(scene.path())
        .into_iter()
        .flatten()
        .flat_map(|id| scene.subtree(id))
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
#[path = "hierarchy_eye_tests.rs"]
mod hierarchy_eye_tests;

fn rows_by_id(scene: &SceneDoc) -> BTreeMap<&str, &EntityRow> {
    scene
        .entities()
        .iter()
        .map(|e| (e.id.as_str(), e))
        .collect()
}

fn row_field<'a>(row: &'a EntityRow, name: &str) -> Option<&'a Value> {
    field(&row.fields, name)
}

/// `parent` then `child`: the child's frame placed in the parent's, as translation, rotation and
/// scale (the frames the gizmo edits in). Exact for uniform scale and for scale along the
/// child's axes; a non-uniform parent scale under a rotated child loses its shear here (the
/// draw items take the matrix product, which keeps it).
#[must_use]
pub fn compose(parent: &Transform, child: &Transform) -> Transform {
    Transform {
        translation: parent.transform_point(child.translation),
        rotation: parent.rotation * child.rotation,
        scale: parent.scale * child.scale,
    }
}

/// The world transform of the parent of `id` (the identity for a root) and the local transform
/// of `id`; none when the scene has no such entity or it stands nowhere (the scene's
/// environment), so it takes no gizmo.
#[must_use]
pub fn frames(scene: &SceneDoc, id: &str) -> Option<(Transform, Transform)> {
    let rows = rows_by_id(scene);
    let row = rows.get(id).filter(|row| is_placed(row))?;
    let parent = row
        .parent
        .as_deref()
        .and_then(|p| rows.get(p))
        .map_or_else(Transform::default, |p| world_transform(&rows, p));
    Some((parent, local_transform(row_field(row, TRANSFORM))))
}

/// The world matrix of the frame `id` stands in (the identity for a root): exact for every chain
/// of parents, where [`frames`] loses the shear of an uneven scale over a turn.
#[must_use]
pub fn parent_matrix(scene: &SceneDoc, id: &str) -> Mat4 {
    let mut world = Mat4::IDENTITY;
    let mut at = scene.entity(id);
    for _ in 0..MAX_DEPTH {
        let up = at.and_then(|row| row.parent.as_deref());
        let Some(row) = up.and_then(|up| scene.entity(up)) else {
            break;
        };
        world = local_transform(row_field(row, TRANSFORM)).matrix() * world;
        at = Some(row);
    }
    world
}

/// How an entity turned by `turn` in the frame `parent` is turned in the world: its x axis, and
/// its y axis as near as a right angle to it allows (an uneven scale bends them, a mirror turns
/// the z axis around).
#[must_use]
pub fn world_turn(parent: &Mat4, turn: Quat) -> Quat {
    let axis = |v: Vec3| parent.transform_vector3(turn * v);
    let x = axis(Vec3::X).normalize_or(Vec3::X);
    let y = axis(Vec3::Y);
    let y = (y - x * y.dot(x)).normalize_or(x.any_orthonormal_vector());
    Quat::from_mat3(&Mat3::from_cols(x, y, x.cross(y))).normalize()
}

/// Whether the entity has a `transform` field.
#[must_use]
pub fn has_transform(scene: &SceneDoc, id: &str) -> bool {
    scene
        .entity(id)
        .is_some_and(|row| row_field(row, TRANSFORM).is_some())
}

fn world_transform(rows: &BTreeMap<&str, &EntityRow>, row: &EntityRow) -> Transform {
    chain(rows, row)
        .iter()
        .rev()
        .fold(Transform::default(), |world, local| compose(&world, local))
}

/// The chain of local transforms from `row` up to its root (`row` first).
fn chain<'a>(rows: &BTreeMap<&str, &'a EntityRow>, row: &'a EntityRow) -> Vec<Transform> {
    let mut chain = vec![local_transform(row_field(row, TRANSFORM))];
    let mut seen: BTreeSet<&str> = BTreeSet::from([row.id.as_str()]);
    let mut parent = row.parent.as_deref();
    while let Some(p) = parent {
        let Some(up) = rows.get(p) else { break };
        if chain.len() >= MAX_DEPTH || !seen.insert(up.id.as_str()) {
            break;
        }
        chain.push(local_transform(row_field(up, TRANSFORM)));
        parent = up.parent.as_deref();
    }
    chain
}

/// The world matrix of `row`: the product of the local matrices from the root down, in `f64`
/// (the runtime's transform propagation computes the same product).
fn world_matrix(rows: &BTreeMap<&str, &EntityRow>, row: &EntityRow) -> Mat4 {
    chain(rows, row)
        .iter()
        .rev()
        .fold(Mat4::IDENTITY, |world, local| world * local.matrix())
}

/// The point and spot lights of the scene's `Light` entities at their world matrices, in entity
/// id order (`atlas-scene-render`, the path the runtime draws with). A light that does not fit
/// is a problem of its entity and is not drawn.
pub fn scene_lights(scene: &SceneDoc, problems: &mut Vec<(String, AtlasError)>) -> Vec<LocalLight> {
    lights_of(&rows_by_id(scene), problems)
}

/// [`scene_lights`] with the row `changed` in place of the scene's row of the same id.
pub fn preview_lights(
    scene: &SceneDoc,
    changed: &EntityRow,
    problems: &mut Vec<(String, AtlasError)>,
) -> Vec<LocalLight> {
    let mut rows = rows_by_id(scene);
    rows.insert(changed.id.as_str(), changed);
    lights_of(&rows, problems)
}

/// The row `id` of `scene` with `value` at `path`: `Component.field` sets one field of a struct
/// field (made when missing), a single name the whole field. None when there is no such row.
#[must_use]
pub fn changed_row(scene: &SceneDoc, id: &str, path: &str, value: &Value) -> Option<EntityRow> {
    let mut row = scene.entity(id)?.clone();
    let (top, inner) = match path.split_once('.') {
        Some((top, inner)) => (top, Some(inner)),
        None => (path, None),
    };
    let new = match (inner, row.fields.iter().find(|(k, _)| k == top)) {
        (None, _) => value.clone(),
        (Some(inner), Some((_, Value::Struct(fields)))) => {
            let mut fields = fields.clone();
            match fields.iter_mut().find(|(k, _)| k == inner) {
                Some((_, v)) => *v = value.clone(),
                None => fields.push((inner.to_owned(), value.clone())),
            }
            Value::Struct(fields)
        }
        (Some(inner), _) => Value::Struct(vec![(inner.to_owned(), value.clone())]),
    };
    match row.fields.iter_mut().find(|(k, _)| k == top) {
        Some((_, v)) => *v = new,
        None => row.fields.push((top.to_owned(), new)),
    }
    Some(row)
}

fn lights_of(
    rows: &BTreeMap<&str, &EntityRow>,
    problems: &mut Vec<(String, AtlasError)>,
) -> Vec<LocalLight> {
    rows.values()
        .filter_map(|row| {
            let world = world_matrix(rows, row);
            match atlas_scene_render::entity_light(&row.id, &row.fields, &world)? {
                Ok(light) => Some(light),
                Err(error) => {
                    problems.push((row.id.clone(), error));
                    None
                }
            }
        })
        .collect()
}

/// Whether the entity stands somewhere in the world. The scene's `Environment` with no
/// transform is the sky and the light of the whole scene: it gets no icon
/// and no gizmo (it is picked in the hierarchy).
fn is_placed(row: &EntityRow) -> bool {
    row_field(row, TRANSFORM).is_some() || row_field(row, ENVIRONMENT).is_none()
}
