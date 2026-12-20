//! A [`NavSource`] of boxes and half-spaces with exact arithmetic, so the bake is tested without
//! a physics engine.

use atlas_core::{AtlasError, Result};
use atlas_math::{Aabb, Vec3};
use atlas_nav::{NavCapsule, NavHit, NavSource};

/// A solid of the fake world, on the collision layers of its mask.
pub enum Solid {
    /// The box between two corners.
    Box(Vec3, Vec3),
    /// Everything below the plane through a point with this unit normal (its Y above zero).
    Below(Vec3, Vec3),
}

/// The fake world.
#[derive(Default)]
pub struct Fake {
    pub solids: Vec<(u32, Solid)>,
    /// Every query fails (to test that an error gets out).
    pub broken: bool,
}

impl Fake {
    /// A floor whose top is at height 0.
    pub fn floor() -> Self {
        Self::default().below(Vec3::ZERO, Vec3::Y)
    }

    pub fn solid(mut self, layers: u32, solid: Solid) -> Self {
        self.solids.push((layers, solid));
        self
    }

    /// A box on layer 0 from `min` to `max`.
    pub fn block(self, min: [f64; 3], max: [f64; 3]) -> Self {
        self.solid(1, Solid::Box(min.into(), max.into()))
    }

    pub fn below(self, point: Vec3, normal: Vec3) -> Self {
        self.solid(1, Solid::Below(point, normal.normalize()))
    }

    fn check(&self) -> Result<()> {
        if self.broken {
            return Err(AtlasError::InvalidArgument("the fake is broken".into()));
        }
        Ok(())
    }

    fn on(&self, layers: u32) -> impl Iterator<Item = &Solid> {
        self.solids
            .iter()
            .filter(move |(on, _)| on & layers != 0)
            .map(|(_, solid)| solid)
    }
}

/// The point of the box nearest the capsule's axis seen from above, and its distance to it.
fn aside(min: Vec3, max: Vec3, at: Vec3) -> (Vec3, f64) {
    let near = Vec3::new(at.x.clamp(min.x, max.x), at.y, at.z.clamp(min.z, max.z));
    (near, (near - at).length())
}

fn overlaps(solid: &Solid, capsule: NavCapsule, at: Vec3) -> bool {
    let (low, high) = (at.y - capsule.half_height, at.y + capsule.half_height);
    match *solid {
        Solid::Box(min, max) => {
            let (_, d) = aside(min, max, at);
            let gap = (low - max.y).max(min.y - high).max(0.0);
            d * d + gap * gap < capsule.radius * capsule.radius
        }
        Solid::Below(point, normal) => {
            let foot = Vec3::new(at.x, low, at.z);
            (foot - point).dot(normal) < capsule.radius
        }
    }
}

/// Where the capsule, let down from `from`, meets the solid (not further than `far`).
fn down(solid: &Solid, capsule: NavCapsule, from: Vec3, far: f64) -> Option<NavHit> {
    let r = capsule.radius;
    let foot = Vec3::new(from.x, from.y - capsule.half_height, from.z);
    let hit = match *solid {
        Solid::Box(min, max) => {
            let (near, d) = aside(min, max, foot);
            if d >= r || foot.y < max.y {
                return None;
            }
            let point = Vec3::new(near.x, max.y, near.z);
            let rest = max.y + (r * r - d * d).sqrt();
            NavHit {
                distance: foot.y - rest,
                point,
                normal: (Vec3::new(foot.x, rest, foot.z) - point).normalize(),
            }
        }
        Solid::Below(point, normal) => {
            let distance = ((foot - point).dot(normal) - r) / normal.y;
            NavHit {
                distance,
                point: foot - Vec3::Y * distance - normal * r,
                normal,
            }
        }
    };
    (hit.distance >= 0.0 && hit.distance <= far).then_some(hit)
}

fn ray(solid: &Solid, from: Vec3, far: f64) -> Option<NavHit> {
    let (top, bottom, normal) = match *solid {
        Solid::Box(min, max) => {
            if from.x < min.x || from.x > max.x || from.z < min.z || from.z > max.z {
                return None;
            }
            (max.y, min.y, Vec3::Y)
        }
        Solid::Below(point, normal) => {
            let flat = Vec3::new(from.x, point.y, from.z);
            let y = point.y - (flat - point).dot(normal) / normal.y;
            (y, f64::NEG_INFINITY, normal)
        }
    };
    if from.y < bottom {
        return None;
    }
    let distance = (from.y - top).max(0.0);
    (distance <= far).then(|| NavHit {
        distance,
        point: from - Vec3::Y * distance,
        normal,
    })
}

/// Whether the solid comes into the space.
fn enters(solid: &Solid, space: &Aabb) -> bool {
    match *solid {
        Solid::Box(min, max) => Aabb::new(min, max).intersects(space),
        Solid::Below(point, normal) => {
            let low = Vec3::new(
                if normal.x > 0.0 {
                    space.min.x
                } else {
                    space.max.x
                },
                space.min.y,
                if normal.z > 0.0 {
                    space.min.z
                } else {
                    space.max.z
                },
            );
            (low - point).dot(normal) <= 0.0
        }
    }
}

/// Whether the solid is level ground under the whole space.
fn carries(solid: &Solid, space: &Aabb) -> bool {
    match *solid {
        Solid::Box(min, max) => {
            min.x <= space.min.x
                && min.z <= space.min.z
                && max.x >= space.max.x
                && max.z >= space.max.z
        }
        Solid::Below(_, normal) => normal == Vec3::Y,
    }
}

fn nearest(hits: impl Iterator<Item = NavHit>) -> Option<NavHit> {
    hits.min_by(|a, b| a.distance.total_cmp(&b.distance))
}

impl NavSource for Fake {
    fn ray_down(&self, from: Vec3, max_distance: f64, layers: u32) -> Result<Option<NavHit>> {
        self.check()?;
        Ok(nearest(
            self.on(layers).filter_map(|s| ray(s, from, max_distance)),
        ))
    }

    fn capsule_overlaps(&self, capsule: NavCapsule, at: Vec3, layers: u32) -> Result<bool> {
        self.check()?;
        Ok(self.on(layers).any(|s| overlaps(s, capsule, at)))
    }

    fn capsule_down(
        &self,
        capsule: NavCapsule,
        from: Vec3,
        max_distance: f64,
        layers: u32,
    ) -> Result<Option<NavHit>> {
        self.check()?;
        Ok(nearest(
            self.on(layers)
                .filter_map(|s| down(s, capsule, from, max_distance)),
        ))
    }

    fn level_ground(&self, area: Aabb, capsule: NavCapsule, layers: u32) -> Result<Option<f64>> {
        self.check()?;
        let sky = Vec3::new(area.center().x, area.max.y, area.center().z);
        let hit = self.ray_down(sky, area.max.y - area.min.y, layers)?;
        let Some(hit) = hit.filter(|h| h.distance > 0.0) else {
            return Ok(None);
        };
        let (top, margin) = (hit.point.y, 0.01);
        let head = top + 2.0 * (capsule.half_height + capsule.radius);
        let round = Vec3::new(capsule.radius, 0.0, capsule.radius) + Vec3::splat(margin);
        let space = Aabb::new(
            Vec3::new(area.min.x, top, area.min.z) - round,
            Vec3::new(area.max.x, head.max(area.max.y), area.max.z) + round,
        );
        let mut inside = self.on(layers).filter(|s| enters(s, &space));
        let alone = inside.next().is_some_and(|s| carries(s, &space)) && inside.next().is_none();
        Ok(alone.then_some(top))
    }
}
