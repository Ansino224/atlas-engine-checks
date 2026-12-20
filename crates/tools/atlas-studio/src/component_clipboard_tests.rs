//! The component menu of the inspector (QL-2 of qol-coverage): Reset to the reflected default,
//! Copy and Paste of component values as `.atl` text on the clipboard, from a component's more
//! button and from a field's right click; each paste or reset is one undo step, also over a
//! selection of several entities. The clipboard text is untrusted: anything wrong is a coded
//! refusal and the scene is left as it was.

use atlas_platform::{ButtonState, Key as PKey, MouseButton, PlatformEvent};
use atlas_project::ComponentTypes;
use atlas_reflect::Value;
use atlas_ui::UiNode;

use crate::panels::inspector;
use crate::session::{Session, ThemeChoice};
use crate::strings::Lang;
use crate::studio_support::{components, options, Folder, Rig, CTRL};

/// A component whose `value` declares a reflected default and whose `limit` declares none.
#[derive(Default)]
pub struct Speed {
    value: f32,
    limit: u32,
}
atlas_reflect::reflect!(Speed {
    value: f32[default(2.5)],
    limit: u32
});

/// `Health` and `Speed` on the first two, `Health` on the third, `Tag` on the first.
const SCENE: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_first\", name: \"One\", transform: { position: [1.0, 2.0, 3.0] }, Health: { hp: 5, regen: 0.5 }, Tag: { label: \"a\" }, Speed: { value: 9.0, limit: 3 } },
    { id: \"ent_second\", name: \"Two\", Health: { hp: 7, regen: 1.5 }, Speed: { value: 1.0, limit: 1 } },
    { id: \"ent_third\", name: \"Three\", Health: { hp: 2, regen: 0.25 } },
  ],
}
";

fn types() -> ComponentTypes {
    let mut t = components();
    t.register::<Speed>();
    t
}

fn rig(test: &str) -> Rig {
    let dir = Folder::project(test, SCENE);
    // Tall enough that the inspector of the canvas (CG-5) shows every field of the first entity.
    let mut s = Session::studio(
        crate::tests::bridge(),
        &options((1280, 900), Lang::En, ThemeChoice::Dark),
    );
    s.app_mut().set_components(types());
    s.app_mut().open(dir.path()).unwrap();
    let mut r = Rig { s, dir };
    r.settle();
    r
}

fn select(r: &mut Rig, ids: &[&str]) {
    for (i, id) in ids.iter().enumerate() {
        let held: &[PKey] = if i == 0 { &[] } else { &[CTRL] };
        r.click_row(id, held);
    }
}

fn under_row(r: &Rig, row: &str, name: &str) -> UiNode {
    let i = r.panel(inspector::ID).expect("inspector");
    r.under(i, &[inspector::GRID, row, name])
        .unwrap_or_else(|| panic!("no {row}/{name}"))
}

/// Opens the menu of a component with its more button.
fn component_menu(r: &mut Rig, component: &str) {
    let more = under_row(r, &format!("c:{component}"), inspector::MORE);
    r.click_node(more, &[]);
}

/// Opens the menu of a field with a right click on its label.
fn field_menu(r: &mut Rig, row: &str) {
    let label = under_row(r, row, "label");
    let (x, y) = r.centre(label);
    let press = |pressed| PlatformEvent::MouseButton {
        button: MouseButton::Right,
        state: if pressed {
            ButtonState::Pressed
        } else {
            ButtonState::Released
        },
    };
    r.events(&[
        PlatformEvent::MouseMove {
            x: f64::from(x),
            y: f64::from(y),
        },
        press(true),
        press(false),
    ]);
}

/// Chooses `item` (`reset`, `copy` or `paste`) of the open row menu.
fn choose(r: &mut Rig, item: &str) {
    let i = r.panel(inspector::ID).expect("inspector");
    let node = r
        .under(i, &[inspector::ROW_MENU, item])
        .unwrap_or_else(|| panic!("no {item} in the row menu"));
    r.click_node(node, &[]);
}

fn undo(r: &mut Rig) {
    {
        let shared = r.s.app_mut().shared_mut();
        let done = shared.project.as_mut().map(crate::project::Project::undo);
        assert!(matches!(done, Some(Ok(true))), "{done:?}");
        shared.changed = true;
    }
    r.settle();
}

fn clipboard(r: &mut Rig) -> String {
    r.s.app_mut().clipboard_for_tests().unwrap_or_default()
}

fn put_on_clipboard(r: &mut Rig, text: &str) {
    r.s.app_mut().copy(text);
}

fn last_code(r: &Rig) -> Option<String> {
    r.studio()
        .shared()
        .diagnostics
        .last()
        .map(|d| d.code.clone())
}

fn entity_line(r: &Rig, id: &str) -> String {
    r.scene_text()
        .lines()
        .find(|l| l.contains(&format!("\"{id}\"")))
        .unwrap_or_default()
        .to_owned()
}

fn s(v: &str) -> String {
    v.to_owned()
}

#[test]
fn reset_field_writes_the_reflected_default() {
    let mut r = rig("clip-reset-field");
    select(&mut r, &["ent_first"]);
    field_menu(&mut r, "f:Speed.value");
    choose(&mut r, "reset");
    assert!(
        entity_line(&r, "ent_first").contains("Speed: { value: 2.5, limit: 3 }"),
        "the declared default: {}",
        r.scene_text()
    );
    undo(&mut r);
    assert_eq!(r.scene_text(), SCENE, "one undo step");

    // A field with no declared default takes the zero of its type.
    field_menu(&mut r, "f:Speed.limit");
    choose(&mut r, "reset");
    assert!(
        entity_line(&r, "ent_first").contains("Speed: { value: 9.0, limit: 0 }"),
        "{}",
        r.scene_text()
    );
    undo(&mut r);

    // The transform's parts reset to the identity.
    field_menu(&mut r, "f:transform.position");
    choose(&mut r, "reset");
    assert!(
        entity_line(&r, "ent_first").contains("position: [0.0, 0.0, 0.0]"),
        "{}",
        r.scene_text()
    );
    undo(&mut r);

    // The component's Reset resets every field, as one undo step.
    component_menu(&mut r, "Speed");
    choose(&mut r, "reset");
    assert!(
        entity_line(&r, "ent_first").contains("Speed: { value: 2.5, limit: 0 }"),
        "{}",
        r.scene_text()
    );
    undo(&mut r);
    assert_eq!(r.scene_text(), SCENE);
}

#[test]
fn copy_component_puts_atl_text_on_clipboard() {
    let mut r = rig("clip-copy");
    select(&mut r, &["ent_first"]);
    component_menu(&mut r, "Health");
    choose(&mut r, "copy");
    let text = clipboard(&mut r);
    assert!(text.starts_with("//! atlas component 1\n"), "{text}");
    let doc = atlas_format::parse("clipboard", &text, &atlas_format::Limits::default())
        .expect("the clipboard is an .atl document");
    let health = Value::Struct(vec![
        (s("hp"), Value::UInt(5)),
        (s("regen"), Value::Float(0.5)),
    ]);
    assert_eq!(doc.value, Value::Struct(vec![(s("Health"), health)]));
    assert_eq!(r.scene_text(), SCENE, "a copy changes nothing");

    // A field's copy holds that field of its component.
    field_menu(&mut r, "f:Health.regen");
    choose(&mut r, "copy");
    let text = clipboard(&mut r);
    let doc = atlas_format::parse("clipboard", &text, &atlas_format::Limits::default()).unwrap();
    let regen = Value::Struct(vec![(s("regen"), Value::Float(0.5))]);
    assert_eq!(doc.value, Value::Struct(vec![(s("Health"), regen)]));

    // The reader takes what the copy wrote.
    let clip = inspector::read_clip(&text).expect("a copy reads back");
    assert_eq!(clip.component, "Health");
    assert_eq!(clip.fields, vec![(s("regen"), Value::Float(0.5))]);
}

#[test]
fn paste_component_values_is_one_undo_step() {
    let mut r = rig("clip-paste");
    select(&mut r, &["ent_first"]);
    component_menu(&mut r, "Health");
    choose(&mut r, "copy");
    select(&mut r, &["ent_second"]);
    let before = r.studio().shared().project.as_ref().unwrap().commands_run();
    component_menu(&mut r, "Health");
    choose(&mut r, "paste");
    let after = r.studio().shared().project.as_ref().unwrap().commands_run();
    assert_eq!(after - before, 1, "one command");
    assert!(
        entity_line(&r, "ent_second").contains("Health: { hp: 5, regen: 0.5 }"),
        "{}",
        r.scene_text()
    );
    assert!(entity_line(&r, "ent_first").contains("Health: { hp: 5, regen: 0.5 }"));
    undo(&mut r);
    assert_eq!(r.scene_text(), SCENE, "one undo step");

    // Values of one field pasted onto the component change that field only.
    put_on_clipboard(
        &mut r,
        "//! atlas component 1\n{ Health: { regen: 4.0 } }\n",
    );
    component_menu(&mut r, "Health");
    choose(&mut r, "paste");
    assert!(
        entity_line(&r, "ent_second").contains("Health: { hp: 7, regen: 4.0 }"),
        "{}",
        r.scene_text()
    );
    undo(&mut r);

    // A field's paste takes that field of the copied component.
    field_menu(&mut r, "f:Health.hp");
    put_on_clipboard(
        &mut r,
        "//! atlas component 1\n{ Health: { hp: 11, regen: 4.0 } }\n",
    );
    choose(&mut r, "paste");
    assert!(
        entity_line(&r, "ent_second").contains("Health: { hp: 11, regen: 1.5 }"),
        "{}",
        r.scene_text()
    );
    undo(&mut r);
    assert_eq!(r.scene_text(), SCENE);
}

#[test]
fn paste_onto_another_type_is_refused_with_a_code() {
    let mut r = rig("clip-refused");
    select(&mut r, &["ent_first"]);
    component_menu(&mut r, "Tag");
    choose(&mut r, "copy");
    component_menu(&mut r, "Health");
    choose(&mut r, "paste");
    assert_eq!(last_code(&r).as_deref(), Some("ATL-STUDIO-0011"));
    assert_eq!(r.scene_text(), SCENE, "nothing written");

    // A field missing from the copied values is another type too.
    put_on_clipboard(&mut r, "//! atlas component 1\n{ Health: { hp: 3 } }\n");
    field_menu(&mut r, "f:Health.regen");
    choose(&mut r, "paste");
    assert_eq!(last_code(&r).as_deref(), Some("ATL-STUDIO-0011"));
    assert_eq!(r.scene_text(), SCENE);

    // Text that is not component values: a coded refusal, nothing written.
    for bad in [
        "not atl at all",
        "//! atlas scene 1\n{ Health: { hp: 3 } }\n",
        "//! atlas component 2\n{ Health: { hp: 3 } }\n",
        "//! atlas component 1\n{ Health: 3 }\n",
        "//! atlas component 1\n{ Health: { hp: 3 }, Tag: { label: \"x\" } }\n",
        "//! atlas component 1\n{ Health: { mana: 3 } }\n",
        "//! atlas component 1\n{ Health: { hp: \"many\" } }\n",
    ] {
        put_on_clipboard(&mut r, bad);
        component_menu(&mut r, "Health");
        choose(&mut r, "paste");
        let code = last_code(&r);
        assert!(
            matches!(code.as_deref(), Some("ATL-STUDIO-0010")),
            "{bad:?}: {code:?}"
        );
        assert_eq!(r.scene_text(), SCENE, "{bad:?}");
    }
}

#[test]
fn paste_onto_a_multi_selection_is_one_undo_step() {
    let mut r = rig("clip-multi");
    select(&mut r, &["ent_first"]);
    component_menu(&mut r, "Health");
    choose(&mut r, "copy");
    select(&mut r, &["ent_second", "ent_third"]);
    let before = r.studio().shared().project.as_ref().unwrap().commands_run();
    component_menu(&mut r, "Health");
    choose(&mut r, "paste");
    let after = r.studio().shared().project.as_ref().unwrap().commands_run();
    assert_eq!(after - before, 1, "one command for both");
    for id in ["ent_second", "ent_third"] {
        assert!(
            entity_line(&r, id).contains("Health: { hp: 5, regen: 0.5 }"),
            "{id}: {}",
            r.scene_text()
        );
    }
    undo(&mut r);
    assert_eq!(r.scene_text(), SCENE, "one undo step");

    // Reset over the selection: each entity, one undo step.
    component_menu(&mut r, "Health");
    choose(&mut r, "reset");
    for id in ["ent_second", "ent_third"] {
        assert!(
            entity_line(&r, id).contains("Health: { hp: 0, regen: 0.0 }"),
            "{id}: {}",
            r.scene_text()
        );
    }
    assert!(entity_line(&r, "ent_first").contains("Health: { hp: 5, regen: 0.5 }"));
    undo(&mut r);
    assert_eq!(r.scene_text(), SCENE);

    // A field's paste over the selection.
    put_on_clipboard(
        &mut r,
        "//! atlas component 1\n{ Health: { regen: 2.0 } }\n",
    );
    field_menu(&mut r, "f:Health.regen");
    choose(&mut r, "paste");
    for (id, hp) in [("ent_second", 7), ("ent_third", 2)] {
        assert!(
            entity_line(&r, id).contains(&format!("Health: {{ hp: {hp}, regen: 2.0 }}")),
            "{id}: {}",
            r.scene_text()
        );
    }
    undo(&mut r);
    assert_eq!(r.scene_text(), SCENE);
}

/// Fuzz-lite: every cut and every one-byte change of a valid clipboard text reads as values or
/// as `ATL-STUDIO-0010`, never a panic and never another code.
#[test]
fn clip_reader_takes_damaged_text_with_a_code() {
    let good = "//! atlas component 1\n{ Health: { hp: 5, regen: 0.5 } }\n";
    let check = |text: &str| match inspector::read_clip(text) {
        Ok(clip) => assert!(!clip.component.is_empty(), "{text:?}"),
        Err(e) => assert_eq!(
            e.to_diagnostic().code.to_string(),
            "ATL-STUDIO-0010",
            "{text:?}"
        ),
    };
    for cut in 0..=good.len() {
        check(&good[..cut]);
    }
    for at in 0..good.len() {
        for b in [b'{', b'}', b'"', b':', b'0', b' ', b'x', b'\n', 0xff] {
            let mut bytes = good.as_bytes().to_vec();
            bytes[at] = b;
            check(&String::from_utf8_lossy(&bytes));
        }
    }
    check(&"[".repeat(10_000));
    check(&format!(
        "//! atlas component 1\n{{ Health: {{ hp: \"{}\" }} }}",
        "x".repeat(2_000_000)
    ));
}

#[test]
fn reset_of_a_light_intensity_writes_its_default() {
    // The engine's `Light` declares its defaults (L-studio-39): Reset gives a lit scene, not 0.
    let scene = "//! atlas scene 1
{
  entities: [
    { id: \"ent_lights\", name: \"Lamp\", Light: { kind: \"spot\", color: [0.5, 0.25, 0.0], intensity: 25.0, range: 3.0, inner_angle: 10.0, outer_angle: 20.0 } },
  ],
}
";
    let mut r = Rig::with(
        "clip-reset-light",
        scene,
        (1280, 720),
        Lang::En,
        ThemeChoice::Dark,
    );
    select(&mut r, &["ent_lights"]);
    field_menu(&mut r, "f:Light.intensity");
    choose(&mut r, "reset");
    assert!(
        entity_line(&r, "ent_lights").contains("intensity: 1000.0"),
        "{}",
        r.scene_text()
    );
    undo(&mut r);
    assert_eq!(r.scene_text(), scene, "one undo step");

    // The whole component: white, 10 m, a 30 to 45 degree cone, a point light.
    component_menu(&mut r, "Light");
    choose(&mut r, "reset");
    let line = entity_line(&r, "ent_lights");
    for part in [
        "kind: \"point\"",
        "color: [1.0, 1.0, 1.0]",
        "intensity: 1000.0",
        "range: 10.0",
        "inner_angle: 30.0",
        "outer_angle: 45.0",
    ] {
        assert!(line.contains(part), "{part} in {line}");
    }
}
