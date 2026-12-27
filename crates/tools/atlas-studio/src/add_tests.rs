//! Create Entity and the Add menu (package SA-6, findings 12 and 13 of the Studio audit of
//! 2026-12-02): what they make stands at the view's focus, is selected and shown, and is one
//! undo step.

use std::fmt::Write as _;

use atlas_platform::{ButtonState, Key as PKey, MouseButton, PlatformEvent};
use atlas_reflect::Value;

use crate::panels::hierarchy;
use crate::session::ThemeChoice;
use crate::strings::Lang;
use crate::studio_support::{Rig, CTRL, SHIFT};

/// A parent that stands away from the origin, turned and scaled, with a child; a loose entity.
const SCENE: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_parent\", name: \"Parent\", transform: { position: [10.0, 0.0, 0.0], rotation: [0.0, 1.0, 0.0, 0.0], scale: [2.0, 2.0, 2.0] } },
    { id: \"ent_child\", name: \"Child\", transform: { position: [0.0, 0.0, 0.0] } },
    { id: \"ent_loose\", name: \"Loose\", transform: { position: [0.0, 0.0, 0.0] } },
  ],
  relations: [
    { kind: \"parent\", from: \"ent_child\", to: \"ent_parent\" },
  ],
}
";

/// The scene above with `extra` more entities in it (a list longer than the panel).
fn long_scene(extra: u32) -> String {
    let letter = |n: u32| char::from_u32(u32::from('a') + n % 26).unwrap();
    let mut rows = String::new();
    for i in 0..extra {
        let _ = writeln!(
            rows,
            "    {{ id: \"ent_filler{}{}\", name: \"Filler {i}\" }},\n",
            letter(i / 26),
            letter(i)
        );
    }
    SCENE.replace("  ],\n  relations", &format!("{rows}  ],\n  relations"))
}

const FOCUS: [f64; 3] = [3.0, 1.0, -2.0];

fn rig(test: &str, scene: &str) -> Rig {
    let mut r = Rig::with(test, scene, (1280, 800), Lang::En, ThemeChoice::Dark);
    r.s.app_mut().shared_mut().view.camera_op(|c| {
        c.target = atlas_math::Vec3::new(FOCUS[0], FOCUS[1], FOCUS[2]);
    });
    r.settle();
    r
}

/// Runs a Studio command as a menu or an agent does.
fn run(r: &mut Rig, id: &str, args: &[(&str, Value)]) {
    let args = crate::project::obj(args);
    let _ = r.s.app_mut().shared_mut().run(id, args);
    // The shell takes queued commands with the next input (L-studio-59).
    for x in [10.0, 400.0] {
        r.events(&[PlatformEvent::MouseMove { x, y: 300.0 }]);
    }
    r.settle();
}

/// Clicks an item of the toolbar's Add menu.
fn toolbar_add(r: &mut Rig, item: &str) {
    let bar = r.toolbar_node(crate::chrome::ADD).expect("the Add menu");
    let title = r.under(bar, &["new"]).expect("its title");
    r.click_node(title, &[]);
    let node = r.toolbar_node(item).expect("an item of Add");
    pick(r, node);
    r.settle();
}

fn field(r: &Rig, id: &str, component: &str) -> Option<Value> {
    let p = r.studio().shared().project.as_ref().unwrap();
    let e = p.scene().unwrap().entity(id).unwrap();
    e.fields
        .iter()
        .find(|(k, _)| k == component)
        .map(|(_, v)| v.clone())
}

fn parent(r: &Rig, id: &str) -> Option<String> {
    let p = r.studio().shared().project.as_ref().unwrap();
    p.scene().unwrap().entity(id).unwrap().parent.clone()
}

/// Where the entity stands in the world.
fn world(r: &Rig, id: &str) -> [f64; 3] {
    let p = r.studio().shared().project.as_ref().unwrap();
    let (parent, local) = crate::viewport::bridge::frames(p.scene().unwrap(), id).expect("placed");
    crate::viewport::bridge::compose(&parent, &local)
        .translation
        .to_array()
}

fn close(a: [f64; 3], b: [f64; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-6)
}

fn undo(r: &mut Rig) {
    r.key(PKey::Char('Z'), &[CTRL]);
}

#[track_caller]
fn made(r: &Rig) -> String {
    let ids = r.selected();
    let said = &r.studio().shared().diagnostics;
    assert_eq!(
        ids.len(),
        1,
        "what was made is selected: {said:?} {}",
        r.scene_text()
    );
    ids[0].clone()
}

/// The row of `id` is wholly inside the list.
fn shown(r: &Rig, id: &str) -> bool {
    let h = r.panel(hierarchy::ID).unwrap();
    let list = r.under(h, &[hierarchy::LIST]).unwrap();
    let Some(row) = r.under(list, &[id]) else {
        return false;
    };
    let (l, w) = (
        r.tree().layout_abs_rect(list).unwrap(),
        r.tree().scrolled_rect(row).unwrap(),
    );
    w.y >= l.y - 0.5 && w.y + w.h <= l.y + l.h + 0.5
}

fn right_click(r: &mut Rig, id: &str) {
    let row = r.row(id);
    let name = r.under(row, &[hierarchy::NAME]).unwrap_or(row);
    let (x, y) = r.centre(name);
    let button = |state| PlatformEvent::MouseButton {
        button: MouseButton::Right,
        state,
    };
    r.events(&[
        PlatformEvent::MouseMove {
            x: f64::from(x),
            y: f64::from(y),
        },
        button(ButtonState::Pressed),
        button(ButtonState::Released),
    ]);
}

/// Points at an item of a menu, as a hand does, and clicks it.
fn pick(r: &mut Rig, item: atlas_ui::UiNode) {
    let (x, y) = r.centre(item);
    r.events(&[PlatformEvent::MouseMove {
        x: f64::from(x),
        y: f64::from(y),
    }]);
    r.click_node(item, &[]);
}

fn menu_item(r: &mut Rig, item: &str) {
    let h = r.panel(hierarchy::ID).unwrap();
    let n = r
        .under(h, &[hierarchy::MENU, item])
        .unwrap_or_else(|| panic!("no {item} in the row's menu"));
    pick(r, n);
}

#[test]
fn a_created_entity_has_a_transform_and_is_shown() {
    let before = long_scene(80);
    let mut r = rig("add_create", &before);
    // With a root selected: beside it, at the view's focus, in the list and selected.
    r.click_row("ent_parent", &[]);
    r.key(PKey::Char('N'), &[CTRL, SHIFT]);
    r.settle();
    let id = made(&r);
    assert!(field(&r, &id, "transform").is_some(), "{}", r.scene_text());
    assert!(close(world(&r, &id), FOCUS), "{:?}", world(&r, &id));
    assert_eq!(parent(&r, &id), None, "a sibling of the selection");
    assert!(shown(&r, &id), "its row is scrolled to");
    undo(&mut r);
    assert_eq!(r.scene_text(), before, "one undo step");

    // With a child selected: under the same parent, still at the focus in the world.
    r.s.app_mut().shared_mut().selection.set("ent_child");
    r.settle();
    r.key(PKey::Char('N'), &[CTRL, SHIFT]);
    r.settle();
    let id = made(&r);
    assert_eq!(parent(&r, &id).as_deref(), Some("ent_parent"));
    assert!(close(world(&r, &id), FOCUS), "{:?}", world(&r, &id));
    assert!(shown(&r, &id), "its row is scrolled to");
    undo(&mut r);

    // From a row's menu: under that row.
    let mut r = rig("add_create_row", SCENE);
    right_click(&mut r, "ent_loose");
    menu_item(&mut r, "create");
    r.settle();
    let id = made(&r);
    assert_eq!(parent(&r, &id).as_deref(), Some("ent_loose"));
    assert!(field(&r, &id, "transform").is_some());

    // While a filter hides it, the filter gives way.
    let mut r = rig("add_create_filter", SCENE);
    let h = r.panel(hierarchy::ID).unwrap();
    let filter = r
        .under(h, &[hierarchy::filter::BAR, hierarchy::FILTER])
        .unwrap();
    r.click_node(filter, &[]);
    r.type_text("loose");
    assert_eq!(r.names(), ["Loose"]);
    r.key(PKey::Char('N'), &[CTRL, SHIFT]);
    r.settle();
    let id = made(&r);
    assert!(shown(&r, &id), "{:?}", r.names());
}

fn shape(r: &Rig, id: &str) -> Option<Value> {
    field(r, id, "Look").and_then(|l| l.field("shape").cloned())
}

#[test]
fn add_offers_primitives_lights_and_camera_in_one_undo_step() {
    let mut r = rig("add_menu", SCENE);
    // The toolbar's Add menu lists what the engine draws or runs.
    let bar = r.toolbar_node(crate::chrome::ADD).expect("the Add menu");
    let title = r.under(bar, &["new"]).expect("its title");
    r.click_node(title, &[]);
    for item in [
        "hierarchy_create",
        "hierarchy_add_cube",
        "hierarchy_add_sphere",
        "hierarchy_add_point_light",
        "hierarchy_add_spot_light",
        "hierarchy_add_camera",
        "hierarchy_add_model",
        "viewport_environment_add",
    ] {
        assert!(r.toolbar_node(item).is_some(), "no {item} in Add");
    }
    let cube = r.toolbar_node("hierarchy_add_cube").unwrap();
    pick(&mut r, cube);
    r.settle();
    let id = made(&r);
    assert_eq!(shape(&r, &id), Some(Value::Str("cuboid".to_owned())));
    assert!(close(world(&r, &id), FOCUS), "{:?}", world(&r, &id));
    assert!(shown(&r, &id));
    undo(&mut r);
    assert_eq!(r.scene_text(), SCENE, "one undo step");

    // The row's menu has them too, under the row.
    right_click(&mut r, "ent_loose");
    menu_item(&mut r, "add");
    let h = r.panel(hierarchy::ID).unwrap();
    let sphere = r
        .under(h, &[hierarchy::MENU, "add_menu", "hierarchy_add_sphere"])
        .expect("Sphere in Add");
    pick(&mut r, sphere);
    r.settle();
    let id = made(&r);
    assert_eq!(shape(&r, &id), Some(Value::Str("sphere".to_owned())));
    assert_eq!(parent(&r, &id).as_deref(), Some("ent_loose"));
    undo(&mut r);
    assert_eq!(r.scene_text(), SCENE);

    // The lights, above the focus; the spot looks down.
    for (command, kind) in [
        ("hierarchy_add_point_light", "point"),
        ("hierarchy_add_spot_light", "spot"),
    ] {
        toolbar_add(&mut r, command);
        let id = made(&r);
        let light = field(&r, &id, "Light").expect("a light");
        assert_eq!(light.field("kind"), Some(&Value::Str(kind.to_owned())));
        let at = world(&r, &id);
        assert!(close([at[0], FOCUS[1], at[2]], FOCUS) && at[1] > FOCUS[1]);
        if kind == "spot" {
            let p = r.studio().shared().project.as_ref().unwrap();
            let (_, local) = crate::viewport::bridge::frames(p.scene().unwrap(), &id).unwrap();
            let dir = local.rotation * atlas_math::Vec3::NEG_Z;
            assert!(dir.y < -0.999, "it lights what is under it: {dir:?}");
        }
        undo(&mut r);
        assert_eq!(r.scene_text(), SCENE, "one undo step");
    }

    // The camera sees what the view sees.
    toolbar_add(&mut r, "hierarchy_add_camera");
    let id = made(&r);
    assert!(field(&r, &id, "Camera").is_some());
    let view = *r.studio().shared().view.camera();
    let (eye, rotation) = (view.eye(), view.to_camera().rotation);
    assert!(close(world(&r, &id), eye.to_array()));
    let p = r.studio().shared().project.as_ref().unwrap();
    let (_, local) = crate::viewport::bridge::frames(p.scene().unwrap(), &id).unwrap();
    assert!(local.rotation.dot(rotation).abs() > 1.0 - 1e-9);
    undo(&mut r);

    // A model by its path.
    run(
        &mut r,
        "hierarchy.add.model",
        &[("path", Value::Str("models/tower.gltf".to_owned()))],
    );
    let id = made(&r);
    let mesh = field(&r, &id, "Mesh").expect("a mesh");
    assert_eq!(
        mesh.field("path"),
        Some(&Value::Str("models/tower.gltf".to_owned()))
    );
    assert_eq!(r.entity_name(&id).as_deref(), Some("tower"));
    undo(&mut r);
    assert_eq!(r.scene_text(), SCENE);
}

#[test]
fn add_model_lists_the_models_of_the_project() {
    let mut r = rig("add_models", SCENE);
    let dir = r.dir.path().to_path_buf();
    std::fs::create_dir_all(dir.join("models")).unwrap();
    std::fs::write(dir.join("models/tower.gltf"), "{}").unwrap();
    std::fs::write(dir.join("models/notes.txt"), "x").unwrap();
    // Opened again: the listing is of the folder as it is now.
    r.s.app_mut().close_project();
    r.settle();
    r.s.app_mut().open(&dir).unwrap();
    r.settle();
    run(&mut r, "hierarchy.add.model", &[]);
    let h = r.panel(hierarchy::ID).unwrap();
    let item = r
        .under(h, &["models", "models/tower.gltf"])
        .expect("the model is listed");
    assert!(
        r.under(h, &["models", "models/notes.txt"]).is_none(),
        "only models"
    );
    pick(&mut r, item);
    r.settle();
    let id = made(&r);
    assert!(field(&r, &id, "Mesh").is_some(), "{}", r.scene_text());
}

/// Words a person types in the palette and the command they find.
const WORDS: [(Lang, &str, &str); 9] = [
    (Lang::En, "cube", "hierarchy.add.cube"),
    (Lang::En, "light", "hierarchy.add.point_light"),
    (Lang::En, "light", "hierarchy.add.spot_light"),
    (Lang::En, "camera", "hierarchy.add.camera"),
    (Lang::En, "sun", "viewport.environment.add"),
    (Lang::Es, "cubo", "hierarchy.add.cube"), // lang-ignore
    (Lang::Es, "luz", "hierarchy.add.point_light"), // lang-ignore
    (Lang::Es, "modelo", "hierarchy.add.model"), // lang-ignore
    (Lang::Es, "esfera", "hierarchy.add.sphere"), // lang-ignore
];

#[test]
fn the_palette_finds_what_add_makes_in_both_languages() {
    for (lang, word, id) in WORDS {
        let mut r = Rig::with("add_palette", SCENE, (1280, 800), lang, ThemeChoice::Dark);
        r.key(PKey::Char('K'), &[CTRL]);
        r.type_text(word);
        let found = r.studio().palette_results();
        assert!(found.iter().any(|f| f == id), "{word}: {found:?}");
    }
}

/// The project's layer of the Studio settings with placement by kind on.
const SECTIONS_ON: &str = "//! atlas config 1\n{ studio: { hierarchy: { sections: true } } }\n";

/// Whether the project's own layer turns placement by kind on.
fn places_by_kind(dir: &std::path::Path) -> bool {
    let text = std::fs::read_to_string(dir.join("studio.config.atl"));
    text.is_ok_and(|t| t.contains("sections: true"))
}

fn sections_on(r: &mut Rig) {
    let dir = r.dir.path().to_path_buf();
    std::fs::write(dir.join("studio.config.atl"), SECTIONS_ON).unwrap();
    r.s.app_mut().close_project();
    r.settle();
    r.s.app_mut().open(&dir).unwrap();
    r.settle();
}

#[test]
fn add_places_by_kind_when_the_setting_is_on() {
    // An existing project does not change by itself.
    let mut r = rig("add_sections_off", SCENE);
    toolbar_add(&mut r, "hierarchy_add_point_light");
    let id = made(&r);
    assert_eq!(parent(&r, &id), None);
    assert!(!r.scene_text().contains("Folder"));

    for (lang, lighting) in [(Lang::En, "Lighting"), (Lang::Es, "Iluminaci\u{f3}n")] {
        let size = (1280, 800);
        let mut r = Rig::with("add_sections", SCENE, size, lang, ThemeChoice::Dark);
        sections_on(&mut r);
        // Beside nothing, whatever is selected: its section, made in the same step.
        r.click_row("ent_child", &[]);
        toolbar_add(&mut r, "hierarchy_add_point_light");
        let id = made(&r);
        let section = parent(&r, &id).expect("in a section");
        assert_eq!(r.entity_name(&section).as_deref(), Some(lighting));
        assert!(shown(&r, &id), "its row is shown");
        let first = r.scene_text();
        undo(&mut r);
        assert_eq!(r.scene_text(), SCENE, "one undo step");
        r.key(PKey::Char('Y'), &[CTRL]);
        assert_eq!(r.scene_text(), first);
        // The next of the kind, and the Environment, go to the same one.
        toolbar_add(&mut r, "hierarchy_add_spot_light");
        let next = made(&r);
        assert_eq!(parent(&r, &next).as_deref(), Some(section.as_str()));
        toolbar_add(&mut r, "viewport_environment_add");
        let text = r.scene_text();
        let p = r.studio().shared().project.as_ref().unwrap();
        let sky = p.scene().unwrap().entities().iter();
        let sky = sky.filter(|e| e.name.as_deref() == Some("Environment"));
        let parents: Vec<_> = sky.map(|e| e.parent.as_deref()).collect();
        assert_eq!(parents, [Some(section.as_str())], "{text}");
        // A row's menu still means that row.
        right_click(&mut r, "ent_loose");
        menu_item(&mut r, "create");
        r.settle();
        let id = made(&r);
        assert_eq!(parent(&r, &id).as_deref(), Some("ent_loose"));
    }
}

#[test]
fn a_new_project_places_by_kind() {
    let state = crate::start_tests::State::new("new_sections");
    let mut r = crate::start_tests::start(&state, Lang::En);
    let dir = state.0.join("made");
    r.click(&crate::start::view::NEW_PATH_AT[1..]);
    r.type_line(&crate::start_tests::text_of(&dir));
    assert_eq!(r.opened(), Some(dir.clone()));
    assert!(places_by_kind(&dir));
}

#[test]
fn organise_is_in_the_scene_menu_and_one_undo_step() {
    let course = crate::menus_tests::COURSE;
    let spoken = [
        (Lang::En, "organise", "World"),
        (Lang::Es, "organizar", "Mundo"), // lang-ignore
    ];
    for (lang, word, world) in spoken {
        let mut r = crate::menus_tests::course("organise_menu", lang);
        // The menu bar has no Scene menu: Organise by Kind is the Edit menu's, and the palette's.
        let menu = crate::menus_tests::open(&mut r, "edit");
        let item = r
            .under(menu, &["scene_organise"])
            .expect("Organise by Kind in the menu");
        pick(&mut r, item);
        r.settle();
        let names: Vec<String> = {
            let p = r.studio().shared().project.as_ref().unwrap();
            let roots = p.scene().unwrap().entities().iter();
            let roots = roots.filter(|e| e.parent.is_none());
            roots.filter_map(|e| e.name.clone()).collect()
        };
        assert_eq!(names.len(), 3, "{names:?}");
        assert_eq!(names[0], world, "named in the person's language");
        let dir = r.dir.path().to_path_buf();
        assert!(
            places_by_kind(&dir),
            "the project places by kind from now on"
        );
        undo(&mut r);
        assert_eq!(r.scene_text(), course, "one undo step");

        r.key(PKey::Char('K'), &[CTRL]);
        r.type_text(word);
        r.key(PKey::Enter, &[]);
        r.settle();
        assert!(r.scene_text().contains(&format!("name: \"{world}\"")));
        assert!(r.studio().shared().diagnostics.is_empty());
    }
}

/// What is typed finds a name with or without its accents, and a word that starts with it goes
/// before one that only holds it, a command or an entity.
#[test]
fn an_accent_does_not_lower_a_result() {
    let scene = SCENE
        .replace("name: \"Parent\"", "name: \"Webcam\"")
        .replace("name: \"Loose\"", "name: \"C\u{e1}mara dos\""); // lang-ignore
    let found = |word: &str| {
        let (size, lang) = ((1280, 800), Lang::Es);
        let mut r = Rig::with("palette_accents", &scene, size, lang, ThemeChoice::Dark);
        r.key(PKey::Char('K'), &[CTRL]);
        r.type_text(word);
        r.studio().palette_results().to_vec()
    };
    for word in ["cam", "c\u{e1}m"] {
        let all = found(word);
        let at = |id: &str| {
            all.iter()
                .position(|f| f == id)
                .unwrap_or_else(|| panic!("{word}: no {id} in {all:?}"))
        };
        let camera = at("hierarchy.add.camera");
        assert!(camera < at("entity:ent_loose"), "{word}: {all:?}");
        assert!(
            at("entity:ent_loose") < at("entity:ent_parent"),
            "{word}: {all:?}"
        );
    }
    let whole = ["anadir camara", "A\u{d1}ADIR C\u{c1}MARA"]; // lang-ignore
    for word in whole {
        let first = found(word).first().cloned();
        assert_eq!(first.as_deref(), Some("hierarchy.add.camera"), "{word}");
    }
}
