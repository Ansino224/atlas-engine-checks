//! The inspector as the owner asked for it on 2026-11-28 (audit AC-13, AU-10, AU-11): every
//! engine component is editable, numbers change by dragging, the wheel and the arrows, rotation
//! is edited in Euler degrees, enums are dropdowns.

use std::collections::BTreeSet;

use atlas_math::Quat;
use atlas_platform::{ButtonState, Key as PKey, MouseButton, PlatformEvent};
use atlas_project::ComponentTypes;
use atlas_reflect::{Describe, FieldInfo, TypeInfo, Value, VariantInfo, VariantKind};
use atlas_ui::UiNode;

use crate::panels::inspector::{self, RowKind};
use crate::panels::number::{euler_degrees, quat_from_euler_degrees};
use crate::project::{obj, text};
use crate::session::ThemeChoice;
use crate::strings::Lang;
use crate::studio_support::{key, Rig, CTRL, SHIFT};

/// One entity with a transform and a camera.
const SCENE: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_first\", name: \"One\", transform: { position: [1.0, 2.0, 3.0], rotation: [0.0, 0.0, 0.0, 1.0], scale: [1.0, 1.0, 1.0] }, Camera: { priority: 1, fov_y: 60.0, near: 0.1, far: 1000.0, ortho_height: 0.0 } },
    { id: \"ent_second\", name: \"Two\", RigidBody: { kind: \"dynamic\", ccd: false }, Gear: { mode: \"Slow\" } },
  ],
}
";

/// The reflection the inspector does not read (it reads the type descriptions only).
macro_rules! no_values {
    ($t:ty) => {
        impl atlas_reflect::Reflect for $t {
            fn to_value(&self) -> Value {
                Value::Null
            }
            fn apply(&mut self, _value: &Value) -> atlas_core::Result<()> {
                Ok(())
            }
            fn as_any(&self) -> &dyn std::any::Any {
                self
            }
            fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
                self
            }
        }
    };
}
no_values!(Mode);
no_values!(Gear);

/// A reflected enum the inspector shows as a dropdown.
struct Mode;
impl Describe for Mode {
    fn type_info() -> TypeInfo {
        let unit = |name| VariantInfo {
            name,
            doc: None,
            kind: VariantKind::Unit,
            fields: Vec::new(),
        };
        TypeInfo {
            name: "Mode",
            doc: None,
            fields: Vec::new(),
            variants: vec![unit("Slow"), unit("Fast")],
        }
    }
}

/// A component with a field of the enum.
struct Gear;
impl Describe for Gear {
    fn type_info() -> TypeInfo {
        TypeInfo::new("Gear", vec![FieldInfo::new("mode", "Mode")])
    }
}

fn rig(test: &str) -> Rig {
    // Tall enough that the inspector of the canvas (CG-5) shows a light's colour row.
    let mut r = Rig::with(test, SCENE, (1280, 900), Lang::En, ThemeChoice::Dark);
    let mut types = crate::studio_support::components();
    types.register::<Gear>().register::<Mode>();
    r.s.app_mut().set_components(types);
    let dir = r.dir.path().to_path_buf();
    r.s.app_mut().open(&dir).unwrap();
    r.settle();
    r
}

fn node(r: &Rig, row: &str, part: &str) -> UiNode {
    let i = r.panel(inspector::ID).expect("inspector");
    r.under(i, &[inspector::GRID, row, part])
        .unwrap_or_else(|| panic!("no {row}/{part}"))
}

/// The value at `path` (component, field, index) of an entity in the scene document.
fn value(r: &Rig, id: &str, path: &[&str]) -> Value {
    let project = r.studio().shared().project.as_ref().unwrap();
    let entity = project.scene().unwrap().entity(id).unwrap();
    let mut v = Value::Struct(entity.fields.clone());
    for step in path {
        v = match (&v, step.parse::<usize>()) {
            (Value::List(items), Ok(i)) => items[i].clone(),
            _ => v.field(step).cloned().unwrap_or(Value::Null),
        };
    }
    v
}

fn number(v: &Value) -> f64 {
    match v {
        Value::Float(f) => *f,
        Value::Int(i) => *i as f64,
        Value::UInt(u) => *u as f64,
        other => panic!("not a number: {other:?}"),
    }
}

fn mouse(x: f32, y: f32) -> PlatformEvent {
    PlatformEvent::MouseMove {
        x: f64::from(x),
        y: f64::from(y),
    }
}

fn button(pressed: bool) -> PlatformEvent {
    PlatformEvent::MouseButton {
        button: MouseButton::Left,
        state: if pressed {
            ButtonState::Pressed
        } else {
            ButtonState::Released
        },
    }
}

/// Drags `node` horizontally by `dx` logical pixels in `steps` moves, `held` keys down.
fn drag(r: &mut Rig, node: UiNode, dx: f32, steps: u32, held: &[PKey]) {
    let (x, y) = r.centre(node);
    let mut ev: Vec<PlatformEvent> = held.iter().map(|k| key(*k, true)).collect();
    ev.push(mouse(x, y));
    ev.push(button(true));
    r.events(&ev);
    for i in 1..=steps {
        r.events(&[mouse(x + dx * i as f32 / steps as f32, y)]);
    }
    let mut ev = vec![button(false)];
    ev.extend(held.iter().map(|k| key(*k, false)));
    r.events(&ev);
}

fn wheel(r: &mut Rig, node: UiNode, lines: f64, held: &[PKey]) {
    let (x, y) = r.centre(node);
    let mut ev: Vec<PlatformEvent> = held.iter().map(|k| key(*k, true)).collect();
    ev.push(mouse(x, y));
    ev.push(PlatformEvent::Scroll { dx: 0.0, dy: lines });
    ev.extend(held.iter().map(|k| key(*k, false)));
    r.events(&ev);
}

/// Double click a number to type into it, then type `typed` and Enter.
fn type_into(r: &mut Rig, row: &str, field: &str, typed: &str) {
    let n = node(r, row, field);
    r.click_node(n, &[]);
    let n = node(r, row, field);
    r.click_node(n, &[]);
    r.key(PKey::Char('A'), &[CTRL]);
    r.type_text(typed);
    r.key(PKey::Enter, &[]);
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

#[test]
fn engine_components_match_the_runtime() {
    let types = crate::project::engine_components(ComponentTypes::default());
    let studio: BTreeSet<&str> = types.names().collect();
    let runtime: BTreeSet<&str> = atlas_runtime::engine_component_names()
        .into_iter()
        .collect();
    assert_eq!(studio, runtime);
    assert!(studio.contains("CharacterController") && studio.contains("Look"));
}

/// Puts `file` in the project and picks it in the open picker of a field that names a file.
fn pick_file(r: &mut Rig, file: &str) {
    std::fs::write(r.dir.path().join(file), "//! atlas ui 1\n{}\n").unwrap();
    for _ in 0..200 {
        r.settle();
        let i = r.panel(inspector::ID).unwrap();
        if let Some(item) = r.under(i, &["assets", "box", "picks", file]) {
            return r.click_node(item, &[]);
        }
    }
    panic!("the picker never lists {file}");
}

/// Edits a text field of `name` as a person does; what it then holds.
fn edit_text(r: &mut Rig, name: &str, field: &str) -> &'static str {
    let row = format!("f:{name}.{field}");
    let n = node(r, &row, &row);
    r.click_node(n, &[]);
    if atlas_project::SCENE_FILE_FIELDS.contains(&(name, field)) {
        let file = if name == "Mesh" { "q.gltf" } else { "q.atl" };
        pick_file(r, file);
        return file;
    }
    r.key(PKey::Char('A'), &[CTRL]);
    r.type_text("q");
    r.key(PKey::Enter, &[]);
    "q"
}

#[test]
fn every_engine_component_field_is_editable() {
    let mut defaults = atlas_scene::ComponentDefaults::default();
    atlas_scene::engine_components(&mut defaults);
    let mut r = Rig::with(
        "every_field",
        "//! atlas scene 1\n{ entities: [ { id: \"ent_holder\", name: \"Holder\" } ] }\n",
        (1280, 900),
        Lang::En,
        ThemeChoice::Dark,
    );
    for (i, (name, default)) in defaults.0.iter().enumerate() {
        let id = format!("ent_comp{i:02}");
        r.s.app_mut()
            .shared_mut()
            .run(
                "scene.entity.create",
                obj(&[("name", text(name)), ("id", text(&id))]),
            )
            .unwrap_or_else(|e| panic!("create {name}: {e}"));
        r.s.app_mut()
            .shared_mut()
            .run(
                "scene.component.add",
                obj(&[
                    ("id", text(&id)),
                    ("component", text(name)),
                    ("value", default.clone()),
                ]),
            )
            .unwrap_or_else(|e| panic!("add {name}: {e}"));
        r.settle();
        // The hierarchy shares its column with Files (CG-2): its row is scrolled into view.
        r.s.app_mut().shared_mut().reveal(&id);
        r.s.app_mut().shared_mut().changed = true;
        r.settle();
        r.click_row(&id, &[]);
        assert_eq!(r.selected(), std::slice::from_ref(&id), "{name}");
        let Value::Struct(fields) = default else {
            panic!("{name}")
        };
        // Every field has an editor; a list of structs (a compound collider's boxes, the parts
        // of `Colliders`) is the one kind still shown read only.
        let path = [inspector::HEAD, inspector::MODE, inspector::COMPLETE];
        let complete = r.under(r.panel(inspector::ID).unwrap(), &path).unwrap();
        r.click_node(complete, &[]);
        let rows = r.inspector_rows();
        for (field, v) in fields {
            let key = format!("f:{name}.{field}");
            // A channel of a colour is edited in the row of the colour.
            let row = rows
                .iter()
                .find(|row| row.key == key || row.parts.contains(&field.as_str()))
                .unwrap_or_else(|| panic!("no row {key}"));
            let list_of_structs = matches!(v, Value::List(items) if items.is_empty() && (field == "boxes" || field == "parts"));
            if !list_of_structs {
                assert!(
                    !matches!(row.kind, RowKind::Other(_)),
                    "{key} has no editor: {:?}",
                    row.kind
                );
            }
        }
        // One field per component goes through the inspector into the scene document.
        let editable = fields.iter().find_map(|(field, v)| match v {
            Value::Float(_) if *name == "Look" && field.len() == 1 => None,
            Value::Float(_) | Value::Int(_) | Value::UInt(_) => Some((field.clone(), None)),
            Value::Struct(inner) if inner.iter().all(|(_, x)| matches!(x, Value::Float(_))) => {
                Some((field.clone(), Some(0)))
            }
            _ => None,
        });
        if let Some((field, index)) = editable {
            let row = format!("f:{name}.{field}");
            let id_of = index.map_or_else(|| row.clone(), |i| format!("{row}#{i}"));
            type_into(&mut r, &row, &id_of, "3");
            let mut path = vec![name.to_string(), field.clone()];
            if index.is_some() {
                path.push("x".to_owned());
            }
            let path: Vec<&str> = path.iter().map(String::as_str).collect();
            // The typed value is kept inside the range the field declares.
            let want = rows
                .iter()
                .find(|x| x.key == row)
                .map_or(3.0, |x| x.clamp(3.0));
            assert!(
                close(number(&value(&r, &id, &path)), want),
                "{name}.{field}"
            );
        } else {
            // `Colliders` is only a list of structs, read only (above); `Folder` is a marker
            // without fields.
            if *name == "Colliders" || fields.is_empty() {
                continue;
            }
            let (field, _) = fields
                .iter()
                .find(|(_, v)| matches!(v, Value::Str(_)))
                .unwrap_or_else(|| panic!("{name} has nothing to edit"));
            if atlas_scene::field_meaning(name, field).is_some() {
                continue;
            }
            let want = edit_text(&mut r, name, field);
            assert_eq!(value(&r, &id, &[name, field]), text(want), "{name}.{field}");
        }
    }
    assert!(r.studio().fault().is_none());
}

#[test]
fn drag_changes_a_number_by_step_per_pixel() {
    let mut r = rig("drag");
    r.click_row("ent_first", &[]);
    let x = node(&r, "f:transform.position", "axis0");
    drag(&mut r, x, 100.0, 4, &[]);
    assert!(close(
        number(&value(&r, "ent_first", &["transform", "position", "0"])),
        2.0
    ));
    // An integer moves one per pixel, dragged from its label.
    let label = node(&r, "f:Camera.priority", "label");
    drag(&mut r, label, 7.0, 1, &[]);
    assert!(close(
        number(&value(&r, "ent_first", &["Camera", "priority"])),
        8.0
    ));
    // Rotation moves half a degree per pixel about its own axis.
    let y = node(&r, "f:transform.rotation", "axis1");
    drag(&mut r, y, 20.0, 2, &[]);
    let q = rotation(&r);
    let want = Quat::from_rotation_y(10f64.to_radians());
    assert!(q.dot(want).abs() > 1.0 - 1e-9, "{q:?}");
}

fn rotation(r: &Rig) -> Quat {
    let c = |i: &str| number(&value(r, "ent_first", &["transform", "rotation", i]));
    Quat::from_xyzw(c("0"), c("1"), c("2"), c("3"))
}

#[test]
fn ctrl_and_shift_scale_the_step() {
    let mut r = rig("scale");
    r.click_row("ent_first", &[]);
    let x = node(&r, "f:transform.position", "axis0");
    drag(&mut r, x, 100.0, 2, &[CTRL]);
    assert!(close(
        number(&value(&r, "ent_first", &["transform", "position", "0"])),
        1.1
    ));
    let x = node(&r, "f:transform.position", "axis0");
    drag(&mut r, x, 10.0, 2, &[SHIFT]);
    assert!(close(
        number(&value(&r, "ent_first", &["transform", "position", "0"])),
        2.1
    ));
}

#[test]
fn wheel_and_arrows_step_a_number() {
    let mut r = rig("wheel");
    r.click_row("ent_first", &[]);
    let z = node(&r, "f:transform.position", "f:transform.position#2");
    wheel(&mut r, z, 1.0, &[]);
    assert!(close(
        number(&value(&r, "ent_first", &["transform", "position", "2"])),
        3.01
    ));
    let z = node(&r, "f:transform.position", "f:transform.position#2");
    wheel(&mut r, z, -1.0, &[SHIFT]);
    assert!(close(
        number(&value(&r, "ent_first", &["transform", "position", "2"])),
        2.91
    ));
    // Focused, the arrows step it.
    let p = node(&r, "f:Camera.priority", "f:Camera.priority");
    r.click_node(p, &[]);
    r.key(PKey::Up, &[]);
    assert!(close(
        number(&value(&r, "ent_first", &["Camera", "priority"])),
        2.0
    ));
    r.key(PKey::Up, &[SHIFT]);
    assert!(close(
        number(&value(&r, "ent_first", &["Camera", "priority"])),
        12.0
    ));
    r.key(PKey::Down, &[]);
    assert!(close(
        number(&value(&r, "ent_first", &["Camera", "priority"])),
        11.0
    ));
}

#[test]
fn a_drag_is_one_undo_step() {
    let mut r = rig("undo_drag");
    r.click_row("ent_first", &[]);
    let x = node(&r, "f:transform.position", "axis0");
    drag(&mut r, x, 60.0, 6, &[]);
    assert!(close(
        number(&value(&r, "ent_first", &["transform", "position", "0"])),
        1.6
    ));
    // Undo from the hierarchy (a click on the selected row's name would rename it).
    r.click_row("ent_second", &[]);
    r.key(PKey::Char('Z'), &[CTRL]);
    assert!(close(
        number(&value(&r, "ent_first", &["transform", "position", "0"])),
        1.0
    ));
    assert_eq!(r.scene_text(), SCENE, "one undo puts the whole drag back");
}

#[test]
fn rotation_edits_as_euler_degrees_round_trip() {
    // Quaternions to degrees and back, away from the poles of the decomposition.
    for (a, b, c) in [
        (0.0, 0.0, 0.0),
        (30.0, 0.0, 0.0),
        (0.0, -45.0, 0.0),
        (10.0, 20.0, 30.0),
        // As (-170, 80, 179) is written with the smallest X and Z (UNS-1).
        (10.0, 100.0, -1.0),
        (123.4, -56.7, 89.1),
    ] {
        let q = quat_from_euler_degrees([a, b, c]);
        let back = quat_from_euler_degrees(euler_degrees(q));
        let dot: f64 = q.iter().zip(back.iter()).map(|(x, y)| x * y).sum();
        assert!(dot.abs() > 1.0 - 1e-9, "{a} {b} {c}: {q:?} {back:?}");
        let e = euler_degrees(q);
        for (got, want) in e.iter().zip([a, b, c]) {
            assert!((got - want).abs() < 1e-9, "{e:?} vs {a} {b} {c}");
        }
    }
    // Through the inspector: the row shows three angles and stores the quaternion.
    let mut r = rig("euler");
    r.click_row("ent_first", &[]);
    let rows = r.inspector_rows();
    let row = rows
        .iter()
        .find(|row| row.key == "f:transform.rotation")
        .unwrap();
    assert!(
        matches!(&row.kind, RowKind::Vector(v) if v.values.len() == 3),
        "{:?}",
        row.kind
    );
    type_into(
        &mut r,
        "f:transform.rotation",
        "f:transform.rotation#1",
        "90",
    );
    let want = Quat::from_rotation_y(90f64.to_radians());
    assert!(
        rotation(&r).dot(want).abs() > 1.0 - 1e-9,
        "{:?}",
        rotation(&r)
    );
}

#[test]
fn enum_field_is_a_dropdown_of_variants() {
    let mut r = rig("enum");
    r.click_row("ent_second", &[]);
    let rows = r.inspector_rows();
    for (key, options) in [
        ("f:RigidBody.kind", vec!["static", "dynamic", "kinematic"]),
        ("f:Gear.mode", vec!["Slow", "Fast"]),
    ] {
        let row = rows.iter().find(|row| row.key == key).unwrap();
        match &row.kind {
            RowKind::Choice { options: got, .. } => assert_eq!(got, &options, "{key}"),
            other => panic!("{key}: {other:?}"),
        }
    }
    let pick = node(&r, "f:RigidBody.kind", "f:RigidBody.kind");
    r.click_node(pick, &[]);
    let i = r.panel(inspector::ID).unwrap();
    let item = r
        .under(i, &[inspector::CHOICE_MENU, "kinematic"])
        .expect("the variants in the menu");
    r.click_node(item, &[]);
    assert_eq!(
        value(&r, "ent_second", &["RigidBody", "kind"]),
        text("kinematic")
    );
    // The add menu lists components, not enum types.
    let add = node(&r, "r:add", "add");
    r.click_node(add, &[]);
    let i = r.panel(inspector::ID).unwrap();
    let menu = [inspector::ADD_MENU, inspector::ADD_BOX, inspector::ADD_LIST];
    assert!(r.under(i, &[&menu[..], &["Mode"]].concat()).is_none());
    assert!(r.under(i, &[&menu[..], &["Camera"]].concat()).is_some());
}

#[test]
fn a_colour_is_a_swatch_and_hex() {
    let mut r = rig("colour");
    r.click_row("ent_first", &[]);
    r.s.app_mut()
        .shared_mut()
        .run(
            "scene.component.add",
            obj(&[("id", text("ent_first")), ("component", text("Light"))]),
        )
        .unwrap();
    r.s.app_mut()
        .shared_mut()
        .run(
            "scene.entity.set",
            obj(&[
                ("id", text("ent_first")),
                ("path", text("Light")),
                (
                    "value",
                    atlas_reflect::Reflect::to_value(&atlas_scene::Light::default()),
                ),
            ]),
        )
        .unwrap();
    r.settle();
    let swatch = node(&r, "f:Light.color", "swatch");
    assert!(r.tree().layout_rect(swatch).is_some());
    let hex = node(&r, "f:Light.color", "f:Light.color");
    r.click_node(hex, &[]);
    r.key(PKey::Char('A'), &[CTRL]);
    r.type_text("#ff8000");
    r.key(PKey::Enter, &[]);
    let c = |i: &str| number(&value(&r, "ent_first", &["Light", "color", i]));
    assert!(close(c("0"), 1.0) && (c("1") - 0.215_861).abs() < 1e-5 && close(c("2"), 0.0));
}
