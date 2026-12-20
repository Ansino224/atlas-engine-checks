//! The title bar and the toolbar row of the approved canvas (studio-ux-v2 section 6, rows 1 and
//! 2, package CG-1): menus, the workspace switcher, the play group and the layout button in a
//! 44 px header; the tools with their labels, Global and Local, snap, Add and the command search
//! in a 48 px row; `Ctrl+K` and `Ctrl+Shift+P` open the palette.

use atlas_platform::Key as PKey;
use atlas_ui::{LocalKey, NodeKind, UiNode};
use atlas_ui_style::StateFlags;

use crate::session::ThemeChoice;
use crate::strings::Lang;
use crate::studio_support::{Rig, CTRL, FRAME, SCENE, SHIFT};
use crate::viewport::gizmo::{Space, Tool};

/// The children of `node` among `known`, by name, in their order (a local key is a hash, so the
/// names are matched, not read).
fn names<'a>(r: &Rig, node: UiNode, known: &[&'a str]) -> Vec<&'a str> {
    r.tree()
        .children(node)
        .filter_map(|c| r.tree().local_key(c))
        .filter_map(|k| known.iter().copied().find(|n| LocalKey::named(n) == k))
        .collect()
}

fn child(r: &Rig, parent: UiNode, name: &str) -> Option<UiNode> {
    r.tree()
        .children(parent)
        .find(|c| r.tree().local_key(*c) == Some(LocalKey::named(name)))
}

fn at(r: &Rig, path: &[&str]) -> UiNode {
    let mut full = vec!["studio"];
    full.extend_from_slice(path);
    r.s.node(&full)
        .unwrap_or_else(|| panic!("no node at {path:?}"))
}

fn selected(r: &Rig, node: UiNode) -> bool {
    r.tree()
        .flags(node)
        .is_some_and(|f| f.contains(StateFlags::SELECTED))
}

fn disabled(r: &Rig, node: UiNode) -> bool {
    r.tree()
        .flags(node)
        .is_some_and(|f| f.contains(StateFlags::DISABLED))
}

/// The icon an image child named `icon` shows.
fn icon(r: &Rig, button: UiNode) -> Option<String> {
    let n = child(r, button, "icon")?;
    (r.tree().kind(n) == Some(NodeKind::Image)).then(|| r.tree().text(n).unwrap_or("").to_owned())
}

fn label(r: &Rig, button: UiNode) -> Option<String> {
    let n = child(r, button, "label")?;
    r.tree().text(n).map(str::to_owned)
}

fn rect(r: &Rig, node: UiNode) -> atlas_ui::layout::Rect {
    r.tree().layout_abs_rect(node).expect("laid out")
}

#[test]
fn header_holds_menus_workspaces_play_and_layout() {
    let r = Rig::new("cg1-header");
    let header = at(&r, &["header"]);
    let title = rect(&r, header);
    assert_eq!(
        (title.y, title.h),
        (0.0, 44.0),
        "the canvas title bar height"
    );
    // Left: the product, then the menus.
    let brand = at(&r, &["header", "brand"]);
    assert_eq!(
        r.tree().text(child(&r, brand, "name").unwrap()),
        Some("Atlas Studio")
    );
    let menubar = at(&r, &["header", "menubar"]);
    for menu in ["file", "edit", "view", "run"] {
        assert!(child(&r, menubar, menu).is_some(), "no {menu} menu");
    }
    // Centre: the one workspace list (studio-ux-v2 6.1), Scene shown; Script, Animation and `+`
    // work (CU-1), the others have no panels yet and cannot be chosen.
    let ws = at(&r, &["header", "workspaces"]);
    let all = [
        "ws_scene",
        "ws_script",
        "ws_interface",
        "ws_animation",
        "ws_audio",
        "ws_add",
    ];
    assert_eq!(names(&r, ws, &all), all);
    assert_eq!(r.tree().children(ws).count(), all.len());
    let scene = child(&r, ws, "ws_scene").unwrap();
    assert!(selected(&r, scene));
    assert_eq!(label(&r, scene).as_deref(), Some("Scene"));
    assert_eq!(icon(&r, scene).as_deref(), Some("entity"));
    for (other, works) in [
        ("ws_script", true),
        ("ws_interface", false),
        ("ws_animation", true),
        ("ws_audio", false),
        ("ws_add", true),
    ] {
        let b = child(&r, ws, other).unwrap();
        assert!(!selected(&r, b), "{other} selected");
        assert_eq!(disabled(&r, b), !works, "{other}");
    }
    // Right: the play group, accent Play first, then Pause, Stop and the run target; then the
    // layout button.
    let run = at(&r, &["header", "runbar"]);
    let group = ["chip", "play", "here", "pause", "stop", "restart", "target"];
    assert_eq!(names(&r, run, &group), ["play", "pause", "stop", "target"]);
    let play = child(&r, run, "play").unwrap();
    assert_eq!(
        r.tree().component(play),
        Some(atlas_ui_style::Component::ButtonPrimary)
    );
    assert_eq!(icon(&r, play).as_deref(), Some("play"));
    let layout = at(&r, &["header", "layout"]);
    assert_eq!(icon(&r, layout).as_deref(), Some("layout"));
    assert!(!disabled(&r, layout), "the layout button opens its menu");
    // In order across the bar, the switcher between the menus and the play group.
    let across: Vec<_> = [menubar, ws, run, layout]
        .iter()
        .map(|n| rect(&r, *n))
        .collect();
    for pair in across.windows(2) {
        assert!(pair[0].x + pair[0].w <= pair[1].x, "{pair:?} out of order");
    }
    for edge in &across {
        assert!(
            edge.y >= 0.0 && edge.y + edge.h <= 44.0,
            "{edge:?} leaves the bar"
        );
    }
    assert!(
        across[3].x + across[3].w <= 1280.0,
        "the layout button is cut"
    );
}

#[test]
fn toolbar_tools_show_the_active_one() {
    let mut r = Rig::new("cg1-tools");
    let bar = at(&r, &["toolbar"]);
    let b = rect(&r, bar);
    assert_eq!(
        (b.y, b.h),
        (44.0, 48.0),
        "the canvas toolbar row under the header"
    );
    // The tools left the viewport panel.
    let view = r.panel(crate::viewport::panel::ID).unwrap();
    assert!(r.under(view, &["strip"]).is_none(), "the old tool strip");
    let tools = at(&r, &["toolbar", "tools"]);
    let four = ["select", "move", "rotate", "scale"];
    assert_eq!(names(&r, tools, &four), four);
    for (name, text) in [
        ("select", "Select"),
        ("move", "Move"),
        ("rotate", "Rotate"),
        ("scale", "Scale"),
    ] {
        let t = child(&r, tools, name).unwrap();
        assert_eq!(icon(&r, t).as_deref(), Some(name));
        assert_eq!(label(&r, t).as_deref(), Some(text));
    }
    let shown = |r: &Rig| -> Vec<&str> {
        let tools = at(r, &["toolbar", "tools"]);
        four.iter()
            .copied()
            .filter(|n| child(r, tools, n).is_some_and(|c| selected(r, c)))
            .collect()
    };
    assert_eq!(r.studio().shared().view.gizmo().tool, Tool::Move);
    assert_eq!(shown(&r), ["move"]);
    let rotate = child(&r, tools, "rotate").unwrap();
    r.click_node(rotate, &[]);
    assert_eq!(r.studio().shared().view.gizmo().tool, Tool::Rotate);
    assert_eq!(shown(&r), ["rotate"]);
    // The key is in the tooltip: hover until it shows.
    let rotate = child(&r, at(&r, &["toolbar", "tools"]), "rotate").unwrap();
    let (x, y) = r.centre(rotate);
    // Off the button first: a press hides the tooltip until the pointer comes back.
    r.s.run_script(&format!("move {x} 300; move {x} {y}"))
        .unwrap();
    let mut text = String::new();
    for _ in 0..200 {
        r.s.frame(&[], FRAME);
        text =
            r.s.node(&["studio", "tips", "text"])
                .and_then(|n| r.tree().text(n))
                .unwrap_or("")
                .to_owned();
        if !text.is_empty() {
            break;
        }
    }
    assert_eq!(text, "Rotate Tool (E)");
    // Global and Local: the shown space is the selected one; the other switches.
    let space = at(&r, &["toolbar", "space"]);
    assert_eq!(names(&r, space, &["global", "local"]), ["global", "local"]);
    assert!(selected(&r, child(&r, space, "global").unwrap()));
    let local = child(&r, space, "local").unwrap();
    r.click_node(local, &[]);
    assert_eq!(r.studio().shared().view.gizmo().space, Space::Local);
    let space = at(&r, &["toolbar", "space"]);
    assert!(selected(&r, child(&r, space, "local").unwrap()));
    assert!(!selected(&r, child(&r, space, "global").unwrap()));
    // The snap button with its steps, and the Add menu.
    let toolbar = at(&r, &["toolbar"]);
    let snaps = child(&r, toolbar, "snaps").expect("the magnet and its steps");
    for name in ["snap", "snap_move", "snap_rotate", "snap_scale"] {
        assert!(child(&r, snaps, name).is_some(), "no {name}");
    }
    assert!(child(&r, toolbar, "add").is_some(), "no add");
    let snap = child(&r, snaps, "snap").unwrap();
    assert_eq!(icon(&r, snap).as_deref(), Some("snap"));
}

#[test]
fn command_search_opens_the_palette() {
    let mut r = Rig::new("cg1-search");
    let search = at(&r, &["toolbar", "search"]);
    assert_eq!(icon(&r, search).as_deref(), Some("search"));
    let keys = child(&r, search, "keys").expect("the shortcut");
    assert_eq!(r.tree().text(keys), Some("Ctrl+K"));
    // At the right end of the row.
    let (s, bar) = (rect(&r, search), rect(&r, at(&r, &["toolbar"])));
    assert!(bar.x + bar.w - (s.x + s.w) < 16.0, "{s:?} in {bar:?}");
    assert!(!r.studio().palette_open());
    r.click_node(search, &[]);
    assert!(r.studio().palette_open());
}

#[test]
fn ctrl_k_opens_the_palette_and_ctrl_shift_p_still_does() {
    let mut r = Rig::new("cg1-keys");
    r.click_row("ent_alpha", &[]);
    r.key(PKey::Char('K'), &[CTRL]);
    assert!(r.studio().palette_open(), "Ctrl+K");
    r.key(PKey::Escape, &[]);
    assert!(!r.studio().palette_open());
    r.key(PKey::Char('P'), &[CTRL, SHIFT]);
    assert!(r.studio().palette_open(), "Ctrl+Shift+P");
    r.key(PKey::Escape, &[]);
    // The View menu shows the new key.
    let table = &r.studio().shortcuts().table;
    let chord = table.chord_for(
        crate::commands::PALETTE,
        &atlas_ui::commands::Context::new(),
    );
    assert_eq!(chord.map(|c| c.to_string()).as_deref(), Some("Ctrl+K"));
}

/// Clicks the button `name` of the Global and Local switch.
fn click_space(r: &mut Rig, name: &str) {
    let node = child(r, at(r, &["toolbar", "space"]), name).expect("a space button");
    r.click_node(node, &[]);
}

#[test]
fn a_click_on_the_shown_space_keeps_it() {
    let mut r = Rig::new("cg1-space-again");
    let space = |r: &Rig| r.studio().shared().view.gizmo().space;
    for (name, want) in [
        ("local", Space::Local),
        ("local", Space::Local),
        ("global", Space::Global),
        ("global", Space::Global),
        ("local", Space::Local),
    ] {
        click_space(&mut r, name);
        assert_eq!(space(&r), want, "after a click on {name}");
        let group = at(&r, &["toolbar", "space"]);
        assert!(
            selected(&r, child(&r, group, name).unwrap()),
            "{name} shown"
        );
    }
}

#[test]
fn a_tool_key_in_the_viewport_selects_the_tool_in_the_toolbar() {
    let mut r = Rig::new("cg1-tool-key");
    // A click in a corner of the picture gives the viewport the focus.
    let content = r.panel(crate::viewport::panel::ID).unwrap();
    let view = crate::viewport::panel::view_node(r.tree(), content).unwrap();
    let pic = rect(&r, view);
    r.s.run_script(&format!(
        "move {} {}; down left; up left",
        pic.x + 20.0,
        pic.y + pic.h - 20.0
    ))
    .unwrap();
    r.settle();
    r.key(PKey::Char('E'), &[]);
    assert_eq!(r.studio().shared().view.gizmo().tool, Tool::Rotate);
    let tools = at(&r, &["toolbar", "tools"]);
    assert!(selected(&r, child(&r, tools, "rotate").unwrap()));
    assert!(!selected(&r, child(&r, tools, "move").unwrap()));
}

/// The top rows of the window (the header and the toolbar row) as a PNG.
fn header_png(r: &Rig) -> Vec<u8> {
    let full = atlas_image::Image::from_png(&r.s.png()).expect("a picture");
    let rows = 92; // the 44 px header and the 48 px toolbar row at 100 percent
    let w = full.width();
    let bytes = (w * rows * 4) as usize;
    atlas_ui::paint::png::encode_rgba(w, rows, &full.rgba()[..bytes])
}

#[test]
fn the_header_matches_its_goldens_in_both_languages() {
    for (lang, tag) in [(Lang::En, "en"), (Lang::Es, "es")] {
        let mut r = Rig::with(
            &format!("cg1-golden-{tag}"),
            SCENE,
            (1440, 900),
            lang,
            ThemeChoice::Dark,
        );
        r.click_row("ent_alpha", &[]);
        crate::tests::golden(&format!("studio_header_{tag}_dark"), &header_png(&r));
    }
}

/// The text of the label `name` in the status bar (or under its node `name`, then `sub`).
fn status_text(r: &Rig, path: &[&str]) -> String {
    let mut full = vec![crate::chrome::STATUS];
    full.extend_from_slice(path);
    let node = at(r, &full);
    r.tree().text(node).unwrap_or_default().to_owned()
}

#[test]
fn status_bar_shows_tool_snap_count_and_fps() {
    // CG-6 (studio-ux-v2 section 5.5 and section 6, row 12): at the right of the status bar,
    // the active tool and its key, the snap steps while snapping, the entity count and the
    // editor's own frames a second and frame time.
    let mut r = Rig::new("cg6-status");
    let tool = r.toolbar_node("move").expect("the move tool");
    r.click_node(tool, &[]);
    assert_eq!(r.studio().shared().view.gizmo().tool, Tool::Move);
    let snap = r.toolbar_node("snap").expect("the snap magnet");
    r.click_node(snap, &[]);
    assert!(r.studio().shared().view.snap().on);
    {
        let shared = r.s.app_mut().shared_mut();
        shared.frame = Some(crate::chrome::FrameRate::of(
            std::time::Duration::from_millis(7),
            std::time::Duration::from_micros(6_900),
        ));
        shared.changed = true;
    }
    r.settle();
    assert_eq!(status_text(&r, &["tool", "name"]), "Move");
    assert_eq!(status_text(&r, &["tool", "key"]), "W");
    assert_eq!(status_text(&r, &["snap"]), "Snap 0.50 m \u{b7} 15\u{b0}"); // lang-ignore
    assert_eq!(status_text(&r, &["entities"]), "Entities 4");
    assert_eq!(status_text(&r, &["fps"]), "143 FPS \u{b7} 6.9 ms"); // lang-ignore
                                                                    // They sit at the right end, after the project's name.
    let name = rect(&r, at(&r, &[crate::chrome::STATUS, "name"]));
    let fps = rect(&r, at(&r, &[crate::chrome::STATUS, "fps"]));
    let bar = rect(&r, at(&r, &[crate::chrome::STATUS]));
    assert!(fps.x > name.x + name.w);
    assert!(
        fps.x + fps.w > bar.x + bar.w - 24.0,
        "{fps:?} not at the end of {bar:?}"
    );
    // Snapping off: the steps leave.
    let snap = r.toolbar_node("snap").unwrap();
    r.click_node(snap, &[]);
    let status = at(&r, &[crate::chrome::STATUS]);
    assert!(r.under(status, &["snap"]).is_none());
    // Spanish has its own words.
    r.s.app_mut().shared_mut().lang = Lang::Es;
    r.s.app_mut().shared_mut().changed = true;
    r.settle();
    assert_eq!(status_text(&r, &["entities"]), "Entidades 4"); // lang-ignore
}
