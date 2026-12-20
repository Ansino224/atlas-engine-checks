//! The polish sweep SA-14: what the menus list and how, the run target and a Play that cannot
//! run, the context menu of the picture, the labels over it, the palette, the list of parents
//! and the icons of the rows, through window events.

use atlas_platform::{ButtonState, Key as PKey, MouseButton, PlatformEvent};
use atlas_ui::layout::Rect;
use atlas_ui::{LocalKey, NodeKind, UiNode};
use atlas_ui_style::component::StateFlags;
use atlas_ui_style::{ColorRole, StudioIcon};

use crate::chrome;
use crate::panels::{console, hierarchy};
use crate::play::process::Answer;
use crate::play::tests::{FakeLauncher, Shared as FakeState};
use crate::play::PlayMode;
use crate::session::ThemeChoice;
use crate::strings::Lang;
use crate::studio_support::{Rig, SCENE};
use crate::viewport::icons::icon_name;
use crate::viewport::overlay::{AXES, BAR};
use crate::viewport::panel::{self as viewport, label_name, view_node, CONTEXT};

const CTRL: PKey = PKey::Control;

/// A floor, a wall nothing draws, a mass, a character, a lamp, a camera that follows.
pub(crate) const COURSE: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_floor1\", name: \"Floor\", transform: { position: [0.0, -0.5, 0.0] }, RigidBody: { kind: \"static\", ccd: false }, Collider: { shape: \"box\" }, Look: { r: 0.5, g: 0.5, b: 0.0, sx: 8.0, sy: 1.0, sz: 8.0, shape: \"cuboid\" } },
    { id: \"ent_zone1\", name: \"Zone\", transform: { position: [1.0, 0.0, 0.0] }, Collider: { shape: \"box\" } },
    { id: \"ent_mass1\", name: \"Mass\", transform: { position: [2.0, 0.0, 0.0] }, RigidBody: { kind: \"dynamic\", ccd: true }, Collider: { shape: \"box\" } },
    { id: \"ent_hero1\", name: \"Hero\", transform: { position: [0.0, 1.0, 1.0] }, CharacterController: { radius: 0.3, half_height: 0.6, skin: 0.02 }, Animator: { skeleton: \"\", clip: \"\", pose_hash: 7 } },
    { id: \"ent_lamp1\", name: \"Lamp\", transform: { position: [0.0, 3.0, 0.0] }, Light: { kind: \"point\" } },
    { id: \"ent_eye01\", name: \"Eye\", transform: { position: [0.0, 2.0, 6.0] }, Camera: { priority: 1, fov_y: 60.0, near: 0.1 }, CameraFollow: { target: \"ent_hero1\" } },
  ],
}
";

pub(crate) fn course(test: &str, lang: Lang) -> Rig {
    Rig::with(test, COURSE, (1280, 900), lang, ThemeChoice::Dark)
}

/// Every node under `from`, itself first.
pub(crate) fn all(r: &Rig, from: UiNode) -> Vec<UiNode> {
    let (mut out, mut stack) = (Vec::new(), vec![from]);
    while let Some(n) = stack.pop() {
        out.push(n);
        stack.extend(r.tree().children(n));
    }
    out
}

fn named(r: &Rig, from: UiNode, name: &str) -> Option<UiNode> {
    let key = LocalKey::named(name);
    let mut nodes = all(r, from).into_iter();
    nodes.find(|n| r.tree().local_key(*n) == Some(key))
}

pub(crate) fn part(r: &Rig, of: UiNode, name: &str) -> Option<UiNode> {
    r.under(of, &[name])
}

fn shown(r: &Rig, node: UiNode) -> bool {
    r.tree().is_visible(node) == Some(true)
}

pub(crate) fn disabled(r: &Rig, node: UiNode) -> bool {
    let flags = r.tree().flags(node).unwrap();
    flags.contains(StateFlags::DISABLED)
}

pub(crate) fn rect(r: &Rig, node: UiNode) -> Rect {
    r.tree().layout_abs_rect(node).unwrap()
}

pub(crate) fn header(r: &Rig, name: &str) -> UiNode {
    let bar = r.s.node(&["studio", chrome::HEADER]).unwrap();
    named(r, bar, name).unwrap_or_else(|| panic!("no {name} in the title bar"))
}

/// Opens the menu `name` of the menu bar; its popup.
pub(crate) fn open(r: &mut Rig, name: &str) -> UiNode {
    let title = header(r, name);
    r.click_node(title, &[]);
    let popup = header(r, &format!("{name}_menu"));
    assert!(shown(r, popup), "{name} opened");
    popup
}

fn items(r: &Rig, menu: UiNode) -> Vec<UiNode> {
    let tree = r.tree();
    tree.children(menu)
        .filter(|n| tree.kind(*n) == Some(NodeKind::Panel) && part(r, *n, "title").is_some())
        .collect()
}

pub(crate) fn fg(r: &Rig, node: UiNode) -> atlas_ui_style::Rgba {
    r.tree().style(node).unwrap().fg
}

/// Every item of an open menu has a look that says whether it is disabled, and its shortcuts end
/// in one column.
fn check_look(r: &Rig, menu: UiNode, at: &str) {
    let theme = r.tree().style_context().theme();
    let off = theme.color(ColorRole::TextDisabled);
    let mut ends = Vec::new();
    for item in items(r, menu) {
        let title = part(r, item, "title").unwrap();
        let name = r.tree().text(title).unwrap().to_owned();
        assert_eq!(fg(r, title) == off, disabled(r, item), "{at}: {name}");
        if let Some(key) = part(r, item, "shortcut") {
            let (k, t) = (rect(r, key), rect(r, title));
            ends.push(k.x + k.w);
            assert!(k.x >= t.x + t.w - 0.5, "{at}: {name}");
        }
    }
    let last = ends.first().copied().unwrap_or(0.0);
    assert!(
        ends.iter().all(|e| (e - last).abs() < 0.5),
        "{at}: {ends:?}"
    );
}

#[test]
fn every_menu_item_is_enabled_or_disabled_with_its_look() {
    for lang in [Lang::En, Lang::Es] {
        let size = (1280, 720);
        let mut r = Rig::with("menus-look", SCENE, size, lang, ThemeChoice::Light);
        for selected in [false, true] {
            if selected {
                r.click_row("ent_gamma", &[]);
            }
            for name in ["file", "edit", "view", "run"] {
                let menu = open(&mut r, name);
                check_look(&r, menu, &format!("{lang:?} {name} {selected}"));
                r.key(PKey::Escape, &[]);
            }
        }
    }
}

#[test]
fn what_acts_on_nothing_is_disabled_and_the_edit_menu_shows_its_keys() {
    let mut r = Rig::new("menus-nothing");
    let menu = open(&mut r, "edit");
    let off = [
        "studio_undo",
        "hierarchy_cut",
        "scene_entity_copy",
        "scene_entity_rename",
        "scene_entity_duplicate",
        "scene_entity_delete",
    ];
    for id in off {
        assert!(disabled(&r, part(&r, menu, id).unwrap()), "{id}");
    }
    for id in ["hierarchy_select_all", "hierarchy_create"] {
        assert!(!disabled(&r, part(&r, menu, id).unwrap()), "{id}");
    }
    let cut = part(&r, menu, "hierarchy_cut").unwrap();
    let key = part(&r, cut, "shortcut").expect("the key of Cut");
    assert_eq!(r.tree().text(key), Some("Ctrl+X"));
    r.key(PKey::Escape, &[]);
    r.click_row("ent_gamma", &[]);
    r.key(PKey::Delete, &[]);
    r.click_row("ent_world", &[]);
    let menu = open(&mut r, "edit");
    for id in off {
        assert!(!disabled(&r, part(&r, menu, id).unwrap()), "{id}");
    }
}

#[test]
fn the_run_target_opens_a_menu_of_the_three_and_changes_only_by_a_choice() {
    let mut r = Rig::new("menus-target");
    let mode = |r: &Rig| r.studio().shared().play.mode();
    assert_eq!(mode(&r), PlayMode::Game);
    let button = header(&r, chrome::TARGET);
    r.click_node(button, &[]);
    assert_eq!(mode(&r), PlayMode::Game, "opening chooses nothing");
    let menu = r.s.node(&["studio", chrome::TARGET_MENU]).unwrap();
    assert!(shown(&r, menu));
    let b = rect(&r, button);
    assert!(
        (rect(&r, menu).y - b.y - b.h).abs() < 1.0,
        "under the button"
    );
    let tick = |r: &Rig, name: &str| {
        let mark = r.under(menu, &[name, "check"]).unwrap();
        r.tree().text(mark) == Some("check")
    };
    assert!(tick(&r, "game") && !tick(&r, "window") && !tick(&r, "headless"));
    let item = part(&r, menu, "headless").unwrap();
    r.click_node(item, &[]);
    assert_eq!(mode(&r), PlayMode::Headless);
    assert!(tick(&r, "headless") && !tick(&r, "game"));
}

/// Rests the pointer on `node` until a tooltip would show.
fn rest(r: &mut Rig, node: UiNode) -> Option<String> {
    let here = at(r.centre(node));
    r.events(&[here]);
    for _ in 0..60 {
        r.settle();
    }
    let tips = r.s.node(&["studio", chrome::TIPS]).unwrap();
    let label = part(r, tips, "text").unwrap();
    shown(r, tips).then(|| r.tree().text(label).unwrap().to_owned())
}

#[test]
fn a_disabled_play_says_why_on_hover_and_looks_disabled() {
    let mut r = Rig::new("menus-noplay");
    let fake = FakeState::default();
    fake.borrow_mut().answer = Some(Answer::Missing);
    let launcher = FakeLauncher(fake.clone());
    r.s.app_mut().set_launcher(Box::new(launcher));
    r.s.app_mut().shared_mut().changed = true;
    r.settle();
    let play = header(&r, "play");
    assert!(disabled(&r, play));
    let theme = *r.tree().style_context().theme();
    let icon = part(&r, play, "icon").unwrap();
    assert_eq!(fg(&r, icon), theme.color(ColorRole::TextDisabled));
    let said = rest(&mut r, play).expect("a tooltip");
    assert!(said.contains("ATL-RUN-0005"), "{said}");
    fake.borrow_mut().answer = None;
    let launcher = FakeLauncher(fake);
    r.s.app_mut().set_launcher(Box::new(launcher));
    r.s.app_mut().shared_mut().changed = true;
    r.settle();
    assert!(!disabled(&r, play));
    assert_eq!(fg(&r, icon), theme.color(ColorRole::TextOnAccent));
}

/// Opens the menu of the header of panel `id`.
fn panel_menu(r: &mut Rig, id: &str) -> UiNode {
    let head = part(r, r.slot(id).unwrap(), "header").unwrap();
    let more = named(r, head, "more").unwrap();
    r.click_node(more, &[]);
    r.s.node(&["studio", "panelmenu"]).unwrap()
}

#[test]
fn the_menu_of_a_panel_is_short_ticked_and_needs_no_arguments() {
    let mut r = Rig::new("menus-panel");
    let menu = panel_menu(&mut r, viewport::ID);
    let count = items(&r, menu).len();
    // The viewport's menu is its View menu: eleven since the Stats check item (PD-1).
    assert!((4..=11).contains(&count), "{count} items");
    for id in [
        "viewport.select.box",
        "viewport.place",
        "viewport.snap.step",
        "viewport.snap.surface",
        "viewport.view.align",
        "viewport.tool.move",
    ] {
        assert!(part(&r, menu, &id.replace('.', "_")).is_none(), "{id}");
    }
    let tick = |r: &Rig, menu: UiNode, id: &str| {
        let mark = r.under(menu, &[id, "check"]).unwrap();
        r.tree().text(mark) == Some("check")
    };
    assert!(tick(&r, menu, "viewport_view_grid") && !tick(&r, menu, "viewport_snap_toggle"));
    let grid = part(&r, menu, "viewport_view_grid").unwrap();
    r.click_node(grid, &[]);
    assert!(!r.studio().shared().view.camera().grid);
    let menu = panel_menu(&mut r, viewport::ID);
    assert!(!tick(&r, menu, "viewport_view_grid"));
    r.key(PKey::Escape, &[]);
    let menu = panel_menu(&mut r, console::ID);
    assert!(tick(&r, menu, "console_show_errors") && !tick(&r, menu, "console_show_messages"));
}

fn view(r: &Rig) -> UiNode {
    view_node(r.tree(), r.panel(viewport::ID).unwrap()).unwrap()
}

fn right(down: bool) -> PlatformEvent {
    let state = if down {
        ButtonState::Pressed
    } else {
        ButtonState::Released
    };
    PlatformEvent::MouseButton {
        button: MouseButton::Right,
        state,
    }
}

fn at((x, y): (f32, f32)) -> PlatformEvent {
    let (x, y) = (f64::from(x), f64::from(y));
    PlatformEvent::MouseMove { x, y }
}

fn context(r: &Rig) -> UiNode {
    r.under(r.panel(viewport::ID).unwrap(), &[CONTEXT]).unwrap()
}

/// A right press at `from`, then `steps`, then the release; whether the menu opened.
fn pressed(r: &mut Rig, from: (f32, f32), steps: &[PlatformEvent]) -> bool {
    r.events(&[at(from), right(true)]);
    for step in steps {
        r.events(std::slice::from_ref(step));
    }
    r.events(&[right(false)]);
    shown(r, context(r))
}

#[test]
fn a_right_click_in_the_picture_selects_and_opens_a_menu_and_a_drag_looks() {
    let mut r = course("menus-context", Lang::En);
    let centre = r.centre(view(&r));
    let aside = |dx: f32| at((centre.0 + dx, centre.1));
    assert!(!pressed(&mut r, centre, &[aside(60.0)]), "a drag");
    assert!(
        !pressed(&mut r, centre, &[aside(60.0), aside(0.0)]),
        "there and back"
    );
    // A pointer the platform holds stays still: its raw motion turns the view.
    r.events(&[at(centre), right(true)]);
    r.s.app_mut().set_pointer_held(true);
    r.events(&[PlatformEvent::MouseDelta { dx: 80.0, dy: 0.0 }]);
    r.events(&[right(false)]);
    assert!(!shown(&r, context(&r)), "a held look");
    // `Escape` ends the look, and its release is no click.
    let escape = [true, false].map(|down| crate::studio_support::key(PKey::Escape, down));
    assert!(!pressed(&mut r, centre, &escape), "a look given up");
    r.s.app_mut()
        .shared_mut()
        .view
        .camera_op(|c| c.look(-140.0, 0.0));
    r.settle();
    assert!(r.selected().is_empty());
    assert!(pressed(&mut r, centre, &[]), "a click");
    assert_eq!(r.selected().len(), 1, "what is under it is selected");
    let menu = context(&r);
    check_look(&r, menu, "context");
    let before = r.entity_count();
    let duplicate = part(&r, menu, "duplicate").unwrap();
    r.click_node(duplicate, &[]);
    assert_eq!(r.entity_count(), before + 1);
}

#[test]
fn a_right_click_on_nothing_offers_what_needs_no_selection() {
    let mut r = Rig::new("menus-context-none");
    let v = rect(&r, view(&r));
    assert!(pressed(&mut r, (v.x + v.w / 2.0, v.y + 60.0), &[]));
    let menu = context(&r);
    for id in ["cut", "copy", "rename", "duplicate", "delete"] {
        assert!(disabled(&r, part(&r, menu, id).unwrap()), "{id}");
    }
    for id in ["select_all", "create"] {
        assert!(!disabled(&r, part(&r, menu, id).unwrap()), "{id}");
    }
}

fn meets(a: Rect, b: Rect) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

const ENTITIES: [&str; 6] = [
    "ent_floor1",
    "ent_zone1",
    "ent_mass1",
    "ent_hero1",
    "ent_lamp1",
    "ent_eye01",
];

/// The labels shown now cover nothing; how many there are.
fn check_labels(r: &Rig, at: &str) -> usize {
    let node = view(r);
    let marks = |name: &dyn Fn(&str) -> String| -> Vec<Rect> {
        ENTITIES
            .iter()
            .filter_map(|e| part(r, node, &name(e)))
            .map(|n| rect(r, n))
            .collect()
    };
    let labels = marks(&label_name);
    let mut taken = marks(&icon_name);
    taken.extend([BAR, AXES].map(|n| rect(r, part(r, node, n).unwrap())));
    let picture = rect(r, node);
    let shared = r.studio().shared();
    let gizmo = shared.view.gizmo();
    for (k, l) in labels.iter().enumerate() {
        for other in taken.iter().chain(&labels[k + 1..]) {
            assert!(!meets(*l, *other), "{at}: {l:?} over {other:?}");
        }
        assert!(l.x >= picture.x - 0.5 && l.y >= picture.y - 0.5, "{at}");
        let Some(frame) = gizmo.frame() else { continue };
        for (dx, dy) in [(0.2, 0.2), (0.5, 0.5), (0.8, 0.8), (0.5, 0.2), (0.2, 0.8)] {
            let point = [
                f64::from(l.x + l.w * dx - picture.x),
                f64::from(l.y + l.h * dy - picture.y),
            ];
            let (w, h) = (f64::from(picture.w), f64::from(picture.h));
            let camera = shared.view.camera();
            let hit = crate::viewport::gizmo::pick_handle(camera, gizmo.tool, frame, point, w, h);
            assert!(hit.is_none(), "{at}: {l:?} over {hit:?}");
        }
    }
    labels.len()
}

#[test]
fn no_label_covers_the_views_bar_the_axes_an_icon_a_handle_or_another() {
    let mut r = course("labels-sweep", Lang::Es);
    let mut seen = 0;
    for tool in ['W', 'E', 'R'] {
        for (i, id) in ENTITIES.iter().enumerate() {
            r.click_row(id, &[]);
            r.key(PKey::Char(tool), &[]);
            for hovered in ENTITIES {
                let turn = 23.0 * i as f64;
                let shared = r.s.app_mut().shared_mut();
                shared.view.set_hovered(Some(hovered));
                shared.view.camera_op(|c| c.look(turn, -7.0));
                shared.changed = true;
                r.settle();
                seen += check_labels(&r, &format!("{tool} {id} {hovered}"));
                let shared = r.s.app_mut().shared_mut();
                shared.view.camera_op(|c| c.look(-turn, 7.0));
            }
        }
    }
    assert!(seen > 60, "labels were shown: {seen}");
    // The bar is drawn over the marks of the scene.
    let tree = r.tree();
    let keys: Vec<_> = tree.children(view(&r)).map(|n| tree.local_key(n)).collect();
    let place = |name: &str| keys.iter().position(|k| *k == Some(LocalKey::named(name)));
    assert!(
        place(BAR) > place(&icon_name("ent_zone1")) && place(&icon_name("ent_zone1")).is_some()
    );
}

fn search(r: &mut Rig, query: &str) -> Vec<String> {
    r.key(PKey::Char('K'), &[CTRL]);
    if !query.is_empty() {
        r.type_text(query);
    }
    r.settle();
    r.studio().palette_results().to_vec()
}

#[test]
fn the_palette_finds_commands_and_entities_by_their_shown_names() {
    let mut r = course("palette", Lang::En);
    let has = |found: &[String], what: &str| found.iter().any(|f| f == what);
    for (query, command) in [
        ("light", "hierarchy.add.point_light"),
        ("frame", "viewport.frame"),
    ] {
        let found = search(&mut r, query);
        assert!(has(&found, command), "{found:?}");
        r.key(PKey::Escape, &[]);
    }
    let found = search(&mut r, "hero");
    assert_eq!(found, ["entity:ent_hero1"]);
    r.key(PKey::Enter, &[]);
    assert_eq!(r.selected(), ["ent_hero1"]);
    let found = search(&mut r, "");
    assert!(!found.iter().any(|f| f.starts_with("entity:")));
    r.key(PKey::Escape, &[]);
    // A press on its row does the same.
    search(&mut r, "lamp");
    let results = ["studio", "palette", "box", chrome::RESULTS];
    let row = part(&r, r.s.node(&results).unwrap(), "r0").unwrap();
    r.click_node(row, &[]);
    assert_eq!(r.selected(), ["ent_lamp1"]);
    // Nothing found says so, and nothing with arguments to give is offered.
    assert!(search(&mut r, "qqqq").is_empty());
    let none = part(&r, r.s.node(&results).unwrap(), "none").expect("a line");
    assert_eq!(r.tree().text(none), Some("No results"));
    r.key(PKey::Escape, &[]);
    for needs in ["studio.layout.apply", "studio.panel.activate"] {
        let found = search(&mut r, needs);
        assert!(!has(&found, needs), "{found:?}");
        r.key(PKey::Escape, &[]);
    }
}

#[test]
fn the_list_of_parents_scrolls_and_searches() {
    let one = |i| {
        format!(
            "    {{ id: \"ent_many{i}a\", name: \"Thing {i}\" }},
"
        )
    };
    let many = (10..70).map(one).collect::<Vec<String>>().concat();
    let scene = format!("//! atlas scene 1\n{{\n  entities: [\n{many}  ],\n}}\n");
    let size = (1280, 720);
    let mut r = Rig::with("parents", &scene, size, Lang::En, ThemeChoice::Dark);
    r.click_row("ent_many10a", &[]);
    let name = r.under(r.row("ent_many10a"), &["name"]).unwrap();
    let here = r.centre(name);
    r.events(&[at(here), right(true), right(false)]);
    let panel = r.panel(hierarchy::ID).unwrap();
    let item = r.under(panel, &[hierarchy::MENU, "reparent"]).unwrap();
    r.click_node(item, &[]);
    let targets = r.under(panel, &[hierarchy::TARGETS]).unwrap();
    assert!(shown(&r, targets));
    let place = rect(&r, targets);
    assert!(place.y >= 0.0 && place.y + place.h <= 720.0, "{place:?}");
    r.type_text("thing 57");
    let list = r.under(targets, &["box", "picks"]).unwrap();
    assert_eq!(r.tree().children(list).count(), 1);
    let found = part(&r, list, "ent_many57a").expect("found");
    r.click_node(found, &[]);
    let project = r.studio().shared().project.as_ref().unwrap();
    let e = project.scene().unwrap().entity("ent_many10a").unwrap();
    assert_eq!(e.parent.as_deref(), Some("ent_many57a"));
}

#[test]
fn a_dropped_row_is_selected_and_the_focused_list_draws_no_line() {
    let mut r = course("dropped", Lang::En);
    let name = |r: &Rig, id: &str| r.centre(r.under(r.row(id), &["name"]).unwrap());
    let (from, to) = (name(&r, "ent_zone1"), name(&r, "ent_hero1"));
    let left = |down: bool| PlatformEvent::MouseButton {
        button: MouseButton::Left,
        state: if down {
            ButtonState::Pressed
        } else {
            ButtonState::Released
        },
    };
    r.click_row("ent_lamp1", &[]);
    r.events(&[at(from), left(true)]);
    for k in 1..=6 {
        let y = from.1 + (to.1 - from.1) * k as f32 / 6.0;
        r.events(&[at((from.0, y))]);
    }
    r.events(&[left(false)]);
    let p = r.studio().shared().project.as_ref().unwrap();
    let e = p.scene().unwrap().entity("ent_zone1").unwrap();
    assert_eq!(e.parent.as_deref(), Some("ent_hero1"));
    assert_eq!(r.selected(), ["ent_zone1"]);
    r.key(PKey::Down, &[]);
    let list = r.under(r.panel(hierarchy::ID).unwrap(), &[hierarchy::LIST]);
    let list = list.unwrap();
    let flags = r.tree().flags(list).unwrap();
    assert!(flags.contains(StateFlags::FOCUSED), "the keys are its");
    assert_eq!(r.tree().style(list).unwrap().focus_ring_width, 0);
}

#[test]
fn a_row_has_the_icon_of_what_the_entity_is() {
    let r = course("icons-role", Lang::En);
    for (id, want) in [
        ("ent_floor1", StudioIcon::Entity),
        ("ent_zone1", StudioIcon::Collider),
        ("ent_mass1", StudioIcon::RigidBody),
        ("ent_hero1", StudioIcon::Character),
        ("ent_lamp1", StudioIcon::Light),
        ("ent_eye01", StudioIcon::Camera),
    ] {
        let node = part(&r, r.row(id), "icon").unwrap();
        assert_eq!(r.tree().text(node), Some(want.name()), "{id}");
    }
}

/// A rig whose recent list holds `others` (folder, name, opened, pinned) and its own project,
/// opened last (SE-1); the state folder, which the test removes.
fn recent_rig(test: &str, others: &[(&str, &str, u64, bool)]) -> (Rig, std::path::PathBuf) {
    use crate::start::recent::{RecentProjects, RECENT_FILE};
    let name = format!("atlas-studio-{test}-state-{}", std::process::id());
    let state = std::env::temp_dir().join(name);
    let _ = std::fs::remove_dir_all(&state);
    let mut list = RecentProjects::default();
    for (path, name, opened, pinned) in others {
        list.touch(path, name, *opened);
        if *pinned {
            list.toggle_pin(path);
        }
    }
    list.save(&state.join(RECENT_FILE)).unwrap();
    let mut r = Rig::new(test);
    r.s.app_mut().set_recent_file(state.join(RECENT_FILE));
    r.s.app_mut().set_clock(1000);
    let dir = r.dir.path().to_path_buf();
    r.s.app_mut().open(&dir).unwrap();
    r.settle();
    (r, state)
}

/// Opens File > Open Recent; its items.
fn recent_items(r: &mut Rig) -> Vec<UiNode> {
    let _ = open(r, "file");
    let recent = header(r, "recent");
    r.click_node(recent, &[]);
    let menu = header(r, "recent_menu");
    assert!(shown(r, menu), "Open Recent opened");
    items(r, menu)
}

fn title_of(r: &Rig, item: UiNode) -> String {
    let title = part(r, item, "title").unwrap();
    r.tree().text(title).unwrap_or_default().to_owned()
}

/// The item of the open Open Recent titled `name`.
fn recent_item(r: &mut Rig, name: &str) -> UiNode {
    let items = recent_items(r);
    let found = items.into_iter().find(|i| title_of(r, *i) == name);
    found.unwrap_or_else(|| panic!("no {name}"))
}

/// A press and a release in the frame the pointer arrives at `node` (an item of a submenu).
fn choose(r: &mut Rig, node: UiNode) {
    let (x, y) = r.centre(node);
    let button = |state| PlatformEvent::MouseButton {
        button: MouseButton::Left,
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
    r.settle();
}

fn open_root(r: &Rig) -> Option<std::path::PathBuf> {
    let p = r.studio().shared().project.as_ref()?;
    p.root().map(std::path::Path::to_path_buf)
}

#[test]
fn open_recent_lists_pinned_first_at_most_ten() {
    let olds: Vec<(String, String)> = (1..=11)
        .map(|i| (format!("P:/atlas-missing/old{i}"), format!("old{i}")))
        .collect();
    let mut others: Vec<(&str, &str, u64, bool)> = Vec::new();
    for (i, (path, name)) in (10..).zip(&olds) {
        others.push((path, name, i, false));
    }
    others.push(("P:/atlas-missing/pinned", "pinned", 1, true));
    let (mut r, state) = recent_rig("menus-recent-ten", &others);
    let items = recent_items(&mut r);
    let titles: Vec<String> = items.iter().map(|i| title_of(&r, *i)).collect();
    let mut want = vec!["pinned".to_owned(), "fixture".to_owned()];
    want.extend((4..=11).rev().map(|i| format!("old{i}")));
    want.push(r.studio().shared().text("menu.recent.more", &[]));
    assert_eq!(titles, want);
    // More... closes to the start screen, where the whole list is (until SE-3's Go to Hub).
    choose(&mut r, *items.last().unwrap());
    assert!(r.studio().shared().project.is_none());
    let _ = std::fs::remove_dir_all(&state);
}

#[test]
fn open_recent_checks_the_open_project() {
    let other = crate::studio_support::Folder::project("menus-recent-check-other", SCENE);
    let path = other.path().to_string_lossy().into_owned();
    let (mut r, state) = recent_rig("menus-recent-check", &[(&path, "other", 50, false)]);
    let items = recent_items(&mut r);
    let marks: Vec<(String, String)> = items
        .iter()
        .take(2)
        .map(|i| {
            let mark = part(&r, *i, "check").unwrap();
            let mark = r.tree().text(mark).unwrap_or_default().to_owned();
            (title_of(&r, *i), mark)
        })
        .collect();
    assert_eq!(
        marks,
        [
            ("fixture".to_owned(), "check".to_owned()),
            ("other".to_owned(), String::new())
        ]
    );
    // Choosing the open project does nothing.
    let first = open_root(&r);
    choose(&mut r, items[0]);
    assert_eq!(open_root(&r), first);
    let _ = std::fs::remove_dir_all(&state);
}

#[test]
fn open_recent_disables_a_missing_folder() {
    let here = crate::studio_support::Folder::project("menus-recent-here", SCENE);
    let path = here.path().to_string_lossy().into_owned();
    let others = [
        (path.as_str(), "here", 60, false),
        ("P:/atlas-missing/gone", "gone", 50, false),
    ];
    let (mut r, state) = recent_rig("menus-recent-missing", &others);
    let items = recent_items(&mut r);
    let more = r.studio().shared().text("menu.recent.more", &[]);
    let off: Vec<(String, bool)> = items
        .iter()
        .map(|i| (title_of(&r, *i), disabled(&r, *i)))
        .collect();
    let want = [
        ("fixture", false),
        ("here", false),
        ("gone", true),
        (more.as_str(), false),
    ];
    let want: Vec<(String, bool)> = want.iter().map(|(t, d)| ((*t).to_owned(), *d)).collect();
    assert_eq!(off, want);
    let _ = std::fs::remove_dir_all(&state);
}

#[test]
fn open_recent_asks_before_replacing() {
    let other = crate::studio_support::Folder::project("menus-recent-ask-other", SCENE);
    let path = other.path().to_string_lossy().into_owned();
    let (mut r, state) = recent_rig("menus-recent-ask", &[(&path, "other", 50, false)]);
    r.click_row("ent_gamma", &[]);
    r.key(PKey::Delete, &[]);
    r.settle();
    let first = open_root(&r);
    let item = recent_item(&mut r, "other");
    choose(&mut r, item);
    let dialog = r.s.node(&["studio", "leave"]);
    assert!(dialog.is_some_and(|d| shown(&r, d)), "it asks first");
    assert_eq!(open_root(&r), first);
    r.key(PKey::Escape, &[]);
    r.settle();
    assert_eq!(open_root(&r), first, "Cancel keeps it");
    let item = recent_item(&mut r, "other");
    choose(&mut r, item);
    let discard = r.s.node(&["studio", "leave", "box", "actions", "discard"]);
    r.click_node(discard.expect("Discard"), &[]);
    r.settle();
    assert_eq!(open_root(&r).as_deref(), Some(other.path()));
    let _ = std::fs::remove_dir_all(&state);
}

#[test]
fn file_menu_strings_exist_in_en_and_es() {
    let strings = crate::strings::Strings::new().unwrap();
    let keys = [
        "cmd.studio.scene.new",
        "cmd.studio.scene.save_as",
        "cmd.studio.project.close",
        "cmd.studio.project.show",
        "menu.recent",
        "menu.recent.more",
    ];
    for key in keys {
        assert!(crate::strings::KEYS.contains(&key), "{key} is a shell key");
        assert!(
            strings.has(Lang::En, key) && strings.has(Lang::Es, key),
            "{key}"
        );
        let (en, es) = (
            strings.get(Lang::En, key, &[]),
            strings.get(Lang::Es, key, &[]),
        );
        assert_ne!(en, es, "{key} is translated");
    }
    // The File menu shows them in the shown language.
    let mut r = Rig::with(
        "menus-file-es",
        SCENE,
        (1280, 720),
        Lang::Es,
        ThemeChoice::Dark,
    );
    let file = open(&mut r, "file");
    let titles: Vec<String> = items(&r, file).iter().map(|i| title_of(&r, *i)).collect();
    for key in &keys[..4] {
        let want = strings.get(Lang::Es, key, &[]);
        assert!(titles.contains(&want), "{want} in {titles:?}");
    }
}
