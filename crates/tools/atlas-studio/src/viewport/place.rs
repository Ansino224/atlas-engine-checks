//! A model file dropped into the view (package SA-12): it rests on the surface under the pointer
//! by the rules of the surface snap ([`super::surface::rest`]), on the ground plane when nothing
//! is there, or at the distance of the view's focus when the pointer is above the horizon. One
//! `scene.entity.create`, so one undo step.

use atlas_math::{Mat4, Quat, Transform, Vec3};
use atlas_reflect::{Reflect, Value};
use atlas_scene::Mesh;

use super::bridge::ModelSource;
use super::loader::Models;
use super::pick::pick_surface;
use super::surface::{corners, rest, Placement};
use crate::panels::add;
use crate::shared::Shared;

/// The command that puts a model file in the view (`{path, at}`: `at` is view pixels `[x, y]`).
pub const PLACE: &str = "viewport.place"; // fixed: a command id

/// Puts the model at `path` under the point `at` of a view of `size`; the new entity's id.
pub fn place(shared: &mut Shared, path: &str, at: [f64; 2], size: (f64, f64)) -> Option<String> {
    let mesh = Mesh {
        path: path.to_owned(),
        ..Mesh::default()
    };
    let view = &mut shared.view;
    let mut models = Models::new(&mut view.loader, &mut view.meshes);
    // A model that does not load is placed too, as a marker, and reported by the scene's sync.
    let items = models
        .items("", &mesh.to_value(), Mat4::IDENTITY)
        .unwrap_or_default();
    let box_corners = corners(&items, &view.meshes);
    let ray = view.camera().ray(at[0], at[1], size.0, size.1);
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
        None => {
            let far = (view.camera().target - ray.origin).length();
            Placement::by(ray.origin + ray.dir * far)
        }
    };
    let stands = Transform {
        translation: placement.apply(Vec3::ZERO),
        rotation: placement.turn * Quat::IDENTITY,
        ..Transform::default()
    };
    add::model(shared, path, stands, None, None)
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
