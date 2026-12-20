//! The camera components of a scene as data (design rendering/camera-system, M1): [`Camera`],
//! [`CameraFollow`] and [`CameraShake`], and the render layers and camera stack of
//! studio/scene-kinds section 5.2: [`RenderLayers`] and [`CameraLayer`]. A project run evaluates them (`atlas-runtime`'s camera
//! system); the Studio edits them. A scene gives every field of a component it uses.
//!
//! ```text
//! { id: "ent_camera1", transform: { position: [0.0, 3.0, 6.0] }, Camera: { priority: 1, fov_y: 60.0, near: 0.1, far: 1000.0, ortho_height: 0.0 },
//!   CameraFollow: { target: "ent_player1", offset: { x: 0.0, y: 3.0, z: 6.0 }, half_life: 0.15 } }
//! ```

use atlas_core::{err, Result};
use atlas_math::Vec3;

use crate::errors::{BAD_CAMERA_LAYER, UNKNOWN_RENDER_LAYER, VIEW_TEXTURE_LIMIT};

/// What starts the name of a view texture where a picture is named (the `texture` of a `Mesh`,
/// the `image` of an interface element): `view:map` is what the cameras whose
/// [`CameraLayer::target`] is `map` draw. A project path cannot hold a colon.
pub const VIEW_PREFIX: &str = "view:"; // fixed: the one spelling of SCP-6
/// The largest side of a view texture, in pixels.
pub const MAX_VIEW_SIDE: i64 = 4096; // fixed: the limit of the renderer (`atlas_render::MAX_VIEW_SIDE`)
/// How many view textures a scene can have.
pub const MAX_VIEWS: usize = 8; // fixed: each is a picture drawn every frame
/// The longest name of a view texture.
const MAX_VIEW_NAME: usize = 32; // fixed: a name a person reads

/// The name of the view texture `picture` names (`view:<name>`), or `None` for a file.
#[must_use]
pub fn view_name(picture: &str) -> Option<&str> {
    picture.strip_prefix(VIEW_PREFIX)
}

/// A camera of the scene. The camera with the highest `priority` is drawn through (the lower
/// scene id hash on a tie); `ortho_height` above 0 makes it orthographic.
#[derive(Clone, Debug, PartialEq)]
pub struct Camera {
    /// Higher is drawn first.
    pub priority: i64,
    /// Vertical field of view in degrees (perspective).
    pub fov_y: f64,
    /// Near plane distance.
    pub near: f64,
    /// Far plane distance.
    pub far: f64,
    /// Height of the view in world units; above 0 the lens is orthographic.
    pub ortho_height: f64,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            priority: 0,
            fov_y: 60.0,
            near: 0.1,
            far: 1_000.0,
            ortho_height: 0.0,
        }
    }
}
atlas_reflect::reflect!(Camera: Persisted {
    priority: i64,
    fov_y: f64 [range(1.0, 179.0), step(0.5), unit("deg"), default(60.0)],
    near: f64 [range(0.0001, 1.0e6), step(0.01), unit("m"), default(0.1)],
    far: f64 [range(0.0001, 1.0e9), step(1.0), unit("m"), default(1_000.0)],
    ortho_height: f64 [range(0.0, 1.0e6), step(0.1), unit("m")]
});

/// The camera follows the entity whose scene id is `target`, standing at `offset` from it and
/// covering half the way to there every `half_life` seconds; it looks at the target plus
/// `look_offset` (a camera over a shoulder looks past it, along the heading).
#[derive(Clone, Debug, PartialEq)]
pub struct CameraFollow {
    /// The scene id of the entity to follow.
    pub target: String,
    /// Where the camera stands, relative to the target.
    pub offset: Vec3,
    /// Seconds to cover half the way (0: rigid).
    pub half_life: f64,
    /// The point the camera looks at, relative to the target (zero: the target itself).
    pub look_offset: Vec3,
}

impl Default for CameraFollow {
    fn default() -> Self {
        Self {
            target: String::new(),
            offset: Vec3::new(0.0, 3.0, 6.0),
            half_life: 0.15,
            look_offset: Vec3::ZERO,
        }
    }
}
atlas_reflect::reflect!(CameraFollow: Persisted {
    target: String,
    offset: Vec3 [unit("m"), default(Vec3::new(0.0, 3.0, 6.0))],
    half_life: f64 [range(0.0, 60.0), step(0.01), unit("s"), default(0.15)],
    look_offset: Vec3 [unit("m"), default(Vec3::ZERO)]
});

/// A shake of the camera that starts at `start_tick` and fades over `ticks` ticks (a system
/// starts one by setting `start_tick` to the current tick).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CameraShake {
    /// The largest offset on each axis at the start.
    pub amplitude: f64,
    /// How many ticks it lasts.
    pub ticks: u64,
    /// The seed of its noise.
    pub seed: u64,
    /// The tick it starts at.
    pub start_tick: u64,
}
atlas_reflect::reflect!(CameraShake: Persisted {
    amplitude: f64 [range(0.0, 1.0e3), step(0.01), unit("m")],
    ticks: u64,
    seed: u64,
    start_tick: u64
});

/// The render layers an entity is on: a [`CameraLayer`] draws the layers of its mask only. An
/// entity without this component, or with an empty list, is on layer 0, `default`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RenderLayers {
    /// The layers, separated by commas: names of the project's `render.layer_names`, or
    /// numbers from 0 to 31 (empty: `default`).
    pub layers: String,
}
atlas_reflect::reflect!(RenderLayers: Persisted { layers: String [default(String::new())] });

impl RenderLayers {
    /// The bit mask of the layers; `entity` names the owner in the error and layer `k` is
    /// `names[k]`.
    ///
    /// # Errors
    /// `ATL-SCENE-0021` for a layer that is neither a known name nor a number from 0 to 31.
    pub fn mask(&self, entity: &str, names: &[String]) -> Result<u32> {
        layer_mask(&self.layers, (entity, "RenderLayers"), names, 1)
    }
}

/// On a [`Camera`]: it is drawn over the main camera instead of competing with it, or into a
/// view texture a mesh or an interface image shows. Every camera with this component draws each
/// frame, by `order` (the scene id on a tie).
#[derive(Clone, Debug, PartialEq)]
pub struct CameraLayer {
    /// Higher is drawn later, on top.
    pub order: i64,
    /// The render layers it draws, separated by commas as in [`RenderLayers`] (empty: every
    /// layer).
    pub layers: String,
    /// One of [`CameraLayer::CLEARS`]: what it clears before it draws. `depth` draws over the
    /// picture below, `none` is also hidden by it, `colour` replaces it.
    pub clear: String,
    /// One of [`CameraLayer::SORTS`]: how it orders what it draws. A mesh is ordered by depth
    /// under both.
    pub sort: String,
    /// What it draws into: `window`, or the name of a view texture, which `view:<name>` shows.
    /// The cameras of one texture are a stack; the one with the lowest `order` gives its size.
    pub target: String,
    /// The width of the view texture in pixels, 1 to [`MAX_VIEW_SIDE`].
    pub view_width: i64,
    /// The height of the view texture in pixels, 1 to [`MAX_VIEW_SIDE`].
    pub view_height: i64,
    /// Above 0, the view texture is this fraction of each side of the window instead, up to 1.
    pub view_fraction: f64,
}

impl CameraLayer {
    /// What a layered camera can clear.
    pub const CLEARS: &'static [&'static str] = &["colour", "depth", "none"]; // fixed: scene-kinds section 5.2
    /// How a layered camera can sort.
    pub const SORTS: &'static [&'static str] = &["depth", "canvas"]; // fixed: scene-kinds section 5.2
    /// The target that is the window and not a view texture.
    pub const WINDOW: &'static str = "window"; // fixed: scene-kinds section 5.2

    /// The name of the view texture it draws into (`None`: it draws into the window).
    #[must_use]
    pub fn view(&self) -> Option<&str> {
        (self.target != Self::WINDOW).then_some(self.target.as_str())
    }

    /// Checks the words and the sizes of the component; `entity` names the owner in the error.
    ///
    /// # Errors
    /// `ATL-SCENE-0022` for a `clear` or `sort` that is not one of its words or a `target` that
    /// is no name; `ATL-SCENE-0025` for a view texture of a size out of range.
    pub fn validate(&self, entity: &str) -> Result<()> {
        for (field, value, known) in [
            ("clear", &self.clear, Self::CLEARS),
            ("sort", &self.sort, Self::SORTS),
        ] {
            if !known.contains(&value.as_str()) {
                return Err(err!(
                    BAD_CAMERA_LAYER,
                    entity = entity,
                    field = field,
                    value = value,
                    known = known.join(", ")
                ));
            }
        }
        self.view()
            .map_or(Ok(()), |name| self.validate_view(entity, name))
    }

    /// Checks the name and the size of the view texture `name`.
    fn validate_view(&self, entity: &str, name: &str) -> Result<()> {
        let word = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
        if name.is_empty() || name.len() > MAX_VIEW_NAME || !name.chars().all(word) {
            return Err(err!(
                BAD_CAMERA_LAYER,
                entity = entity,
                field = "target",
                value = name,
                known = format!(
                    "{}, or a name of 1 to {MAX_VIEW_NAME} letters, digits, `-` or `_`",
                    Self::WINDOW
                )
            ));
        }
        let limit = |what: &str, value: String, limit: String| {
            err!(
                VIEW_TEXTURE_LIMIT,
                view = name,
                what = format!("`{what}` of entity `{entity}`"),
                value = value,
                limit = limit
            )
        };
        if !(0.0..=1.0).contains(&self.view_fraction) {
            let value = self.view_fraction.to_string();
            return Err(limit("view_fraction", value, "from 0 to 1".to_owned()));
        }
        for (field, side) in [
            ("view_width", self.view_width),
            ("view_height", self.view_height),
        ] {
            if !(1..=MAX_VIEW_SIDE).contains(&side) {
                let range = format!("from 1 to {MAX_VIEW_SIDE}");
                return Err(limit(field, side.to_string(), range));
            }
        }
        Ok(())
    }

    /// The bit mask of the layers it draws, as [`RenderLayers::mask`].
    ///
    /// # Errors
    /// `ATL-SCENE-0021` for a layer that is neither a known name nor a number from 0 to 31.
    pub fn mask(&self, entity: &str, names: &[String]) -> Result<u32> {
        layer_mask(&self.layers, (entity, "CameraLayer"), names, u32::MAX)
    }
}

impl Default for CameraLayer {
    fn default() -> Self {
        Self {
            order: 0,
            layers: String::new(),
            clear: "depth".to_owned(),
            sort: "depth".to_owned(),
            target: Self::WINDOW.to_owned(),
            view_width: 256,
            view_height: 256,
            view_fraction: 0.0,
        }
    }
}
atlas_reflect::reflect!(CameraLayer: Persisted {
    order: i64 [default(0)],
    layers: String [default(String::new())],
    clear: String [default("depth".to_owned())],
    sort: String [default("depth".to_owned())],
    target: String [default(CameraLayer::WINDOW.to_owned())],
    view_width: i64 [default(256)],
    view_height: i64 [default(256)],
    view_fraction: f64 [range(0.0, 1.0), step(0.05), default(0.0)]
});

/// The bit mask of the render layers `list` names; `empty` for an empty list.
fn layer_mask(
    list: &str,
    (entity, component): (&str, &str),
    names: &[String],
    empty: u32,
) -> Result<u32> {
    let mut mask = 0_u32;
    for name in list.split(',').map(str::trim).filter(|n| !n.is_empty()) {
        let bit = names
            .iter()
            .position(|n| n == name)
            .and_then(|k| u32::try_from(k).ok())
            .or_else(|| name.parse::<u32>().ok())
            .and_then(|k| 1_u32.checked_shl(k))
            .ok_or_else(|| {
                err!(
                    UNKNOWN_RENDER_LAYER,
                    entity = entity,
                    component = component,
                    name = name,
                    known = names.join(", ")
                )
            })?;
        mask |= bit;
    }
    Ok(if mask == 0 { empty } else { mask })
}
