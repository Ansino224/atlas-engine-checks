//! The panels of the approved canvas (studio-ux-v2 section 6, rows 3 to 5, package CG-2): the
//! default layout's columns, panels as rounded cards with 6 px gaps, a panel header with a grip,
//! pill tabs and a menu of the panel's actions, a Files panel, the open scene as the viewport's
//! tab; and the command palette's field, which shows its hint, never its catalogue key.

use atlas_platform::Key as PKey;
use atlas_ui::layout::Rect;
use atlas_ui::{LocalKey, NodeKind, UiNode};

use crate::panels::{console, hierarchy, inspector};
use crate::session::ThemeChoice;
use crate::strings::Lang;
use crate::studio_support::{Rig, CTRL, SCENE};
use crate::viewport::panel as viewport;

/// The id of the Files panel.
const FILES: &str = "atlas.files";

/// The card (the stack) that holds panel `id`.
fn rect(r: &Rig, id: &str) -> Rect {
    let slot = r.slot(id).unwrap_or_else(|| panic!("no panel {id}"));
    let stack = r.tree().parent(slot).unwrap();
    r.tree().layout_abs_rect(stack).expect("laid out")
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() <= 1.0
}

fn bottom(r: Rect) -> f32 {
    r.y + r.h
}

fn right(r: Rect) -> f32 {
    r.x + r.w
}

/// The node `name` among the children of `node`.
fn child(r: &Rig, node: UiNode, name: &str) -> Option<UiNode> {
    r.tree()
        .children(node)
        .find(|c| r.tree().local_key(*c) == Some(LocalKey::named(name)))
}

#[test]
#[expect(
    clippy::many_single_char_names,
    reason = "one letter per panel of the canvas keeps the geometry readable"
)]
fn default_layout_matches_the_canvas_columns() {
    let r = Rig::new("cg2-columns");
    let (h, f) = (rect(&r, hierarchy::ID), rect(&r, FILES));
    let (v, c) = (rect(&r, viewport::ID), rect(&r, console::ID));
    let i = rect(&r, inspector::ID);
    // Left column: the hierarchy over Files, 270 px wide, 3 to 2 in height.
    assert!(near(h.x, 6.0), "a 6 px margin at the left: {h:?}");
    assert!(near(h.x, f.x) && near(h.w, f.w), "{h:?} {f:?}");
    assert!(near(h.w, 270.0), "the canvas's left column: {h:?}");
    assert!(near(f.y, bottom(h) + 6.0), "a 6 px gap: {h:?} {f:?}");
    assert!((h.h / f.h - 1.5).abs() < 0.02, "3 to 2: {h:?} {f:?}");
    // Centre: the viewport over the console, which is under the viewport only.
    assert!(near(v.x, right(h) + 6.0), "{h:?} {v:?}");
    assert!(near(v.x, c.x) && near(v.w, c.w), "{v:?} {c:?}");
    assert!(near(c.y, bottom(v) + 6.0), "{v:?} {c:?}");
    assert!(near(c.h, 220.0), "the canvas's console: {c:?}");
    // Right: the inspector, full height, 330 px wide.
    assert!(near(i.x, right(v) + 6.0), "{v:?} {i:?}");
    assert!(near(i.w, 330.0), "the canvas's inspector: {i:?}");
    assert!(
        near(i.y, h.y) && near(bottom(i), bottom(f)),
        "{i:?} {h:?} {f:?}"
    );
    assert!(near(bottom(c), bottom(f)), "{c:?} {f:?}");
    assert!(
        near(right(i), 1280.0 - 6.0),
        "a 6 px margin at the right: {i:?}"
    );
    // Each stack is a rounded card on the app tone.
    let theme = atlas_ui_style::Theme::studio();
    let app = theme.color(atlas_ui_style::ColorRole::BgApp);
    let panel = theme.color(atlas_ui_style::ColorRole::BgPanel);
    for id in [
        hierarchy::ID,
        FILES,
        viewport::ID,
        console::ID,
        inspector::ID,
    ] {
        let stack = r.tree().parent(r.slot(id).unwrap()).unwrap();
        assert_eq!(r.tree().kind(stack), Some(NodeKind::TabGroup));
        let s = r.tree().style(stack).unwrap();
        assert_eq!((s.radius, s.bg), (8, panel), "{id}: a card");
    }
    let body = r.s.node(&["studio", crate::chrome::BODY]).unwrap();
    assert_eq!(
        r.tree().style(body).unwrap().bg,
        app,
        "the gaps show the app tone"
    );
    // The viewport still shows the picture under the interface.
    let view = r.panel(viewport::ID).unwrap();
    let see = r.under(view, &[crate::viewport::panel::VIEW]).unwrap();
    assert_eq!(r.tree().is_see_through(see), Some(true));
}

#[test]
fn panel_menu_lists_panel_actions() {
    let mut r = Rig::new("cg2-menu");
    let header = r
        .under(r.slot(hierarchy::ID).unwrap(), &["header"])
        .expect("a header");
    // The canvas's header: a grip, the pill tabs, the panel's menu button.
    let grip = child(&r, header, "grip").expect("a grip");
    assert_eq!(r.tree().text(grip), Some("grip"));
    let tab = child(&r, header, "tab:atlas.hierarchy").expect("a tab");
    let more = child(&r, header, "more").expect("a menu button");
    assert!(r.tree().layout_abs_rect(more).unwrap().x > r.tree().layout_abs_rect(tab).unwrap().x);
    r.click_node(more, &[]);
    // A popup of the window, so it draws and takes the pointer over every panel.
    let menu = r.s.node(&["studio", "panelmenu"]).expect("the panel menu");
    assert_eq!(r.tree().is_visible(menu), Some(true), "the menu opened");
    // It lists the commands the panel gives its menu, then Close.
    let ids: Vec<String> = r
        .studio()
        .panels()
        .panels()
        .find(|p| p.id() == hierarchy::ID)
        .unwrap()
        .menu(r.studio().shared())
        .unwrap()
        .into_iter()
        .map(|(id, _)| id.to_owned())
        .collect();
    assert!(!ids.is_empty());
    for id in &ids {
        let item =
            child(&r, menu, &id.replace('.', "_")).unwrap_or_else(|| panic!("no item for {id}"));
        let title = child(&r, item, "title").unwrap();
        assert_eq!(
            r.tree().text(title),
            Some(r.studio().shared().text(&format!("cmd.{id}"), &[]).as_str())
        );
    }
    let close = child(&r, menu, "close").expect("a Close item");
    r.click_node(close, &[]);
    assert!(
        !r.studio().panels().is_open(hierarchy::ID),
        "Close closed it"
    );
}

/// Opens the menu of panel `id` from its header's button; the window's menu popup.
fn open_panel_menu(r: &mut Rig, id: &str) -> UiNode {
    let header = r.under(r.slot(id).unwrap(), &["header"]).unwrap();
    let more = child(r, header, "more").expect("a menu button");
    r.click_node(more, &[]);
    let menu = r.s.node(&["studio", "panelmenu"]).expect("the panel menu");
    assert_eq!(
        r.tree().is_visible(menu),
        Some(true),
        "{id}: the menu opened"
    );
    menu
}

/// The ids panel `id` gives its menu: a command of one row (its arguments come from the row) is
/// not among them.
fn menu_of(r: &Rig, id: &str) -> Vec<&'static str> {
    r.studio()
        .panels()
        .panels()
        .find(|p| p.id() == id)
        .unwrap()
        .menu(r.studio().shared())
        .unwrap()
        .into_iter()
        .map(|(id, _)| id)
        .collect()
}

/// The menu is one popup kept for every panel: opened for another panel it lists that panel's
/// commands, and its Close closes that panel (a kept node whose command arguments change, the
/// trap of L-ui-34).
#[test]
fn panel_menu_follows_the_panel_it_opens_for() {
    let mut r = Rig::new("cg2-menu-two");
    let _ = open_panel_menu(&mut r, hierarchy::ID);
    r.key(PKey::Escape, &[]);
    let menu = open_panel_menu(&mut r, console::ID);
    let ids = menu_of(&r, console::ID);
    assert!(!ids.is_empty());
    for id in &ids {
        assert!(
            child(&r, menu, &id.replace('.', "_")).is_some(),
            "no item for {id}"
        );
    }
    let row = "console.row.hide_code";
    assert!(
        child(&r, menu, &row.replace('.', "_")).is_none(),
        "{row} needs a row"
    );
    for id in menu_of(&r, hierarchy::ID) {
        if !ids.contains(&id) {
            assert!(
                child(&r, menu, &id.replace('.', "_")).is_none(),
                "{id} is the hierarchy's"
            );
        }
    }
    let close = child(&r, menu, "close").expect("a Close item");
    r.click_node(close, &[]);
    assert!(
        !r.studio().panels().is_open(console::ID),
        "Close closed the console"
    );
    assert!(
        r.studio().panels().is_open(hierarchy::ID),
        "the hierarchy stays"
    );
}

#[test]
fn files_panel_lists_project_files() {
    let r = Rig::new("cg2-files");
    let content = r.panel(FILES).expect("a Files panel");
    let list = r.under(content, &["list"]).expect("a list");
    let rows: Vec<(String, f32)> = r
        .tree()
        .children(list)
        .map(|row| {
            let name = child(&r, row, "name").expect("a name");
            let x = r.tree().layout_abs_rect(name).unwrap().x;
            (r.tree().text(name).unwrap_or("").to_owned(), x)
        })
        .collect();
    let at = |n: &str| {
        rows.iter()
            .position(|(name, _)| name == n)
            .unwrap_or_else(|| panic!("no row {n} in {rows:?}"))
    };
    // Folders first, then files; a file under its folder, indented.
    let (scenes, main, manifest) = (at("scenes"), at("main.atl"), at("project.atl"));
    assert!(scenes < main && main < manifest, "{rows:?}");
    assert!(rows[main].1 > rows[scenes].1, "indented: {rows:?}");
    assert!(near(rows[manifest].1, rows[scenes].1), "{rows:?}");
    assert!(
        !rows.iter().any(|(n, _)| n.starts_with('.')),
        "hidden folders stay out: {rows:?}"
    );
    // A folder shows the folder icon, a scene the scene icon (ICN-2).
    let icon = |i: usize| {
        let row = r.tree().children(list).nth(i).unwrap();
        r.tree()
            .text(child(&r, row, "icon").unwrap())
            .map(str::to_owned)
    };
    assert_eq!(icon(scenes).as_deref(), Some("folder"));
    assert_eq!(icon(main).as_deref(), Some("scene"));
    // Its tab is localised.
    let es = Rig::with(
        "cg2-files-es",
        SCENE,
        (1280, 720),
        Lang::Es,
        ThemeChoice::Dark,
    );
    let header = es.under(es.slot(FILES).unwrap(), &["header"]).unwrap();
    let tab = child(&es, header, "tab:atlas.files").unwrap();
    let name = child(&es, tab, "name").unwrap();
    assert_eq!(es.tree().text(name), Some("Archivos")); // lang-ignore
}

#[test]
fn scene_tab_shows_the_open_scene() {
    let mut r = Rig::new("cg2-scene-tab");
    let tab = |r: &Rig| {
        let header = r.under(r.slot(viewport::ID).unwrap(), &["header"]).unwrap();
        child(r, header, "tab:atlas.viewport").expect("the viewport's tab")
    };
    let t = tab(&r);
    let name = child(&r, t, "name").expect("a name");
    assert_eq!(r.tree().text(name), Some("main.atl"));
    let icon = child(&r, t, "icon").expect("an icon");
    assert_eq!(r.tree().text(icon), Some("entity"));
    assert!(child(&r, t, "dot").is_none(), "saved: no dot");
    // The title bar no longer holds the scene: the canvas has it over the viewport.
    assert!(r.s.node(&["studio", "header", "scenetab"]).is_none());
    // An edit puts the unsaved dot on the tab.
    r.click_row("ent_gamma", &[]);
    r.key(PKey::Delete, &[]);
    assert!(child(&r, tab(&r), "dot").is_some(), "unsaved: the dot");
}

/// The text of the palette's query field.
fn palette_hint(lang: Lang, test: &str) -> String {
    let mut r = Rig::with(test, SCENE, (1280, 720), lang, ThemeChoice::Dark);
    r.key(PKey::Char('K'), &[CTRL]);
    assert!(r.studio().palette_open());
    let node =
        r.s.node(&[
            "studio",
            crate::chrome::PALETTE_POPUP,
            "box",
            crate::chrome::QUERY,
            atlas_ui::widgets::FIELD_TEXT,
        ])
        .expect("the query field");
    r.tree().text(node).unwrap_or("").to_owned()
}

#[test]
fn palette_field_shows_its_hint_not_its_key() {
    assert_eq!(palette_hint(Lang::En, "cg2-hint-en"), "Search command");
    assert_eq!(palette_hint(Lang::Es, "cg2-hint-es"), "Buscar comando"); // lang-ignore
}

#[test]
fn no_shown_text_is_a_catalogue_key() {
    let mut r = Rig::new("cg2-keys");
    r.key(PKey::Char('K'), &[CTRL]);
    let tree = r.tree();
    let mut stack: Vec<UiNode> = tree.root().into_iter().collect();
    let mut keys = Vec::new();
    while let Some(n) = stack.pop() {
        if tree.is_visible(n) == Some(false) {
            continue;
        }
        if let Some(t) = tree.text(n) {
            if t.contains('.') && crate::strings::KEYS.contains(&t) {
                keys.push(t.to_owned());
            }
        }
        stack.extend(tree.children(n));
    }
    assert!(keys.is_empty(), "keys shown as text: {keys:?}");
}
