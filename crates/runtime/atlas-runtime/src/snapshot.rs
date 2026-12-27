//! Snapshots: what the renderer needs to draw one picture, copied out of the simulation.
//!
//! The simulation owns the world and changes it at the fixed rate; the renderer works at the
//! rate of the display. Between them goes a **snapshot**: the camera, the light and a flat list
//! of draw items, each with a **key** that stays the same for the same thing from one tick to the
//! next (an entity number, say). Because items are matched by key, the renderer can draw a frame
//! that falls between two ticks by blending the two latest snapshots ([`Snapshot::interpolate`]),
//! and the simulation never waits for the renderer nor the renderer for the simulation.
//!
//! The translation, rotation and scale of every item are taken apart once, when the item is
//! pushed (on the simulation's side, at extract time), not on every frame; and two snapshots in
//! key order (what the extract step makes) are matched by walking both side by side, with no map.
//!
//! An interpolated snapshot is not computed when it is made: it shares the items of the two and
//! blends one when it is asked for, so what no camera sees ([`Snapshot::fill_seen`]) is never
//! blended.

use std::collections::BTreeSet;
use std::sync::{Arc, OnceLock};

use atlas_camera::ViewFit;
use atlas_math::{Mat4, Real, Transform, Vec3};
use atlas_render::{
    Camera, CameraStack, DrawItem, Light, LocalLight, PictureCull, StackCamera, ViewSize,
    ViewTexture,
};

use crate::snapshot_list::{Block, List, Old};

/// The bounding sphere of a mesh in its own frame, when it has one.
type Bounds<'a> = &'a dyn Fn(usize) -> Option<(Vec3, Real)>;

/// How far a matrix may be from the recomposition of its own translation, rotation and scale
/// and still count as having no shear (relative to its largest entry); at least
/// [`SHEAR_ROUNDING`].
const SHEAR_TOLERANCE: Real = 1e-9; // fixed: far above rounding of a decomposition, far below a visible shear
/// The rounding of a decomposition, 64 ulps of `Real`: above [`SHEAR_TOLERANCE`] in an f32 build
/// only, so an f32 decomposition is not refused for its own rounding.
const SHEAR_ROUNDING: Real = Real::EPSILON * 64.0; // fixed: a decomposition's rounding error, with room

/// One thing to draw and the key that identifies it across snapshots.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SnapshotItem {
    /// Stable identity of the thing (the same in every snapshot that has it).
    pub key: u64,
    /// Which part of the thing (a model of several meshes has one item per part).
    pub part: u32,
    /// What to draw.
    pub item: DrawItem,
}

/// The cameras drawn over the main one and the render layers of the items. The default is a
/// picture of one camera that draws everything.
#[derive(Clone, Debug, PartialEq)]
pub struct SnapshotStack {
    /// The layers the main camera draws.
    pub base_layers: u32,
    /// The main camera draws the sky when the scene has one.
    pub sky: bool,
    /// The cameras drawn after the main one, the last on top.
    pub cameras: Vec<StackCamera>,
    /// The identity of each camera, the same in every snapshot that has it.
    pub keys: Vec<u64>,
    /// The layers of each item, in the order of the items (empty: all on layer 0).
    pub item_layers: Vec<u32>,
    /// The cameras drawn into view textures, each before the ones that show it.
    pub views: Vec<SnapshotView>,
}

/// A picture drawn into a view texture: its camera, and the cameras over it.
#[derive(Clone, Debug, PartialEq)]
pub struct SnapshotView {
    /// The name of the texture.
    pub name: String,
    /// The texture id of the items that show it (`None`: no item does).
    pub texture: Option<usize>,
    /// The size of the texture.
    pub size: ViewSize,
    /// The camera drawn first.
    pub camera: Camera,
    /// The identity of that camera, the same in every snapshot that has it.
    pub key: u64,
    /// The layers of the camera and the cameras over it; the layers of the items are those of
    /// the stack this view is in.
    pub stack: SnapshotStack,
}

impl Default for SnapshotStack {
    fn default() -> Self {
        let one = CameraStack::default();
        Self {
            base_layers: one.base_layers,
            sky: one.sky,
            cameras: Vec::new(),
            keys: Vec::new(),
            item_layers: Vec::new(),
            views: Vec::new(),
        }
    }
}

impl SnapshotStack {
    /// The stack as the renderer takes it.
    #[must_use]
    pub fn view(&self) -> CameraStack<'_> {
        self.over(&self.item_layers)
    }

    /// The pictures drawn into view textures as the renderer takes them, in their order.
    #[must_use]
    pub fn view_textures(&self) -> Vec<ViewTexture<'_>> {
        let views = self.views.iter().map(|v| ViewTexture {
            name: &v.name,
            texture: v.texture,
            size: v.size,
            camera: v.camera,
            stack: v.stack.over(&self.item_layers),
        });
        views.collect()
    }

    /// The stack over items of the layers `item_layers`.
    fn over<'a>(&'a self, item_layers: &'a [u32]) -> CameraStack<'a> {
        CameraStack {
            item_layers,
            base_layers: self.base_layers,
            sky: self.sky,
            cameras: &self.cameras,
        }
    }

    /// `later` with each camera `earlier` has too, and that is not in `cuts`, placed a fraction `t`
    /// of the way between them.
    fn blend(earlier: &Self, later: &Self, t: Real, cuts: &BTreeSet<u64>) -> Self {
        let mut out = later.clone();
        for (camera, key) in out.cameras.iter_mut().zip(&later.keys) {
            if cuts.contains(key) {
                continue;
            }
            let old = earlier.keys.iter().position(|k| k == key);
            if let Some(old) = old.and_then(|k| earlier.cameras.get(k)) {
                camera.camera = blend_camera(&old.camera, &camera.camera, t);
            }
        }
        for view in &mut out.views {
            if let Some(old) = earlier.views.iter().find(|v| v.key == view.key) {
                if !cuts.contains(&view.key) {
                    view.camera = blend_camera(&old.camera, &view.camera, t);
                }
                view.stack = Self::blend(&old.stack, &view.stack, t, cuts);
            }
        }
        out
    }
}

/// `new` with its position and orientation a fraction `t` of the way from `old`.
fn blend_camera(old: &Camera, new: &Camera, t: Real) -> Camera {
    Camera {
        position: old.position.lerp(new.position, t),
        rotation: old.rotation.slerp(new.rotation, t),
        ..*new
    }
}

/// The picture of one simulation tick.
#[derive(Clone, Debug)]
pub struct Snapshot {
    /// The tick this picture is of.
    pub tick: u64,
    /// The camera.
    pub camera: Camera,
    /// The light.
    pub light: Light,
    /// The colour the target is cleared to.
    pub clear: [f64; 4],
    /// The point and spot lights (the scene's `Light` entities; empty: none).
    pub lights: Vec<LocalLight>,
    /// The palette of each skinned mesh an animator poses, by mesh id, in id order (empty:
    /// none); a presenter sets them on its renderer before drawing (AN-5). An interpolated
    /// picture takes the later picture's.
    pub skins: Vec<(usize, Vec<[f32; 16]>)>,
    /// The cameras drawn over [`Snapshot::camera`] and the layers of the items.
    pub stack: SnapshotStack,
    /// How the picture follows the shape of the window it is drawn in: the fit of the cameras'
    /// field of view and the bars (the default keeps the vertical angle and has none).
    pub fit: ViewFit,
    /// The items, with the poses of their matrices.
    list: List,
    /// The earlier items and how far from them the picture is (`None`: the items are drawn as
    /// they are).
    blend: Option<(List, Real)>,
    /// The items as drawn, in one list, once something asked for it.
    flat: OnceLock<Arc<Block>>,
    /// The keys moved by a cut at this tick (a teleport, a respawn): never blended with the
    /// earlier picture ([`Snapshot::cut`]).
    cuts: BTreeSet<u64>,
    /// [`Snapshot::camera`] was moved by a cut at this tick: it is never blended with the camera
    /// of the earlier picture.
    pub camera_cut: bool,
    /// The keys of the cameras of the stack and of the view textures moved by a cut.
    pub(crate) stack_cuts: BTreeSet<u64>,
    /// How many scenes the game played before the one of this picture: two pictures of different
    /// scenes have nothing to blend, and each is drawn with the objects of its own.
    pub(crate) scene: u32,
}

/// Two snapshots are equal when what they draw is equal (the poses are derived from it).
impl PartialEq for Snapshot {
    fn eq(&self, other: &Self) -> bool {
        (
            self.tick,
            &self.camera,
            &self.light,
            self.clear,
            &self.lights,
            &self.skins,
            (&self.stack, self.fit),
            self.items(),
            &self.cuts,
            (self.camera_cut, &self.stack_cuts),
        ) == (
            other.tick,
            &other.camera,
            &other.light,
            other.clear,
            &other.lights,
            &other.skins,
            (&other.stack, other.fit),
            other.items(),
            &other.cuts,
            (other.camera_cut, &other.stack_cuts),
        )
    }
}

impl Snapshot {
    /// An empty snapshot of `tick`.
    #[must_use]
    pub fn new(tick: u64, camera: Camera, light: Light, clear: [f64; 4]) -> Self {
        Self {
            tick,
            camera,
            light,
            clear,
            lights: Vec::new(),
            skins: Vec::new(),
            stack: SnapshotStack::default(),
            fit: ViewFit::default(),
            list: List::default(),
            blend: None,
            flat: OnceLock::new(),
            cuts: BTreeSet::new(),
            camera_cut: false,
            scene: 0,
            stack_cuts: BTreeSet::new(),
        }
    }

    /// Marks the thing `key` (every part) as moved by a cut at this tick: a picture between
    /// the earlier snapshot and this one shows it only where this one has it, with no blend
    /// from its old place (Godot's `reset_physics_interpolation`).
    pub fn cut(&mut self, key: u64) {
        if self.blend.is_some() {
            // The marks of the two pictures decide what was blended.
            self.flat();
        }
        self.cuts.insert(key);
    }

    /// Whether the thing `key` was moved by a cut at this tick.
    #[must_use]
    pub fn is_cut(&self, key: u64) -> bool {
        self.cuts.contains(&key)
    }

    /// Adds a thing to draw. Keys should be unique; if two items share one, only the last of
    /// them is blended with its earlier self.
    pub fn push(&mut self, key: u64, item: DrawItem) {
        self.push_part(key, 0, item);
    }

    /// Adds part `part` of the thing `key` (items are matched across snapshots by both).
    pub fn push_part(&mut self, key: u64, part: u32, item: DrawItem) {
        if self.blend.is_some() || self.list.is_extracted() {
            let flat = Arc::clone(self.flat());
            self.list = List::flat(flat, self.list.sorted);
            self.blend = None;
        }
        self.flat.take();
        self.list
            .push(SnapshotItem { key, part, item }, decompose(&item.matrix));
    }

    /// Replaces the items with those of `list` (shared, no copy).
    #[cfg(feature = "ecs-extract")]
    pub(crate) fn set_list(&mut self, list: List) {
        self.flat.take();
        self.blend = None;
        self.list = list;
    }

    /// The items as drawn, in one list.
    fn flat(&self) -> &Arc<Block> {
        self.flat.get_or_init(|| {
            let mut out = Block::with_capacity(self.list.len());
            self.each_pair(&[], |_, old, new, pose| {
                let (item, pose) = self.drawn(old, &new.item, pose);
                out.push(SnapshotItem { item, ..*new }, pose);
            });
            Arc::new(out)
        })
    }

    /// Calls `f` with every item in order, but those of the blocks that are true in `out`: its
    /// place, what it is blended from (`None`: it is drawn as it is), the item and its pose.
    fn each_pair<'a>(
        &'a self,
        out: &[bool],
        f: impl FnMut(usize, Option<Old<'a>>, &'a SnapshotItem, Option<Transform>),
    ) {
        let earlier = self.blend.as_ref().map(|(earlier, _)| earlier);
        self.list.each_pair(earlier, (&self.cuts, out), f);
    }

    /// The item `new` as this picture draws it, and its pose.
    fn drawn(
        &self,
        old: Option<Old<'_>>,
        new: &DrawItem,
        pose: Option<Transform>,
    ) -> (DrawItem, Option<Transform>) {
        match (old, &self.blend) {
            (Some((old, old_pose)), Some((_, t))) => blend_parts(old, old_pose, new, pose, *t),
            _ => (*new, pose),
        }
    }

    /// The items, in the order they were pushed. In a picture extracted from a world or
    /// interpolated the first call copies them into one list.
    #[must_use]
    pub fn items(&self) -> &[SnapshotItem] {
        if self.blend.is_none() && !self.list.is_extracted() {
            return self.list.pushed();
        }
        &self.flat().items
    }

    /// The chunks the picture was read from, and which of them it draws as they are: nothing in
    /// them changed since the picture it is blended from.
    #[cfg(any(
        all(test, feature = "ecs-extract"),
        feature = "window",
        feature = "capture"
    ))]
    pub(crate) fn chunks(&self) -> impl Iterator<Item = (&Arc<Block>, bool)> {
        let earlier = self.blend.as_ref().map(|(earlier, _)| earlier.chunks());
        let before: Option<BTreeSet<_>> =
            earlier.map(|blocks| blocks.iter().map(Arc::as_ptr).collect());
        self.list.chunks().iter().map(move |block| {
            let same = before
                .as_ref()
                .is_none_or(|b| b.contains(&Arc::as_ptr(block)));
            (block, same)
        })
    }

    /// The layers of the items of each chunk, when the picture names them.
    #[cfg(any(feature = "window", feature = "capture"))]
    pub(crate) fn layers_by_chunk(&self) -> Vec<Vec<u32>> {
        let named = &self.stack.item_layers;
        if named.is_empty() {
            return Vec::new();
        }
        let mut out = vec![Vec::new(); self.list.chunks().len()];
        // The rows of a block come in their order.
        for (at, block) in self.list.block_of_each().enumerate() {
            if let Some(layers) = out.get_mut(block) {
                layers.push(named.get(at).copied().unwrap_or(1));
            }
        }
        out
    }

    /// How many items the picture has, without a copy of the items.
    #[must_use]
    pub fn item_count(&self) -> usize {
        self.list.len()
    }

    /// The key of each item, in their order, without a copy of the items.
    #[cfg(feature = "sim-host")]
    pub(crate) fn keys(&self) -> impl Iterator<Item = u64> + '_ {
        self.list.iter().map(|(item, _)| item.key)
    }

    /// The items as the renderer takes them.
    #[must_use]
    pub fn draw_items(&self) -> Vec<DrawItem> {
        let mut out = Vec::new();
        self.fill_draw_items(&mut out);
        out
    }

    /// The items as the renderer takes them, written into `out` (cleared first), so a renderer
    /// can keep one buffer across frames.
    pub fn fill_draw_items(&self, out: &mut Vec<DrawItem>) {
        out.clear();
        if let Some(flat) = self.flat.get() {
            out.extend(flat.items.iter().map(|i| i.item));
            return;
        }
        out.reserve(self.list.len());
        self.each_pair(&[], |_, old, new, pose| {
            out.push(self.drawn(old, &new.item, pose).0);
        });
    }

    /// As [`Snapshot::fill_draw_items`], with only the items `cull` sees, which are the only ones
    /// blended, and in `layers` the render layers of each when the picture names them (else empty,
    /// as [`SnapshotStack::item_layers`]). `bounds` gives the bounding sphere of a mesh in its own
    /// frame; an item whose mesh has none is kept.
    ///
    /// An item between two pictures is tested at its place in this one, with a sphere that holds
    /// it whatever its rotation there.
    pub fn fill_seen(
        &self,
        cull: &PictureCull,
        bounds: &dyn Fn(usize) -> Option<(Vec3, Real)>,
        out: &mut Vec<DrawItem>,
        layers: &mut Vec<u32>,
    ) {
        self.fill_moving((cull, bounds), &[], out, layers);
    }

    /// [`Snapshot::fill_seen`] without the items of the blocks that are true in `still`.
    pub(crate) fn fill_moving(
        &self,
        (cull, bounds): (&PictureCull, Bounds<'_>),
        still: &[bool],
        out: &mut Vec<DrawItem>,
        layers: &mut Vec<u32>,
    ) {
        out.clear();
        layers.clear();
        let named = &self.stack.item_layers;
        // The items of a picture come in runs of one mesh.
        let mut last = None;
        self.each_pair(still, |at, old, new, pose| {
            let own = named.get(at).copied().unwrap_or(1);
            let mesh = new.item.mesh;
            let sphere = match last {
                Some((id, sphere)) if id == mesh => sphere,
                _ => last.insert((mesh, bounds(mesh))).1,
            };
            let seen =
                sphere.is_none_or(|sphere| match self.around(old, &new.item, pose, sphere) {
                    Some((centre, radius)) => cull.sees(centre, radius, own),
                    None => cull.sees_mesh(&new.item.matrix, sphere, own),
                });
            if seen {
                out.push(self.drawn(old, &new.item, pose).0);
                if !named.is_empty() {
                    layers.push(own);
                }
            }
        });
    }

    /// A sphere that holds the mesh of `new` (its own bounding sphere is `centre` and `radius`)
    /// where this picture draws it; `None` when it is drawn under its own matrix. Its origin goes
    /// straight between the two places, and no point of it is farther from there than in the mesh
    /// times the most either end stretches it.
    fn around(
        &self,
        old: Option<Old<'_>>,
        new: &DrawItem,
        pose: Option<Transform>,
        (centre, radius): (Vec3, Real),
    ) -> Option<(Vec3, Real)> {
        let ((old, old_pose), (_, t)) = (old?, self.blend.as_ref()?);
        let (a, b) = (old_pose?, pose?);
        if same_bits(&old.matrix, &new.matrix) {
            return None;
        }
        // A blend of two scales is between them.
        let stretch = a.scale.abs().max(b.scale.abs()).max_element();
        let reach = (centre.length() + radius) * stretch * (1.0 + tolerance());
        Some((a.translation.lerp(b.translation, *t), reach))
    }

    /// The picture a fraction `alpha` of the way from `earlier` to `later` (0 is `earlier`, 1 is
    /// `later`; values outside are clamped, and one that is not a number counts as 1, the newest
    /// picture). Items present in both (same key and part) are blended: position and scale
    /// linearly, rotation along the short way, colour linearly; when either matrix has a shear
    /// (it is not a translation, rotation and scale) the later matrix is taken as it is and only
    /// the colour blends; an item whose mesh or texture changed is not blended; an
    /// item only in `later` is drawn where it is, one only in `earlier` is dropped. The result
    /// keeps the order of `later` and is a picture of its tick; the light, the point and spot
    /// lights, the clear colour and the camera's lens come from `later`, the position
    /// and orientation of the cameras are blended. An item or a camera `later` marks as cut ([`Snapshot::cut`], [`Snapshot::camera_cut`]) is drawn
    /// as `later` has it, and the result keeps the marks of `later`. When both are in key order the items are matched in one
    /// walk over the two; otherwise through a map of the earlier items.
    #[must_use]
    pub fn interpolate(earlier: &Self, later: &Self, alpha: f64) -> Self {
        let t: Real = if alpha.is_nan() {
            1.0
        } else {
            alpha.clamp(0.0, 1.0) as Real
        };
        let camera = if later.camera_cut {
            later.camera
        } else {
            blend_camera(&earlier.camera, &later.camera, t)
        };
        let mut out = Self::new(later.tick, camera, later.light, later.clear);
        out.lights.clone_from(&later.lights);
        out.skins.clone_from(&later.skins);
        out.stack = SnapshotStack::blend(&earlier.stack, &later.stack, t, &later.stack_cuts);
        out.fit = later.fit;
        out.scene = later.scene;
        out.cuts.clone_from(&later.cuts);
        out.camera_cut = later.camera_cut;
        out.stack_cuts.clone_from(&later.stack_cuts);
        out.list = later.whole();
        out.blend = Some((earlier.whole(), t));
        out
    }

    /// The items as drawn, to blend with: those of an interpolated picture are blended now.
    fn whole(&self) -> List {
        match self.blend {
            Some(_) => List::flat(Arc::clone(self.flat()), self.list.sorted),
            None => self.list.clone(),
        }
    }
}

/// Whether two matrices are the same bit for bit.
pub(crate) fn same_bits(a: &Mat4, b: &Mat4) -> bool {
    a.to_cols_array().map(Real::to_bits) == b.to_cols_array().map(Real::to_bits)
}

/// How far the matrix of a transform may be from the original and still give it back.
fn tolerance() -> Real {
    SHEAR_TOLERANCE.max(SHEAR_ROUNDING)
}

/// The pose of the world matrix `m` of an entity whose own transform is `local`: `local`
/// itself, with no rounding, when `m` is its matrix (a root) and it is the pose [`decompose`]
/// would find but for that rounding (scales above 0, a rotation of length 1).
#[cfg(feature = "ecs-extract")]
pub(crate) fn root_pose(local: &Transform, m: &Mat4) -> Option<Transform> {
    let plain = local.scale.min_element() > 0.0
        && (local.rotation.length_squared() - 1.0).abs() <= tolerance()
        && local.translation.is_finite()
        && local.scale.is_finite();
    if plain && same_bits(&local.matrix(), m) {
        return Some(*local);
    }
    decompose(m)
}

/// The translation, rotation and scale of `m` when they give `m` back (no shear).
pub(crate) fn decompose(m: &Mat4) -> Option<Transform> {
    let (scale, rotation, translation) = m.to_scale_rotation_translation();
    let back = Mat4::from_scale_rotation_translation(scale, rotation, translation);
    let largest = m
        .to_cols_array()
        .iter()
        .fold(1.0, |a: Real, v| a.max(v.abs()));
    m.abs_diff_eq(back, tolerance() * largest)
        .then_some(Transform {
            translation,
            rotation,
            scale,
        })
}

/// `new` blended a fraction `t` of the way from `old`, given the poses of their matrices
/// (from [`decompose`]); returns the item and its pose. One that did not move keeps its matrix as
/// it is.
pub(crate) fn blend_parts(
    old: &DrawItem,
    old_pose: Option<Transform>,
    new: &DrawItem,
    new_pose: Option<Transform>,
    t: Real,
) -> (DrawItem, Option<Transform>) {
    let mut item = *new;
    let mut pose = new_pose;
    let moved = !same_bits(&old.matrix, &new.matrix);
    if let (true, Some(a), Some(b)) = (moved, old_pose, new_pose) {
        let blended = Transform {
            translation: a.translation.lerp(b.translation, t),
            rotation: a.rotation.slerp(b.rotation, t),
            scale: a.scale.lerp(b.scale, t),
        };
        item.matrix = blended.matrix();
        pose = Some(blended);
    }
    let blend = |a: f32, b: f32| a + (b - a) * t as f32;
    item.color = [
        blend(old.color[0], new.color[0]),
        blend(old.color[1], new.color[1]),
        blend(old.color[2], new.color[2]),
        blend(old.color[3], new.color[3]),
    ];
    (item, pose)
}
