//! The Files panel and the asset fields (package SA-12, findings 14 and 38 of the Studio audit of
//! 2026-12-02): folders fold, the row's menu, a rename that would
//! leave a reference dangling is refused, a model dragged into the view, and the picker of a
//! field that names a file.

use std::path::Path;

use atlas_platform::{ButtonState, Key as PKey, MouseButton, PlatformEvent};
use atlas_reflect::Value;
use atlas_ui::UiNode;

use crate::panels::{files, hierarchy, inspector};
use crate::session::{Session, ThemeChoice};
use crate::strings::Lang;
use crate::studio_support::{components, options, Folder, Rig, CTRL};
use crate::viewport::panel as view;

/// A floor whose top is at y 0, an entity with a picture and an empty sound, and nothing else.
const SCENE: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_floor\", name: \"Floor\", transform: { position: [0.0, -0.5, 0.0], rotation: [0.0, 0.0, 0.0, 1.0], scale: [1.0, 1.0, 1.0] }, Look: { shape: \"cuboid\", size: { x: 40.0, y: 1.0, z: 40.0 } } },
    { id: \"ent_noise\", name: \"Noise\", transform: { position: [0.0, 0.0, 0.0] }, Animator: { skeleton: \"\", clip: \"\" }, AudioSource: { sound: \"\" }, Mesh: { path: \"models/box.gltf\", texture: \"art/a.png\" } },
  ],
}
";

const OTHER: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_other\", name: \"Other\" },
  ],
}
";

/// A triangle one unit high whose lowest edge is at -0.5.
const MODEL: &str = r#"{
  "asset": { "version": "2.0" },
  "buffers": [{ "byteLength": 36, "uri": "data:application/octet-stream;base64,AAAAvwAAAL8AAAAAAAAAPwAAAL8AAAAAAAAAAAAAAD8AAAAA" }],
  "bufferViews": [{ "buffer": 0, "byteOffset": 0, "byteLength": 36 }],
  "accessors": [{ "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [-0.5, -0.5, 0], "max": [0.5, 0.5, 0] }],
  "meshes": [{ "name": "Tri", "primitives": [{ "attributes": { "POSITION": 0 } }] }],
  "nodes": [{ "mesh": 0 }],
  "scenes": [{ "nodes": [0] }],
  "scene": 0
}"#;

fn write(dir: &Path, path: &str, text: &str) {
    let file = dir.join(path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, text).unwrap();
}

fn fill(dir: &Path) {
    write(dir, "scenes/other.atl", OTHER);
    write(dir, "models/box.gltf", MODEL);
    write(dir, "models/spare.gltf", MODEL);
    let png = atlas_image::encode_png(1, 1, &[255; 4]).unwrap();
    std::fs::create_dir_all(dir.join("art")).unwrap();
    std::fs::write(dir.join("art/a.png"), png).unwrap();
    write(dir, "art/b.png", "not read here");
    write(dir, "sounds/step.wav", "not read here");
    write(dir, "notes/todo.txt", "nothing");
}

pub(crate) fn open(dir: Folder) -> Rig {
    let mut s = Session::studio(
        crate::tests::bridge(),
        &options((1280, 1700), Lang::En, ThemeChoice::Dark),
    );
    s.app_mut().set_components(components());
    s.app_mut().open(dir.path()).unwrap();
    let mut r = Rig { s, dir };
    r.settle();
    r
}

pub(crate) fn rig(test: &str) -> Rig {
    let dir = Folder::project(test, SCENE);
    fill(dir.path());
    open(dir)
}

pub(crate) fn row(r: &Rig, path: &str) -> Option<UiNode> {
    let content = r.panel(files::ID).expect("the Files panel");
    r.under(content, &[files::LIST, path])
}

/// Waits for the watcher to see the file (its clock is the frames').
#[track_caller]
pub(crate) fn listed(r: &mut Rig, path: &str) {
    for _ in 0..200 {
        if row(r, path).is_some() {
            return;
        }
        r.settle();
    }
    panic!("{path} is never listed");
}

#[track_caller]
fn at(r: &Rig, path: &str) -> (f32, f32) {
    let node = row(r, path).unwrap_or_else(|| panic!("no row {path}"));
    r.centre(r.under(node, &["name"]).unwrap_or(node))
}

fn to(p: (f32, f32)) -> PlatformEvent {
    PlatformEvent::MouseMove {
        x: f64::from(p.0),
        y: f64::from(p.1),
    }
}

fn button(button: MouseButton, down: bool) -> PlatformEvent {
    PlatformEvent::MouseButton {
        button,
        state: if down {
            ButtonState::Pressed
        } else {
            ButtonState::Released
        },
    }
}

#[track_caller]
pub(crate) fn click(r: &mut Rig, path: &str) {
    let p = at(r, path);
    r.events(&[
        to(p),
        button(MouseButton::Left, true),
        button(MouseButton::Left, false),
    ]);
    r.settle();
}

#[track_caller]
pub(crate) fn menu(r: &mut Rig, path: &str) -> UiNode {
    let p = at(r, path);
    r.events(&[
        to(p),
        button(MouseButton::Right, true),
        button(MouseButton::Right, false),
    ]);
    r.settle();
    let content = r.panel(files::ID).unwrap();
    r.under(content, &["menu"]).expect("the row's menu")
}

#[track_caller]
pub(crate) fn choose(r: &mut Rig, path: &str, item: &str) {
    let m = menu(r, path);
    let node = r
        .under(m, &[item])
        .unwrap_or_else(|| panic!("no {item} in the menu of {path}"));
    r.click_node(node, &[]);
    r.settle();
}

/// The items of the menu of `path` that exist.
pub(crate) fn items(r: &mut Rig, path: &str) -> Vec<&'static str> {
    let m = menu(r, path);
    let found = [
        "open",
        "rename",
        "new_folder",
        "copy_path",
        "show_in_folder",
    ]
    .into_iter()
    .filter(|i| r.under(m, &[i]).is_some())
    .collect();
    r.key(PKey::Escape, &[]);
    r.settle();
    found
}

fn drag(r: &mut Rig, from: (f32, f32), onto: (f32, f32)) {
    r.events(&[to(from), button(MouseButton::Left, true)]);
    for i in 1..=8 {
        #[expect(clippy::cast_precision_loss, reason = "a small step count")]
        let t = i as f32 / 8.0;
        r.events(&[to((
            from.0 + (onto.0 - from.0) * t,
            from.1 + (onto.1 - from.1) * t,
        ))]);
    }
    r.events(&[button(MouseButton::Left, false)]);
    r.events(&[to((onto.0 + 1.0, onto.1))]);
    r.settle();
}

pub(crate) fn codes(r: &Rig) -> Vec<String> {
    let said = &r.studio().shared().diagnostics;
    said.iter().map(|d| d.code.clone()).collect()
}

fn said(r: &Rig) -> String {
    let said = &r.studio().shared().diagnostics;
    said.last().map_or_else(String::new, |d| d.message.clone())
}

fn field(r: &Rig, id: &str, component: &str, name: &str) -> Option<Value> {
    let p = r.studio().shared().project.as_ref().unwrap();
    let e = p.scene().unwrap().entity(id)?;
    let (_, v) = e.fields.iter().find(|(n, _)| n == component)?;
    v.field(name).cloned()
}

#[expect(clippy::unnecessary_wraps, reason = "compared with what `field` gives")]
fn text(s: &str) -> Option<Value> {
    Some(Value::Str(s.to_owned()))
}

fn type_name(r: &mut Rig, name: &str) {
    r.key(PKey::Char('A'), &[CTRL]);
    r.type_text(name);
    r.key(PKey::Enter, &[]);
    r.settle();
}

#[test]
fn a_folder_folds_and_is_remembered() {
    let mut r = rig("files_fold");
    assert!(row(&r, "models/box.gltf").is_some());
    click(&mut r, "models");
    assert!(row(&r, "models").is_some());
    assert!(row(&r, "models/box.gltf").is_none(), "folded");
    assert!(row(&r, "art/a.png").is_some(), "only that folder");
    click(&mut r, "art");
    click(&mut r, "art");
    assert!(row(&r, "art/a.png").is_some(), "a second press unfolds");
    // The next session shows it folded; the scene and its files do not change.
    let Rig { s, dir } = r;
    drop(s);
    let mut r = open(dir);
    assert!(row(&r, "models/box.gltf").is_none(), "remembered");
    assert!(row(&r, "art/a.png").is_some());
    click(&mut r, "models");
    let Rig { s, dir } = r;
    drop(s);
    let r = open(dir);
    assert!(row(&r, "models/box.gltf").is_some());
    assert_eq!(codes(&r), Vec::<String>::new());
}

#[test]
fn the_row_menu_offers_what_the_studio_can_do() {
    let mut r = rig("files_menu");
    assert_eq!(
        items(&mut r, "models/box.gltf"),
        ["rename", "new_folder", "copy_path"],
        "what the Studio can do with a file"
    );
    assert_eq!(
        items(&mut r, "project.atl"),
        ["new_folder", "copy_path"],
        "the engine reads it by its name"
    );
    choose(&mut r, "models/box.gltf", "copy_path");
    assert_eq!(
        r.s.app_mut().clipboard_for_tests().as_deref(),
        Some("models/box.gltf")
    );
}

#[test]
fn renaming_a_referenced_file_is_refused_naming_who() {
    let mut r = rig("files_rename_refused");
    choose(&mut r, "models/box.gltf", "rename");
    type_name(&mut r, "crate.gltf");
    assert_eq!(codes(&r), ["ATL-STUDIO-0014"]);
    assert!(said(&r).contains("scenes/main.atl"), "{}", said(&r));
    assert!(r.dir.path().join("models/box.gltf").exists());
    assert!(row(&r, "models/box.gltf").is_some());
    // A folder that holds a referenced file, the open scene and a scene the manifest names.
    for path in ["art", "scenes/main.atl"] {
        let before = codes(&r).len();
        r.key(PKey::Escape, &[]);
        r.settle();
        choose(&mut r, path, "rename");
        type_name(&mut r, "moved.atl");
        assert_eq!(codes(&r)[before..], ["ATL-STUDIO-0014"], "{path}");
        assert!(r.dir.path().join(path).exists(), "{path}");
    }
    // A reference that is not saved yet counts.
    r.key(PKey::Escape, &[]);
    r.settle();
    let args = crate::project::obj(&[
        ("id", Value::Str("ent_noise".to_owned())),
        ("path", Value::Str("Mesh.path".to_owned())),
        ("value", Value::Str("models/spare.gltf".to_owned())),
    ]);
    r.s.app_mut()
        .shared_mut()
        .run("scene.entity.set", args)
        .unwrap();
    let before = codes(&r).len();
    choose(&mut r, "models/spare.gltf", "rename");
    type_name(&mut r, "other.gltf");
    assert_eq!(codes(&r)[before..], ["ATL-STUDIO-0014"]);
    assert!(r.dir.path().join("models/spare.gltf").exists());
}

#[test]
fn a_file_nothing_names_is_renamed_and_never_over_another() {
    let mut r = rig("files_rename");
    choose(&mut r, "models/spare.gltf", "rename");
    type_name(&mut r, "chest.gltf");
    assert_eq!(codes(&r), Vec::<String>::new(), "{}", said(&r));
    assert!(!r.dir.path().join("models/spare.gltf").exists());
    assert_eq!(
        std::fs::read_to_string(r.dir.path().join("models/chest.gltf")).unwrap(),
        MODEL
    );
    listed(&mut r, "models/chest.gltf");
    assert!(row(&r, "models/spare.gltf").is_none());
    for (name, why) in [
        ("box.gltf", "taken"),
        ("../out.gltf", "a path"),
        ("a:b.gltf", "refused"),
    ] {
        let before = codes(&r).len();
        choose(&mut r, "models/chest.gltf", "rename");
        type_name(&mut r, name);
        assert_eq!(codes(&r).len(), before + 1, "{why}");
        assert!(r.dir.path().join("models/chest.gltf").exists(), "{why}");
        r.key(PKey::Escape, &[]);
        r.settle();
    }
    // Escape leaves it.
    let before = codes(&r).len();
    choose(&mut r, "models/chest.gltf", "rename");
    r.type_text("zzz");
    r.key(PKey::Escape, &[]);
    r.settle();
    assert!(r.dir.path().join("models/chest.gltf").exists());
    assert_eq!(codes(&r).len(), before);
    // A folder nothing names.
    choose(&mut r, "notes", "rename");
    type_name(&mut r, "pages");
    assert!(r.dir.path().join("pages/todo.txt").exists(), "{}", said(&r));
    listed(&mut r, "pages/todo.txt");
}

#[test]
fn a_new_folder_shows_though_it_is_empty_and_is_named_in_place() {
    let mut r = rig("files_new_folder");
    choose(&mut r, "models", "new_folder");
    type_name(&mut r, "trees");
    assert!(r.dir.path().join("models/trees").is_dir(), "{}", said(&r));
    assert!(row(&r, "models/trees").is_some(), "an empty folder shows");
    // From a file: beside it.
    choose(&mut r, "art/a.png", "new_folder");
    r.key(PKey::Escape, &[]);
    r.settle();
    let made: Vec<_> = std::fs::read_dir(r.dir.path().join("art"))
        .unwrap()
        .filter(|e| e.as_ref().unwrap().file_type().unwrap().is_dir())
        .collect();
    assert_eq!(made.len(), 1);
    assert_eq!(codes(&r), Vec::<String>::new());
}

fn view_centre(r: &Rig) -> (f32, f32) {
    let content = r.panel(view::ID).unwrap();
    r.centre(view::view_node(r.tree(), content).unwrap())
}

fn placed(r: &Rig) -> (String, [f64; 3]) {
    let ids = r.selected();
    assert_eq!(ids.len(), 1, "what was dropped is selected: {:?}", codes(r));
    let p = r.studio().shared().project.as_ref().unwrap();
    let (up, local) = crate::viewport::bridge::frames(p.scene().unwrap(), &ids[0]).unwrap();
    let at = crate::viewport::bridge::compose(&up, &local).translation;
    (ids[0].clone(), at.to_array())
}

#[test]
fn dragging_a_model_into_the_view_places_it_in_one_undo_step() {
    let mut r = rig("files_drag_view");
    let before = r.scene_text();
    let from = at(&r, "models/spare.gltf");
    let onto = view_centre(&r);
    drag(&mut r, from, onto);
    assert_eq!(r.entity_count(), 3, "{:?}", codes(&r));
    let (id, p) = placed(&r);
    assert_eq!(field(&r, &id, "Mesh", "path"), text("models/spare.gltf"));
    // It rests on the floor (its top is at 0): half its height above.
    assert!((p[1] - 0.5).abs() < 1e-6, "{p:?}");
    r.key(PKey::Char('Z'), &[CTRL]);
    r.settle();
    assert_eq!(r.scene_text(), before, "one undo step");
    // A picture has no place in the view, and a drop on the panel it came from is nothing.
    let from = at(&r, "art/a.png");
    drag(&mut r, from, onto);
    let from = at(&r, "models/spare.gltf");
    let onto = at(&r, "art");
    drag(&mut r, from, onto);
    assert_eq!(r.scene_text(), before);
    assert_eq!(codes(&r), Vec::<String>::new());
}

#[test]
fn dragging_a_model_into_the_hierarchy_places_it_under_the_row() {
    let mut r = rig("files_drag_tree");
    let before = r.scene_text();
    let from = at(&r, "models/spare.gltf");
    let node = r.row("ent_noise");
    let onto = r.centre(node);
    drag(&mut r, from, onto);
    assert_eq!(r.entity_count(), 3, "{:?}", codes(&r));
    let (id, _) = placed(&r);
    let p = r.studio().shared().project.as_ref().unwrap();
    let made = p.scene().unwrap().entity(&id).unwrap().parent.clone();
    assert_eq!(made.as_deref(), Some("ent_noise"));
    r.key(PKey::Char('Z'), &[CTRL]);
    r.settle();
    assert_eq!(r.scene_text(), before);
    // Off the rows: a root.
    let h = r.panel(hierarchy::ID).unwrap();
    let list = r
        .tree()
        .layout_abs_rect(r.under(h, &["list"]).unwrap())
        .unwrap();
    let from = at(&r, "models/spare.gltf");
    drag(&mut r, from, (list.x + 60.0, list.y + list.h - 6.0));
    let (id, _) = placed(&r);
    let p = r.studio().shared().project.as_ref().unwrap();
    assert_eq!(p.scene().unwrap().entity(&id).unwrap().parent, None);
}

#[test]
fn a_model_dropped_between_two_rows_goes_there() {
    let mut r = rig("files_drag_between");
    let before = r.scene_text();
    let rows = r.names();
    let line = |r: &Rig| {
        let rect = r.tree().scrolled_rect(r.row("ent_noise")).unwrap();
        let first = r.names()[0] == "Noise";
        // The line the two rows share, whichever of them is first.
        (
            rect.x + 60.0,
            if first {
                rect.y + rect.h - 1.0
            } else {
                rect.y + 1.0
            },
        )
    };
    let (from, to) = (at(&r, "models/spare.gltf"), line(&r));
    drag(&mut r, from, to);
    assert_eq!(codes(&r), Vec::<String>::new());
    let (id, _) = placed(&r);
    let names = r.names();
    assert_eq!(names.len(), 3, "{names:?}");
    assert_eq!((&names[0], &names[2]), (&rows[0], &rows[1]), "{names:?}");
    let p = r.studio().shared().project.as_ref().unwrap();
    assert_eq!(p.scene().unwrap().entity(&id).unwrap().parent, None);
    r.key(PKey::Char('Z'), &[CTRL]);
    r.settle();
    assert_eq!(r.scene_text(), before, "one undo step");

    // Not while the rows are sorted by name: nothing is made.
    let sort = r.s.app_mut().shared_mut();
    sort.run("studio.hierarchy.sort_name", crate::project::obj(&[]))
        .unwrap();
    r.settle();
    let (from, to) = (at(&r, "models/spare.gltf"), line(&r));
    drag(&mut r, from, to);
    assert_eq!(r.scene_text(), before);
    assert!(
        r.studio().shared().notice.is_some(),
        "the status bar says why"
    );
}

/// The asset button of a field's row, and the text it shows.
fn asset(r: &Rig, component: &str, name: &str) -> (UiNode, String) {
    let key = format!("f:{component}.{name}");
    let i = r.panel(inspector::ID).unwrap();
    let node = r
        .under(i, &[inspector::GRID, &key, &key])
        .unwrap_or_else(|| panic!("no {key}"));
    let shown = r
        .tree()
        .text(node)
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
        .or_else(|| {
            r.tree()
                .children(node)
                .find_map(|c| r.tree().text(c).map(str::to_owned))
        });
    (node, shown.unwrap_or_default())
}

fn offered(r: &Rig) -> Vec<String> {
    let i = r.panel(inspector::ID).unwrap();
    let list = r.under(i, &["assets", "box", "picks"]).expect("the picker");
    let known = [
        "none",
        "models/box.gltf",
        "models/spare.gltf",
        "art/a.png",
        "art/b.png",
        "sounds/step.wav",
        "sounds/steps.atl",
        "scenes/other.atl",
    ];
    known
        .into_iter()
        .filter(|k| r.under(list, &[k]).is_some())
        .map(str::to_owned)
        .collect()
}

fn pick(r: &mut Rig, item: &str) {
    let i = r.panel(inspector::ID).unwrap();
    let node = r.under(i, &["assets", "box", "picks", item]).expect(item);
    r.click_node(node, &[]);
    r.settle();
}

#[test]
fn an_asset_field_picks_by_type_and_shows_none() {
    let dir = Folder::project("asset_fields", SCENE);
    fill(dir.path());
    let asset_text = "//! atlas sound_asset 1
{ clips: [{ sound: \"sounds/step.wav\" }] }
";
    write(dir.path(), "sounds/steps.atl", asset_text);
    let mut r = open(dir);
    r.click_row("ent_noise", &[]);
    let (node, shown) = asset(&r, "AudioSource", "sound");
    assert_eq!(shown, "None", "an empty field says None, not its label");
    r.click_node(node, &[]);
    r.settle();
    assert_eq!(offered(&r), ["none", "sounds/step.wav", "sounds/steps.atl"]);
    pick(&mut r, "sounds/step.wav");
    assert_eq!(
        field(&r, "ent_noise", "AudioSource", "sound"),
        text("sounds/step.wav"),
        "{:?}",
        codes(&r)
    );
    assert_eq!(asset(&r, "AudioSource", "sound").1, "sounds/step.wav");
    // A text that names no file says so too.
    let i = r.panel(inspector::ID).unwrap();
    let key = "f:Animator.clip";
    let clip = r.under(i, &[inspector::GRID, key, key]).expect("the clip");
    let says: Vec<_> = r
        .tree()
        .children(clip)
        .filter_map(|c| r.tree().text(c).map(str::to_owned))
        .filter(|t| !t.is_empty())
        .collect();
    assert_eq!(says, ["None"]);
    let before = r.scene_text();

    let (node, shown) = asset(&r, "Mesh", "texture");
    assert_eq!(shown, "art/a.png");
    r.click_node(node, &[]);
    r.settle();
    assert_eq!(offered(&r), ["none", "art/a.png", "art/b.png"]);
    r.type_text("b.p");
    r.settle();
    assert_eq!(offered(&r), ["none", "art/b.png"], "the search");
    pick(&mut r, "art/b.png");
    assert_eq!(field(&r, "ent_noise", "Mesh", "texture"), text("art/b.png"));
    r.key(PKey::Char('Z'), &[CTRL]);
    r.settle();
    assert_eq!(r.scene_text(), before, "one undo step");

    let (node, _) = asset(&r, "Mesh", "texture");
    r.click_node(node, &[]);
    r.settle();
    pick(&mut r, "none");
    assert_eq!(field(&r, "ent_noise", "Mesh", "texture"), text(""));
    assert_eq!(asset(&r, "Mesh", "texture").1, "None");
}

#[test]
fn dragging_an_asset_onto_a_matching_field_sets_it() {
    let mut r = rig("asset_drag");
    r.click_row("ent_noise", &[]);
    let before = r.scene_text();
    let onto = r.centre(asset(&r, "AudioSource", "sound").0);
    let from = at(&r, "art/a.png");
    drag(&mut r, from, onto);
    assert_eq!(r.scene_text(), before, "a picture is no sound");
    let from = at(&r, "sounds/step.wav");
    drag(&mut r, from, onto);
    assert_eq!(
        field(&r, "ent_noise", "AudioSource", "sound"),
        text("sounds/step.wav")
    );
    r.key(PKey::Char('Z'), &[CTRL]);
    r.settle();
    assert_eq!(r.scene_text(), before, "one undo step");
    assert_eq!(codes(&r), Vec::<String>::new());
}

#[test]
fn files_panel_shows_every_kind_in_both_themes() {
    // ICN-2: one file of every kind, each with its own icon, on the dark and the light theme.
    for (theme, tag) in [(ThemeChoice::Dark, "dark"), (ThemeChoice::Light, "light")] {
        let dir = Folder::project(&format!("icn2-kinds-{tag}"), OTHER);
        let path = dir.path();
        // At the top level, so the panel holds every row: only scenes and materials need
        // their folder.
        write(path, "box.gltf", MODEL);
        let png = atlas_image::encode_png(1, 1, &[255; 4]).unwrap();
        std::fs::write(path.join("a.png"), png).unwrap();
        write(path, "materials/stone.atl", OTHER);
        write(path, "a.as", "// a\n");
        write(path, "b.lua", "-- b\n");
        write(path, "c.rs", "// c\n");
        write(path, "d.wgsl", "// d\n");
        write(path, "e.ttf", "not read here");
        write(path, "f.wav", "not read here");
        write(path, "g.txt", "nothing");
        let mut s = Session::studio(
            crate::tests::bridge(),
            &options((1024, 1440), Lang::En, theme),
        );
        s.app_mut().set_components(components());
        s.app_mut().open(path).unwrap();
        let mut r = Rig { s, dir };
        r.settle();
        listed(&mut r, "g.txt");
        crate::tests::golden(&format!("studio_files_kinds_en_{tag}"), &r.s.png());
    }
}
