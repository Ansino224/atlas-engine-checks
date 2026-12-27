//! Saving, restoring and hashing a Rapier world.
//!
//! A saved state is a copy of every part of `PhysicsWorld` that carries simulation state:
//! bodies, colliders, joints, islands (sleep), the broad phase and the narrow phase (contacts
//! and warm-start impulses), the CCD solver's cache, and our list of the surfaces that are
//! one-way or move. The step pipeline holds only scratch
//! buffers (Rapier's own note) and is made anew on restore. The copy is in memory; a byte
//! format for files and the network is not part of trait v0.

use atlas_math::StateHasher;

use super::rp;
use super::surfaces::{Surface, SurfaceRow, Surfaces};
use rp::dynamics::{
    CCDSolver, ImpulseJointSet, IslandManager, MultibodyJointSet, RigidBodySet, SoftBodySet,
};
use rp::geometry::{BroadPhaseBvh, ColliderSet, NarrowPhase};
use rp::pipeline::{PhysicsPipeline, PhysicsWorld};

/// Everything of a world a replay depends on.
pub(super) struct Saved {
    islands: IslandManager,
    broad_phase: BroadPhaseBvh,
    narrow_phase: NarrowPhase,
    bodies: RigidBodySet,
    colliders: ColliderSet,
    impulse_joints: ImpulseJointSet,
    multibody_joints: MultibodyJointSet,
    soft_bodies: SoftBodySet,
    ccd_solver: CCDSolver,
    surfaces: Surfaces,
}

impl Saved {
    /// The colliders whose surface is one-way or moves.
    pub(super) fn surfaces(&self) -> &Surfaces {
        &self.surfaces
    }
}

pub(super) fn save(world: &PhysicsWorld, surfaces: &Surfaces) -> Saved {
    Saved {
        islands: world.islands.clone(),
        broad_phase: world.broad_phase.clone(),
        narrow_phase: world.narrow_phase.clone(),
        bodies: world.bodies.clone(),
        colliders: world.colliders.clone(),
        impulse_joints: world.impulse_joints.clone(),
        multibody_joints: world.multibody_joints.clone(),
        soft_bodies: world.soft_bodies.clone(),
        ccd_solver: world.ccd_solver.clone(),
        surfaces: surfaces.clone(),
    }
}

pub(super) fn restore(world: &mut PhysicsWorld, saved: &Saved) {
    world.islands = saved.islands.clone();
    world.broad_phase = saved.broad_phase.clone();
    world.narrow_phase = saved.narrow_phase.clone();
    world.bodies = saved.bodies.clone();
    world.colliders = saved.colliders.clone();
    world.impulse_joints = saved.impulse_joints.clone();
    world.multibody_joints = saved.multibody_joints.clone();
    world.soft_bodies = saved.soft_bodies.clone();
    world.ccd_solver = saved.ccd_solver.clone();
    // A new pipeline forgets the last step's caches; the world keeps its own pool (PH-9b).
    #[cfg(feature = "rapier-parallel")]
    let pool = world.thread_pool();
    world.physics_pipeline = PhysicsPipeline::new();
    #[cfg(feature = "rapier-parallel")]
    world.set_thread_pool(pool);
}

/// The first bytes of a Rapier state in bytes.
const MAGIC: [u8; 8] = *b"rapier\0\0"; // fixed: the mark of this backend's bytes
/// The layout of the bytes after the mark (raised when the order of the parts changes).
const LAYOUT: u32 = 1; // fixed: the layout below
/// The layout with the surfaces that are one-way or move after the parts (PH-14). A world with
/// none is written as layout 1, which every build reads.
const LAYOUT_SURFACES: u32 = 2; // fixed: the layout below
/// The Rapier release whose `serde` layout the payload is: bytes of another release are
/// foreign, never guessed at.
const RAPIER: &str = "0.36.1"; // fixed: the exact pin of the workspace Cargo.toml
/// The width of a Rapier scalar in this build.
#[cfg(feature = "rapier-f32")]
const PRECISION: u8 = 32; // fixed: `rapier3d`, f32
#[cfg(not(feature = "rapier-f32"))]
const PRECISION: u8 = 64; // fixed: `rapier3d-f64`, f64

/// The parts a file keeps, in order; the CCD solver holds only a cache (Rapier skips it).
type Parts = (
    IslandManager,
    BroadPhaseBvh,
    NarrowPhase,
    RigidBodySet,
    ColliderSet,
    ImpulseJointSet,
    MultibodyJointSet,
    SoftBodySet,
);

/// Who wrote bytes this build cannot read, for `ATL-PHYS-0004`.
pub(super) enum Unread {
    /// Another backend, release or precision wrote them.
    Foreign(String),
    /// They are cut, changed or do not decode.
    Damaged(String),
}

/// The bytes of `saved` at `tick`:
///
/// ```text
/// 8  the mark `rapier\0\0`      4  layout (u32)       1  precision (32 or 64)
/// 1  length R of the release    R  Rapier's release   8  tick (u64)
/// 8  FNV-1a 64 of the payload   .. the payload: the parts of `Parts` in the own encoding,
///                                  then (layout 2) the list of the surfaces
/// ```
///
/// # Errors
/// A part Rapier cannot write (none in this release).
pub(super) fn to_bytes(saved: &Saved, tick: u64) -> Result<Vec<u8>, String> {
    let parts = (
        &saved.islands,
        &saved.broad_phase,
        &saved.narrow_phase,
        &saved.bodies,
        &saved.colliders,
        &saved.impulse_joints,
        &saved.multibody_joints,
        &saved.soft_bodies,
    );
    let (layout, payload) = if saved.surfaces.is_empty() {
        (LAYOUT, super::bytes::to_bytes(&parts))
    } else {
        let rows: Vec<SurfaceRow> = saved.surfaces.iter().map(|(k, s)| s.row(*k)).collect();
        (LAYOUT_SURFACES, super::bytes::to_bytes(&(parts, rows)))
    };
    let payload = payload.map_err(|e| e.0)?;
    let mut out = Vec::with_capacity(payload.len() + 40);
    out.extend_from_slice(&MAGIC);
    out.extend_from_slice(&layout.to_le_bytes());
    out.push(PRECISION);
    out.push(RAPIER.len() as u8);
    out.extend_from_slice(RAPIER.as_bytes());
    out.extend_from_slice(&tick.to_le_bytes());
    out.extend_from_slice(&atlas_math::fnv1a64(&payload).to_le_bytes());
    out.extend_from_slice(&payload);
    Ok(out)
}

/// Splits `n` bytes off the front of `bytes`.
fn split<'a>(bytes: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
    let (head, rest) = (bytes.get(..n)?, bytes.get(n..)?);
    *bytes = rest;
    Some(head)
}

fn le_u64(bytes: &mut &[u8]) -> Option<u64> {
    Some(u64::from_le_bytes(split(bytes, 8)?.try_into().ok()?))
}

/// The state and tick `bytes` hold ([`to_bytes`]); nothing is built until all of it reads.
///
/// # Errors
/// [`Unread::Foreign`] for bytes of another backend, layout, precision or Rapier release;
/// [`Unread::Damaged`] for bytes that are cut, whose payload hash differs, or that do not
/// decode.
pub(super) fn from_bytes(bytes: &[u8]) -> Result<(Saved, u64), Unread> {
    let cut = || Unread::Damaged("the state is cut short".to_owned());
    let mut rest = bytes;
    if split(&mut rest, MAGIC.len()) != Some(MAGIC.as_slice()) {
        return Err(Unread::Foreign("another backend".to_owned()));
    }
    let layout = u32::from_le_bytes(
        split(&mut rest, 4)
            .ok_or_else(cut)?
            .try_into()
            .map_err(|_| cut())?,
    );
    let precision = *split(&mut rest, 1)
        .and_then(<[u8]>::first)
        .ok_or_else(cut)?;
    let length = *split(&mut rest, 1)
        .and_then(<[u8]>::first)
        .ok_or_else(cut)?;
    let release = split(&mut rest, usize::from(length)).ok_or_else(cut)?;
    let known = layout == LAYOUT || layout == LAYOUT_SURFACES;
    if !known || precision != PRECISION || release != RAPIER.as_bytes() {
        let release = String::from_utf8_lossy(release);
        let from = format!("rapier {release} f{precision} (layout {layout})");
        return Err(Unread::Foreign(from));
    }
    let tick = le_u64(&mut rest).ok_or_else(cut)?;
    let hash = le_u64(&mut rest).ok_or_else(cut)?;
    if atlas_math::fnv1a64(rest) != hash {
        return Err(Unread::Damaged(
            "its bytes changed after it was saved".to_owned(),
        ));
    }
    let (parts, rows): (Parts, Vec<SurfaceRow>) = if layout == LAYOUT {
        super::bytes::from_bytes(rest).map(|parts| (parts, Vec::new()))
    } else {
        super::bytes::from_bytes(rest)
    }
    .map_err(|e| Unread::Damaged(e.0))?;
    let (
        islands,
        broad_phase,
        narrow_phase,
        bodies,
        colliders,
        impulse_joints,
        multibody_joints,
        soft_bodies,
    ) = parts;
    let saved = Saved {
        islands,
        broad_phase,
        narrow_phase,
        bodies,
        colliders,
        impulse_joints,
        multibody_joints,
        soft_bodies,
        ccd_solver: CCDSolver::default(),
        surfaces: rows.into_iter().map(Surface::from_row).collect(),
    };
    Ok((saved, tick))
}

/// The name of this build's writer, for the errors of foreign bytes.
pub(super) fn this_writer() -> String {
    format!("rapier {RAPIER} f{PRECISION}")
}

/// Hashes a Rapier scalar of either precision (widening `f32` is exact).
fn put<T: Into<f64>>(hasher: &mut StateHasher, value: T) {
    hasher.write_f64(value.into());
}

fn put3(hasher: &mut StateHasher, v: rp::math::Vector) {
    put(hasher, v.x);
    put(hasher, v.y);
    put(hasher, v.z);
}

/// The tick, then every body in handle order: handle, position, rotation, velocities, sleep.
pub(super) fn hash(world: &PhysicsWorld, tick: u64) -> u64 {
    let mut hasher = StateHasher::new();
    hasher.write_u64(tick);
    hasher.write_u64(world.bodies.len() as u64);
    for (handle, body) in world.bodies.iter() {
        let (slot, generation) = handle.into_raw_parts();
        hasher.write_u32(slot);
        hasher.write_u32(generation);
        put3(&mut hasher, body.translation());
        let r = body.rotation();
        for c in [r.x, r.y, r.z, r.w] {
            put(&mut hasher, c);
        }
        put3(&mut hasher, body.linvel());
        put3(&mut hasher, body.angvel());
        hasher.write_u8(u8::from(body.is_sleeping()));
    }
    hasher.finish()
}
