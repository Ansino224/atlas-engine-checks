//! Studio scenarios with no window: the panel host, project open, save and undo, the hierarchy,
//! the inspector, the palette and the menus, driven by platform events like the window.

use atlas_command::Actor;
use atlas_platform::Key as PKey;
use atlas_ui::LocalKey;

use crate::panels::{hierarchy, inspector};
use crate::project::{obj, text};
use crate::session::{Session, ThemeChoice};
use crate::shell::{Studio, LAYOUT_FILE};
use crate::strings::Lang;
use crate::studio_support::{components, options, Rig, CTRL, SHIFT};

#[test]
fn removing_each_builtin_panel_leaves_the_others_declaring_and_running() {
    let count = crate::panels::builtin().len();
    for skip in 0..count {
        let dir = crate::studio_support::Folder::project(
            &format!("remove{skip}"),
            crate::studio_support::SCENE,
        );
        let mut panels = crate::panels::builtin();
        let removed = panels.remove(skip).id();
        let mut s = Session::with_app(
            crate::tests::bridge(),
            &options((1280, 720), Lang::En, ThemeChoice::Dark),
            Studio::with_panels(crate::tests::bridge(), Lang::En, ThemeChoice::Dark, panels),
        );
        s.app_mut().set_components(components());
        s.app_mut().open(dir.path()).unwrap();
        s.settle();
        s.settle();
        assert!(
            s.app().fault().is_none(),
            "without {removed}: {:?}",
            s.app().fault()
        );
        let ids = s.app().panels().ids();
        assert!(!ids.contains(&removed));
        assert_eq!(ids.len(), count - 1);
        // A panel opened by an action (the Game panel on Play) is closed at first.
        for id in ids {
            let open = !crate::panel::ON_DEMAND.contains(&id);
            assert_eq!(
                s.app().panels().is_open(id),
                open,
                "{id} shown without {removed}"
            );
        }
        // A frame with input still runs.
        s.run_script("move 100 100; down left; up left; key Down")
            .unwrap();
        assert!(s.app().fault().is_none());
    }
}

#[test]
fn the_hierarchy_shows_the_scene_tree_in_file_order() {
    let r = Rig::new("tree");
    assert_eq!(r.names(), ["World", "Alpha", "Beta", "Gamma"]);
}

#[test]
fn click_shift_and_ctrl_select_like_the_design_says() {
    let mut r = Rig::new("select");
    r.click_row("ent_alpha", &[]);
    assert_eq!(r.selected(), ["ent_alpha"]);
    r.click_row("ent_gamma", &[SHIFT]);
    assert_eq!(r.selected(), ["ent_alpha", "ent_bravo", "ent_gamma"]);
    r.click_row("ent_bravo", &[CTRL]);
    assert_eq!(r.selected(), ["ent_alpha", "ent_gamma"]);
    r.click_row("ent_world", &[]);
    assert_eq!(r.selected(), ["ent_world"]);
    // Arrows move the selection; Shift extends it.
    r.key(PKey::Down, &[]);
    assert_eq!(r.selected(), ["ent_alpha"]);
    r.key(PKey::Down, &[SHIFT]);
    assert_eq!(r.selected(), ["ent_alpha", "ent_bravo"]);
}

#[test]
fn collapsing_hides_the_children_and_expanding_shows_them() {
    let mut r = Rig::new("expand");
    let twisty = r.under(r.row("ent_world"), &[hierarchy::TWISTY]).unwrap();
    r.click_node(twisty, &[]);
    assert_eq!(r.names(), ["World", "Gamma"]);
    r.click_row("ent_world", &[]);
    r.key(PKey::Right, &[]);
    assert_eq!(r.names(), ["World", "Alpha", "Beta", "Gamma"]);
    r.key(PKey::Left, &[]);
    assert_eq!(r.names(), ["World", "Gamma"]);
}

#[test]
fn rename_in_place_commits_on_enter_and_reverts_on_escape() {
    let mut r = Rig::new("rename");
    r.click_row("ent_alpha", &[]);
    r.key(PKey::F(2), &[]);
    r.key(PKey::Char('A'), &[CTRL]);
    r.type_text("Zed");
    r.key(PKey::Enter, &[]);
    assert_eq!(r.entity_name("ent_alpha").as_deref(), Some("Zed"));
    assert!(r.names().contains(&"Zed".to_owned()), "{:?}", r.names());
    // Escape leaves the name as it was.
    r.key(PKey::F(2), &[]);
    r.key(PKey::Char('A'), &[CTRL]);
    r.type_text("Nope");
    r.key(PKey::Escape, &[]);
    assert_eq!(r.entity_name("ent_alpha").as_deref(), Some("Zed"));
    assert!(r.names().contains(&"Zed".to_owned()));
}

#[test]
fn create_delete_and_duplicate_change_the_scene_and_the_rows() {
    let mut r = Rig::new("edit");
    r.click_row("ent_gamma", &[]);
    r.key(PKey::Char('N'), &[CTRL, SHIFT]);
    assert_eq!(r.entity_count(), 5);
    let made = r.selected();
    assert_eq!(made.len(), 1);
    assert_eq!(r.names(), ["World", "Alpha", "Beta", "Gamma", "Entity"]);
    r.key(PKey::Delete, &[]);
    assert_eq!(r.entity_count(), 4);
    assert!(r.selected().is_empty(), "{:?}", r.selected());
    r.click_row("ent_alpha", &[]);
    r.key(PKey::Char('D'), &[CTRL]);
    assert_eq!(r.entity_count(), 5);
    assert!(
        r.names().contains(&"Alpha (2)".to_owned()),
        "{:?}",
        r.names()
    );
    assert_ne!(r.selected(), ["ent_alpha"]);
}

#[test]
fn an_agent_edit_appears_after_one_frame() {
    let mut r = Rig::new("agent");
    let agent = Actor::agent("helper").unwrap();
    {
        let p = r.s.app_mut().shared_mut().project.as_mut().unwrap();
        p.grant_edit(&agent);
        p.run_as(
            &agent,
            "scene.entity.rename",
            obj(&[("id", text("ent_gamma")), ("name", text("Delta"))]),
        )
        .unwrap();
    }
    r.s.frame(&[], crate::studio_support::FRAME);
    assert_eq!(r.names(), ["World", "Alpha", "Beta", "Delta"]);
}

#[test]
fn open_save_undo_and_redo_through_the_shortcuts() {
    let mut r = Rig::new("save");
    r.click_row("ent_gamma", &[]);
    r.key(PKey::Delete, &[]);
    assert_eq!(r.entity_count(), 3);
    assert!(r.studio().shared().project.as_ref().unwrap().is_dirty());
    r.key(PKey::Char('Z'), &[CTRL]);
    assert_eq!(r.entity_count(), 4);
    assert_eq!(r.scene_text(), crate::studio_support::SCENE);
    r.key(PKey::Char('Y'), &[CTRL]);
    assert_eq!(r.entity_count(), 3);
    r.key(PKey::Char('S'), &[CTRL]);
    assert!(!r.studio().shared().project.as_ref().unwrap().is_dirty());
    let on_disk = std::fs::read_to_string(r.dir.path().join("scenes/main.atl")).unwrap();
    assert!(!on_disk.contains("Gamma"));
    assert!(r.dir.path().join(LAYOUT_FILE).exists());
}

#[test]
fn the_menu_the_shortcut_and_the_palette_run_the_same_command() {
    let mut r = Rig::new("same");
    r.click_row("ent_gamma", &[]);
    // Shortcut.
    r.key(PKey::Char('D'), &[CTRL]);
    assert_eq!(r.entity_count(), 5);
    // Menu: Edit, then Duplicate.
    r.click_row("ent_gamma", &[]);
    let edit = r.s.node(&["studio", "header", "menubar", "edit"]).unwrap();
    r.click_node(edit, &[]);
    let item =
        r.s.node(&[
            "studio",
            "header",
            "menubar",
            "edit_menu",
            "scene_entity_duplicate",
        ])
        .unwrap();
    let vis = r.tree().is_visible(item);
    let rect = r.tree().layout_abs_rect(item);
    let flags = r.tree().flags(item);
    r.click_node(item, &[]);
    assert_eq!(
        r.entity_count(),
        6,
        "{vis:?} {rect:?} {flags:?} {:?}",
        r.studio().shared().diagnostics
    );
    // Palette.
    r.click_row("ent_gamma", &[]);
    r.key(PKey::Char('P'), &[CTRL, SHIFT]);
    assert!(r.studio().palette_open());
    r.type_text("duplicate");
    assert_eq!(
        r.studio().palette_results().first().map(String::as_str),
        Some("scene.entity.duplicate")
    );
    r.key(PKey::Enter, &[]);
    assert!(!r.studio().palette_open());
    assert_eq!(r.entity_count(), 7);
}

#[test]
fn a_layout_document_round_trips_and_a_bad_one_is_refused_with_a_code() {
    let r = Rig::new("layout");
    let text = r.studio().panels().layout_text();
    let mut host = crate::panel::PanelHost::new(crate::panels::builtin());
    host.load_layout(&text).unwrap();
    assert_eq!(host.layout_text(), text);
    let newer = text.replacen("atlas-dock 2", "atlas-dock 9", 1);
    assert_eq!(
        host.load_layout(&newer).unwrap_err().code().to_string(),
        "ATL-UI-0011"
    );
    assert_eq!(
        host.load_layout("atlas-dock 1\nnonsense\n")
            .unwrap_err()
            .code()
            .to_string(),
        "ATL-UI-0012"
    );
    assert_eq!(
        host.layout_text(),
        text,
        "a refused document changes nothing"
    );
    // An unknown panel is kept dormant; a known one stays.
    host.load_layout("atlas-dock 1\ndocked\n  split row 1 1\n    stack 0 atlas.hierarchy\n    stack 0 ext.gone\n")
        .unwrap();
    assert_eq!(host.dormant(), ["ext.gone"]);
    assert!(host.is_open("atlas.hierarchy") && !host.is_open("atlas.inspector"));
}

#[test]
fn a_damaged_layout_file_keeps_the_builtin_layout_and_reports_it() {
    let dir = crate::studio_support::Folder::project("badlayout", crate::studio_support::SCENE);
    std::fs::create_dir_all(dir.path().join(".atlas")).unwrap();
    std::fs::write(dir.path().join(LAYOUT_FILE), "atlas-dock 7\n").unwrap();
    let mut s = Session::studio(
        crate::tests::bridge(),
        &options((800, 500), Lang::En, ThemeChoice::Dark),
    );
    s.app_mut().open(dir.path()).unwrap();
    s.settle();
    let d = &s.app().shared().diagnostics;
    assert_eq!(d.last().map(|d| d.code.as_str()), Some("ATL-UI-0011"));
    assert!(s.app().panels().is_open(inspector::ID));
}

fn inspector_field(r: &Rig, row: &str, field: &str) -> atlas_ui::UiNode {
    let i = r.panel(inspector::ID).expect("inspector");
    r.under(i, &[inspector::GRID, row, field])
        .unwrap_or_else(|| panic!("no field {row}/{field}"))
}

/// The name field in the inspector's header.
fn name_field(r: &Rig) -> atlas_ui::UiNode {
    let i = r.panel(inspector::ID).expect("inspector");
    r.under(i, &[inspector::HEAD, inspector::NAME_ROW])
        .expect("the name field")
}

/// Removes `component` with the last item of its more menu.
fn remove_component(r: &mut Rig, component: &str) {
    let more = inspector_field(r, &format!("c:{component}"), inspector::MORE);
    r.click_node(more, &[]);
    let i = r.panel(inspector::ID).expect("inspector");
    let item = r
        .under(i, &[inspector::ROW_MENU, "remove"])
        .expect("remove in the component menu");
    r.click_node(item, &[]);
}

fn edit_field(r: &mut Rig, node: atlas_ui::UiNode, value: &str) {
    // A click: a number turns into a text field (another node), a text field takes the focus.
    r.click_node(node, &[]);
    r.key(PKey::Char('A'), &[CTRL]);
    r.type_text(value);
    r.key(PKey::Enter, &[]);
}

#[test]
fn the_inspector_edits_a_number_and_undo_restores_it() {
    let mut r = Rig::new("number");
    r.click_row("ent_alpha", &[]);
    let hp = inspector_field(&r, "f:Health.hp", "f:Health.hp");
    edit_field(&mut r, hp, "42");
    assert!(r.scene_text().contains("hp: 42"), "{}", r.scene_text());
    // The field keeps the focus and its own undo; the scene's undo runs from the hierarchy.
    r.click_row("ent_alpha", &[]);
    r.key(PKey::Char('Z'), &[CTRL]);
    assert_eq!(r.scene_text(), crate::studio_support::SCENE);
}

#[test]
fn an_invalid_edit_is_refused_and_shown_on_the_field() {
    let mut r = Rig::new("invalid");
    r.click_row("ent_bravo", &[]);
    let name = name_field(&r);
    r.click_node(name, &[]);
    r.key(PKey::Char('A'), &[CTRL]);
    r.key(PKey::Backspace, &[]);
    r.key(PKey::Enter, &[]);
    assert_eq!(r.entity_name("ent_bravo").as_deref(), Some("Beta"));
    let node = name_field(&r);
    let flags = r.tree().flags(node).unwrap();
    assert!(flags.contains(atlas_ui_style::component::StateFlags::ERROR));
    let last = r.studio().shared().diagnostics.last().unwrap();
    assert!(last.code.starts_with("ATL-PROJECT"), "{last:?}");
}

#[test]
fn a_component_is_added_and_removed_and_undo_puts_it_back() {
    // The add menu scrolls and filters (L-studio-37): the usual window is enough.
    let mut r = Rig::new("component");
    r.click_row("ent_gamma", &[]);
    let add = inspector_field(&r, "r:add", "add");
    r.click_node(add, &[]);
    r.type_text("Tag");
    let i = r.panel(inspector::ID).unwrap();
    let item = r
        .under(
            i,
            &[
                inspector::ADD_MENU,
                inspector::ADD_BOX,
                inspector::ADD_LIST,
                "Tag",
            ],
        )
        .expect("Tag in the menu");
    r.click_node(item, &[]);
    assert!(r.scene_text().contains("Tag"), "{}", r.scene_text());
    remove_component(&mut r, "Tag");
    assert!(!r.scene_text().contains("Tag"));
    r.key(PKey::Char('Z'), &[CTRL]);
    assert!(r.scene_text().contains("Tag"));
}

#[test]
fn the_inspector_shows_vectors_flags_and_text_by_kind() {
    let mut r = Rig::new("kinds");
    r.click_row("ent_bravo", &[]);
    let rows: Vec<String> = Vec::new();
    let _ = rows;
    let y = inspector_field(&r, "f:pos", "f:pos#1");
    edit_field(&mut r, y, "7");
    assert!(
        r.scene_text().contains("pos: [1.0, 7.0, 3.0]") || r.scene_text().contains("7.0"),
        "{}",
        r.scene_text()
    );
    let check = inspector_field(&r, "f:on", "check");
    r.click_node(check, &[]);
    assert!(r.scene_text().contains("on: false"), "{}", r.scene_text());
    let label = inspector_field(&r, "f:label", "f:label");
    edit_field(&mut r, label, "y");
    assert!(
        r.scene_text().contains("label: \"y\""),
        "{}",
        r.scene_text()
    );
    let _ = LocalKey::named("x");
}

#[test]
fn the_studio_matches_its_golden_screenshots() {
    use crate::tests::golden;
    let mut empty = Session::studio(
        crate::tests::bridge(),
        &options((1280, 720), Lang::En, ThemeChoice::Dark),
    );
    empty.settle();
    empty.settle();
    golden("studio_empty_en_dark", &empty.png());

    let mut r = Rig::new("golden_en");
    r.click_row("ent_alpha", &[]);
    golden("studio_project_en_dark", &r.s.png());

    let mut es = Rig::with(
        "golden_es",
        crate::studio_support::SCENE,
        (1280, 720),
        Lang::Es,
        ThemeChoice::Light,
    );
    es.click_row("ent_bravo", &[]);
    golden("studio_project_es_light", &es.s.png());

    r.key(PKey::Char('P'), &[CTRL, SHIFT]);
    r.type_text("scene");
    golden("studio_palette_en_dark", &r.s.png());
    r.key(PKey::Escape, &[]);
    assert!(!r.studio().palette_open());

    let edit = r.s.node(&["studio", "header", "menubar", "edit"]).unwrap();
    r.click_node(edit, &[]);
    golden("studio_menu_edit_en_dark", &r.s.png());
}

#[test]
fn a_long_hierarchy_and_a_long_inspector_declare_only_the_rows_in_view() {
    use std::fmt::Write as _;
    let mut scene = String::from("//! atlas scene 1\n{\n  entities: [\n");
    let fields: Vec<String> = (0..300).map(|f| format!("f{f}: {f}.5")).collect();
    let _ = writeln!(
        scene,
        "    {{ id: \"ent_widest\", name: \"Widest\", Wide: {{ {} }} }},",
        fields.join(", ")
    );
    for i in 0..300 {
        let _ = writeln!(scene, "    {{ id: \"ent_e{i:05}\", name: \"E{i}\" }},");
    }
    scene.push_str("  ],\n}\n");
    let mut rig = Rig::with("long", &scene, (1280, 720), Lang::En, ThemeChoice::Dark);
    let r = &mut rig;
    let panel = r.panel(hierarchy::ID).unwrap();
    let list = r.under(panel, &[hierarchy::LIST]).unwrap();
    let rows = r.tree().children(list).count();
    assert!(rows < 60, "{rows} hierarchy rows declared");
    let lr = r.tree().layout_abs_rect(list).unwrap();
    assert!(lr.h < 720.0, "the list is as tall as the panel: {lr:?}");
    r.click_row("ent_widest", &[]);
    let panel = r.panel(inspector::ID).unwrap();
    let grid = r.under(panel, &[inspector::GRID]).unwrap();
    let rows = r.tree().children(grid).count();
    assert!(rows < 60, "{rows} inspector rows declared");
    // The wheel scrolls the list and new rows are declared.
    let (x, y) = r.centre(list);
    r.s.run_script(&format!("move {x} {y}; wheel 0 400; wheel 0 400"))
        .unwrap();
    r.settle();
    assert!(r.names().iter().any(|n| n == "E40"), "{:?}", r.names());
}

#[test]
fn the_default_layout_puts_the_viewport_between_the_hierarchy_and_the_inspector() {
    let host = crate::panel::PanelHost::new(crate::panels::builtin());
    assert_eq!(
        host.layout_text(),
        "atlas-dock 2
docked px
  split row 270 656 330
    split column 351.6 234.4
      stack 0 atlas.hierarchy
      stack 0 atlas.files
    split column 366 220
      stack 0 atlas.viewport
      stack 0 atlas.console
    stack 0 atlas.inspector
"
    );
}
