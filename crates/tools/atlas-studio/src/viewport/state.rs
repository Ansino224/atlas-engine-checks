//! The viewport's part of the document model: the draw items of the open scene, the meshes,
//! the camera, the selection it outlines, and a generation that moves only when something the
//! picture shows changed (the dirty flag of the 3D pass).

use atlas_core::AtlasError;
use atlas_math::{Aabb, Mat4, Quat, Transform, Vec3};
use atlas_project::SceneDoc;

use atlas_render::LocalLight;
use atlas_scene_render::Shading;
use atlas_ui_host::Watched;

use super::bridge::{
    changed_row, frames, parent_matrix, preview_lights, scene_lights, world_turn, SceneDraw,
};
use super::camera::ViewportCamera;
use super::environment::{preview, view_shading};
use super::gizmo::{GizmoState, Handle, Hud, PivotMode, Space, Tool};
use super::loader::{ModelLoader, Models};
use super::meshes::MeshLibrary;
use super::navigate::Navigator;
use super::pick::bounds_of;
use super::snap::Snap;

#[path = "state_model.rs"]
mod model;
pub use model::ViewLook;

/// What the last 3D pass drew: the generation and the target size in physical pixels.
pub type Drawn = (u64, u32, u32);

/// What the gizmo's pivot and turn were computed for: the scene revision, the selection, the
/// tool, the space, the pivot mode and whether the pivot of a group is edited.
type PivotKey = (u64, Vec<String>, Tool, Space, PivotMode, bool);

/// Whether a pass is needed: the generation or the size moved since `drawn`, and the size is
/// not empty.
#[must_use]
pub fn needs_draw(drawn: Option<Drawn>, generation: u64, size: (u32, u32)) -> bool {
    size.0 > 0 && size.1 > 0 && drawn != Some((generation, size.0, size.1))
}

/// The smallest radius the first view frames, metres.
const MIN_FRAME_RADIUS: f64 = 3.0; // fixed: a few small entities are seen from a room-sized distance

/// `bounds`, grown around its centre until half its diagonal is at least `MIN_FRAME_RADIUS`, so a
/// scene of tiny things is not framed from a hand's width.
fn padded(bounds: Aabb) -> Aabb {
    let least = Vec3::splat(MIN_FRAME_RADIUS * 0.577_350_269_189_625_8); // fixed: one over the root of three
    let half = bounds.half_extents().max(least);
    let c = bounds.center();
    Aabb::new(c - half, c + half)
}

/// How many times the middle entity's longest side an entity's must be to count as outsize.
const OUTSIZE: f64 = 4.0; // fixed: a floor, a wall or a sky round things a person places

/// The boxes of `all` that are the scene's content: those whose longest side is at most
/// [`OUTSIZE`] times the median one (the lower of the two middle ones). The median is of the
/// content itself, so a single entity, or many large ones, is never outsize.
fn content(all: &[Aabb]) -> Option<Aabb> {
    let side = |b: &Aabb| 2.0 * b.half_extents().max_element();
    let mut sides: Vec<f64> = all.iter().map(side).collect();
    sides.sort_by(f64::total_cmp);
    let median = *sides.get(sides.len().saturating_sub(1) / 2)?;
    all.iter()
        .filter(|b| side(b) <= OUTSIZE * median)
        .copied()
        .reduce(|a, b| a.union(&b))
}

/// Half the side of the box an icon is framed as, metres.
const ICON_HALF: f64 = 0.5; // fixed: an icon has no size in the world, a metre is a close look

/// The box an icon at `at` is framed as.
fn icon_box(at: Vec3) -> Aabb {
    Aabb::new(at - Vec3::splat(ICON_HALF), at + Vec3::splat(ICON_HALF))
}

/// The viewport model. What an interface may read is in cells, so a declaration root that reads
/// one is declared again when it changes; a cell changes only when its value does.
#[derive(Clone, Debug, Default)]
pub struct ViewState {
    /// The draw items of the open scene.
    pub draw: SceneDraw,
    /// The meshes and textures.
    pub meshes: Watched<MeshLibrary>,
    /// Reads the model files the scene names, cached by content hash.
    pub loader: ModelLoader,
    camera: Watched<ViewportCamera>,
    /// What the interface shows of the camera.
    look: Watched<ViewLook>,
    nav: Watched<Navigator>,
    gizmo: Watched<GizmoState>,
    /// The tool, the space and the pivot of [`ViewState::gizmo`]: what the bar shows of it, which
    /// the moves of a drag do not change.
    strip: Watched<(Tool, Space, PivotMode)>,
    snap: Watched<Snap>,
    hud: Watched<Option<Hud>>,
    selected: Watched<Vec<String>>,
    /// The selected entity the inspector shows (outlined as the primary one).
    primary: Watched<Option<String>>,
    /// The entity under the pointer, in the hierarchy or the view (studio-ux-v2 5.1).
    hovered: Watched<Option<String>>,
    /// The group whose parts a click picks ([`super::grouping::Groups::entered`]).
    entered: Watched<Option<String>>,
    /// The group whose pivot alone the gizmo moves (*Edit Pivot*).
    pivot_edit: Watched<Option<String>>,
    /// The linear colour of the entered group's box (`border_strong` of the theme).
    edge: Watched<[f32; 4]>,
    generation: u64,
    framed: bool,
    /// The entity with the scene's `Environment` and the settings drawn (`None`: the preview).
    environment: Watched<Option<(Option<String>, Shading)>>,
    /// The project's `render.*` settings: the sun's cascades of the shading drawn.
    project_render: Watched<atlas_project::ProjectRender>,
    /// The point and spot lights of the scene's `Light` entities.
    lights: Watched<Vec<LocalLight>>,
    /// What the gizmo pivot and turn were computed for (they are recomputed only when one part
    /// moves: finding them walks the scene, audit AP-01).
    pivot_of: Option<PivotKey>,
    /// Decoded pixels were released after an upload ([`ViewState::release_pixels`]).
    released: bool,
    /// The entities drawn from a value not yet written ([`ViewState::preview`]).
    previewed: Vec<String>,
}

impl ViewState {
    /// Moves when anything the picture shows changed.
    #[must_use]
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Drops the decoded pixels of these textures (they are on the GPU of the renderer that
    /// uploaded them; L-scene-render-06).
    pub fn release_pixels(&mut self, names: &[String]) {
        for name in names {
            // The pixels are on the GPU: no size and no picture changes.
            let gone = self.meshes.change_if(|m| m.release_pixels(name), |_| false);
            self.released |= gone;
        }
    }

    /// Reads the files of the `Mesh` components of `scene` again, so the textures whose pixels
    /// were released have them back for a new renderer (a lost device); the problems by
    /// entity. Nothing is read when no pixels were released.
    pub fn restore_pixels(&mut self, scene: &SceneDoc) -> Vec<(String, AtlasError)> {
        let mut problems = Vec::new();
        if !std::mem::take(&mut self.released) {
            return problems;
        }
        let mut paths: std::collections::BTreeMap<&str, &str> = std::collections::BTreeMap::new();
        for e in scene.entities() {
            let Some(mesh) = atlas_scene_render::field(&e.fields, atlas_scene_render::MESH) else {
                continue;
            };
            for (path, _) in atlas_scene_render::mesh_files(mesh) {
                paths.entry(path).or_insert(e.id.as_str());
            }
        }
        for (path, entity) in paths {
            if let Err(e) = self.loader.restore(&mut self.meshes, path) {
                problems.push((
                    entity.to_owned(),
                    super::loader::model_load(entity, path, &e),
                ));
            }
        }
        problems
    }

    /// Marks the picture as changed.
    pub fn touch(&mut self) {
        self.generation += 1;
    }

    /// The camera.
    #[must_use]
    pub fn camera(&self) -> &ViewportCamera {
        &self.camera
    }

    /// The transform gizmo: tool, hovered and dragged handle, pivot.
    #[must_use]
    pub fn gizmo(&self) -> &GizmoState {
        &self.gizmo
    }

    /// The tool, the space and the pivot the gizmo has (what a bar of them reads, so it does not
    /// follow the moves of a drag).
    #[must_use]
    pub fn strip(&self) -> (Tool, Space, PivotMode) {
        *self.strip
    }

    /// Changes the gizmo; the picture is marked only if it changed.
    pub fn gizmo_op(&mut self, change: impl FnOnce(&mut GizmoState)) {
        let before = *self.gizmo;
        let mut gizmo = before;
        change(&mut gizmo);
        if gizmo != before {
            self.gizmo.assign(gizmo);
            let strip = (gizmo.tool, gizmo.space, gizmo.pivot_mode);
            self.strip.assign(strip);
            self.touch();
        }
    }

    /// Shows another tool.
    pub fn set_tool(&mut self, tool: Tool) {
        self.gizmo_op(|g| g.tool = tool);
    }

    /// Switches the gizmo between global and local axes.
    pub fn toggle_space(&mut self) {
        self.gizmo_op(|g| g.space = g.space.other());
    }

    /// Switches the gizmo between the pivot and the centre of the selection.
    pub fn toggle_pivot_mode(&mut self) {
        self.gizmo_op(|g| g.pivot_mode = g.pivot_mode.other());
    }

    /// The handle under the pointer.
    pub fn set_hover(&mut self, hover: Option<Handle>) {
        self.gizmo_op(|g| g.hover = hover);
    }

    /// Whether drags snap, and the steps.
    #[must_use]
    pub fn snap(&self) -> Snap {
        *self.snap
    }

    /// Replaces the snap state (the picture does not change; the tool strip shows it).
    pub fn set_snap(&mut self, snap: Snap) {
        self.snap.assign(snap);
    }

    /// The label shown at the pointer while a handle is dragged.
    #[must_use]
    pub fn hud(&self) -> Option<&Hud> {
        self.hud.as_ref()
    }

    /// Shows or clears the drag label (the 3D picture is not redrawn: the interface shows it).
    pub fn set_hud(&mut self, hud: Option<Hud>) {
        self.hud.assign(hud);
    }

    /// Changes the camera; the picture is marked only if it moved.
    pub fn camera_op(&mut self, change: impl FnOnce(&mut ViewportCamera)) {
        let before = *self.camera;
        let mut next = self.nav.shown(&before);
        change(&mut next);
        if next != self.nav.shown(&before) {
            self.put_camera(next);
            self.nav_op(Navigator::end_ease);
            self.touch();
        }
    }

    /// The camera as the picture shows it: on its way to [`ViewState::camera`] for a moment after
    /// framing.
    #[must_use]
    pub fn shown_camera(&self) -> ViewportCamera {
        self.nav.shown(&self.camera)
    }

    /// Framing on its way ends where the picture is: a press grabs what is seen.
    pub fn land(&mut self) {
        self.put_camera(self.shown_camera());
        self.nav_op(Navigator::end_ease);
    }

    /// The movement of the camera: the fly and its keys.
    #[must_use]
    pub fn nav(&self) -> &Navigator {
        &self.nav
    }

    /// Changes the movement of the camera (gives it keys).
    pub fn nav_op<R>(&mut self, change: impl FnOnce(&mut Navigator) -> R) -> R {
        let mut nav = Navigator::clone(&self.nav);
        let result = change(&mut nav);
        self.nav.assign(nav);
        result
    }

    /// Looking around starts: the keys fly at the speed of the scene's content.
    pub fn start_look(&mut self) {
        let content = self.content_bounds();
        self.nav_op(|n| n.look(content.as_ref()));
    }

    /// Looks around by a drag of `dx`, `dy` pixels.
    pub fn look_by(&mut self, dx: f64, dy: f64) {
        self.camera_op(|c| c.look(dx, dy));
    }

    /// Looks at `bounds`; the picture moves there over a moment ([`ViewState::shown_camera`]).
    pub fn frame_bounds(&mut self, bounds: &Aabb, aspect: f64) {
        let from = self.shown_camera();
        self.camera_op(|c| c.frame(bounds, aspect));
        if *self.camera != from {
            self.nav.ease_from(&from);
        }
    }

    /// One frame of the camera's movement; the picture is marked (`true`) only if it moved.
    pub fn advance(&mut self, dt: std::time::Duration) -> bool {
        let before = *self.camera;
        let mut camera = before;
        let eased = self.nav_op(|n| n.advance(&mut camera, dt));
        self.put_camera(camera);
        let moved = eased || camera != before;
        if moved {
            self.touch();
        }
        moved
    }

    /// The point of the scene under the point `at` of a view of `size` (logical pixels): the
    /// nearest surface, else the point as far ahead as the target.
    #[must_use]
    pub fn point_under(&self, at: [f64; 2], size: (f64, f64)) -> Vec3 {
        let ray = self.camera.ray(at[0], at[1], size.0, size.1);
        if let Some(hit) = super::pick::pick(&ray, self.draw.items(), &self.meshes) {
            return ray.at(hit.distance);
        }
        let ahead = ray.dir.dot(-self.camera.back());
        ray.at((self.camera.distance - self.camera.depth(ray.origin)) / ahead)
    }

    /// Puts the camera where a saved view had it; the scene is then not framed on its first
    /// read.
    pub fn restore_camera(&mut self, camera: ViewportCamera) {
        let scene_radius = self.camera.scene_radius;
        self.put_camera(ViewportCamera {
            scene_radius,
            ..camera
        });
        self.framed = true;
        self.nav.end_ease();
        self.touch();
    }

    /// The entity whose `Environment` the view draws; `None` while it draws the preview.
    #[must_use]
    pub fn scene_environment(&self) -> Option<&str> {
        self.environment.as_ref().and_then(|(id, _)| id.as_deref())
    }

    /// The light, sky, fog and grade the view draws with: the scene's `Environment`, or the
    /// default look as a preview; the sun's shadow follows the project's cascades
    /// (`render.shadow.directional.*`), as the runtime draws it.
    #[must_use]
    pub fn shading(&self) -> Shading {
        let shading = match &*self.environment {
            Some((_, shading)) => *shading,
            None => preview(),
        };
        Shading {
            shadow: shading
                .shadow
                .map(|s| atlas_runtime::project_sun_shadow(&self.project_render, s)),
            ..shading
        }
    }

    /// The sun's contact shadows the lit view draws: the project's `render.shadow.contact.*`
    /// (on by default), as the runtime draws them; `None` when the project turns them off.
    #[must_use]
    pub fn contact_shadow(&self) -> Option<atlas_render::ContactShadow> {
        atlas_runtime::project_contact_shadow(&self.project_render)
    }

    /// Sets the project's `render.*` settings (a project opened); the picture is marked only if
    /// they changed.
    pub fn set_project_render(&mut self, render: atlas_project::ProjectRender) {
        if render != *self.project_render {
            self.project_render.assign(render);
            self.touch();
        }
    }

    /// The point and spot lights the view draws: one per `Light` entity of the scene, in
    /// entity id order.
    #[must_use]
    pub fn lights(&self) -> &[LocalLight] {
        &self.lights
    }

    /// Replaces the lights (a scene placed by code, a test); the picture is marked only if they
    /// changed.
    pub fn set_lights(&mut self, lights: Vec<LocalLight>) {
        if lights != *self.lights {
            self.lights.assign(lights);
            self.touch();
        }
    }

    /// Reads the scene's look again; a bad `Environment` is a problem and the preview is drawn.
    fn sync_environment(&mut self, scene: &SceneDoc, problems: &mut Vec<(String, AtlasError)>) {
        let next = match view_shading(scene) {
            Ok(found) => Some(found),
            Err(error) => {
                problems.push((String::new(), error));
                None
            }
        };
        if next != *self.environment {
            self.environment.assign(next);
            self.touch();
        }
    }

    /// Draws `entity` (and what is under it) and the lights as if `value` were at `path` of it,
    /// with nothing written: the live picture of an inspector or gizmo drag (several entities
    /// of a group drag, each under none of the others). The next scene change, or
    /// [`ViewState::end_preview`], draws the scene again.
    pub fn preview(
        &mut self,
        scene: &SceneDoc,
        entity: &str,
        path: &str,
        value: &atlas_reflect::Value,
    ) {
        let Some(row) = changed_row(scene, entity, path, value) else {
            return;
        };
        let mut models = Models::new(&mut self.loader, &mut self.meshes);
        self.draw.preview(scene, &row, &mut models);
        let mut problems = Vec::new();
        self.lights
            .assign(preview_lights(scene, &row, &mut problems));
        if !self.previewed.iter().any(|p| p == entity) {
            self.previewed.push(entity.to_owned());
        }
        self.touch();
    }

    /// Draws the previewed entities and the lights from the scene again.
    pub fn end_preview(&mut self, scene: &SceneDoc) {
        if self.previewed.is_empty() {
            return;
        }
        let mut models = Models::new(&mut self.loader, &mut self.meshes);
        for entity in std::mem::take(&mut self.previewed) {
            self.draw.restore(scene, &entity, &mut models);
        }
        let mut problems = Vec::new();
        self.lights.assign(scene_lights(scene, &mut problems));
        self.touch();
    }

    /// The entities outlined, as of the last sync.
    #[must_use]
    pub fn selected(&self) -> &[String] {
        &self.selected
    }

    /// The primary selected entity: the one set by [`ViewState::set_primary`] while it is
    /// selected, else the last selected.
    #[must_use]
    pub fn primary(&self) -> Option<&str> {
        self.primary
            .as_deref()
            .filter(|p| self.selected.iter().any(|s| s == p))
            .or_else(|| self.selected.last().map(String::as_str))
    }

    /// Sets the primary selected entity (the selection's, after each sync).
    pub fn set_primary(&mut self, primary: Option<&str>) {
        if self.primary.as_deref() != primary {
            self.primary.assign(primary.map(str::to_owned));
            self.touch();
        }
        let kept = self.entered.as_deref();
        let entered = self.draw.groups().entered(primary, kept);
        if entered != *self.entered {
            self.entered.assign(entered);
            self.touch();
        }
    }

    /// The group whose parts a click picks, as of the last sync.
    #[must_use]
    pub fn entered(&self) -> Option<&str> {
        self.entered.as_deref()
    }

    /// The linear colour of the entered group's box.
    #[must_use]
    pub fn edge(&self) -> [f32; 4] {
        *self.edge
    }

    /// Sets the colour of the entered group's box; the picture is marked only if it changed.
    pub fn set_edge(&mut self, edge: [f32; 4]) {
        if self.edge.map(f32::to_bits) != edge.map(f32::to_bits) {
            self.edge.assign(edge);
            self.touch();
        }
    }

    /// The group whose pivot alone the gizmo moves.
    #[must_use]
    pub fn pivot_edit(&self) -> Option<&str> {
        self.pivot_edit.as_deref()
    }

    /// Starts editing the pivot of a group, or ends it (`None`); another selection ends it too.
    pub fn set_pivot_edit(&mut self, group: Option<String>) {
        self.gizmo_op(|g| g.pivot_only = group.is_some());
        self.pivot_edit.assign(group);
    }

    /// The entity under the pointer, in the hierarchy or the view.
    #[must_use]
    pub fn hovered(&self) -> Option<&str> {
        self.hovered.as_deref()
    }

    /// Sets the entity under the pointer; the picture is marked only if it changed.
    pub fn set_hovered(&mut self, hovered: Option<&str>) {
        if self.hovered.as_deref() != hovered {
            self.hovered.assign(hovered.map(str::to_owned));
            self.touch();
        }
    }

    /// The open scene was read again from its file: the next sync builds every item; the
    /// camera stays where it is.
    pub fn scene_reread(&mut self) {
        self.draw.clear();
        self.touch();
    }

    /// Live reload of the file at `path` (one a `Mesh` of `scene` reads): the models and
    /// materials that read it are read again and the picture too, then the entities
    /// that use them are drawn again. A file that does not import keeps the old picture and
    /// gives `ATL-ASSET-0010`; a file the scene does not read gives nothing.
    pub fn reload_file(&mut self, scene: &SceneDoc, path: &str) -> Option<AtlasError> {
        let uses = |e: &atlas_project::EntityRow, file: &str| {
            let mesh = atlas_scene_render::field(&e.fields, atlas_scene_render::MESH);
            let files = mesh.map(atlas_scene_render::mesh_files);
            files.unwrap_or_default().iter().any(|(p, _)| *p == file)
        };
        let mut changed = self.loader.dependents(path);
        if scene.entities().iter().any(|e| uses(e, path)) && !changed.iter().any(|c| c == path) {
            changed.push(path.to_owned());
        }
        if changed.is_empty() {
            return None;
        }
        for file in &changed {
            if let Err(e) = self.loader.reload(&mut self.meshes, file) {
                return Some(atlas_assets::kept_old(path, None, &e));
            }
        }
        let ids: Vec<String> = scene
            .entities()
            .iter()
            .filter(|e| changed.iter().any(|c| uses(e, c)))
            .map(|e| e.id.clone())
            .collect();
        let mut models = Models::new(&mut self.loader, &mut self.meshes);
        for id in &ids {
            self.draw.restore(scene, id, &mut models);
        }
        // The versions this reload replaced go when no item draws them (L-scene-render-09).
        let mut drawn = std::collections::BTreeSet::new();
        for item in self.draw.items() {
            if let atlas_scene_render::Shape::Model { model, .. } = &item.shape {
                drawn.insert(model.clone());
            }
            drawn.extend(item.texture.clone());
            drawn.extend(item.material.clone());
        }
        let drawn = |name: &str| drawn.contains(name);
        self.loader.forget_replaced(&mut self.meshes, &drawn);
        self.touch();
        None
    }

    /// Forgets the scene (another project): the next sync reads it whole and frames it.
    pub fn reset_scene(&mut self) {
        self.draw.clear();
        self.nav.stop();
        self.nav.end_ease();
        self.framed = false;
        self.environment.assign(None);
        self.lights.assign(Vec::new());
        self.hovered.assign(None);
        self.entered.assign(None);
        self.set_pivot_edit(None);
        self.touch();
    }

    /// The box around every item.
    #[must_use]
    pub fn bounds(&self) -> Option<Aabb> {
        bounds_of(self.draw.items(), &self.meshes)
    }

    /// The box around what the first view and a reset one frame: the drawn entities but the
    /// outsize ones (a floor round the content, see [`content`]), else the icons.
    #[must_use]
    pub fn content_bounds(&self) -> Option<Aabb> {
        let mut boxes: std::collections::BTreeMap<&str, Aabb> = std::collections::BTreeMap::new();
        for item in self.draw.items() {
            if let Some(b) = bounds_of(std::iter::once(item), &self.meshes) {
                boxes
                    .entry(&item.entity)
                    .and_modify(|all| *all = all.union(&b))
                    .or_insert(b);
            }
        }
        let boxes: Vec<Aabb> = boxes.into_values().collect();
        content(&boxes).or_else(|| {
            let icons = self.draw.icons().map(|(_, _, at)| icon_box(at));
            icons.reduce(|a, b| a.union(&b))
        })
    }

    /// The box around the items and the icons of the selected entities, with what is under the
    /// groups and folders of them.
    #[must_use]
    pub fn selected_bounds(&self) -> Option<Aabb> {
        self.bounds_under(self.selected.iter().map(String::as_str))
    }

    /// The box around all the items of the group `id`, the hidden ones too.
    #[must_use]
    pub fn whole_bounds(&self, id: &str) -> Option<Aabb> {
        let icons = || self.bounds_under([id]);
        bounds_of(self.draw.whole(id), &self.meshes).or_else(icons)
    }

    /// The box around the items and the icons of `ids`, with what is under the groups and
    /// folders of them.
    #[must_use]
    pub fn bounds_under<'a>(&self, ids: impl IntoIterator<Item = &'a str>) -> Option<Aabb> {
        let groups = self.draw.groups();
        let ids: Vec<&str> = ids.into_iter().flat_map(|id| groups.parts(id)).collect();
        let items = ids.iter().flat_map(|id| self.draw.of(id));
        let drawn = bounds_of(items, &self.meshes);
        let icons = ids.iter().filter_map(|id| self.draw.icon(id));
        icons
            .map(|(_, at)| icon_box(at))
            .chain(drawn)
            .reduce(|a, b| a.union(&b))
    }

    /// Brings the items in line with the scene (only what changed) and the outline with the
    /// selection; the first scene read is framed by the camera. Returns the entities whose model
    /// could not be shown (each is drawn as a marker) with the coded error, once per change.
    pub fn sync(
        &mut self,
        scene: Option<&SceneDoc>,
        selection: &[String],
    ) -> Vec<(String, AtlasError)> {
        let mut problems = Vec::new();
        match scene {
            None => {
                if !self.draw.is_empty() {
                    self.reset_scene();
                }
            }
            Some(scene) => {
                let (draw, loader) = (&mut self.draw, &mut self.loader);
                let read = |m: &mut MeshLibrary| {
                    let mut models = Models::new(loader, m);
                    draw.sync_with(scene, &mut models)
                };
                // Every frame looks; only an entity drawn again reads a model.
                let report = self.meshes.change_if(read, |r| r.full || r.updated > 0);
                problems = report.problems;
                if report.full || report.updated > 0 || report.removed > 0 {
                    self.sync_environment(scene, &mut problems);
                    let lights = scene_lights(scene, &mut problems);
                    self.set_lights(lights);
                    self.touch();
                    let bounds = self.bounds();
                    let radius = bounds.map_or(0.0, |b| b.half_extents().length());
                    let mut camera = *self.camera;
                    camera.scene_radius = radius;
                    if !self.framed {
                        let shown = self.content_bounds().map(padded);
                        camera.reset(shown.as_ref(), 1.0);
                        self.framed = true;
                    }
                    self.put_camera(camera);
                }
            }
        }
        if *self.selected != selection {
            self.selected.assign(selection.to_vec());
            self.touch();
        }
        if let Some(of) = self.pivot_edit.as_ref() {
            let only = matches!(selection, [id] if id == of);
            if !only || !self.draw.groups().is_group(of) {
                self.set_pivot_edit(None);
            }
        }
        if self.gizmo.active.is_some() {
            self.pivot_of = None;
        } else {
            let g = *self.gizmo;
            let of = scene.map(|s| {
                let place = (g.tool, g.space, g.pivot_mode, g.pivot_only);
                (s.revision(), selection, place)
            });
            let known = self
                .pivot_of
                .as_ref()
                .map(|(r, ids, t, s, m, p)| (*r, ids.as_slice(), (*t, *s, *m, *p)));
            if known != of {
                let (pivot, orient) = scene.map_or((None, Quat::IDENTITY), |s| self.pivot_for(s));
                self.gizmo_op(|g| {
                    g.pivot = pivot;
                    g.orient = orient;
                });
                self.pivot_of = of.map(|(r, ids, (t, s, m, p))| (r, ids.to_vec(), t, s, m, p));
            }
        }
        problems
    }

    /// Where the gizmo of the selection stands and how it is turned: the last selected entity's
    /// origin, or the centre of the selection's bounds (the mean of the origins when nothing is
    /// drawn; never while a pivot is edited); the world axes, or that entity's world rotation in
    /// local space and for the scale tool. A folder stands nowhere and is passed over.
    fn pivot_for(&self, scene: &SceneDoc) -> (Option<Vec3>, Quat) {
        let placed = |id: &&String| !self.draw.groups().is_folder(id);
        let stands = |id: &String| Some((parent_matrix(scene, id), frames(scene, id)?.1));
        let last = self.selected.iter().rev().find(placed);
        let Some((parent, local)) = last.and_then(stands) else {
            return (None, Quat::IDENTITY);
        };
        let orient = if self.gizmo.follows_entity() {
            world_turn(&parent, local.rotation)
        } else {
            Quat::IDENTITY
        };
        let origin =
            |(parent, local): (Mat4, Transform)| parent.transform_point3(local.translation);
        let ids = || self.selected.iter().filter(placed);
        let at = match self.gizmo.pivot_mode {
            PivotMode::Center if !self.gizmo.pivot_only => {
                let bounds = self.bounds_under(ids().map(String::as_str));
                bounds.map_or_else(
                    || {
                        let origins: Vec<Vec3> = ids().filter_map(stands).map(origin).collect();
                        origins.iter().copied().sum::<Vec3>() / origins.len().max(1) as f64
                    },
                    |b| b.center(),
                )
            }
            _ => origin((parent, local)),
        };
        (Some(at), orient)
    }
}
