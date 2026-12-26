//! The cameras of a project's scene (design rendering/camera-system, M1): components as data
//! (`Camera`, `CameraFollow`, `CameraShake`, `CameraLayer`, `RenderLayers`, registered by every run) and the system
//! [`CAMERA_SYSTEM`], added when the scene has a camera, which runs after transform
//! propagation in every tick: it moves each
//! follow rig towards its target with damping, adds the shake, lets the director pick the live
//! camera by priority (blending on a switch) and sets [`ActiveCamera`](crate::ActiveCamera),
//! which the extract step draws through; a camera with a `CameraLayer` is never picked: each is
//! drawn over the live one by its order. A scene gives every field of a component it uses. All of it is evaluated in the simulation tick from the
//! tick and the world, so it is the same in a replay; the display blends two ticks.
//!
//! ```text
//! { id: "ent_camera1", transform: { position: [0.0, 3.0, 6.0] }, Camera: { priority: 1, fov_y: 60.0, near: 0.1, far: 1000.0, ortho_height: 0.0 },
//!   CameraFollow: { target: "ent_player1", offset: { x: 0.0, y: 3.0, z: 6.0 }, half_life: 0.15 } }
//! ```

use std::collections::{BTreeMap, BTreeSet};

use atlas_camera::{CameraDirector, CameraState, Candidate, Follow, FollowRig, Lens, Shake};
use atlas_core::{AtlasError, Result};
use atlas_ecs::{Entity, World};
use atlas_math::{fnv1a64, Mat3, Mat4, Quat, Real, Transform, Vec3};
use atlas_reflect::Value;
use atlas_scene::{Links, LocalTransform, WorldMatrix, PROPAGATE_SYSTEM};
use atlas_sim::{SimContext, System};

use crate::camera_stack::{self, Layered};
use crate::camera_turn;
use crate::extract::{is_cut, InterpolationCut};
use crate::host::{ActiveStack, CutCameras};
use crate::project::{ProjectRun, SceneId};
use crate::view_textures::ViewIds;
use crate::ActiveCamera;

/// The name of the camera system.
pub const CAMERA_SYSTEM: &str = "camera"; // fixed: a system name diagnostics and orders use
/// Seconds a switch of the live camera blends over.
const BLEND_SECONDS: Real = 0.5; // fixed: until the director has a setting of its own

pub use atlas_scene::{Camera, CameraFollow, CameraLayer, CameraShake, RenderLayers};

/// The lens of a camera component.
#[must_use]
pub fn lens(camera: &Camera) -> Lens {
    if camera.ortho_height > 0.0 {
        Lens::Orthographic {
            height: camera.ortho_height as Real,
            near: camera.near as Real,
            far: camera.far as Real,
        }
    } else {
        Lens::Perspective {
            fov_y: camera.fov_y.to_radians() as Real,
            near: camera.near as Real,
            far: camera.far as Real,
        }
    }
}

/// A load puts this resource in the simulation and the next tick of the camera system takes it:
/// the cameras start again from the loaded world, as in a new process, so a camera that follows
/// stands at its place at once and never glides to it from where the run in progress had it.
#[cfg(feature = "saves")]
pub(crate) struct CameraCut;

/// One camera of the world this tick.
struct Seen {
    id: String,
    camera: Camera,
    follow: Option<CameraFollow>,
    shake: Option<CameraShake>,
    entity: Entity,
}

/// The state the camera system keeps between ticks. A tick reads the world matrices of the
/// cameras (through their entities) and of their follow targets only, never those of every
/// entity: the targets are found through `ids`, an id-to-entity map built at load. A target
/// that is not in the map, or whose entity no longer carries that id, is looked up with one
/// scan of the scene ids, which refreshes the map.
pub(crate) struct Cameras {
    rigs: BTreeMap<String, FollowRig>,
    director: CameraDirector,
    ids: BTreeMap<String, Entity>,
    /// The scans of the scene ids made after the load (a target the map did not know).
    pub(crate) scans: u64,
    /// The names of the render layers, layer 0 first.
    pub(crate) names: Vec<String>,
    /// The layered cameras of the last tick, in scene id order.
    layered: Vec<Layered>,
    /// The keys of the cameras a cut moved in the last tick.
    cuts: BTreeSet<u64>,
}

/// The entity of every scene id (the last one seen wins for an id given twice).
fn scene_ids(world: &mut World) -> Result<BTreeMap<String, Entity>> {
    let mut ids = BTreeMap::new();
    world.for_each::<(&SceneId,)>(|entity, (id,)| {
        ids.insert(id.0.clone(), entity);
    })?;
    Ok(ids)
}

impl Cameras {
    /// The camera state of `world` at load, with the map of its scene ids.
    ///
    /// # Errors
    /// A failed query of the world.
    pub(crate) fn new(world: &mut World) -> Result<Self> {
        Ok(Self {
            rigs: BTreeMap::new(),
            director: CameraDirector::new(BLEND_SECONDS),
            ids: scene_ids(world)?,
            scans: 0,
            names: Vec::new(),
            layered: Vec::new(),
            cuts: BTreeSet::new(),
        })
    }

    fn run(&mut self, ctx: &mut SimContext<'_>) -> Result<()> {
        #[cfg(feature = "saves")]
        if ctx.resources.remove::<CameraCut>().is_some() {
            self.rigs.clear();
            self.director = CameraDirector::new(BLEND_SECONDS);
        }
        let active = self.update(ctx.world, ctx.tick, ctx.dt as Real)?;
        let layered = std::mem::take(&mut self.layered);
        let (active, stack) = camera_stack::stack(
            ctx.world,
            active,
            layered,
            &self.names,
            ctx.resources.get::<ViewIds>(),
        )?;
        ctx.resources.insert(CutCameras {
            live: self.director.live(),
            keys: std::mem::take(&mut self.cuts),
        });
        ctx.resources.insert(ActiveCamera(active));
        ctx.resources.insert::<Option<ActiveStack>>(stack);
        Ok(())
    }

    /// Steps the rigs and the director for `tick` and returns the live camera, the layered
    /// ones kept for the stack.
    ///
    /// # Errors
    /// A failed query, a layer that is not valid, a lens that is not valid, or a follow target without a world matrix.
    pub(crate) fn update(
        &mut self,
        world: &mut World,
        tick: u64,
        dt: Real,
    ) -> Result<Option<CameraState>> {
        let mut seen: Vec<Seen> = Vec::new();
        world.for_each::<(&SceneId, &Camera)>(|entity, (id, camera)| {
            seen.push(Seen {
                id: id.0.clone(),
                camera: camera.clone(),
                follow: None,
                shake: None,
                entity,
            });
        })?;
        seen.sort_by(|a, b| a.id.cmp(&b.id));
        for camera in &mut seen {
            camera.follow = world.get::<CameraFollow>(camera.entity).cloned();
            camera.shake = world.get::<CameraShake>(camera.entity).cloned();
        }
        let mut candidates = Vec::with_capacity(seen.len());
        self.layered.clear();
        self.cuts.clear();
        // The tick of the picture this tick makes, as a teleport marks it.
        let shown = world.tick() + 1;
        // The parents of a camera are read only in the picture of a cut.
        let mut cut_now = false;
        world.for_each::<(&InterpolationCut,)>(|_, (cut,)| cut_now |= cut.0 == shown)?;
        for camera in seen {
            let state = self.state_of(&camera, world, tick, dt)?;
            let key = fnv1a64(camera.id.as_bytes());
            // A follow camera goes where its target goes; one with a half-life glides there.
            let carrier = match &camera.follow {
                Some(follow) if follow.half_life > 0.0 => None,
                Some(follow) => self.ids.get(&follow.target).copied(),
                None => Some(camera.entity),
            };
            let is_moved = |entity| is_cut(world, Links::new(world), entity, shown);
            if cut_now && carrier.is_some_and(is_moved) {
                self.cuts.insert(key);
            }
            if let Some(layer) = world.get::<CameraLayer>(camera.entity) {
                let layered = Layered::new(layer, (&camera.id, key), state, &self.names)?;
                self.layered.push(layered);
                continue;
            }
            candidates.push(Candidate {
                key,
                priority: camera.camera.priority,
                state,
            });
        }
        Ok(self.director.update(&candidates, dt))
    }

    /// The world matrix of the entity whose scene id is `id`: through the map, and with one
    /// scan of the scene ids when the map does not know it.
    fn place_of(&mut self, world: &mut World, id: &str) -> Result<Option<Mat4>> {
        let known = self
            .ids
            .get(id)
            .copied()
            .filter(|entity| world.get::<SceneId>(*entity).is_some_and(|own| own.0 == id));
        let entity = if known.is_some() {
            known
        } else {
            self.scans += 1;
            self.ids = scene_ids(world)?;
            self.ids.get(id).copied()
        };
        Ok(entity
            .and_then(|entity| world.get::<WorldMatrix>(entity))
            .map(|matrix| matrix.0))
    }

    fn state_of(
        &mut self,
        seen: &Seen,
        world: &mut World,
        tick: u64,
        dt: Real,
    ) -> Result<CameraState> {
        let lens = lens(&seen.camera);
        lens.validate()?;
        let mut state = if let Some(follow) = &seen.follow {
            let target = self.place_of(world, &follow.target)?.ok_or_else(|| {
                AtlasError::NotFound(format!(
                    "the camera {} follows {}, which has no world matrix",
                    seen.id, follow.target
                ))
            })?;
            let target = target.w_axis.truncate();
            let wanted = Follow {
                offset: follow.offset,
                half_life: follow.half_life as Real,
            };
            let rig = self
                .rigs
                .entry(seen.id.clone())
                .or_insert_with(|| FollowRig::new(wanted));
            rig.set_follow(wanted);
            rig.step(target, dt)?;
            // The camera looks at the target plus its look offset (over a shoulder: along the
            // heading, not across it, owner report 2026-12-11).
            rig.state(target + follow.look_offset, lens)
        } else {
            let own = world
                .get::<WorldMatrix>(seen.entity)
                .map_or(Mat4::IDENTITY, |matrix| matrix.0);
            CameraState {
                position: own.w_axis.truncate(),
                rotation: camera_turn::of(world, seen.entity, &own),
                lens,
            }
        };
        if let Some(shake) = &seen.shake {
            if let Some(since) = tick.checked_sub(shake.start_tick) {
                let shake = Shake {
                    amplitude: shake.amplitude as Real,
                    ticks: shake.ticks,
                    seed: shake.seed,
                };
                state.position += shake.offset(since);
            }
        }
        Ok(state)
    }
}

/// Where *Play from here* puts the scene's first camera (studio-ux-v2 PT-5): at `eye`, looking
/// at `target`, level (no roll). On the command line it is `--camera-at <eye> <target>`, each
/// point `x,y,z`. Both points are finite and apart ([`CameraAt::new`] checks it).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraAt {
    /// Where the camera stands.
    pub eye: Vec3,
    /// The point it looks at.
    pub target: Vec3,
}

// Equality of finite numbers is an equivalence, and both points are finite.
impl Eq for CameraAt {}

impl CameraAt {
    /// A camera at `eye` looking at `target`.
    ///
    /// # Errors
    /// `InvalidArgument` when a point is not finite or the two are the same point.
    pub fn new(eye: Vec3, target: Vec3) -> Result<Self> {
        if !eye.is_finite() || !target.is_finite() {
            return Err(AtlasError::InvalidArgument(
                "`--camera-at` needs finite points".into(),
            ));
        }
        if eye == target {
            return Err(AtlasError::InvalidArgument(
                "`--camera-at` needs an eye apart from its target".into(),
            ));
        }
        Ok(Self { eye, target })
    }

    /// Reads the two points of `--camera-at` (`x,y,z` each).
    ///
    /// # Errors
    /// `InvalidArgument` for a point that is not three numbers, and as [`CameraAt::new`].
    pub fn parse(eye: &str, target: &str) -> Result<Self> {
        Self::new(point(eye)?, point(target)?)
    }

    /// The two points as `--camera-at` takes them; [`CameraAt::parse`] reads them back exactly.
    #[must_use]
    pub fn args(&self) -> [String; 2] {
        let text = |p: Vec3| format!("{},{},{}", p.x, p.y, p.z);
        [text(self.eye), text(self.target)]
    }

    /// The rotation of a camera at the eye looking at the target (it looks along its `-z`), with
    /// its right axis level; looking straight up or down, its right axis is the world's `x`.
    #[must_use]
    pub fn rotation(&self) -> Quat {
        let back = (self.eye - self.target).normalize();
        let right = Vec3::Y.cross(back);
        let right = if right.length_squared() > LEVEL_EPSILON {
            right.normalize()
        } else {
            Vec3::X
        };
        Quat::from_mat3(&Mat3::from_cols(right, back.cross(right), back))
    }
}

/// Below this squared length the right axis of a camera at [`CameraAt`] is the world's `x`.
const LEVEL_EPSILON: Real = 1e-18; // fixed: the view axis is within a nanoradian of vertical

/// A point `x,y,z`.
fn point(text: &str) -> Result<Vec3> {
    let bad = || AtlasError::InvalidArgument(format!("`{text}` is not a point `x,y,z`"));
    let parts: Vec<Real> = text
        .split(',')
        .map(|n| n.trim().parse::<Real>().map_err(|_| bad()))
        .collect::<Result<_>>()?;
    match parts[..] {
        [x, y, z] => Ok(Vec3::new(x, y, z)),
        _ => Err(bad()),
    }
}

impl ProjectRun {
    /// *Play from here*: puts the scene's first camera (the one the director shows at the start:
    /// the highest priority, then the director's order; a layered camera only when there is no
    /// other) where `at` says, before the first tick.
    /// A camera under a parent is placed in the world all the same. Returns its scene id, or
    /// `None` when the scene has no camera.
    ///
    /// # Errors
    /// A failed query or transform propagation of the world.
    pub fn place_camera(&mut self, at: &CameraAt) -> Result<Option<String>> {
        let world = &mut self.host.sim_mut().world;
        let mut cameras = Vec::new();
        world.for_each::<(&SceneId, &Camera)>(|entity, (id, camera)| {
            cameras.push((entity, id.0.clone(), camera.priority));
        })?;
        let rank = |(entity, id, priority): &(Entity, String, i64)| match world
            .get::<CameraLayer>(*entity)
        {
            None => {
                let hash = fnv1a64(id.as_bytes());
                (false, priority.saturating_neg(), hash, String::new())
            }
            Some(layer) => (true, layer.order, 0, id.clone()),
        };
        let first = cameras.iter().min_by_key(|c| rank(c)).cloned();
        let Some((entity, id, _)) = first else {
            return Ok(None);
        };
        let mut place = Mat4::from_rotation_translation(at.rotation(), at.eye);
        if let Some(parent) = Links::new(world).parent(entity) {
            // The world matrices are written by the first tick; the parent's is needed now.
            atlas_scene::propagate(world)?;
            // One whose transform is off keeps an old matrix and places nothing.
            let placing = Links::new(world).transform(parent);
            if let Some(matrix) = placing.and_then(|_| world.get::<WorldMatrix>(parent)) {
                place = matrix.0.inverse() * place;
            }
        }
        let (scale, rotation, translation) = place.to_scale_rotation_translation();
        let local = LocalTransform(Transform {
            translation,
            rotation,
            scale,
        });
        world.insert(entity, local);
        Ok(Some(id))
    }
}

/// Adds an empty [`ActiveCamera`](crate::ActiveCamera) to `sim` and, when its world holds a
/// [`Camera`], the camera system (after transform propagation) with the map of the scene ids
/// at load; a scene without a camera runs no camera system and draws the default view. `scene` is
/// the document of the scene and `names`
/// are the render layers of the project, layer 0 first.
///
/// # Errors
/// `ATL-SCENE-0021` for an unknown render layer, `ATL-SCENE-0022` for a bad word of a
/// `CameraLayer`, `ATL-SCENE-0023` to `0025` for the view textures ([`crate::view_textures`]); a
/// failed query of the world.
pub(crate) fn add_camera(
    sim: &mut atlas_sim::Simulation,
    scene: &Value,
    names: &[String],
) -> Result<()> {
    camera_stack::check(&mut sim.world, scene, names)?;
    sim.resources.insert(ActiveCamera(None));
    let mut any = false;
    sim.world.for_each::<(&Camera,)>(|_, _| any = true)?;
    if !any {
        return Ok(());
    }
    let mut cameras = Cameras::new(&mut sim.world)?;
    cameras.names = names.to_vec();
    sim.add(
        System::new(CAMERA_SYSTEM, move |ctx| cameras.run(ctx))
            .in_group(crate::project::WORLD_GROUP)
            .after(PROPAGATE_SYSTEM),
    );
    Ok(())
}
