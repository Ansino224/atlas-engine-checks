//! A model file dropped into the view (package SA-12): it rests on the surface under the pointer
//! by the rules of the surface snap ([`super::surface::rest`]), on the ground plane when nothing
//! is there, or at the distance of the view's focus when the pointer is above the horizon. One
//! `scene.entity.create`, so one undo step.

use atlas_math::{Mat4, Quat, Ray, Transform, Vec3};
use atlas_reflect::{Reflect, Value};
use atlas_scene::Mesh;

use super::bridge::ModelSource;
use super::pick::pick_surface;
use super::surface::{corners, rest, Placement};
use crate::panels::add;
use crate::shared::Shared;

/// The command that puts a model file in the view (`{path, at}`: `at` is view pixels `[x, y]`).
pub const PLACE: &str = "viewport.place"; // fixed: a command id

/// A model dropped into the view: where the pointer was.
#[derive(Clone, Debug)]
pub(crate) struct Dropped {
    path: String,
    ray: Ray,
    /// How far the view's focus was.
    far: f64,
}

impl Dropped {
    fn mesh(&self) -> Value {
        let mesh = Mesh {
            path: self.path.clone(),
            ..Mesh::default()
        };
        mesh.to_value()
    }
}

/// Puts the model at `path` under the point `at` of a view of `size`; the new entity's id. A
/// model that is not loaded yet stands there when it is ([`frame`]).
pub fn place(shared: &mut Shared, path: &str, at: [f64; 2], size: (f64, f64)) -> Option<String> {
    let camera = shared.view.camera();
    let ray = camera.ray(at[0], at[1], size.0, size.1);
    let drop = Dropped {
        path: path.to_owned(),
        ray,
        far: (camera.target - ray.origin).length(),
    };
    if shared.view.models().ready(&drop.mesh()) {
        return stand(shared, &drop);
    }
    shared.view.drops().push(drop);
    None
}

/// The dropped models whose file arrived stand in the scene.
pub(crate) fn frame(shared: &mut Shared) {
    if shared.view.drops().is_empty() {
        return;
    }
    for drop in std::mem::take(shared.view.drops()) {
        if shared.view.models().ready(&drop.mesh()) {
            stand(shared, &drop);
        } else {
            shared.view.drops().push(drop);
        }
    }
}

fn stand(shared: &mut Shared, drop: &Dropped) -> Option<String> {
    let view = &mut shared.view;
    // A model that does not load is placed too, as a marker, and reported by the scene's sync.
    let items = view.models().items("", &drop.mesh(), Mat4::IDENTITY);
    let box_corners = corners(&items.unwrap_or_default(), &view.meshes);
    let ray = drop.ray;
    let hit = pick_surface(&ray, view.draw.items(), &view.meshes, false)
        .map(|h| (h.point, h.normal))
        .or_else(|| {
            let t = -ray.origin.y / ray.dir.y;
            (t.is_finite() && t > 0.0).then(|| (ray.origin + ray.dir * t, Vec3::Y))
        });
    let up = view.snap().align.then_some(Vec3::Y);
    let placement = match hit {
        Some((point, _)) if box_corners.is_empty() => Placement::by(point),
        Some((point, normal)) => rest(&box_corners, point, normal, up),
        None => Placement::by(ray.origin + ray.dir * drop.far),
    };
    let stands = Transform {
        translation: placement.apply(Vec3::ZERO),
        rotation: placement.turn * Quat::IDENTITY,
        ..Transform::default()
    };
    add::model(shared, &drop.path, stands, None, None)
}

/// The text and the point of a drop's arguments.
#[must_use]
pub fn dropped(args: &Value) -> Option<(String, [f64; 2])> {
    let number = |v: &Value| match v {
        Value::Float(f) => Some(*f),
        Value::Int(i) => i32::try_from(*i).ok().map(f64::from),
        _ => None,
    };
    let at = match args.field("at")? {
        Value::List(v) => match v.as_slice() {
            [x, y] => [number(x)?, number(y)?],
            _ => return None,
        },
        _ => return None,
    };
    Some((crate::panel::arg_text(args, "path")?, at))
}
