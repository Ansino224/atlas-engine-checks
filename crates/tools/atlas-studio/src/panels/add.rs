//! What the Add menu makes (package SA-6): an empty entity, the primitives a `Look` draws, the
//! point and spot lights, a camera and a model of the project. Each is one `scene.entity.create`
//! (one undo step) of an entity that stands where the view looks, beside the selection, or under
//! it from a row's menu; it is then selected and its row shown. The environment (sky, sun, fog)
//! is the viewport's command, which the menus list too.

use atlas_command::{CommandSpec, Step};
use atlas_math::{Quat, Transform, Vec3};
use atlas_project::SceneDoc;
use atlas_reflect::{Reflect, Value};
use atlas_scene::{Camera, Light, Look, Mesh};
use atlas_ui::widgets::{menu, MenuEntry, MenuItemSpec, Metrics, Widget};

use super::number::tidy;
use crate::commands::{spec, PROJECT_OPEN};
use crate::history::settings;
use crate::panel::{arg_text, Shared};
use crate::project::{obj, text};
use crate::viewport::bridge::{compose, frames};
use crate::viewport::ENVIRONMENT_ADD;

/// Adds a cube.
pub const CUBE: &str = "hierarchy.add.cube";
/// Adds a sphere.
pub const SPHERE: &str = "hierarchy.add.sphere";
/// Adds a point light.
pub const POINT_LIGHT: &str = "hierarchy.add.point_light";
/// Adds a spot light.
pub const SPOT_LIGHT: &str = "hierarchy.add.spot_light";
/// Adds a camera that sees what the view sees.
pub const CAMERA: &str = "hierarchy.add.camera";
/// Adds a model file of the project (`{path}`; without it, opens the menu of the project's
/// models).
pub const MODEL: &str = "hierarchy.add.model";

/// The commands the Add menus list after *Create Entity*, in order.
pub const ITEMS: [&str; 7] = [
    CUBE,
    SPHERE,
    POINT_LIGHT,
    SPOT_LIGHT,
    CAMERA,
    MODEL,
    ENVIRONMENT_ADD,
]; // fixed: what the engine draws or runs today

/// The argument of a row's menu: what is made goes under the selected entity.
pub const CHILD: &str = "child";
/// The name of the menu of the project's models.
pub const MODELS: &str = "models";
/// The default sections: their keys in the `names` of a command and in the catalogue.
const SECTIONS: [&str; 5] = ["world", "lighting", "cameras", "interface", "audio"]; // fixed: hierarchy-organisation 3.1
/// The models the menu lists.
const SHOWN: usize = 20; // fixed: what fits a 720 pixel window; the menu does not scroll (L-studio-61)
/// How far above the focus a light stands, metres.
const ABOVE: f64 = 2.0; // fixed: it lights what the view looks at, not the inside of it

/// What a command makes: its name, its place in the world and its components.
struct Made {
    name: String,
    at: Vec3,
    rotation: Quat,
    fields: Vec<(String, Value)>,
}

/// The Add commands.
pub(super) fn specs() -> Vec<CommandSpec> {
    [
        (CUBE, "Add a cube where the view looks"),
        (SPHERE, "Add a sphere where the view looks"),
        (
            POINT_LIGHT,
            "Add a point light above what the view looks at",
        ),
        (SPOT_LIGHT, "Add a spot light above what the view looks at"),
        (CAMERA, "Add a camera that sees what the view sees"),
        (MODEL, "Add a model file of the project (path)"),
    ]
    .into_iter()
    .map(|(id, summary)| {
        spec(id, summary)
            .title(&format!("cmd.{id}"))
            .category("scene")
            .when(PROJECT_OPEN)
    })
    .collect()
}

/// The entity `command` makes, of the view's focus and, for a model, of its file.
fn made(shared: &Shared, command: &str, path: Option<&str>) -> Option<Made> {
    let view = shared.view.camera();
    let simple = |name: &str, component: &str, value: Value| Made {
        name: name.to_owned(),
        at: view.target,
        rotation: Quat::IDENTITY,
        fields: vec![(component.to_owned(), value)],
    };
    let look = |shape: &str| {
        Look {
            shape: shape.to_owned(),
            ..Look::default()
        }
        .to_value()
    };
    let light = |name: &str, kind: &str, rotation: Quat| {
        let value = Light {
            kind: kind.to_owned(),
            ..Light::default()
        };
        Made {
            at: view.target + Vec3::Y * ABOVE,
            rotation,
            ..simple(name, "Light", value.to_value())
        }
    };
    Some(match command {
        super::hierarchy::CREATE => Made {
            fields: Vec::new(),
            ..simple("Entity", "", Value::Null)
        },
        CUBE => simple("Cube", "Look", look("cuboid")),
        SPHERE => simple("Sphere", "Look", look("sphere")),
        POINT_LIGHT => light("Point Light", "point", Quat::IDENTITY),
        // A spot points along its `-Z`: turned to look straight down.
        SPOT_LIGHT => light(
            "Spot Light",
            "spot",
            Quat::from_rotation_x(-std::f64::consts::FRAC_PI_2),
        ),
        CAMERA => Made {
            at: view.eye(),
            rotation: view.to_camera().rotation,
            ..simple("Camera", "Camera", Camera::default().to_value())
        },
        MODEL => {
            let path = path?;
            let file = crate::chrome::file_name(path);
            let name = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
            let mesh = Mesh {
                path: path.to_owned(),
                ..Mesh::default()
            };
            simple(name, "Mesh", mesh.to_value())
        }
        _ => return None,
    })
}

fn list(v: &[f64]) -> Value {
    // `+ 0.0`: no minus zero in the file.
    Value::List(v.iter().map(|x| Value::Float(tidy(*x) + 0.0)).collect())
}

/// The scene's `transform` that puts something at `at` with `rotation` in the world, under a
/// parent at `parent` (a parent flattened to nothing has no inverse: its own origin then).
fn placed(parent: &Transform, at: Vec3, rotation: Quat) -> Value {
    let inverse = parent.rotation.inverse();
    let local = inverse * (at - parent.translation) / parent.scale;
    let local = if local.is_finite() { local } else { Vec3::ZERO };
    let turn = inverse * rotation;
    obj(&[
        ("position", list(&local.to_array())),
        ("rotation", list(&[turn.x, turn.y, turn.z, turn.w])),
        ("scale", list(&[1.0, 1.0, 1.0])),
    ])
}

/// Selects the entity a command's result names and asks the hierarchy to show its row.
pub fn show(shared: &mut Shared, result: &Value) -> Option<String> {
    let id = arg_text(result, "id")?;
    shared.selection.set(&id);
    shared.reveal(&id);
    Some(id)
}

/// Whether the open project places what is added by kind (`studio.hierarchy.sections`).
#[must_use]
pub fn sections(shared: &Shared) -> bool {
    let root = shared.project.as_ref().and_then(|p| p.root());
    root.is_some_and(settings::load_sections)
}

/// The names of the default sections in the person's language, the `names` of a command.
pub(super) fn section_names(shared: &Shared) -> Value {
    let named = SECTIONS.map(|key| {
        let name = shared.text(&format!("hierarchy.section.{key}"), &[]);
        (key, text(&name))
    });
    obj(&named)
}

/// The arguments that put a new entity with no parent in the section of its kind, made when it is
/// missing; none while the project does not place by kind.
#[must_use]
pub fn placement(shared: &Shared) -> Vec<(&'static str, Value)> {
    if sections(shared) {
        vec![("place", text("create")), ("names", section_names(shared))]
    } else {
        Vec::new()
    }
}

/// Runs an Add command: the new entity under the primary selected one with `child`, else in the
/// section of its kind while the project places by kind, else beside the primary one; its id. `None` for a command it does not know or a refusal (reported).
pub(super) fn add(shared: &mut Shared, command: &str, args: &Value) -> Option<String> {
    let path = arg_text(args, "path");
    let made = made(shared, command, path.as_deref())?;
    let child = is_child(args);
    let parent = {
        let scene = shared.project.as_ref().and_then(|p| p.scene())?;
        let primary = shared.selection.primary();
        if child {
            primary.map(str::to_owned)
        } else if sections(shared) {
            None
        } else {
            primary.and_then(|id| scene.entity(id)?.parent.clone())
        }
    };
    create(shared, made, parent.as_deref(), None)
}

/// Adds the model file at `path` where `stands` says, under `parent` (without one, where a new
/// entity goes), or with `index` as that child of `parent` (a root without one), and selects it; its id, or `None` for a refusal (reported).
pub fn model(
    shared: &mut Shared,
    path: &str,
    stands: Transform,
    parent: Option<&str>,
    index: Option<usize>,
) -> Option<String> {
    let made = Made {
        at: stands.translation,
        rotation: stands.rotation,
        ..made(shared, MODEL, Some(path))?
    };
    create(shared, made, parent, index)
}

/// An id that no entity of `scene` has.
fn free_id(scene: &SceneDoc) -> Option<String> {
    let mut ids = (1_u32..).map(|n| format!("ent_model{n}"));
    ids.find(|id| scene.entity(id).is_none())
}

/// Creates what `made` says under `parent`, as one undo step. With `index` it is made at the root
/// and moved to that place, which keeps where it stands.
fn create(
    shared: &mut Shared,
    made: Made,
    parent: Option<&str>,
    index: Option<usize>,
) -> Option<String> {
    let scene = shared.project.as_ref().and_then(|p| p.scene())?;
    let place = match index {
        Some(index) => Some((free_id(scene)?, parent, index)),
        None => None,
    };
    let parent = parent.filter(|_| index.is_none());
    let frame = parent
        .and_then(|id| frames(scene, id))
        .map_or_else(Transform::default, |(up, local)| compose(&up, &local));
    let mut fields = vec![(
        "transform".to_owned(),
        placed(&frame, made.at, made.rotation),
    )];
    fields.extend(made.fields);
    let mut create = vec![
        ("name", text(&made.name)),
        ("fields", Value::Struct(fields)),
    ];
    if let Some((id, to, index)) = place {
        create.extend([("id", text(&id)), ("place", text("none"))]);
        let steps = [
            Step::new("scene.entity.create", obj(&create)),
            super::hierarchy_drop::move_step(&id, to, index),
        ];
        let done = shared.run_batch(&steps).ok()?;
        return show(shared, done.first()?);
    }
    match parent {
        Some(p) => create.push(("parent", text(p))),
        None => create.extend(placement(shared)),
    }
    let result = shared.run("scene.entity.create", obj(&create)).ok()?;
    show(shared, &result)
}

/// Whether a row's menu asked for something under its row.
pub(super) fn is_child(args: &Value) -> bool {
    args.field(CHILD) == Some(&Value::Bool(true))
}

/// The Add submenu of a context menu: what its items make goes under the selected entity
/// (`child`) or beside it.
pub(super) fn entries(shared: &Shared, child: bool) -> Vec<MenuEntry> {
    let entries = ITEMS
        .iter()
        .map(|id| {
            let title = shared.text(&format!("cmd.{id}"), &[]);
            let mut item = MenuItemSpec::new(&id.replace('.', "_"), &title);
            item.command = Some(((*id).to_owned(), obj(&[(CHILD, Value::Bool(child))])));
            MenuEntry::Item(item)
        })
        .collect();
    vec![MenuEntry::Submenu {
        id: "add".to_owned(),
        title_key: shared.text("toolbar.add", &[]),
        entries,
    }]
}

/// The menu of the project's model files; a disabled line when it has none.
pub(super) fn models_menu(m: &Metrics, shared: &Shared, child: bool) -> Widget {
    let paths = shared
        .live
        .as_ref()
        .map_or(&[][..], |l| l.listing().paths());
    let mut entries: Vec<MenuEntry> = paths
        .iter()
        .filter(|p| super::files::is_model(p))
        .take(SHOWN)
        .map(|p| {
            let mut item = MenuItemSpec::new(p, p);
            item.command = Some((
                MODEL.to_owned(),
                obj(&[("path", text(p)), (CHILD, Value::Bool(child))]),
            ));
            MenuEntry::Item(item)
        })
        .collect();
    if entries.is_empty() {
        let mut none = MenuItemSpec::new("none", &shared.text("hierarchy.models.none", &[]));
        none.enabled = false;
        entries.push(MenuEntry::Item(none));
    }
    menu(MODELS, m, &entries)
}
