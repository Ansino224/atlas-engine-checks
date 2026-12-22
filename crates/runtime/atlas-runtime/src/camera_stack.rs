//! The render layers and the layered cameras of a run (scene-kinds design section 5.2), read by
//! the camera system every tick: which cameras carry a `CameraLayer`, in draw order, and the
//! layers of the entities that name theirs. A bad layer name or word is refused at load with its
//! code, and a value a script spoils later fails the tick the same way. The cameras whose target is
//! a view texture (SCP-6, `view_textures`) are stacked apart, a picture per texture.

use std::collections::BTreeMap;

use atlas_camera::CameraState;
use atlas_core::Result;
use atlas_ecs::World;
use atlas_reflect::Value;
use atlas_render::{CameraClear, StackCamera, ViewSize};
use atlas_scene::{CameraLayer, RenderLayers};

use crate::host::{render_camera, ActiveStack};
use crate::project::SceneId;
use crate::view_textures::{self, Reader, ViewIds};
use crate::{entity_key, SnapshotStack, SnapshotView};

/// A camera of the scene with a `CameraLayer`, its fields resolved.
pub(crate) struct Layered {
    /// The hash of its scene id, which tells it apart between two ticks.
    pub(crate) key: u64,
    pub(crate) order: i64,
    pub(crate) state: CameraState,
    pub(crate) layers: u32,
    pub(crate) clear: CameraClear,
    /// The view texture it draws into (`None`: the window).
    pub(crate) view: Option<(String, ViewSize)>,
}

/// The size of the view texture of `layer`, whose values are checked.
fn view_size(layer: &CameraLayer) -> ViewSize {
    if layer.view_fraction > 0.0 {
        return ViewSize::Window(layer.view_fraction);
    }
    let side = |pixels: i64| u32::try_from(pixels).unwrap_or(1);
    ViewSize::Fixed(side(layer.view_width), side(layer.view_height))
}

impl Layered {
    /// `layer` of the camera `id` at `state`, with the layers named by `names`.
    ///
    /// # Errors
    /// `ATL-SCENE-0021` for an unknown layer, `ATL-SCENE-0022` for a word that is not one of a
    /// field's, `ATL-SCENE-0025` for a size out of range.
    pub(crate) fn new(
        layer: &CameraLayer,
        (id, key): (&str, u64),
        state: CameraState,
        names: &[String],
    ) -> Result<Self> {
        layer.validate(id)?;
        Ok(Self {
            key,
            order: layer.order,
            state,
            layers: layer.mask(id, names)?,
            clear: match layer.clear.as_str() {
                "colour" => CameraClear::Colour,
                "none" => CameraClear::None,
                _ => CameraClear::Depth,
            },
            view: layer.view().map(|name| (name.to_owned(), view_size(layer))),
        })
    }
}

/// Checks the layers of every entity of `world` and the view textures they show in the document
/// `scene` at load, drawn
/// this tick or not.
///
/// # Errors
/// As [`Layered::new`] and [`view_textures::check`]; a failed query.
pub(crate) fn check(world: &mut World, scene: &Value, names: &[String]) -> Result<()> {
    let masks = layer_masks(world, names)?;
    let mut draws = BTreeMap::new();
    let mut bad = Ok(());
    world.for_each::<(&SceneId, &CameraLayer)>(|_, (id, layer)| {
        if bad.is_ok() {
            bad = layer
                .validate(&id.0)
                .and_then(|()| layer.mask(&id.0, names))
                .map(|mask| {
                    if let Some(view) = layer.view() {
                        *draws.entry(view.to_owned()).or_default() |= mask;
                    }
                });
        }
    })?;
    bad?;
    let readers = view_textures::readers(world, scene)?;
    view_textures::check(&draws, &readers, &masks)
}

/// The layers of every entity with a `RenderLayers`, by its key in a snapshot.
fn layer_masks(world: &mut World, names: &[String]) -> Result<BTreeMap<u64, u32>> {
    let mut masks = BTreeMap::new();
    let mut bad = None;
    world.for_each::<(&RenderLayers,)>(|entity, (layers,)| match layers.mask("", names) {
        Ok(mask) => drop(masks.insert(entity_key(entity), mask)),
        Err(_) if bad.is_none() => bad = Some((entity, layers.clone())),
        Err(_) => {}
    })?;
    if let Some((entity, layers)) = bad {
        layers.mask(&view_textures::name_of(world, entity), names)?;
    }
    Ok(masks)
}

/// The first of `cameras` as the base of a picture (its state, and a stack with its layers and
/// the sky behind it unless it clears the colour) and the rest drawn over it.
fn over_lowest(cameras: &[Layered]) -> Option<(CameraState, SnapshotStack)> {
    let (lowest, above) = cameras.split_first()?;
    let mut stack = SnapshotStack {
        base_layers: lowest.layers,
        sky: lowest.clear != CameraClear::Colour,
        ..SnapshotStack::default()
    };
    put_over(&mut stack, above);
    Some((lowest.state, stack))
}

/// Draws `cameras` over the base of `stack`, in their order.
fn put_over(stack: &mut SnapshotStack, cameras: &[Layered]) {
    stack.keys = cameras.iter().map(|c| c.key).collect();
    stack.cameras = cameras
        .iter()
        .map(|c| StackCamera {
            camera: render_camera(&c.state),
            layers: c.layers,
            clear: c.clear,
        })
        .collect();
}

/// The main camera and the stack of a tick. `cameras` (in scene id order) are drawn by their
/// order; without a `main` camera the lowest takes its place, with its own layers and the sky
/// behind it unless it clears the colour. The cameras of each view texture are a picture of their
/// own the same way, shown through the texture ids `ids`. No stack when every
/// entity is drawn by one camera.
///
/// # Errors
/// `ATL-SCENE-0021` for an unknown layer of an entity; as [`view_textures::order`]; a failed
/// query.
pub(crate) fn stack(
    world: &mut World,
    main: Option<CameraState>,
    mut cameras: Vec<Layered>,
    names: &[String],
    ids: Option<&ViewIds>,
) -> Result<(Option<CameraState>, Option<ActiveStack>)> {
    if cameras.is_empty() {
        return Ok((main, None));
    }
    cameras.sort_by_key(|c| c.order);
    let (into_views, window): (Vec<_>, Vec<_>) =
        cameras.into_iter().partition(|c| c.view.is_some());
    let mut base = main;
    let mut base_key = None;
    let mut stack = SnapshotStack::default();
    if main.is_some() {
        put_over(&mut stack, &window);
    } else if let Some((lowest, over)) = over_lowest(&window) {
        base = Some(lowest);
        base_key = window.first().map(|camera| camera.key);
        stack = over;
    }
    let layers = layer_masks(world, names)?;
    if !into_views.is_empty() {
        let readers = match ids {
            Some(ids) => view_textures::drawn_readers(world, ids)?,
            None => Vec::new(),
        };
        stack.views = views(into_views, &readers, &layers, ids)?;
    }
    Ok((
        base,
        Some(ActiveStack {
            stack,
            layers,
            base: base_key,
        }),
    ))
}

/// The pictures of `cameras`, each with a view texture, in the order they are drawn.
fn views(
    cameras: Vec<Layered>,
    readers: &[Reader],
    layers: &BTreeMap<u64, u32>,
    ids: Option<&ViewIds>,
) -> Result<Vec<SnapshotView>> {
    let mut groups: BTreeMap<String, Vec<Layered>> = BTreeMap::new();
    let mut draws: BTreeMap<String, u32> = BTreeMap::new();
    for mut camera in cameras {
        // The name is the group's; the size stays with the camera.
        let Some((name, _)) = camera.view.as_mut().map(|(n, s)| (std::mem::take(n), s)) else {
            continue;
        };
        *draws.entry(name.clone()).or_default() |= camera.layers;
        groups.entry(name).or_default().push(camera);
    }
    let order = view_textures::order(&draws, readers, layers)?;
    let picture = |name: &&str| {
        let cameras = groups.get(*name)?;
        let lowest = cameras.first()?;
        let (state, stack) = over_lowest(cameras)?;
        Some(SnapshotView {
            name: (*name).to_owned(),
            texture: ids.and_then(|ids| ids.0.get(*name).copied()),
            size: lowest.view.as_ref()?.1,
            camera: render_camera(&state),
            key: lowest.key,
            stack,
        })
    };
    Ok(order.iter().filter_map(picture).collect())
}
