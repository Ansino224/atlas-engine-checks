//! The view textures of a run (SCP-6): which entities show the texture of a camera
//! (`view:<name>`), the order their cameras are drawn in (a texture before what shows it) and
//! the names, loops and numbers refused, at load and again when a script changes a camera. Only
//! a scene that has such a camera or such a picture comes here.

use std::collections::{BTreeMap, BTreeSet};

use atlas_core::{err, Result};
use atlas_ecs::{Entity, World};
use atlas_reflect::Value;
use atlas_scene::errors::{UNKNOWN_VIEW_TEXTURE, VIEW_TEXTURE_LIMIT, VIEW_TEXTURE_LOOP};
#[cfg(feature = "game-ui")]
use atlas_scene::CameraLayer;
use atlas_scene::{view_name, MAX_VIEWS};

use crate::project::SceneId;
use crate::scene_draw::fields_by_id;
use crate::{entity_key, Drawable};

/// The texture ids of the view textures the meshes of the scene show, by name: a resource the
/// load of the scene's meshes sets and the camera system reads.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ViewIds(pub(crate) BTreeMap<String, usize>);

/// An entity that shows a view texture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Reader {
    /// Its key in a snapshot.
    key: u64,
    id: String,
    view: String,
}

/// The entities of `world` whose `Mesh` in the scene `document` shows a view texture, in scene id
/// order (what a mesh draws is resolved from the document, as `scene_draw::load` does).
///
/// # Errors
/// A failed query.
pub(crate) fn readers(world: &mut World, document: &Value) -> Result<Vec<Reader>> {
    let mut shown = BTreeMap::new();
    for (id, fields) in fields_by_id(document) {
        let mesh = atlas_scene_render::field(fields, atlas_scene_render::MESH);
        if let Some(Value::Str(texture)) = mesh.and_then(|m| m.field("texture")) {
            shown.extend(view_name(texture).map(|view| (id, view)));
        }
    }
    if shown.is_empty() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    world.for_each::<(&SceneId,)>(|entity, (id,)| {
        if let Some(view) = shown.get(id.0.as_str()) {
            out.push(Reader {
                key: entity_key(entity),
                id: id.0.clone(),
                view: (*view).to_owned(),
            });
        }
    })?;
    out.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(out)
}

/// The entities whose [`Drawable`] shows one of the view textures `ids` now, in entity order:
/// those a script or a crate made are here, those that were despawned are not.
///
/// # Errors
/// A failed query.
pub(crate) fn drawn_readers(world: &mut World, ids: &ViewIds) -> Result<Vec<Reader>> {
    let mut seen: Vec<(Entity, &String)> = Vec::new();
    world.for_each::<(&Drawable,)>(|entity, (drawable,)| {
        for texture in drawable.0.iter().filter_map(|part| part.texture) {
            let shown = ids.0.iter().find(|(_, id)| **id == texture);
            seen.extend(shown.map(|(view, _)| (entity, view)));
        }
    })?;
    let mut out: Vec<Reader> = seen
        .into_iter()
        .map(|(entity, view)| Reader {
            key: entity_key(entity),
            id: name_of(world, entity),
            view: view.clone(),
        })
        .collect();
    out.sort_by_key(|r| r.key);
    out.dedup();
    Ok(out)
}

/// What an error calls `entity`: its scene id, or that it was made in the run.
pub(crate) fn name_of(world: &World, entity: Entity) -> String {
    world.get::<SceneId>(entity).map_or_else(
        || format!("an entity made in the run ({entity:?})"),
        |id| id.0.clone(),
    )
}

/// The names of the view textures the cameras of `world` draw into.
#[cfg(feature = "game-ui")]
pub(crate) fn names(world: &World) -> BTreeSet<String> {
    let of = |e| world.get::<CameraLayer>(e)?.view().map(str::to_owned);
    world.iter_entities().filter_map(of).collect()
}

/// Refuses `name`, shown by `owner`, when it is not one of the view textures `known`.
///
/// # Errors
/// `ATL-SCENE-0024`.
pub(crate) fn check_name<'a>(
    owner: &str,
    name: &str,
    mut known: impl Iterator<Item = &'a String> + Clone,
) -> Result<()> {
    if known.clone().any(|k| k == name) {
        return Ok(());
    }
    let first = known.next().map_or("no view texture", String::as_str);
    let list = known.fold(first.to_owned(), |list, k| format!("{list}, {k}"));
    Err(err!(
        UNKNOWN_VIEW_TEXTURE,
        owner = owner,
        name = name,
        known = list
    ))
}

/// Checks what the meshes of a scene show against the views of its cameras (`draws`, the layers
/// drawn into each), at load.
///
/// # Errors
/// `ATL-SCENE-0024` for a name no camera draws into; as [`order`].
pub(crate) fn check(
    draws: &BTreeMap<String, u32>,
    readers: &[Reader],
    masks: &BTreeMap<u64, u32>,
) -> Result<()> {
    for r in readers {
        check_name(&format!("Entity `{}`", r.id), &r.view, draws.keys())?;
    }
    order(draws, readers, masks).map(drop)
}

/// The views in the order they are drawn: each after the views its cameras see, by name when
/// nothing decides. `masks` are the layers of the entities that name theirs, by key.
///
/// # Errors
/// `ATL-SCENE-0025` for more than [`MAX_VIEWS`]; `ATL-SCENE-0023` when a view is seen by its own
/// cameras, at once or through other views.
pub(crate) fn order<'a>(
    draws: &'a BTreeMap<String, u32>,
    readers: &'a [Reader],
    masks: &BTreeMap<u64, u32>,
) -> Result<Vec<&'a str>> {
    if let Some(view) = draws.keys().nth(MAX_VIEWS) {
        return Err(err!(
            VIEW_TEXTURE_LIMIT,
            view = view,
            what = "the number of view textures of the scene",
            value = draws.len(),
            limit = format!("at most {MAX_VIEWS}")
        ));
    }
    let mut walk = Walk {
        draws,
        readers,
        masks,
        done: BTreeSet::new(),
        order: Vec::with_capacity(draws.len()),
        path: Vec::new(),
    };
    for view in draws.keys() {
        walk.visit(view)?;
    }
    Ok(walk.order)
}

/// The walk of [`order`]: the views on the way to the one looked at, each with the entity
/// through which its cameras see the next.
struct Walk<'a, 'm> {
    draws: &'a BTreeMap<String, u32>,
    readers: &'a [Reader],
    masks: &'m BTreeMap<u64, u32>,
    done: BTreeSet<&'a str>,
    order: Vec<&'a str>,
    path: Vec<(&'a str, &'a str)>,
}

impl<'a> Walk<'a, '_> {
    /// Puts `view` in the order after every view its cameras see.
    fn visit(&mut self, view: &'a str) -> Result<()> {
        if let Some(from) = self.path.iter().position(|(v, _)| *v == view) {
            let seen = |(v, id): &(&str, &str)| format!("the camera of `{v}` draws `{id}`, ");
            let path: String = self.path.iter().skip(from).map(seen).collect();
            return Err(err!(
                VIEW_TEXTURE_LOOP,
                view = view,
                path = format!("{path}which shows `{view}`")
            ));
        }
        let Some(layers) = self.draws.get(view).filter(|_| !self.done.contains(view)) else {
            return Ok(());
        };
        for r in self.readers {
            if self.masks.get(&r.key).copied().unwrap_or(1) & layers != 0 {
                self.path.push((view, &r.id));
                self.visit(&r.view)?;
                self.path.pop();
            }
        }
        self.done.insert(view);
        self.order.push(view);
        Ok(())
    }
}
