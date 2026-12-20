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

use std::collections::{BTreeMap, BTreeSet};

use atlas_math::{Mat4, Transform};
use atlas_render::{Camera, DrawItem, Light, LocalLight};

/// How far a matrix may be from the recomposition of its own translation, rotation and scale
/// and still count as having no shear (relative to its largest entry).
const SHEAR_TOLERANCE: f64 = 1e-9; // fixed: far above rounding of a decomposition, far below a visible shear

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
    items: Vec<SnapshotItem>,
    /// The translation, rotation and scale of each item's matrix (`None`: it has a shear).
    poses: Vec<Option<Transform>>,
    /// Whether the items are in strictly increasing (key, part) order.
    sorted: bool,
    /// The keys moved by a cut at this tick (a teleport, a respawn): never blended with the
    /// earlier picture ([`Snapshot::cut`]).
    cuts: BTreeSet<u64>,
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
            &self.items,
            &self.cuts,
        ) == (
            other.tick,
            &other.camera,
            &other.light,
            other.clear,
            &other.lights,
            &other.skins,
            &other.items,
            &other.cuts,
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
            items: Vec::new(),
            poses: Vec::new(),
            sorted: true,
            cuts: BTreeSet::new(),
        }
    }

    /// Marks the thing `key` (every part) as moved by a cut at this tick: a picture between
    /// the earlier snapshot and this one shows it only where this one has it, with no blend
    /// from its old place (Godot's `reset_physics_interpolation`).
    pub fn cut(&mut self, key: u64) {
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
        self.push_posed(SnapshotItem { key, part, item }, decompose(&item.matrix));
    }

    /// Replaces the items with `items` (taken as they are, no copy), taking their poses apart.
    #[cfg(feature = "ecs-extract")]
    pub(crate) fn set_items(&mut self, items: Vec<SnapshotItem>) {
        self.sorted = items
            .windows(2)
            .all(|w| (w[0].key, w[0].part) < (w[1].key, w[1].part));
        self.poses.clear();
        self.poses
            .extend(items.iter().map(|i| decompose(&i.item.matrix)));
        self.items = items;
    }

    fn push_posed(&mut self, item: SnapshotItem, pose: Option<Transform>) {
        if let Some(last) = self.items.last() {
            self.sorted &= (last.key, last.part) < (item.key, item.part);
        }
        self.items.push(item);
        self.poses.push(pose);
    }

    /// The items, in the order they were pushed.
    #[must_use]
    pub fn items(&self) -> &[SnapshotItem] {
        &self.items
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
        out.extend(self.items.iter().map(|i| i.item));
    }

    /// The picture a fraction `alpha` of the way from `earlier` to `later` (0 is `earlier`, 1 is
    /// `later`; values outside are clamped, and one that is not a number counts as 1, the newest
    /// picture). Items present in both (same key and part) are blended: position and scale
    /// linearly, rotation along the short way, colour linearly; when either matrix has a shear
    /// (it is not a translation, rotation and scale) the later matrix is taken as it is and only
    /// the colour blends; an item whose mesh or texture changed is not blended; an
    /// item only in `later` is drawn where it is, one only in `earlier` is dropped. The result
    /// keeps the order of `later` and is a picture of its tick; the light, the point and spot
    /// lights, the clear colour and the camera's lens come from `later`, the camera's position
    /// and orientation are blended. An item `later` marks as cut ([`Snapshot::cut`]) is drawn
    /// as `later` has it, and the result keeps the marks of `later`. When both are in key order the items are matched in one
    /// walk over the two; otherwise through a map of the earlier items.
    #[must_use]
    pub fn interpolate(earlier: &Self, later: &Self, alpha: f64) -> Self {
        let t = if alpha.is_nan() {
            1.0
        } else {
            alpha.clamp(0.0, 1.0)
        };
        let mut camera = later.camera;
        camera.position = earlier.camera.position.lerp(later.camera.position, t);
        camera.rotation = earlier.camera.rotation.slerp(later.camera.rotation, t);
        let mut out = Self::new(later.tick, camera, later.light, later.clear);
        out.lights.clone_from(&later.lights);
        out.skins.clone_from(&later.skins);
        out.cuts.clone_from(&later.cuts);
        out.items.reserve(later.items.len());
        out.poses.reserve(later.items.len());
        let pairs = later.items.iter().zip(&later.poses);
        if earlier.sorted && later.sorted {
            let mut old = earlier.items.iter().zip(&earlier.poses).peekable();
            for (new, new_pose) in pairs {
                let at = (new.key, new.part);
                while old.next_if(|(o, _)| (o.key, o.part) < at).is_some() {}
                let matched = old.next_if(|(o, _)| (o.key, o.part) == at);
                out.push_blend(matched.map(|(o, p)| (&o.item, *p)), new, *new_pose, t);
            }
        } else {
            let before: BTreeMap<(u64, u32), (&DrawItem, Option<Transform>)> = earlier
                .items
                .iter()
                .zip(&earlier.poses)
                .map(|(i, p)| ((i.key, i.part), (&i.item, *p)))
                .collect();
            for (new, new_pose) in pairs {
                let matched = before.get(&(new.key, new.part)).copied();
                out.push_blend(matched, new, *new_pose, t);
            }
        }
        out
    }

    /// Pushes `new` blended with its earlier self when it has one with the same mesh and
    /// texture and is not cut (the marks are `self`'s, copied from the later picture), or as
    /// it is.
    fn push_blend(
        &mut self,
        old: Option<(&DrawItem, Option<Transform>)>,
        new: &SnapshotItem,
        new_pose: Option<Transform>,
        t: f64,
    ) {
        let (item, pose) = match old {
            Some((old, old_pose))
                if old.mesh == new.item.mesh
                    && old.texture == new.item.texture
                    && !self.cuts.contains(&new.key) =>
            {
                blend_parts(old, old_pose, &new.item, new_pose, t)
            }
            _ => (new.item, new_pose),
        };
        self.push_posed(SnapshotItem { item, ..*new }, pose);
    }
}

/// The translation, rotation and scale of `m` when they give `m` back (no shear).
pub(crate) fn decompose(m: &Mat4) -> Option<Transform> {
    let (scale, rotation, translation) = m.to_scale_rotation_translation();
    let back = Mat4::from_scale_rotation_translation(scale, rotation, translation);
    let largest = m
        .to_cols_array()
        .iter()
        .fold(1.0_f64, |a, v| a.max(v.abs()));
    m.abs_diff_eq(back, SHEAR_TOLERANCE * largest)
        .then_some(Transform {
            translation,
            rotation,
            scale,
        })
}

/// `new` blended a fraction `t` of the way from `old`, given the poses of their matrices
/// (from [`decompose`]); returns the item and its pose.
pub(crate) fn blend_parts(
    old: &DrawItem,
    old_pose: Option<Transform>,
    new: &DrawItem,
    new_pose: Option<Transform>,
    t: f64,
) -> (DrawItem, Option<Transform>) {
    let mut item = *new;
    let mut pose = new_pose;
    if let (Some(a), Some(b)) = (old_pose, new_pose) {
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
