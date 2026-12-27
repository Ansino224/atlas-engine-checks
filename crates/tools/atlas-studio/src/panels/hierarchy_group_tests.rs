//! Folders and groups in the hierarchy (package GR-3): the keys and the menu that group,
//! ungroup and make folders, expand and collapse, the icons of the rows and the person's lock.
//! Grouping never moves an entity in the world, and the lock never touches the scene.

use atlas_math::Mat4;
use atlas_platform::{ButtonState, Key as PKey, MouseButton, PlatformEvent};

use crate::commands::{bindings, studio_dispatcher};
use crate::panel::PanelHost;
use crate::panels::{builtin, hierarchy, inspector};
use crate::session::ThemeChoice;
use crate::strings::{Lang, KEYS};
use crate::studio_support::{Rig, CTRL, SHIFT};
use crate::viewport::bridge_tests::SCENE;

const ALT: PKey = PKey::Alt;
/// The person's file of the locked entities.
const LOCKED: &str = ".atlas/studio-locked.atl"; // fixed: the design's file name
/// A moved, turned and scaled child keeps its world matrix to within rounding.
const NEAR: f64 = 1e-12; // fixed: a few roundings of numbers of size 10

/// Two branches of three levels.
const TREE: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_root1\", name: \"Root\" },
    { id: \"ent_mid11\", name: \"Mid\" },
    { id: \"ent_leaf1\", name: \"Leaf\" },
    { id: \"ent_other\", name: \"Other\" },
    { id: \"ent_kid11\", name: \"Kid\" },
  ],
  relations: [
    { kind: \"parent\", from: \"ent_mid11\", to: \"ent_root1\" },
    { kind: \"parent\", from: \"ent_leaf1\", to: \"ent_mid11\" },
    { kind: \"parent\", from: \"ent_kid11\", to: \"ent_other\" },
  ],
}
";

fn rig(test: &str, scene: &str, lang: Lang) -> Rig {
    Rig::with(test, scene, (1280, 1200), lang, ThemeChoice::Dark)
}

fn boxes(test: &str) -> Rig {
    rig(test, SCENE, Lang::En)
}

fn parent(r: &Rig, id: &str) -> Option<String> {
    let p = r.studio().shared().project.as_ref().unwrap();
    p.scene().unwrap().entity(id).unwrap().parent.clone()
}

/// Whether the entity `id` has the component `name`.
fn has(r: &Rig, id: &str, name: &str) -> bool {
    let p = r.studio().shared().project.as_ref().unwrap();
    let scene = p.scene().unwrap();
    let e = scene.entity(id).unwrap_or_else(|| panic!("no {id}"));
    e.fields.iter().any(|(n, _)| n == name)
}

fn revision(r: &Rig) -> u64 {
    let p = r.studio().shared().project.as_ref().unwrap();
    p.scene().unwrap().revision()
}

fn world(r: &Rig, id: &str) -> Mat4 {
    r.studio().shared().view.draw.of(id)[0].matrix
}

const DRAWN: [&str; 4] = ["ent_ground", "ent_sphere", "ent_crate", "ent_lever"];

fn worlds(r: &Rig) -> Vec<Mat4> {
    DRAWN.iter().map(|id| world(r, id)).collect()
}

#[track_caller]
fn stayed(r: &Rig, before: &[Mat4]) {
    for ((id, was), now) in DRAWN.iter().zip(before).zip(worlds(r)) {
        assert!(was.abs_diff_eq(now, NEAR as _), "{id}: {was} became {now}");
    }
}

/// The one selected entity.
#[track_caller]
fn only(r: &Rig) -> String {
    let ids = r.selected();
    assert_eq!(ids.len(), 1, "{ids:?}");
    ids[0].clone()
}

fn refused(r: &Rig) -> Vec<String> {
    let lines = r.studio().shared().diagnostics.iter();
    lines.map(|d| d.code.clone()).collect()
}

/// Chooses `item` in the context menu of the row `id`.
fn choose(r: &mut Rig, id: &str, item: &str) {
    let (x, y) = r.centre(r.row(id));
    let button = |state| PlatformEvent::MouseButton {
        button: MouseButton::Right,
        state,
    };
    r.events(&[
        at(x, y),
        button(ButtonState::Pressed),
        button(ButtonState::Released),
    ]);
    let h = r.panel(hierarchy::ID).expect("hierarchy");
    let node = r
        .under(h, &[hierarchy::MENU, item])
        .unwrap_or_else(|| panic!("no {item} in the context menu"));
    r.click_node(node, &[]);
    r.settle();
}

fn at(x: f32, y: f32) -> PlatformEvent {
    PlatformEvent::MouseMove {
        x: f64::from(x),
        y: f64::from(y),
    }
}

fn part(r: &Rig, id: &str, name: &str) -> atlas_ui::UiNode {
    r.under(r.row(id), &[name])
        .unwrap_or_else(|| panic!("no {name} on {id}"))
}

/// The icon the part `name` of a row draws (empty: nothing).
fn icon(r: &Rig, id: &str, name: &str) -> String {
    let node = part(r, id, name);
    r.tree().text(node).unwrap_or_default().to_owned()
}

#[test]
fn ctrl_g_groups_the_selection_keeping_world_place() {
    let mut r = boxes("gr3-group");
    let before = worlds(&r);
    r.click_row("ent_sphere", &[]);
    r.click_row("ent_crate", &[CTRL]);
    r.key(PKey::Char('G'), &[CTRL]);
    r.settle();
    let group = only(&r);
    assert!(has(&r, &group, "Group"));
    assert_eq!(parent(&r, "ent_sphere").as_deref(), Some(group.as_str()));
    assert_eq!(parent(&r, "ent_crate").as_deref(), Some(group.as_str()));
    assert_eq!(parent(&r, "ent_lever").as_deref(), Some("ent_crate"));
    stayed(&r, &before);
    // Its row is shown unfolded, and one undo takes the group away.
    assert_eq!(
        r.names(),
        ["Ground", "Group", "Ball", "Crate", "Arm", "Empty"]
    );
    r.key(PKey::Char('Z'), &[CTRL]);
    assert_eq!(r.scene_text(), SCENE);
}

#[test]
fn ctrl_g_with_nothing_selected_does_nothing() {
    let mut r = boxes("gr3-group-none");
    for held in [&[CTRL][..], &[CTRL, ALT][..], &[CTRL, SHIFT][..]] {
        r.key(PKey::Char('G'), held);
        r.settle();
        assert_eq!(r.scene_text(), SCENE, "{held:?}");
        assert_eq!(refused(&r), Vec::<String>::new(), "{held:?}");
    }
}

#[test]
fn ctrl_alt_g_groups_into_a_folder() {
    let mut r = boxes("gr3-folder");
    let before = worlds(&r);
    r.click_row("ent_sphere", &[]);
    r.click_row("ent_crate", &[CTRL]);
    r.key(PKey::Char('G'), &[CTRL, ALT]);
    r.settle();
    let folder = only(&r);
    assert!(has(&r, &folder, "Folder") && !has(&r, &folder, "Group"));
    assert!(
        !has(&r, &folder, "transform"),
        "a folder stays the identity"
    );
    assert_eq!(parent(&r, "ent_sphere").as_deref(), Some(folder.as_str()));
    stayed(&r, &before);
}

#[test]
fn ctrl_shift_g_and_ctrl_u_ungroup() {
    let mut r = boxes("gr3-ungroup");
    let before = worlds(&r);
    for held in [&[CTRL, SHIFT][..], &[CTRL][..]] {
        let key = if held.len() == 2 { 'G' } else { 'U' };
        r.click_row("ent_sphere", &[]);
        r.click_row("ent_crate", &[CTRL]);
        r.key(PKey::Char('G'), &[CTRL]);
        r.settle();
        let group = only(&r);
        r.key(PKey::Char(key), held);
        r.settle();
        assert_eq!(parent(&r, "ent_sphere"), None, "{key}");
        let mut ids = r.selected();
        ids.sort();
        assert_eq!(
            ids,
            ["ent_crate", "ent_sphere"],
            "the children stay selected"
        );
        assert!(!r.names().contains(&"Group".to_owned()), "{group} is gone");
        stayed(&r, &before);
        r.key(PKey::Char('Z'), &[CTRL]);
        assert_eq!(parent(&r, "ent_sphere").as_deref(), Some(group.as_str()));
        r.key(PKey::Char('Z'), &[CTRL]);
        assert_eq!(r.scene_text(), SCENE, "one undo step each");
    }
}

#[test]
fn group_keys_have_no_conflict() {
    let r = Rig::new("gr3-keys");
    let studio = studio_dispatcher(&PanelHost::new(builtin())).expect("registers");
    let project = r.studio().shared().project.as_ref().unwrap();
    let specs = project.dispatcher().specs().chain(studio.specs());
    let (table, bad) = bindings(specs);
    assert_eq!(bad, Vec::<String>::new());
    let ctx = {
        let mut ctx = r.studio().context_for_tests().clone();
        ctx.set_bool(crate::commands::SELECTION_ANY, true);
        ctx
    };
    for (id, key) in [
        ("studio.scene.group", "Ctrl+G"),
        ("studio.scene.group_folder", "Ctrl+Alt+G"),
        ("studio.scene.ungroup", "Ctrl+Shift+G"),
    ] {
        let chord = table.chord_for(id, &ctx).map(|s| s.to_string());
        assert_eq!(chord.as_deref(), Some(key), "{id}");
    }
    let ours = [
        "studio.scene.group",
        "studio.scene.group_folder",
        "studio.scene.ungroup",
    ];
    for c in table.conflicts() {
        let ids = [c.first.command.as_str(), c.second.command.as_str()];
        assert!(!ids.iter().any(|id| ours.contains(id)), "{c:?}");
    }
}

#[test]
fn new_folder_goes_under_the_selection_parent() {
    let mut r = boxes("gr3-new-folder");
    r.click_row("ent_lever", &[]);
    choose(&mut r, "ent_lever", "new_folder");
    let folder = only(&r);
    assert!(has(&r, &folder, "Folder"));
    assert_eq!(parent(&r, &folder).as_deref(), Some("ent_crate"));
    assert!(r.names().contains(&"Folder".to_owned()), "{:?}", r.names());
    r.key(PKey::Char('Z'), &[CTRL]);
    assert_eq!(r.scene_text(), SCENE, "one undo step");
}

#[test]
fn select_children_selects_the_direct_children() {
    let mut r = rig("gr3-children", TREE, Lang::En);
    r.click_row("ent_root1", &[]);
    choose(&mut r, "ent_root1", "select_children");
    assert_eq!(r.selected(), ["ent_mid11"], "direct children only");
    assert_eq!(r.scene_text(), TREE);
}

#[test]
fn shift_click_on_a_chevron_expands_the_branch() {
    let mut r = rig("gr3-branch", TREE, Lang::En);
    assert_eq!(r.names(), ["Root", "Mid", "Leaf", "Other", "Kid"]);
    r.click_node(part(&r, "ent_root1", hierarchy::TWISTY), &[SHIFT]);
    assert_eq!(r.names(), ["Root", "Other", "Kid"]);
    r.click_node(part(&r, "ent_root1", hierarchy::TWISTY), &[]);
    assert_eq!(
        r.names(),
        ["Root", "Mid", "Other", "Kid"],
        "the branch was folded"
    );
    r.click_node(part(&r, "ent_root1", hierarchy::TWISTY), &[]);
    r.click_node(part(&r, "ent_root1", hierarchy::TWISTY), &[SHIFT]);
    assert_eq!(r.names(), ["Root", "Mid", "Leaf", "Other", "Kid"]);
}

#[test]
fn expand_all_and_collapse_all() {
    let mut r = rig("gr3-all", TREE, Lang::En);
    choose(&mut r, "ent_other", "collapse_all");
    assert_eq!(r.names(), ["Root", "Other"]);
    r.click_node(part(&r, "ent_root1", hierarchy::TWISTY), &[]);
    assert_eq!(
        r.names(),
        ["Root", "Mid", "Other"],
        "the inner ones folded too"
    );
    choose(&mut r, "ent_other", "expand_all");
    assert_eq!(r.names(), ["Root", "Mid", "Leaf", "Other", "Kid"]);
    assert_eq!(r.scene_text(), TREE);
}

#[test]
fn folder_and_group_rows_show_their_icons() {
    let mut r = boxes("gr3-icons");
    r.click_row("ent_sphere", &[]);
    r.key(PKey::Char('G'), &[CTRL]);
    r.settle();
    let group = only(&r);
    assert_eq!(icon(&r, &group, "icon"), "group");
    r.key(PKey::Char('G'), &[CTRL, ALT]);
    r.settle();
    let folder = only(&r);
    assert_eq!(icon(&r, &folder, "icon"), "folder");
    // An empty folder is a folder too.
    choose(&mut r, "ent_empty", "new_folder");
    let empty = only(&r);
    assert_eq!(icon(&r, &empty, "icon"), "folder");
}

#[test]
fn lock_is_saved_per_person_and_changes_no_revision() {
    let mut r = boxes("gr3-lock");
    let (text, rev) = (r.scene_text(), revision(&r));
    let (x, y) = r.centre(r.row("ent_crate"));
    r.events(&[at(x, y)]);
    let selected = r.selected();
    r.click_node(part(&r, "ent_crate", "lock"), &[]);
    assert_eq!(r.selected(), selected, "the lock does not select");
    let file = r.dir.path().join(LOCKED);
    let saved = std::fs::read_to_string(&file).expect("the person's file");
    assert_eq!(saved, "atlas-locked 1\nent_crate scenes/main.atl\n");
    assert_eq!(r.scene_text(), text);
    assert_eq!(revision(&r), rev, "no command ran");
    let undo = r
        .studio()
        .context_for_tests()
        .get(crate::commands::UNDO_ANY);
    assert_ne!(undo, Some(&atlas_ui::commands::ContextValue::Bool(true)));
    // Opened again, it is still locked; a click on the lock frees it and the file says so.
    let dir = r.dir.path().to_path_buf();
    r.s.app_mut().open(&dir).expect("opens again");
    r.settle();
    assert_eq!(icon(&r, "ent_crate", "lock"), "lock");
    r.click_node(part(&r, "ent_crate", "lock"), &[]);
    let saved = std::fs::read_to_string(&file).expect("the person's file");
    assert_eq!(saved, "atlas-locked 1\n");
}

#[test]
fn lock_shows_on_hover_and_when_set() {
    let mut r = boxes("gr3-lock-hover");
    let (x, y) = r.centre(r.row("ent_ground"));
    r.events(&[at(x, y)]);
    assert_eq!(icon(&r, "ent_crate", "lock"), "", "nothing at rest");
    let (x, y) = r.centre(r.row("ent_crate"));
    r.events(&[at(x, y)]);
    assert_eq!(icon(&r, "ent_crate", "lock"), "unlock", "under the pointer");
    r.click_node(part(&r, "ent_crate", "lock"), &[]);
    let (x, y) = r.centre(r.row("ent_ground"));
    r.events(&[at(x, y)]);
    assert_eq!(icon(&r, "ent_crate", "lock"), "lock", "always when set");
    assert_eq!(icon(&r, "ent_lever", "lock"), "", "only the locked row");
}

#[test]
fn old_locked_fixtures_load() {
    // The file of version 1 opens and locks what it names.
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/formats/locked/v1/studio-locked.atl");
    let mut r = boxes("gr3-lock-fixture");
    let dir = r.dir.path().to_path_buf();
    std::fs::create_dir_all(dir.join(".atlas")).expect("the person's folder");
    std::fs::copy(fixture, dir.join(LOCKED)).expect("the fixture");
    r.s.app_mut().open(&dir).expect("opens again");
    r.settle();
    assert_eq!(icon(&r, "ent_crate", "lock"), "lock");
    assert_eq!(icon(&r, "ent_sphere", "lock"), "");
    // A damaged file locks nothing and opens.
    std::fs::write(
        dir.join(LOCKED),
        "not the file\nent_crate scenes/main.atl\n",
    )
    .expect("written");
    r.s.app_mut().open(&dir).expect("opens again");
    r.settle();
    assert_eq!(icon(&r, "ent_crate", "lock"), "");
}

#[test]
fn drag_keeps_world_place() {
    let mut r = boxes("gr3-drag");
    let before = worlds(&r);
    let name = |r: &Rig, id: &str| r.centre(part(r, id, hierarchy::NAME));
    let (from, to) = (name(&r, "ent_sphere"), name(&r, "ent_crate"));
    let left = |state| PlatformEvent::MouseButton {
        button: MouseButton::Left,
        state,
    };
    r.events(&[at(from.0, from.1), left(ButtonState::Pressed)]);
    for step in 1..=6_u8 {
        let t = f32::from(step) / 6.0;
        r.events(&[at(from.0, from.1 + (to.1 - from.1) * t)]);
    }
    r.events(&[left(ButtonState::Released)]);
    r.settle();
    assert_eq!(parent(&r, "ent_sphere").as_deref(), Some("ent_crate"));
    stayed(&r, &before);
}

#[test]
fn grouping_strings_exist_in_en_and_es() {
    let keys = [
        "cmd.studio.scene.group",
        "cmd.studio.scene.group_folder",
        "cmd.studio.scene.ungroup",
        "cmd.studio.scene.new_folder",
        "cmd.studio.scene.select_children",
        "cmd.studio.hierarchy.expand_all",
        "cmd.studio.hierarchy.collapse_all",
        "hierarchy.lock",
    ];
    for lang in [Lang::En, Lang::Es] {
        let r = rig("gr3-strings", SCENE, lang);
        for key in keys {
            assert!(KEYS.contains(&key), "{key}");
            let shown = r.studio().shared().text(key, &[]);
            assert!(!shown.is_empty() && shown != key, "{lang:?} {key}");
        }
    }
}

/// The items of the picker of the primary part of the selected group, opened.
fn primary_picks(r: &mut Rig) -> Vec<String> {
    const KEY: &str = "f:Group.primary";
    let panel = r.panel(inspector::ID).expect("inspector");
    let button = r
        .under(panel, &[inspector::GRID, KEY, KEY])
        .expect("a row for the primary part");
    r.click_node(button, &[]);
    let panel = r.panel(inspector::ID).expect("inspector");
    let list = r.under(panel, &["assets", "box", "picks"]).expect("picker");
    let title = |item| {
        let node = r.under(item, &["title"]).expect("a title");
        r.tree().text(node).unwrap_or_default().to_owned()
    };
    r.tree().children(list).map(title).collect()
}

#[test]
fn primary_field_lists_only_descendants() {
    let mut r = boxes("gr6-primary");
    r.click_row("ent_sphere", &[]);
    r.click_row("ent_crate", &[CTRL]);
    r.key(PKey::Char('G'), &[CTRL]);
    r.settle();
    let group = only(&r);
    assert!(!r.scene_text().contains("primary"), "none in the text yet");
    // The children and what is under them; not the group, nor what is beside it.
    assert_eq!(primary_picks(&mut r), ["None", "Ball", "Crate", "Arm"]);
    let panel = r.panel(inspector::ID).expect("inspector");
    let item = r.under(panel, &["assets", "box", "picks", "ent_lever"]);
    r.click_node(item.expect("the arm"), &[]);
    let text = r.scene_text();
    assert!(text.contains("primary: \"ent_lever\""), "{text}");
    assert_eq!(refused(&r), Vec::<String>::new());
    r.key(PKey::Char('Z'), &[CTRL]);
    assert!(!r.scene_text().contains("primary"), "one undo step");
    // Of two groups, one in the other, only what is under both.
    r.click_row("ent_sphere", &[]);
    r.key(PKey::Char('G'), &[CTRL]);
    r.settle();
    r.click_row(&group, &[CTRL]);
    assert_eq!(r.selected().len(), 2);
    assert_eq!(primary_picks(&mut r), ["None", "Ball"]);
}

#[test]
fn the_edit_menu_has_the_grouping_commands() {
    /// Opens the Edit menu; its popup.
    fn open(r: &mut Rig) -> atlas_ui::UiNode {
        let bar = ["studio", "header", "menubar"];
        let bar = r.s.node(&bar).expect("the menu bar");
        let title = r.under(bar, &["edit"]).expect("Edit");
        r.click_node(title, &[]);
        crate::menus_tests::header(r, "edit_menu")
    }
    let off = |r: &Rig, menu, id: &str| {
        let item = r.under(menu, &[id]).unwrap_or_else(|| panic!("no {id}"));
        crate::menus_tests::disabled(r, item)
    };
    let over = [
        "studio_scene_group",
        "studio_scene_group_folder",
        "studio_scene_ungroup",
        "studio_scene_select_children",
    ];
    let mut r = boxes("gr6-edit");
    let menu = open(&mut r);
    for id in over {
        assert!(off(&r, menu, id), "{id} without a selection");
    }
    assert!(!off(&r, menu, "studio_scene_new_folder"));
    r.key(PKey::Escape, &[]);
    r.click_row("ent_crate", &[]);
    let menu = open(&mut r);
    for id in over {
        assert!(!off(&r, menu, id), "{id}");
    }
    let item = r.under(menu, &["studio_scene_group"]).expect("Group");
    r.click_node(item, &[]);
    r.settle();
    assert!(has(&r, &only(&r), "Group"));
}
