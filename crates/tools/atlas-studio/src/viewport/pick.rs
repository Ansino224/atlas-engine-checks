//! Picking on the CPU: a ray against each item's world box, then against the triangles of its
//! mesh for the closest hit, and the click rules of the selection.

use std::collections::BTreeMap;

use atlas_math::{Aabb, Ray, Vec3};
use atlas_ui::input::Modifiers;

use super::bridge::ViewItem;
use super::camera::ViewportCamera;
use super::gizmo::project;
use super::meshes::MeshLibrary;
use crate::selection::{Pick, Selection};

/// A determinant below this is a ray parallel to the triangle.
const PARALLEL: f64 = 1e-12; // fixed: far below any triangle a scene draws

/// What a pick found.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    /// The entity.
    pub entity: String,
    /// The distance along the ray, metres.
    pub distance: f64,
}

/// The world box of an item whose mesh has the box `local` in its own frame.
#[must_use]
pub fn world_bounds(item: &ViewItem, local: &Aabb) -> Aabb {
    let corner = |i: usize| {
        let pick = |bit: usize, lo: f64, hi: f64| if i & bit == 0 { lo } else { hi };
        item.matrix.transform_point3(Vec3::new(
            pick(1, local.min.x, local.max.x),
            pick(2, local.min.y, local.max.y),
            pick(4, local.min.z, local.max.z),
        ))
    };
    let first = corner(0);
    (1..8).map(corner).fold(Aabb::new(first, first), |b, p| {
        Aabb::new(b.min.min(p), b.max.max(p))
    })
}

/// The distance at which `ray` meets the triangle `a b c` (either side), if it does.
#[must_use]
#[expect(
    clippy::many_single_char_names,
    reason = "the names of the Moller-Trumbore test"
)]
pub fn ray_triangle(ray: &Ray, a: Vec3, b: Vec3, c: Vec3) -> Option<f64> {
    let e1 = b - a;
    let e2 = c - a;
    let p = ray.dir.cross(e2);
    let det = e1.dot(p);
    if det.abs() < PARALLEL {
        return None;
    }
    let inv = 1.0 / det;
    let s = ray.origin - a;
    let u = s.dot(p) * inv;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = s.cross(e1);
    let v = ray.dir.dot(q) * inv;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = e2.dot(q) * inv;
    (t >= 0.0).then_some(t)
}

fn nearer(t: f64, entity: &str, best: Option<&Hit>) -> bool {
    best.is_none_or(|b| match t.total_cmp(&b.distance) {
        std::cmp::Ordering::Less => true,
        std::cmp::Ordering::Equal => entity < b.entity.as_str(),
        std::cmp::Ordering::Greater => false,
    })
}

/// The nearest item the ray meets, by its mesh triangles (equal distances: the smaller id).
#[must_use]
pub fn pick<'a>(
    ray: &Ray,
    items: impl IntoIterator<Item = &'a ViewItem>,
    meshes: &MeshLibrary,
) -> Option<Hit> {
    pick_counted(ray, items, meshes, &mut 0)
}

/// [`pick`], adding the number of triangles it tested to `tested` (only the items whose box
/// the ray meets, and that could still be nearer, are tested).
#[must_use]
pub fn pick_counted<'a>(
    ray: &Ray,
    items: impl IntoIterator<Item = &'a ViewItem>,
    meshes: &MeshLibrary,
    tested: &mut usize,
) -> Option<Hit> {
    let mut best: Option<Hit> = None;
    for item in items {
        let (Some(local), Some(mesh)) = (meshes.bounds(&item.shape), meshes.mesh(&item.shape))
        else {
            continue;
        };
        let Some(entry) = ray.hit_aabb(&world_bounds(item, &local)) else {
            continue;
        };
        if !nearer(entry, &item.entity, best.as_ref()) {
            continue;
        }
        let world = |i: u32| {
            let p = mesh.positions.get(i as usize).copied().unwrap_or_default();
            item.matrix.transform_point3(Vec3::new(
                f64::from(p[0]),
                f64::from(p[1]),
                f64::from(p[2]),
            ))
        };
        for tri in mesh.indices.chunks_exact(3) {
            *tested += 1;
            let Some(t) = ray_triangle(ray, world(tri[0]), world(tri[1]), world(tri[2])) else {
                continue;
            };
            if nearer(t, &item.entity, best.as_ref()) {
                best = Some(Hit {
                    entity: item.entity.clone(),
                    distance: t,
                });
            }
        }
    }
    best
}

/// What a ray met on a surface (studio-ux-v2 TT-5).
#[derive(Clone, Debug, PartialEq)]
pub struct SurfaceHit {
    /// The entity.
    pub entity: String,
    /// The distance along the ray, metres.
    pub distance: f64,
    /// The point met.
    pub point: Vec3,
    /// The unit normal of the face met, turned towards the ray's origin.
    pub normal: Vec3,
}

/// The nearest surface the ray meets among `items`, by their mesh triangles (equal distances:
/// the smaller id). With `front_only` a face counts only from its front, the side its winding
/// shows (a ray down then meets the top of a slab, not the bottom of one it starts inside).
#[must_use]
pub fn pick_surface<'a>(
    ray: &Ray,
    items: impl IntoIterator<Item = &'a ViewItem>,
    meshes: &MeshLibrary,
    front_only: bool,
) -> Option<SurfaceHit> {
    let mut best: Option<SurfaceHit> = None;
    for item in items {
        let (Some(local), Some(mesh)) = (meshes.bounds(&item.shape), meshes.mesh(&item.shape))
        else {
            continue;
        };
        let Some(entry) = ray.hit_aabb(&world_bounds(item, &local)) else {
            continue;
        };
        let nearer_hit = |t: f64, best: Option<&SurfaceHit>| {
            best.is_none_or(|b| match t.total_cmp(&b.distance) {
                std::cmp::Ordering::Less => true,
                std::cmp::Ordering::Equal => item.entity < b.entity,
                std::cmp::Ordering::Greater => false,
            })
        };
        if !nearer_hit(entry, best.as_ref()) {
            continue;
        }
        let mirror = if item.matrix.determinant() < 0.0 {
            -1.0
        } else {
            1.0
        };
        let world = |i: u32| {
            let p = mesh.positions.get(i as usize).copied().unwrap_or_default();
            item.matrix.transform_point3(Vec3::new(
                f64::from(p[0]),
                f64::from(p[1]),
                f64::from(p[2]),
            ))
        };
        for tri in mesh.indices.chunks_exact(3) {
            let (a, b, c) = (world(tri[0]), world(tri[1]), world(tri[2]));
            let Some(t) = ray_triangle(ray, a, b, c) else {
                continue;
            };
            // A mirrored item (a negative scale) turns its winding around.
            let face = (b - a).cross(c - a).normalize_or_zero() * mirror;
            let front = face.dot(ray.dir) < 0.0;
            if (front_only && !front) || !nearer_hit(t, best.as_ref()) {
                continue;
            }
            best = Some(SurfaceHit {
                entity: item.entity.clone(),
                distance: t,
                point: ray.at(t),
                normal: if front { face } else { -face },
            });
        }
    }
    best
}

/// How much nearer than a point something must be to stand in front of it, as a share of its
/// distance.
const IN_FRONT: f64 = 1e-3; // fixed: a point on a surface is not behind it

/// Whether something drawn stands between the eye of `camera` and `point`, which a view of
/// `size` shows; the items of `own` do not count.
#[must_use]
pub fn is_behind<'a>(
    camera: &ViewportCamera,
    point: Vec3,
    (w, h): (f64, f64),
    items: impl IntoIterator<Item = &'a ViewItem>,
    meshes: &MeshLibrary,
    own: &str,
) -> bool {
    let Some(at) = project(camera, point, w, h) else {
        return false;
    };
    let ray = camera.ray(at[0], at[1], w, h);
    let reach = (point - ray.origin).length() / ray.dir.length().max(f64::MIN_POSITIVE);
    let others = items.into_iter().filter(|i| i.entity != own);
    pick(&ray, others, meshes).is_some_and(|hit| hit.distance < reach * (1.0 - IN_FRONT))
}

/// Hits nearer to each other than this are entities in the same place, metres.
const SAME_PLACE: f64 = 1e-6; // fixed: a micrometre, far below anything placed by hand

/// The entities the ray meets at the nearest distance (entities in the same place, such as a
/// copy that was not moved), by id; empty when it meets nothing.
#[must_use]
pub fn pick_level<'a>(
    ray: &Ray,
    items: impl IntoIterator<Item = &'a ViewItem>,
    meshes: &MeshLibrary,
) -> Vec<String> {
    let items: Vec<&ViewItem> = items.into_iter().collect();
    let Some(nearest) = pick(ray, items.iter().copied(), meshes) else {
        return Vec::new();
    };
    let mut ids: Vec<String> = Vec::new();
    for item in items {
        if ids.contains(&item.entity) {
            continue;
        }
        let hit = pick(ray, std::iter::once(item), meshes);
        if hit.is_some_and(|h| (h.distance - nearest.distance).abs() <= SAME_PLACE) {
            ids.push(item.entity.clone());
        }
    }
    ids.sort();
    ids
}

/// The entity a plain click selects among `level` (the entities at the nearest distance): the
/// one after the selected one when the selection is one of them alone (a second click reaches
/// the entity in the same place), else the first.
#[must_use]
pub fn next_in_level<'a>(level: &'a [String], selected: &[String]) -> Option<&'a str> {
    let after = match selected {
        [only] => level.iter().position(|id| id == only).map(|i| i + 1),
        _ => None,
    };
    level
        .get(after.unwrap_or(0) % level.len().max(1))
        .map(String::as_str)
}

/// The box around every item, if there is any.
#[must_use]
pub fn bounds_of<'a>(
    items: impl IntoIterator<Item = &'a ViewItem>,
    meshes: &MeshLibrary,
) -> Option<Aabb> {
    items
        .into_iter()
        .filter_map(|item| Some(world_bounds(item, &meshes.bounds(&item.shape)?)))
        .reduce(|a, b| a.union(&b))
}

/// The entities whose drawn box lies wholly inside the screen rectangle between the corners
/// `a` and `b` (pixels of a view of `size`, either order), by id: every corner of every item's
/// world box projects inside it, in front of the eye (studio-ux-v2 TT-6).
#[must_use]
pub fn covered<'a>(
    camera: &ViewportCamera,
    items: impl IntoIterator<Item = &'a ViewItem>,
    meshes: &MeshLibrary,
    (a, b): ([f64; 2], [f64; 2]),
    (w, h): (f64, f64),
) -> Vec<String> {
    let lo = [a[0].min(b[0]), a[1].min(b[1])];
    let hi = [a[0].max(b[0]), a[1].max(b[1])];
    let inside = |p: Vec3| {
        project(camera, p, w, h)
            .is_some_and(|s| s[0] >= lo[0] && s[0] <= hi[0] && s[1] >= lo[1] && s[1] <= hi[1])
    };
    let mut all: BTreeMap<String, bool> = BTreeMap::new();
    for item in items {
        let Some(local) = meshes.bounds(&item.shape) else {
            continue;
        };
        let world = world_bounds(item, &local);
        let corner = |i: usize| {
            let pick = |bit: usize, lo: f64, hi: f64| if i & bit == 0 { lo } else { hi };
            Vec3::new(
                pick(1, world.min.x, world.max.x),
                pick(2, world.min.y, world.max.y),
                pick(4, world.min.z, world.max.z),
            )
        };
        let wholly = (0..8).all(|i| inside(corner(i)));
        *all.entry(item.entity.clone()).or_insert(true) &= wholly;
    }
    all.into_iter()
        .filter(|(_, v)| *v)
        .map(|(k, _)| k)
        .collect()
}

/// A box selection of the entities `ids`: it replaces the selection, `Shift` adds them, `Ctrl`
/// removes them. The last one added is the primary.
pub fn box_pick(selection: &mut Selection, ids: &[String], modifiers: Modifiers) {
    if modifiers.contains(Modifiers::CTRL) {
        for id in ids {
            selection.remove(id);
        }
        return;
    }
    if !modifiers.contains(Modifiers::SHIFT) {
        selection.clear();
    }
    for id in ids {
        selection.add(id);
    }
}

/// A click in the viewport: on an entity it replaces the selection, `Ctrl` toggles the entity,
/// `Shift` adds it; on empty space it clears the selection unless a modifier is held.
pub fn click(selection: &mut Selection, hit: Option<&str>, modifiers: Modifiers) {
    let ctrl = modifiers.contains(Modifiers::CTRL);
    let shift = modifiers.contains(Modifiers::SHIFT);
    match hit {
        Some(id) if ctrl => selection.click(id, Pick::Toggle, &[]),
        Some(id) if shift => selection.add(id),
        Some(id) => selection.set(id),
        None if ctrl || shift => {}
        None => selection.clear(),
    }
}
