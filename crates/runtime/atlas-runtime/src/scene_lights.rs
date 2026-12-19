//! The scene's point and spot lights in a run: each entity with a `Light` field is read at load
//! through `atlas_scene_render::entity_light` (the path the Studio viewport uses) at the
//! entity's world matrix, and read again after a tick that moved it. A light that does not fit
//! is one warning line with its code (`ATL-DRAW-0004`) and is not drawn, as in the Studio; a
//! light whose entity is despawned is dropped. An entity made in a run lights with the `Light`
//! component, read after each tick by the same function (SPN-2). The run hands the list to every
//! snapshot, and the window's presenter gives it to the renderer with `apply_lights`.

use std::any::TypeId;

use atlas_core::Result;
use atlas_ecs::{Entity, World};
use atlas_math::Mat4;
use atlas_reflect::{Reflect as _, Value};
use atlas_render::LocalLight;
use atlas_scene::{Light, LocalTransform, Parent, WorldMatrix};
use atlas_scene_render::{entity_light, LIGHT};

use crate::project::SceneId;
use crate::scene_draw::fields_by_id;

/// One light entity: its component as the scene wrote it and where it was last read.
#[derive(Clone, Debug)]
struct Lamp {
    entity: Entity,
    id: String,
    fields: Vec<(String, Value)>,
    at: Mat4,
}

/// A light of an entity made in the run: its component and place when it was read, and what
/// was read (`None` for a light that does not fit).
#[derive(Clone, Debug)]
struct MadeLamp {
    light: Light,
    at: Mat4,
    read: Option<LocalLight>,
}

/// The lights of a run: the scene's in entity id order, then those of the entities made in the
/// run in entity order.
#[derive(Clone, Debug, Default)]
pub(crate) struct SceneLights {
    lamps: Vec<Lamp>,
    made: std::collections::BTreeMap<Entity, MadeLamp>,
    lights: Vec<LocalLight>,
}

/// The world matrix of `entity`: its [`WorldMatrix`] once propagation has run, before that the
/// product of the local transforms up its parents (the product propagation computes; a parent
/// that is gone or has no transform ends the chain, as propagation places such a child as a
/// root). An entity without a transform is at the origin.
fn placed(world: &World, entity: Entity) -> Mat4 {
    if let Some(m) = world.get::<WorldMatrix>(entity) {
        return m.0;
    }
    let mut chain = Vec::new();
    let mut at = Some(entity);
    while let Some(e) = at {
        let Some(local) = world.get::<LocalTransform>(e) else {
            break;
        };
        if chain.len() > world.len() {
            break;
        }
        chain.push(local.0.matrix());
        at = world
            .get::<Parent>(e)
            .map(|p| p.0)
            .filter(|p| world.is_alive(*p));
    }
    let mut down = chain.into_iter().rev();
    let root = down.next().unwrap_or(Mat4::IDENTITY);
    down.fold(root, |world, local| world * local)
}

impl SceneLights {
    /// The lights of the entities of `world` whose scene entity (in `scene`, the document as
    /// read) has a `Light`, and one warning line per light that does not fit.
    ///
    /// # Errors
    /// A failed query of the scene ids.
    pub(crate) fn load(scene: &Value, world: &mut World) -> Result<(Self, Vec<String>)> {
        let mut entities = std::collections::BTreeMap::new();
        world.for_each::<(&SceneId,)>(|entity, (id,)| {
            entities.insert(id.0.clone(), entity);
        })?;
        let mut out = Self::default();
        let mut lines = Vec::new();
        for (id, fields) in fields_by_id(scene) {
            let (Some(entity), Some((_, value))) =
                (entities.get(id), fields.iter().find(|(k, _)| k == LIGHT))
            else {
                continue;
            };
            let fields = vec![(LIGHT.to_owned(), value.clone())];
            let at = placed(world, *entity);
            match entity_light(id, &fields, &at) {
                Some(Ok(light)) => {
                    out.lamps.push(Lamp {
                        entity: *entity,
                        id: id.to_owned(),
                        fields,
                        at,
                    });
                    out.lights.push(light);
                }
                Some(Err(error)) => lines.push(format!("atlas run: warning: {error}")),
                None => {}
            }
        }
        Ok((out, lines))
    }

    /// The lights now.
    pub(crate) fn lights(&self) -> &[LocalLight] {
        &self.lights
    }

    /// Reads again every light whose entity moved, and drops those whose entity is gone; then the
    /// lights of the entities made in the run ([`SceneLights::refresh_made`]). Returns one
    /// warning line per made light that does not fit.
    ///
    /// # Errors
    /// None in practice: a light that loaded keeps its component, so it reads again.
    pub(crate) fn refresh(&mut self, world: &World) -> Result<Vec<String>> {
        let before = self.lamps.len();
        self.lamps.retain(|lamp| world.is_alive(lamp.entity));
        let mut changed = self.lamps.len() != before;
        for lamp in &mut self.lamps {
            let at = placed(world, lamp.entity);
            if at != lamp.at {
                lamp.at = at;
                changed = true;
            }
        }
        let (made, lines) = self.refresh_made(world);
        if changed || made {
            let scene = self
                .lamps
                .iter()
                .filter_map(|lamp| entity_light(&lamp.id, &lamp.fields, &lamp.at));
            let mut lights = scene.collect::<Result<Vec<_>>>()?;
            lights.extend(self.made.values().filter_map(|m| m.read));
            self.lights = lights;
        }
        Ok(lines)
    }

    /// The lights of the entities made in the run that carry a `Light` component (SPN-2), in
    /// entity order after the scene's: one new, changed or moved is read again, one gone or
    /// without its component is dropped. Whether any changed, and a warning line per light that
    /// does not fit (it is not drawn).
    fn refresh_made(&mut self, world: &World) -> (bool, Vec<String>) {
        let known_before = self.made.len();
        let (mut seen, mut changed, mut lines) = (0, false, Vec::new());
        world.for_each_chunk_view(|chunk| {
            let Some(lights) = chunk
                .column(TypeId::of::<Light>())
                .and_then(|c| c.downcast_ref::<Vec<Light>>())
            else {
                return;
            };
            let on = |row| !chunk.is_disabled(TypeId::of::<Light>(), row);
            for (row, (entity, light)) in chunk.entities().iter().zip(lights).enumerate() {
                // A light switched off (CE-1) is not seen, so it is dropped.
                if !on(row) {
                    continue;
                }
                let at = placed(world, *entity);
                let known = self.made.get(entity);
                seen += usize::from(known.is_some());
                if known.is_some_and(|k| k.light == *light && k.at == at) {
                    continue;
                }
                let id = crate::scene_draw::made_name(world, *entity);
                let fields = [(LIGHT.to_owned(), light.to_value())];
                let read = match entity_light(&id, &fields, &at) {
                    Some(Ok(read)) => Some(read),
                    Some(Err(error)) => {
                        // Said once per new light, not again each time it moves.
                        if known.is_none_or(|k| k.light != *light) {
                            lines.push(format!("atlas run: warning: {error}"));
                        }
                        None
                    }
                    None => None,
                };
                let lamp = MadeLamp {
                    light: light.clone(),
                    at,
                    read,
                };
                self.made.insert(*entity, lamp);
                changed = true;
            }
        });
        // A known lamp not seen: its entity is gone or lost its light.
        if seen < known_before {
            self.made
                .retain(|entity, _| world.is_enabled::<Light>(*entity) == Some(true));
            changed = true;
        }
        (changed, lines)
    }
}
