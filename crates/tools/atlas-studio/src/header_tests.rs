//! The title bar and the toolbar row of the approved canvas (studio-ux-v2 section 6, rows 1 and
//! 2, package CG-1): menus, the workspace switcher, the play group and the layout button in a
//! 44 px header; the tools with their labels, Global and Local, snap, Add and the command search
//! in a 48 px row; `Ctrl+K` and `Ctrl+Shift+P` open the palette.

use atlas_platform::Key as PKey;
use atlas_ui::{LocalKey, NodeKind, UiNode};
use atlas_ui_style::{ColorRole, Component, StateFlags};

use crate::chrome::{HEADER, RUN_BAR};
use crate::session::ThemeChoice;
use crate::start_tests::{start, Rig2, State};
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
    // Left: the mark alone (the interface rule), then the menus.
    let brand = at(&r, &["header", "brand"]);
    assert!(child(&r, brand, "logo").is_some(), "no mark");
    assert!(child(&r, brand, "name").is_none(), "a name beside the mark");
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
    // The light theme takes its own accent for the mark (visual language 9.6).
    let mut r = Rig::with(
        "logo1-golden-light",
        SCENE,
        (1440, 900),
        Lang::En,
        ThemeChoice::Light,
    );
    r.click_row("ent_alpha", &[]);
    crate::tests::golden("studio_header_en_light", &header_png(&r));
}

#[test]
fn header_draws_the_logo_in_accent() {
    // LOGO-1 (icons-and-logo 5.3): the title bar shows the Meridian mark at 18 in `accent`, no
    // name; the Hub's header adds "Atlas" (hub.md 4.1).
    for theme in [ThemeChoice::Dark, ThemeChoice::Light] {
        let r = Rig::with("logo1-mark", SCENE, (1440, 900), Lang::En, theme);
        let accent = r.tree().style_context().theme().color(ColorRole::Accent);
        let brand = at(&r, &["header", "brand"]);
        let mark = child(&r, brand, "logo").expect("the mark in the title bar");
        assert_eq!(r.tree().kind(mark), Some(NodeKind::Image));
        assert_eq!(r.tree().text(mark), Some("logo"));
        assert_eq!(r.tree().style(mark).unwrap().fg, accent, "{theme:?}");
        let side = rect(&r, mark);
        assert_eq!((side.w, side.h), (18.0, 18.0));
        assert!(child(&r, brand, "name").is_none(), "a name beside the mark");
    }
    let state = State::new("logo1-hub");
    let r = start(&state, Lang::En);
    let tree = r.s.host().tree();
    let accent = tree.style_context().theme().color(ColorRole::Accent);
    let mark =
        r.s.node(&["studio", HEADER, "brand", "logo"])
            .expect("the Hub's mark");
    assert_eq!(tree.text(mark), Some("logo"));
    assert_eq!(tree.style(mark).unwrap().fg, accent);
    let name =
        r.s.node(&["studio", HEADER, "brand", "name"])
            .expect("the Hub's name");
    assert_eq!(tree.text(name), Some("Atlas"));
    let ink = tree.style_context().theme().color(ColorRole::Text);
    assert_eq!(tree.style(name).unwrap().fg, ink, "the name in `text`");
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
    // the snap steps while snapping, the entity count and the editor's own frames a second and
    // frame time. The active tool and its key left the bar (owner, 2026-12-05).
    let mut r = Rig::new("cg6-status");
    let tool = r.toolbar_node("move").expect("the move tool");
    r.click_node(tool, &[]);
    assert_eq!(r.studio().shared().view.gizmo().tool, Tool::Move);
    let snap = r.toolbar_node("snap").expect("the snap magnet");
    r.click_node(snap, &[]);
    assert!(r.studio().shared().view.snap().on);
    {
        let shared = r.s.app_mut().shared_mut();
        *shared.frame = Some(crate::chrome::FrameRate::of(
            std::time::Duration::from_millis(7),
            std::time::Duration::from_micros(6_900),
        ));
        shared.changed = true;
    }
    r.settle();
    assert_eq!(status_text(&r, &["snap"]), "Snap 0.50 m \u{b7} 15\u{b0}"); // lang-ignore
    assert_eq!(status_text(&r, &["entities", "value"]), "Entities 4");
    assert_eq!(status_text(&r, &["fps", "value"]), "143 FPS \u{b7} 6.9 ms"); // lang-ignore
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
    r.s.app_mut().shared_mut().lang.assign(Lang::Es);
    r.s.app_mut().shared_mut().changed = true;
    r.settle();
    assert_eq!(status_text(&r, &["entities", "value"]), "Entidades 4"); // lang-ignore
}

/// Gives the status bar a frame of `fps` frames a second whose work took `ms`.
fn feed_rate(r: &mut Rig, fps: u32, ms: f32) {
    let shared = r.s.app_mut().shared_mut();
    *shared.frame = Some(crate::chrome::FrameRate { fps, ms });
    shared.changed = true;
    r.settle();
}

#[test]
fn status_fps_readout_keeps_its_place() {
    // Owner bug 2026-12-05: the frame rate changed width with its digits, so it and its
    // neighbours moved with every update. It keeps the room of its widest value, right-aligned.
    let mut r = Rig::new("status-fps-steady");
    let mut seen = Vec::new();
    for (fps, ms) in [(9, 111.1), (144, 6.9), (60, 16.4)] {
        feed_rate(&mut r, fps, ms);
        let cell = rect(&r, at(&r, &[crate::chrome::STATUS, "fps"]));
        let text = rect(&r, at(&r, &[crate::chrome::STATUS, "fps", "value"]));
        let entities = rect(&r, at(&r, &[crate::chrome::STATUS, "entities"]));
        seen.push((cell, text.x + text.w, entities.x, entities.w));
    }
    assert_eq!(seen[0], seen[1], "9 fps against 144 fps");
    assert_eq!(seen[1], seen[2], "144 fps against 60 fps");
}

#[test]
fn status_bar_declares_no_key_hint() {
    // Owner bug 2026-12-05: the status bar showed the active tool with its key ("W Move"). The
    // engine assumes no keys there; a tool's shortcut lives in its tooltip and the menus.
    let mut r = Rig::new("status-no-key");
    let tool = r.toolbar_node("move").expect("the move tool");
    r.click_node(tool, &[]);
    feed_rate(&mut r, 60, 16.4);
    let tree = r.tree();
    let mut stack = vec![at(&r, &[crate::chrome::STATUS])];
    while let Some(n) = stack.pop() {
        assert_ne!(tree.component(n), Some(Component::Keycap), "a keycap");
        for name in ["tool", "key"] {
            assert_ne!(tree.local_key(n), Some(LocalKey::named(name)), "{name}");
        }
        stack.extend(tree.children(n));
    }
}

/// The children of the node at `path` (from the root) among `known`, by name, in their order.
fn hub_names<'a>(r: &Rig2, path: &[&str], known: &[&'a str]) -> Vec<&'a str> {
    let mut full = vec!["studio"];
    full.extend_from_slice(path);
    let Some(node) = r.s.node(&full) else {
        return Vec::new();
    };
    let tree = r.s.host().tree();
    tree.children(node)
        .filter_map(|c| tree.local_key(c))
        .filter_map(|k| known.iter().copied().find(|n| LocalKey::named(n) == k))
        .collect()
}

/// The menus a menu bar can hold.
const MENUS: [&str; 5] = ["file", "edit", "view", "run", "help"];
/// The items a File menu can hold, by node name.
const FILE_ITEMS: [&str; 7] = [
    "studio_project_new",
    "studio_open",
    "recent",
    "studio_project_close",
    "studio_save",
    "studio_version_save",
    "studio_quit",
];

#[test]
fn hub_header_shows_file_and_help_only() {
    // hub.md 11.4: with no project the header holds what works in the Hub. Help comes with its
    // first item (SE-7); a menu with nothing in it is not drawn, so today it is File alone.
    let state = State::new("hs15d-header");
    let r = start(&state, Lang::En);
    let bar = [HEADER, crate::chrome::MENUBAR];
    assert_eq!(hub_names(&r, &bar, &MENUS), ["file"]);
    let file = [HEADER, crate::chrome::MENUBAR, "file_menu"];
    assert_eq!(
        hub_names(&r, &file, &FILE_ITEMS),
        ["studio_project_new", "studio_open", "recent", "studio_quit"]
    );
    // No workspaces and no run in the Hub.
    assert!(r.s.node(&["studio", HEADER, "workspaces"]).is_none());
    assert!(r.s.node(&["studio", HEADER, RUN_BAR]).is_none());
}

#[test]
fn project_menus_return_when_a_project_opens() {
    let state = State::new("hs15d-menus");
    let mut r = start(&state, Lang::En);
    let dir = crate::studio_support::Folder::project("hs15d-menus", SCENE);
    r.s.app_mut().open(dir.path()).unwrap();
    r.settle();
    let bar = [HEADER, crate::chrome::MENUBAR];
    assert_eq!(
        hub_names(&r, &bar, &MENUS),
        ["file", "edit", "view", "run", "help"]
    );
    // The File menu with a project is studio-essentials', unchanged.
    let file = [HEADER, crate::chrome::MENUBAR, "file_menu"];
    assert_eq!(
        hub_names(&r, &file, &FILE_ITEMS),
        [
            "studio_open",
            "recent",
            "studio_project_close",
            "studio_save",
            "studio_version_save",
            "studio_quit"
        ]
    );
}

/// The palette's results in the Hub for `query`.
fn hub_palette(r: &mut Rig2, query: &str) -> Vec<String> {
    use crate::studio_support::key;
    r.events(&[
        key(CTRL, true),
        key(PKey::Char('K'), true),
        key(PKey::Char('K'), false),
        key(CTRL, false),
    ]);
    assert!(r.studio().palette_open(), "Ctrl+K in the Hub");
    if !query.is_empty() {
        r.events(&[atlas_platform::PlatformEvent::Text(query.to_owned())]);
    }
    let found = r.studio().palette_results().to_vec();
    r.press_key(PKey::Escape);
    found
}

#[test]
fn hub_palette_lists_only_commands_without_a_project() {
    use crate::commands as c;
    // What works in the Hub with nothing selected and nothing typed beside it: no command that
    // needs a project, a path only a row or a menu gives, or the New project form.
    let works = [
        c::PROJECT_NEW,
        c::OPEN,
        c::FOLDER_CHOOSE,
        c::THEME,
        c::LANG,
        c::ACCENT,
        c::ZOOM_IN,
        c::ZOOM_OUT,
        c::ZOOM_RESET,
        c::QUIT,
    ];
    let state = State::new("hs15d-palette");
    let mut r = start(&state, Lang::En);
    let mut seen = 0;
    for query in [
        "", "open", "project", "recent", "pin", "folder", "start", "run",
    ] {
        let found = hub_palette(&mut r, query);
        for id in &found {
            assert!(works.contains(&id.as_str()), "{id} for {query:?}");
        }
        seen += found.len();
    }
    assert!(seen > 0, "the palette lists the Hub's commands");
    let all = hub_palette(&mut r, "");
    for id in [c::PROJECT_NEW, c::OPEN, c::QUIT] {
        assert!(all.iter().any(|f| f == id), "{id} in {all:?}");
    }
}

#[test]
fn hub_has_no_status_bar() {
    // hub.md 11.4: no status bar with no project; with one it is back.
    let state = State::new("hs15d-status");
    let mut r = start(&state, Lang::En);
    assert!(r.s.node(&["studio", crate::chrome::STATUS]).is_none());
    let dir = crate::studio_support::Folder::project("hs15d-status", SCENE);
    r.s.app_mut().open(dir.path()).unwrap();
    r.settle();
    assert!(r.s.node(&["studio", crate::chrome::STATUS]).is_some());
}
