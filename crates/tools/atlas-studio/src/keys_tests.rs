//! The keys of the view, the focus and the menus (package SA-4, findings 7, 21 and 22 of the
//! Studio audit of 2026-12-02, and L-ui-37): a tool key works wherever the focus is, except in a
//! text field, an open menu or a game that has the input; the focus returns where it was; a
//! submenu beside its menu takes the click.

use atlas_platform::{ButtonState, Key as PKey, MouseButton, PlatformEvent};
use atlas_ui::{UiNode, WidgetKey};

use crate::panels::{hierarchy, inspector};
use crate::play::tests::{FakeLauncher, Shared as FakeState};
use crate::play::view::Frame;
use crate::play::PlayState;
use crate::session::ThemeChoice;
use crate::strings::Lang;
use crate::studio_support::{key, Rig, CTRL, SHIFT};
use crate::viewport::camera::ViewportCamera;
use crate::viewport::gizmo::Tool;
use crate::viewport::panel::{view_node, ID};

/// The command that frames the selection.
const FRAME: &str = "viewport.frame";

/// Two lit shapes apart.
const SHAPES: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_first\", name: \"First\", transform: { position: [0.0, 0.0, 0.0] }, Look: { shape: \"cuboid\" } },
    { id: \"ent_second\", name: \"Second\", transform: { position: [9.0, 2.0, 4.0] }, Look: { shape: \"sphere\" } },
  ],
}
";

fn rig(test: &str) -> Rig {
    Rig::with(test, SHAPES, (1280, 720), Lang::En, ThemeChoice::Dark)
}

fn tool(r: &Rig) -> Tool {
    r.studio().shared().view.gizmo().tool
}

fn camera(r: &Rig) -> ViewportCamera {
    *r.studio().shared().view.camera()
}

/// A letter as the platform sends it: the key, then the text it types.
fn press(r: &mut Rig, c: char) {
    r.events(&[
        key(PKey::Char(c), true),
        PlatformEvent::Text(c.to_lowercase().to_string()),
        key(PKey::Char(c), false),
    ]);
}

/// `W`, `E`, `R`, `Q` pick their tools and `T` switches the axes.
#[track_caller]
fn tools_work(r: &mut Rig, after: &str) {
    for (c, want) in [
        ('E', Tool::Rotate),
        ('R', Tool::Scale),
        ('Q', Tool::Select),
        ('W', Tool::Move),
    ] {
        press(r, c);
        assert_eq!(tool(r), want, "{c} {after}");
    }
    let before = r.studio().shared().view.gizmo().space;
    press(r, 'T');
    assert_ne!(r.studio().shared().view.gizmo().space, before, "T {after}");
    press(r, 'T');
}

fn focused(r: &Rig) -> Option<WidgetKey> {
    r.s.host().router().focused()
}

fn local(r: &Rig, path: &[&str]) -> UiNode {
    let mut full = vec!["studio"];
    full.extend_from_slice(path);
    r.s.node(&full).unwrap_or_else(|| panic!("no {path:?}"))
}

fn shown(r: &Rig, node: UiNode) -> bool {
    r.tree().is_visible(node) == Some(true)
}

fn move_to(r: &Rig, node: UiNode) -> PlatformEvent {
    let (x, y) = r.centre(node);
    PlatformEvent::MouseMove {
        x: f64::from(x),
        y: f64::from(y),
    }
}

fn button(button: MouseButton, pressed: bool) -> PlatformEvent {
    PlatformEvent::MouseButton {
        button,
        state: if pressed {
            ButtonState::Pressed
        } else {
            ButtonState::Released
        },
    }
}

/// A click of the right button on the row of `id`.
fn row_menu(r: &mut Rig, id: &str) {
    let ev = [
        move_to(r, r.row(id)),
        button(MouseButton::Right, true),
        button(MouseButton::Right, false),
    ];
    r.events(&ev);
}

/// A press and a release in the frame the pointer arrives at `node`.
fn click_at_once(r: &mut Rig, node: UiNode) {
    let ev = [
        move_to(r, node),
        button(MouseButton::Left, true),
        button(MouseButton::Left, false),
    ];
    r.events(&ev);
}

#[test]
fn tool_keys_work_without_the_focus_in_the_picture() {
    let mut r = rig("keys-tools");
    tools_work(&mut r, "at the start");
    r.click_row("ent_second", &[]);
    tools_work(&mut r, "after a row");
    let n = r.toolbar_node("rotate").expect("the rotate button");
    r.click_node(n, &[]);
    tools_work(&mut r, "after a tool button");
    let file = local(&r, &["header", "menubar", "file"]);
    r.click_node(file, &[]);
    r.key(PKey::Escape, &[]);
    tools_work(&mut r, "after a menu");
    for panel in [inspector::ID, crate::panels::console::ID] {
        let n = r.panel(panel).unwrap();
        let rect = r.tree().layout_abs_rect(n).unwrap();
        r.events(&[
            PlatformEvent::MouseMove {
                x: f64::from(rect.x + rect.w / 2.0),
                y: f64::from(rect.y + rect.h - 4.0),
            },
            button(MouseButton::Left, true),
            button(MouseButton::Left, false),
        ]);
        tools_work(&mut r, panel);
    }
    // With the right button down in the view the same keys fly and pick no tool.
    press(&mut r, 'R');
    let content = r.panel(ID).unwrap();
    let view = view_node(r.tree(), content).unwrap();
    let ev = [move_to(&r, view), button(MouseButton::Right, true)];
    r.events(&ev);
    for c in ['W', 'A', 'S', 'D', 'E', 'Q'] {
        let before = camera(&r).target;
        press(&mut r, c);
        assert_ne!(camera(&r).target, before, "{c} flies");
        assert_eq!(tool(&r), Tool::Scale, "{c} picks no tool");
    }
    r.events(&[button(MouseButton::Right, false)]);
}

#[test]
fn tool_keys_do_not_fire_in_a_text_field_or_a_running_game() {
    let mut r = rig("keys-text");
    r.click_row("ent_second", &[]);
    press(&mut r, 'W');
    let start = (
        tool(&r),
        r.studio().shared().view.gizmo().space,
        camera(&r).target,
    );
    let quiet = |r: &mut Rig, what: &str| {
        for c in ['Q', 'E', 'R', 'T', 'F'] {
            press(r, c);
            let now = (
                tool(r),
                r.studio().shared().view.gizmo().space,
                camera(r).target,
            );
            assert_eq!(now, start, "{c} in {what}");
        }
    };
    let h = r.panel(hierarchy::ID).unwrap();
    let field = [hierarchy::filter::BAR, hierarchy::FILTER];
    let filter = r.under(h, &field).unwrap();
    r.click_node(filter, &[]);
    quiet(&mut r, "the filter");
    assert_eq!(
        r.studio()
            .fields_text_for_tests(r.tree(), filter)
            .as_deref(),
        Some("qertf"),
        "the letters are the field's"
    );
    r.key(PKey::Char('A'), &[CTRL]);
    r.key(PKey::Backspace, &[]);
    r.click_row("ent_second", &[]);
    r.key(PKey::F(2), &[]);
    quiet(&mut r, "a rename");
    r.key(PKey::Escape, &[]);
    r.key(PKey::Char('K'), &[CTRL]);
    quiet(&mut r, "the palette");
    r.key(PKey::Escape, &[]);
    r.key(PKey::Char('O'), &[CTRL]);
    quiet(&mut r, "the project field");
    r.key(PKey::Escape, &[]);
    row_menu(&mut r, "ent_second");
    quiet(&mut r, "a menu");
    // A press on a part of the menu that takes no focus leaves its letters to the menu.
    let menu = r.under(h, &[hierarchy::MENU]).unwrap();
    let rect = r.tree().layout_abs_rect(menu).unwrap();
    r.events(&[
        PlatformEvent::MouseMove {
            x: f64::from(rect.x + 1.0),
            y: f64::from(rect.y + 1.0),
        },
        button(MouseButton::Left, true),
        button(MouseButton::Left, false),
    ]);
    assert!(shown(&r, menu));
    quiet(&mut r, "a menu with nothing of it focused");
    r.key(PKey::Escape, &[]);
    assert!(!shown(&r, menu));

    // A game that has the input.
    let mut r = rig("keys-game");
    press(&mut r, 'W');
    let target = camera(&r).target;
    let fake = FakeState::default();
    r.s.app_mut()
        .set_launcher(Box::new(FakeLauncher(fake.clone())));
    r.key(PKey::F(5), &[]);
    fake.borrow_mut()
        .pending
        .push("atlas run: started fixture scene scenes/main.atl entities 2".into());
    r.settle();
    assert_eq!(r.studio().shared().play.state(), PlayState::Running);
    let (w, h) = *fake.borrow().sizes.last().unwrap();
    fake.borrow_mut().frames.push(Frame {
        width: w,
        height: h,
        tick: 1,
        pixels: vec![9; usize::try_from(w * h * 4).unwrap()],
        pointer: false,
    });
    r.settle();
    let rect = r.studio().game_rect(r.tree()).unwrap();
    r.events(&[
        PlatformEvent::MouseMove {
            x: f64::from(rect.x + rect.w / 2),
            y: f64::from(rect.y + rect.h / 2),
        },
        button(MouseButton::Left, true),
        button(MouseButton::Left, false),
    ]);
    assert!(r.studio().game_has_input());
    fake.borrow_mut().inputs.clear();
    for c in ['Q', 'E', 'R', 'F'] {
        press(&mut r, c);
        assert_eq!(tool(&r), Tool::Move, "{c} in the game");
        assert_eq!(camera(&r).target, target, "{c} in the game");
    }
    assert!(fake.borrow().inputs.len() >= 8, "the keys are the game's");
    // Given back, the key is a tool's again although the Game panel is the focused one.
    r.key(PKey::F(1), &[SHIFT]);
    press(&mut r, 'E');
    assert_eq!(tool(&r), Tool::Rotate);
}

#[test]
fn frame_is_a_command_and_frames_the_selection() {
    let mut r = rig("keys-frame");
    let start = camera(&r);
    let centre = |r: &Rig| r.studio().shared().view.selected_bounds().unwrap().center();
    // The key, with the focus in the hierarchy.
    r.click_row("ent_second", &[]);
    press(&mut r, 'F');
    let second = centre(&r);
    assert_eq!(camera(&r).target, second);
    assert!((camera(&r).distance - start.distance).abs() > 1e-6);
    // The View menu.
    r.click_row("ent_first", &[]);
    let view = local(&r, &["header", "menubar", "view"]);
    r.click_node(view, &[]);
    let item = local(&r, &["header", "menubar", "view_menu", "viewport_frame"]);
    let shortcut = r.under(item, &["shortcut"]).expect("its key is shown");
    assert_eq!(r.tree().text(shortcut), Some("F"));
    let ev = move_to(&r, item);
    r.events(&[ev]);
    r.click_node(item, &[]);
    assert_eq!(camera(&r).target, centre(&r));
    // The palette, by its title.
    r.click_row("ent_second", &[]);
    r.key(PKey::Char('K'), &[CTRL]);
    r.type_text("frame");
    assert_eq!(
        r.studio().palette_results().first().map(String::as_str),
        Some(FRAME)
    );
    r.key(PKey::Enter, &[]);
    assert_eq!(camera(&r).target, second);
    // With nothing selected it frames the whole scene.
    r.s.app_mut().shared_mut().selection.clear();
    r.settle();
    press(&mut r, 'F');
    let all = r.studio().shared().view.bounds().unwrap().center();
    assert_eq!(camera(&r).target, all);
}

#[test]
fn focus_returns_after_a_rename_and_the_palette() {
    let mut r = Rig::new("keys-focus");
    let arrows = |r: &mut Rig, what: &str| {
        r.s.app_mut().shared_mut().selection.set("ent_alpha");
        r.settle();
        r.key(PKey::Down, &[]);
        assert_eq!(r.selected(), ["ent_bravo"], "{what}: the arrows still step");
    };
    r.click_row("ent_alpha", &[]);
    let list = focused(&r).expect("the list has the focus");
    for end in [PKey::Enter, PKey::Escape] {
        r.key(PKey::F(2), &[]);
        assert_ne!(focused(&r), Some(list), "the field has it");
        r.type_text("x");
        r.key(end, &[]);
        assert_eq!(focused(&r), Some(list), "a rename ended by {end:?}");
        arrows(&mut r, "a rename");
    }
    r.key(PKey::Char('K'), &[CTRL]);
    r.key(PKey::Escape, &[]);
    assert_eq!(focused(&r), Some(list), "the palette closed");
    r.key(PKey::Char('K'), &[CTRL]);
    r.type_text("toggle snap");
    r.key(PKey::Enter, &[]);
    assert!(!r.studio().palette_open());
    assert_eq!(focused(&r), Some(list), "the palette ran a command");
    arrows(&mut r, "the palette");
    // The search field of the toolbar opens the palette too.
    let search = r.toolbar_node(crate::chrome::SEARCH).unwrap();
    r.click_node(search, &[]);
    r.key(PKey::Escape, &[]);
    assert_eq!(focused(&r), Some(list), "the palette of the toolbar");
    // A menu of the bar, opened with the pointer and closed in each way.
    let file = local(&r, &["header", "menubar", "file"]);
    r.click_node(file, &[]);
    r.key(PKey::Escape, &[]);
    assert_eq!(focused(&r), Some(list), "Escape closed the menu");
    r.click_node(file, &[]);
    r.click_node(file, &[]);
    assert_eq!(focused(&r), Some(list), "its title closed the menu");
    let edit = local(&r, &["header", "menubar", "edit"]);
    r.click_node(edit, &[]);
    let undo = local(&r, &["header", "menubar", "edit_menu", "studio_undo"]);
    r.click_node(undo, &[]);
    assert_eq!(focused(&r), Some(list), "a choice closed the menu");
    // The menu of a panel's header.
    let slot = r.slot(hierarchy::ID).unwrap();
    let more = r.under(slot, &["header", "more"]).unwrap();
    r.click_node(more, &[]);
    assert_ne!(focused(&r), Some(list), "the panel's menu is open");
    r.key(PKey::Escape, &[]);
    assert_eq!(focused(&r), Some(list), "the panel's menu closed");
    arrows(&mut r, "a menu");

    // With nothing focused before, no other control takes it after.
    let mut r = Rig::new("keys-focus-none");
    assert_eq!(focused(&r), None);
    r.key(PKey::Char('K'), &[CTRL]);
    r.key(PKey::Escape, &[]);
    assert_eq!(focused(&r), None, "after the palette");
    r.s.app_mut().shared_mut().selection.set("ent_alpha");
    r.settle();
    r.key(PKey::F(2), &[]);
    assert!(focused(&r).is_some(), "the rename field");
    r.key(PKey::Escape, &[]);
    // A field that goes with nothing before it leaves the focus in the list of the hierarchy.
    let h = r.panel(hierarchy::ID).unwrap();
    let list = r.under(h, &[hierarchy::LIST]).unwrap();
    assert_eq!(focused(&r), r.tree().key(list), "after a rename");
}

#[test]
fn enter_adds_the_only_component() {
    let mut r = Rig::new("keys-add");
    let open = |r: &mut Rig| {
        let i = r.panel(inspector::ID).unwrap();
        let add = r.under(i, &[inspector::GRID, "r:add", "add"]).unwrap();
        r.click_node(add, &[]);
        let menu = r.under(i, &[inspector::ADD_MENU]).unwrap();
        assert!(shown(r, menu));
        menu
    };
    r.click_row("ent_gamma", &[]);
    let start = r.scene_text();
    let menu = open(&mut r);
    r.type_text("a");
    r.key(PKey::Enter, &[]);
    assert_eq!(r.scene_text(), start, "several matches");
    assert!(shown(&r, menu));
    r.type_text("qzx");
    r.key(PKey::Enter, &[]);
    assert_eq!(r.scene_text(), start, "no match");
    r.key(PKey::Escape, &[]);
    r.key(PKey::Escape, &[]);
    // One match: added once, the menu closes.
    let menu = open(&mut r);
    r.type_text("health");
    r.key(PKey::Enter, &[]);
    assert!(r.scene_text().contains("Health"), "{}", r.scene_text());
    assert!(!shown(&r, menu), "the menu closes");
    r.settle();
    r.key(PKey::Char('Z'), &[CTRL]);
    assert_eq!(r.scene_text(), start, "one undo step, added once");
    // Closing the menu without Enter adds nothing.
    open(&mut r);
    r.type_text("health");
    r.key(PKey::Escape, &[]);
    r.key(PKey::Escape, &[]);
    r.settle();
    assert_eq!(r.scene_text(), start, "Escape adds nothing");
    // Several entities: one step for all of them.
    r.click_row("ent_gamma", &[]);
    r.click_row("ent_bravo", &[CTRL]);
    open(&mut r);
    r.type_text("health");
    r.key(PKey::Enter, &[]);
    let added = r.scene_text();
    assert_eq!(
        added.matches("Health").count(),
        start.matches("Health").count() + 2,
        "{added}"
    );
    let said = &r.studio().shared().diagnostics;
    assert!(said.is_empty(), "added once: {said:?}");
    r.key(PKey::Char('Z'), &[CTRL]);
    assert_eq!(r.scene_text(), start, "one step");
}

#[test]
fn a_submenu_takes_the_click() {
    // Run > Time Scale, over the panels.
    let mut r = Rig::new("keys-submenu");
    r.click_row("ent_gamma", &[]);
    let run = local(&r, &["header", "menubar", "run"]);
    r.click_node(run, &[]);
    let scale = local(&r, &["header", "menubar", "run_menu", "scale"]);
    click_at_once(&mut r, scale);
    let sub = local(&r, &["header", "menubar", "run_menu", "scale_menu"]);
    assert!(shown(&r, sub));
    let quarter = local(
        &r,
        &["header", "menubar", "run_menu", "scale_menu", "scale_25"],
    );
    let ev = move_to(&r, quarter);
    r.events(&[ev]);
    r.click_node(quarter, &[]);
    assert_eq!(r.studio().shared().play.scale(), 25);
    assert_eq!(r.selected(), ["ent_gamma"], "nothing behind it was clicked");
    assert!(!shown(&r, sub), "the choice closed the menus");

    // File > Versions: the first click arms the restore.
    r.key(PKey::Char('S'), &[CTRL, SHIFT]);
    r.settle();
    let file = local(&r, &["header", "menubar", "file"]);
    r.click_node(file, &[]);
    let versions = local(&r, &["header", "menubar", "file_menu", "versions"]);
    r.click_node(versions, &[]);
    let v0 = local(
        &r,
        &["header", "menubar", "file_menu", "versions_menu", "v0"],
    );
    click_at_once(&mut r, v0);
    assert!(
        r.studio().shared().armed_restore.is_some(),
        "File > Versions"
    );
    assert_eq!(r.selected(), ["ent_gamma"]);

    // The Add submenu of a row's menu, which leaves its panel.
    let mut r = Rig::new("keys-submenu-add");
    let before = r.entity_count();
    row_menu(&mut r, "ent_gamma");
    let h = r.panel(hierarchy::ID).unwrap();
    let add = r.under(h, &[hierarchy::MENU, "add"]).expect("Add");
    r.click_node(add, &[]);
    let cube = r
        .under(h, &[hierarchy::MENU, "add_menu", "hierarchy_add_cube"])
        .expect("Cube");
    let panel = r.tree().layout_abs_rect(h).expect("laid out");
    assert!(
        r.centre(cube).0 > panel.x + panel.w,
        "the submenu is outside its panel"
    );
    click_at_once(&mut r, cube);
    assert_eq!(r.entity_count(), before + 1);

    // The keyboard: Right opens it, Down steps, Enter chooses.
    row_menu(&mut r, "ent_gamma");
    let add = r.under(h, &[hierarchy::MENU, "add"]).unwrap();
    let add = r.tree().key(add);
    for _ in 0..24 {
        if focused(&r) == add {
            break;
        }
        r.key(PKey::Down, &[]);
    }
    assert_eq!(focused(&r), add, "the arrows reach the submenu's item");
    r.key(PKey::Right, &[]);
    r.key(PKey::Left, &[]);
    assert_eq!(focused(&r), add, "Left goes back to it");
    r.key(PKey::Right, &[]);
    r.key(PKey::Down, &[]);
    r.key(PKey::Enter, &[]);
    assert_eq!(r.entity_count(), before + 2, "the second of Add");
    assert!(r.names().contains(&"Sphere".to_owned()), "{:?}", r.names());
}

#[test]
fn a_just_opened_menu_takes_a_press() {
    let mut r = Rig::new("keys-press");
    let before = r.entity_count();
    // The menu of a row: the first move the pointer makes ends on an item, and it presses there.
    row_menu(&mut r, "ent_gamma");
    let h = r.panel(hierarchy::ID).unwrap();
    let create = r.under(h, &[hierarchy::MENU, "create"]).unwrap();
    click_at_once(&mut r, create);
    assert_eq!(r.entity_count(), before + 1, "the row's menu");
    // A menu of the bar.
    let edit = local(&r, &["header", "menubar", "edit"]);
    r.click_node(edit, &[]);
    let item = local(&r, &["header", "menubar", "edit_menu", "hierarchy_create"]);
    click_at_once(&mut r, item);
    assert_eq!(r.entity_count(), before + 2, "the Edit menu");
    // The Add menu of the toolbar.
    let title = r.toolbar_node("new").unwrap();
    r.click_node(title, &[]);
    let cube = r.toolbar_node("hierarchy_add_cube").unwrap();
    let at = move_to(&r, cube);
    click_at_once(&mut r, cube);
    assert_eq!(r.entity_count(), before + 3, "the Add menu");
    // The press in the very frame that opened the menu: a slow frame holds both.
    let title = r.toolbar_node("new").unwrap();
    let opening = [
        move_to(&r, title),
        button(MouseButton::Left, true),
        button(MouseButton::Left, false),
        at,
        button(MouseButton::Left, true),
        button(MouseButton::Left, false),
    ];
    r.events(&opening);
    assert_eq!(r.entity_count(), before + 4, "in the frame that opens it");

    // An item of a menu that is longer than the panel it opened in.
    let mut r = Rig::with(
        "keys-press-low",
        crate::studio_support::SCENE,
        (1280, 360),
        Lang::En,
        ThemeChoice::Dark,
    );
    row_menu(&mut r, "ent_world");
    let h = r.panel(hierarchy::ID).unwrap();
    let panel = r.tree().layout_abs_rect(h).unwrap();
    let create = r.under(h, &[hierarchy::MENU, "create"]).unwrap();
    let y = r.centre(create).1;
    assert!(
        y < panel.y || y > panel.y + panel.h,
        "an item outside its panel: {y} {panel:?}"
    );
    click_at_once(&mut r, create);
    assert_eq!(r.entity_count(), 5);
}

#[test]
fn close_project_key_has_no_conflict() {
    use atlas_ui::commands::{CommandCatalog, Sequence};
    // Every command of the Studio and of the open project, by its registered key.
    let r = Rig::new("keys-close-project");
    let catalog = r.studio().catalog_for_tests();
    let key = |id: &str| {
        let text = catalog.info(id).and_then(|i| i.shortcut.clone())?;
        Sequence::parse(&text).ok()
    };
    let want = Sequence::parse("Ctrl+Shift+Q").ok();
    let holders: Vec<&str> = catalog.ids().filter(|id| key(id) == want).collect();
    assert_eq!(holders, ["studio.project.close"]);
    assert_eq!(
        key("studio.quit"),
        Sequence::parse("Ctrl+Q").ok(),
        "Quit keeps its key"
    );
}
