//! The panels are the person's (CU-1, CU-6): a panel moves by its grip or its tab with a preview
//! of where it lands, closes and comes back where it was, fills the dock and gives it back, and
//! the layouts switch, are saved and fall back. Everything goes through the window's events, the
//! pointer and the keys, the path a person uses.

use atlas_platform::{ButtonState, Key as PKey, MouseButton, PlatformEvent};
use atlas_ui::layout::Rect;
use atlas_ui::{LocalKey, UiNode};

use crate::panels::{console, files, hierarchy, inspector};
use crate::session::ThemeChoice;
use crate::shell::LAYOUT_FILE;
use crate::strings::Lang;
use crate::studio_support::{key, Rig, CTRL, FRAME, SHIFT};
use crate::viewport::panel as viewport;

pub(crate) fn to(x: f32, y: f32) -> PlatformEvent {
    PlatformEvent::MouseMove {
        x: f64::from(x),
        y: f64::from(y),
    }
}

pub(crate) fn left(state: ButtonState) -> PlatformEvent {
    PlatformEvent::MouseButton {
        button: MouseButton::Left,
        state,
    }
}

pub(crate) fn rect(r: &Rig, node: UiNode) -> Rect {
    r.tree().layout_abs_rect(node).expect("laid out")
}

/// The card (the stack) that shows panel `id`.
pub(crate) fn card(r: &Rig, id: &str) -> Rect {
    let slot = r.slot(id).unwrap_or_else(|| panic!("no panel {id}"));
    rect(r, r.tree().parent(slot).unwrap())
}

pub(crate) fn near(a: f32, b: f32) -> bool {
    (a - b).abs() <= 1.5
}

pub(crate) fn child(r: &Rig, node: UiNode, name: &str) -> Option<UiNode> {
    r.tree()
        .children(node)
        .find(|c| r.tree().local_key(*c) == Some(LocalKey::named(name)))
}

/// A part of the header of panel `id`: its grip, a tab, a button.
pub(crate) fn part(r: &Rig, id: &str, name: &str) -> UiNode {
    let header = r.under(r.slot(id).unwrap(), &["header"]).unwrap();
    child(r, header, name).unwrap_or_else(|| panic!("no {name} in the header of {id}"))
}

pub(crate) fn grip(r: &Rig, id: &str) -> (f32, f32) {
    r.centre(part(r, id, "grip"))
}

fn tab(r: &Rig, of: &str, id: &str) -> (f32, f32) {
    r.centre(part(r, of, &format!("tab:{id}")))
}

/// Presses at `from` and moves to `at`, a frame per step, with the button still down.
pub(crate) fn drag_to(r: &mut Rig, from: (f32, f32), at: (f32, f32)) {
    r.s.frame(&[to(from.0, from.1), left(ButtonState::Pressed)], FRAME);
    let half = (f32::midpoint(from.0, at.0), f32::midpoint(from.1, at.1));
    r.s.frame(&[to(half.0, half.1)], FRAME);
    r.s.frame(&[to(at.0, at.1)], FRAME);
    r.s.frame(&[], FRAME);
}

pub(crate) fn release(r: &mut Rig) {
    r.s.frame(&[left(ButtonState::Released)], FRAME);
    r.settle();
}

pub(crate) fn drag(r: &mut Rig, from: (f32, f32), at: (f32, f32)) {
    drag_to(r, from, at);
    release(r);
}

/// The shown preview of a drop.
fn preview(r: &Rig) -> Option<Rect> {
    let node = r.s.node(&["studio", "dockdrop"])?;
    (r.tree().is_visible(node) == Some(true)).then(|| rect(r, node))
}

pub(crate) fn at(c: Rect, fx: f32, fy: f32) -> (f32, f32) {
    (c.x + c.w * fx, c.y + c.h * fy)
}

pub(crate) fn text(r: &Rig) -> String {
    r.studio().panels().layout_text()
}

/// The panels whose header shows in the stack of `id`, by their tabs.
pub(crate) fn tabs(r: &Rig, id: &str) -> Vec<&'static str> {
    let header = r.under(r.slot(id).unwrap(), &["header"]).unwrap();
    let ids = r.studio().panels().ids();
    r.tree()
        .children(header)
        .filter_map(|c| {
            let local = r.tree().local_key(c);
            ids.iter()
                .copied()
                .find(|id| local == Some(LocalKey::named(&format!("tab:{id}"))))
        })
        .collect()
}

#[test]
#[expect(
    clippy::many_single_char_names,
    reason = "one letter per panel keeps the geometry readable"
)]
fn panel_drop_on_an_edge_splits_and_in_the_centre_tabs() {
    let mut r = Rig::new("dock-edge");
    let view = card(&r, viewport::ID);
    // The console by its grip to the right half of the viewport: the preview is that half.
    let from = grip(&r, console::ID);
    drag_to(&mut r, from, at(view, 0.9, 0.5));
    let drop = preview(&r).expect("a preview of the drop");
    assert!(
        near(drop.x + drop.w, view.x + view.w) && near(drop.h, view.h),
        "{drop:?} in {view:?}"
    );
    assert!((drop.w / view.w - 0.5).abs() < 0.02, "half: {drop:?}");
    release(&mut r);
    assert!(preview(&r).is_none(), "the preview goes with the drop");
    let (v, c) = (card(&r, viewport::ID), card(&r, console::ID));
    assert!(near(v.y, c.y) && near(v.h, c.h), "side by side {v:?} {c:?}");
    assert!(c.x > v.x + v.w, "{v:?} {c:?}");
    // The space the console had is the viewport's: an empty pane closes.
    assert!(v.h > view.h + 100.0, "{view:?} -> {v:?}");
    // The layout is the person's: it is saved with the drop.
    let saved = std::fs::read_to_string(r.dir.path().join(LAYOUT_FILE)).expect("saved");
    assert_eq!(saved, text(&r));
    // The hierarchy by its tab to the middle of the inspector: a tab of it, in front.
    let (from, over) = (
        tab(&r, hierarchy::ID, hierarchy::ID),
        at(card(&r, inspector::ID), 0.5, 0.5),
    );
    drag_to(&mut r, from, over);
    let drop = preview(&r).expect("a preview");
    let i = card(&r, inspector::ID);
    assert!(near(drop.x, i.x) && near(drop.w, i.w), "{drop:?} {i:?}");
    release(&mut r);
    assert_eq!(tabs(&r, hierarchy::ID), [inspector::ID, hierarchy::ID]);
    assert!(rect(&r, r.slot(hierarchy::ID).unwrap()).w > 100.0);
    // Between the tabs: before the inspector's.
    let first = rect(
        &r,
        part(&r, hierarchy::ID, &format!("tab:{}", inspector::ID)),
    );
    let from = tab(&r, hierarchy::ID, hierarchy::ID);
    drag(&mut r, from, (first.x + 2.0, first.y + first.h / 2.0));
    assert_eq!(tabs(&r, hierarchy::ID), [hierarchy::ID, inspector::ID]);
    // The view moves too, and above another panel.
    let (from, over) = (
        grip(&r, viewport::ID),
        at(card(&r, files::ID), 0.5, 0.05 + 0.15),
    );
    drag(&mut r, from, over);
    let (v, f) = (card(&r, viewport::ID), card(&r, files::ID));
    assert!(near(v.x, f.x) && v.y < f.y, "above Files: {v:?} {f:?}");
    r.studio().panels().dock().validate().unwrap();
}

#[test]
fn a_drop_at_the_window_edge_takes_the_whole_side() {
    let mut r = Rig::new("dock-window");
    let body = rect(&r, r.s.node(&["studio", crate::chrome::BODY]).unwrap());
    let from = grip(&r, console::ID);
    drag_to(&mut r, from, (body.x + 3.0, body.y + body.h / 2.0));
    let drop = preview(&r).expect("a preview");
    assert!(near(drop.x, 6.0) && near(drop.h, body.h - 12.0), "{drop:?}");
    release(&mut r);
    let c = card(&r, console::ID);
    assert!(near(c.x, 6.0) && near(c.h, body.h - 12.0), "{c:?}");
    assert!(near(c.w, drop.w), "as shown: {drop:?} {c:?}");
    let from = grip(&r, inspector::ID);
    drag(&mut r, from, (body.x + body.w / 2.0, body.y + body.h - 3.0));
    let i = card(&r, inspector::ID);
    assert!(near(i.w, body.w - 12.0), "the whole bottom: {i:?}");
    assert!(near(i.y + i.h, body.y + body.h - 6.0), "{i:?}");
}

#[test]
fn escape_cancels_a_panel_drag() {
    let mut r = Rig::new("dock-escape");
    let before = text(&r);
    let (from, over) = (grip(&r, console::ID), at(card(&r, inspector::ID), 0.5, 0.5));
    drag_to(&mut r, from, over);
    assert!(preview(&r).is_some());
    r.key(PKey::Escape, &[]);
    assert!(preview(&r).is_none(), "Escape takes the preview away");
    release(&mut r);
    assert_eq!(text(&r), before);
    assert!(!r.dir.path().join(LAYOUT_FILE).exists(), "nothing to save");
    // A drop on itself and a press without a move change nothing either.
    let (from, over) = (grip(&r, console::ID), at(card(&r, console::ID), 0.5, 0.5));
    drag_to(&mut r, from, over);
    assert!(preview(&r).is_none(), "no drop on itself");
    release(&mut r);
    let (x, y) = grip(&r, console::ID);
    r.events(&[to(x, y), left(ButtonState::Pressed)]);
    r.events(&[left(ButtonState::Released)]);
    assert_eq!(text(&r), before);
}

/// A scene of many entities, so the hierarchy scrolls.
fn long_scene() -> String {
    use std::fmt::Write as _;
    let mut s = String::from("//! atlas scene 1\n{\n  entities: [\n");
    for i in 0..80 {
        let _ = writeln!(s, "    {{ id: \"ent_row{i:03}\", name: \"Row {i}\" }},");
    }
    s.push_str("  ],\n}\n");
    s
}

#[test]
fn a_moved_panel_keeps_its_state() {
    let scene = long_scene();
    let mut r = Rig::with(
        "dock-state",
        &scene,
        (1280, 720),
        Lang::En,
        ThemeChoice::Dark,
    );
    let list = |r: &Rig| {
        let panel = r.panel(hierarchy::ID).unwrap();
        r.under(panel, &["list"]).unwrap()
    };
    r.click_row("ent_row003", &[]);
    let (x, y) = r.centre(list(&r));
    r.s.run_script(&format!("move {x} {y}; wheel 0 300; wheel 0 300"))
        .unwrap();
    r.settle();
    let scrolled = r.tree().scroll_offset(list(&r)).unwrap();
    assert!(scrolled[1] > 100.0, "{scrolled:?}");
    let key = r.tree().key(list(&r));
    let (from, over) = (
        grip(&r, hierarchy::ID),
        at(card(&r, viewport::ID), 0.1, 0.5),
    );
    drag(&mut r, from, over);
    assert!(card(&r, hierarchy::ID).x > 250.0, "it moved");
    assert_eq!(
        r.tree().scroll_offset(list(&r)),
        Some(scrolled),
        "the scroll"
    );
    assert_eq!(r.selected(), ["ent_row003"], "the selection");
    assert_eq!(r.tree().key(list(&r)), key, "the same nodes");
    // Text being typed: the panel moves under the caret, the text and the focus stay.
    let head = r.panel(inspector::ID).unwrap();
    let name = r
        .under(head, &[inspector::HEAD, inspector::NAME_ROW])
        .unwrap();
    r.click_node(name, &[]);
    r.key(PKey::Char('A'), &[CTRL]);
    r.type_text("Half typed");
    let focus = r.s.host().router().focused();
    let (from, over) = (grip(&r, inspector::ID), at(card(&r, console::ID), 0.5, 0.5));
    drag(&mut r, from, over);
    assert_eq!(tabs(&r, inspector::ID), [console::ID, inspector::ID]);
    assert_eq!(r.s.host().router().focused(), focus, "the focus stays");
    assert_eq!(
        r.entity_name("ent_row003").as_deref(),
        Some("Row 3"),
        "the move commits nothing"
    );
    r.type_text(" name");
    r.key(PKey::Enter, &[]);
    assert_eq!(
        r.entity_name("ent_row003").as_deref(),
        Some("Half typed name")
    );
}

pub(crate) fn run(r: &mut Rig, id: &str, args: &[(&str, &str)]) {
    let fields: Vec<(&str, atlas_reflect::Value)> = args
        .iter()
        .map(|(k, v)| (*k, crate::project::text(v)))
        .collect();
    r.s.app_mut()
        .shared_mut()
        .run(id, crate::project::obj(&fields))
        .unwrap();
    // A queued Studio command runs with the next input the shell handles.
    r.events(&[to(640.0, 70.0)]);
    r.settle();
}

/// Clicks the items of the View menu down to the last name.
pub(crate) fn view_menu(r: &mut Rig, path: &[&str]) {
    let bar = ["studio", "header", "menubar"];
    let title = r.s.node(&[bar[0], bar[1], bar[2], "view"]).unwrap();
    r.click_node(title, &[]);
    let mut at = vec![bar[0], bar[1], bar[2], "view_menu"];
    for (i, name) in path.iter().enumerate() {
        let menu = r.s.node(&at).unwrap();
        let item = child(r, menu, name).unwrap_or_else(|| panic!("no {name} in {at:?}"));
        r.click_node(item, &[]);
        if i + 1 < path.len() {
            let sub: &'static str = match *name {
                "panels" => "panels_menu",
                _ => "layouts_menu",
            };
            at.push(sub);
        }
    }
    r.settle();
}

#[test]
fn a_closed_panel_returns_where_it_was() {
    let mut r = Rig::new("dock-return");
    let before = text(&r);
    let was = card(&r, console::ID);
    // Closed from its own menu, opened again from View > Panels (with its tick).
    r.click_node(part(&r, console::ID, "more"), &[]);
    let close = r.s.node(&["studio", "panelmenu", "close"]).unwrap();
    r.click_node(close, &[]);
    r.settle();
    assert!(!r.studio().panels().is_open(console::ID));
    assert!(
        card(&r, viewport::ID).h > was.h + 200.0,
        "its pane closed with it"
    );
    view_menu(&mut r, &["panels", "atlas_console"]);
    assert!(r.studio().panels().is_open(console::ID));
    assert_eq!(text(&r), before);
    let back = card(&r, console::ID);
    assert!(
        near(back.h, was.h) && near(back.y, was.y),
        "{was:?} {back:?}"
    );
    // A tab comes back as the tab it was, after the rest moved and after a save and an open.
    let (from, over) = (grip(&r, files::ID), at(card(&r, inspector::ID), 0.5, 0.5));
    drag(&mut r, from, over);
    assert_eq!(tabs(&r, files::ID), [inspector::ID, files::ID]);
    run(&mut r, "studio.panel.toggle.files", &[]);
    assert!(!r.studio().panels().is_open(files::ID));
    let dir = r.dir.path().to_path_buf();
    r.s.app_mut().close_project();
    r.s.app_mut().open(&dir).unwrap();
    r.settle();
    assert!(
        !r.studio().panels().is_open(files::ID),
        "closed stays closed"
    );
    // From the palette.
    r.key(PKey::Char('K'), &[CTRL]);
    r.type_text("files");
    let found = r.studio().palette_results().to_vec();
    assert!(
        found.iter().any(|id| id == "studio.panel.toggle.files"),
        "{found:?}"
    );
    r.key(PKey::Escape, &[]);
    run(&mut r, "studio.panel.toggle.files", &[]);
    assert_eq!(tabs(&r, files::ID), [inspector::ID, files::ID]);
    // Middle click closes a tab.
    let (x, y) = tab(&r, files::ID, files::ID);
    let middle = |state| PlatformEvent::MouseButton {
        button: MouseButton::Middle,
        state,
    };
    r.events(&[to(x, y), middle(ButtonState::Pressed)]);
    r.events(&[middle(ButtonState::Released)]);
    r.settle();
    assert!(!r.studio().panels().is_open(files::ID));
}

#[test]
fn closing_every_panel_leaves_a_way_back() {
    let mut r = Rig::new("dock-empty");
    for id in r.studio().panels().ids() {
        if r.studio().panels().is_open(id) {
            run(&mut r, "studio.panel.toggle", &[("panel", id)]);
        }
    }
    assert!(r.studio().panels().dock().panels().is_empty());
    let button =
        r.s.node(&["studio", crate::chrome::BODY, "reopen", "reset"])
            .expect("a button in the empty window");
    r.click_node(button, &[]);
    r.settle();
    assert_eq!(
        text(&r),
        crate::panel::PanelHost::new(crate::panels::builtin()).layout_text()
    );
    assert!(r.slot(viewport::ID).is_some());
    // Reset from the View menu after a change.
    let (from, over) = (grip(&r, console::ID), at(card(&r, inspector::ID), 0.5, 0.5));
    let before = text(&r);
    drag(&mut r, from, over);
    assert_ne!(text(&r), before);
    view_menu(&mut r, &["layouts", "studio_layout_reset"]);
    assert_eq!(text(&r), before);
}

#[test]
fn maximise_and_restore_a_panel() {
    let mut r = Rig::new("dock-max");
    let before = text(&r);
    let dock = rect(
        &r,
        r.s.node(&["studio", crate::chrome::BODY, crate::chrome::DOCK])
            .unwrap(),
    );
    let was = card(&r, console::ID);
    let twice = |r: &mut Rig, of: &str, id: &str| {
        let (x, y) = tab(r, of, id);
        r.events(&[to(x, y), left(ButtonState::Pressed)]);
        r.events(&[left(ButtonState::Released)]);
        r.events(&[left(ButtonState::Pressed)]);
        r.events(&[left(ButtonState::Released)]);
        r.settle();
    };
    twice(&mut r, console::ID, console::ID);
    let full = card(&r, console::ID);
    assert!(near(full.w, dock.w) && near(full.h, dock.h), "{full:?}");
    assert_eq!(
        r.studio().viewport_rect(r.tree()),
        None,
        "the view is hidden"
    );
    assert_eq!(text(&r), before, "the maximised state is not the layout");
    twice(&mut r, console::ID, console::ID);
    assert_eq!(card(&r, console::ID), was, "restored exactly");
    assert_eq!(text(&r), before);
    // The command maximises the focused panel; its key too; opening another panel restores.
    r.click_row("ent_gamma", &[]);
    r.key(PKey::Space, &[SHIFT]);
    r.settle();
    assert!(near(card(&r, hierarchy::ID).w, dock.w));
    r.key(PKey::Space, &[SHIFT]);
    r.settle();
    assert!(near(card(&r, hierarchy::ID).w, 270.0));
    run(&mut r, "studio.panel.maximise", &[("panel", inspector::ID)]);
    assert!(near(card(&r, inspector::ID).w, dock.w));
    run(&mut r, "studio.panel.toggle.console", &[]);
    run(&mut r, "studio.panel.toggle.console", &[]);
    assert!(
        near(card(&r, console::ID).w, was.w),
        "shown again, so restored"
    );
}

#[test]
fn panels_move_by_commands() {
    let mut r = Rig::new("dock-commands");
    // The palette's commands move the focused panel.
    r.click_row("ent_gamma", &[]);
    let whole = card(&r, inspector::ID).h;
    run(&mut r, "studio.panel.move.right", &[]);
    let h = card(&r, hierarchy::ID);
    assert!(h.x > card(&r, inspector::ID).x && near(h.h, whole), "{h:?}");
    run(&mut r, "studio.panel.move.down", &[]);
    assert!(card(&r, hierarchy::ID).w > 1200.0);
    run(&mut r, "studio.panel.move.up", &[]);
    assert!(card(&r, hierarchy::ID).y < card(&r, viewport::ID).y);
    run(&mut r, "studio.panel.move.left", &[]);
    assert!(near(card(&r, hierarchy::ID).x, 6.0));
    run(&mut r, "studio.panel.move.tab", &[]);
    assert!(tabs(&r, hierarchy::ID).len() > 1, "a tab of the next stack");
    r.studio().panels().dock().validate().unwrap();
    // Beside a panel by name; a target that does not exist is a coded line, nothing moves.
    run(
        &mut r,
        "studio.panel.move",
        &[
            ("panel", console::ID),
            ("to", "up"),
            ("target", inspector::ID),
        ],
    );
    let (c, i) = (card(&r, console::ID), card(&r, inspector::ID));
    assert!(near(c.x, i.x) && c.y < i.y, "{c:?} {i:?}");
    let before = text(&r);
    run(
        &mut r,
        "studio.panel.move",
        &[("panel", console::ID), ("to", "up"), ("target", "nobody")],
    );
    assert_eq!(text(&r), before);
    let last = r.studio().shared().diagnostics.last().unwrap();
    assert_eq!(last.code, "ATL-UI-0004");
    // The panel's menu moves it too.
    r.click_node(part(&r, console::ID, "more"), &[]);
    let menu = r.s.node(&["studio", "panelmenu"]).unwrap();
    assert!(child(&r, menu, "move").is_some() && child(&r, menu, "maximise").is_some());
    r.key(PKey::Escape, &[]);
}

/// A small generator (no dependency): the same numbers on every run.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % n
    }
}

/// Any sequence of moves with the pointer, closes, opens, resizes, presets and maximising keeps
/// every panel exactly once, the tree valid and the text exact.
#[test]
fn any_sequence_of_moves_keeps_every_panel_once() {
    let mut r = Rig::new("dock-property");
    let ids: Vec<&'static str> = r.studio().panels().ids();
    for seed in 0..4 {
        let mut rng = Rng(seed);
        for step in 0..60 {
            let open: Vec<&str> = ids
                .iter()
                .copied()
                .filter(|id| {
                    r.slot(id)
                        .is_some_and(|n| rect(&r, n).w > 0.0 && rect(&r, n).h > 0.0)
                })
                .collect();
            match rng.below(10) {
                0 | 1 => {
                    let id = ids[usize::try_from(rng.below(ids.len() as u64)).unwrap()];
                    run(&mut r, "studio.panel.toggle", &[("panel", id)]);
                }
                2 => {
                    run(&mut r, "studio.panel.maximise", &[]);
                }
                3 if step % 7 == 0 => {
                    let k = ['1', '2', '3'][usize::try_from(rng.below(3)).unwrap()];
                    r.key(PKey::Char(k), &[CTRL]);
                }
                _ if !open.is_empty() => {
                    let id = open[usize::try_from(rng.below(open.len() as u64)).unwrap()];
                    let from = grip(&r, id);
                    let over = (rng.below(1280) as f32, 92.0 + rng.below(604) as f32);
                    drag(&mut r, from, over);
                }
                _ => {}
            }
            let host = r.studio().panels();
            host.dock()
                .validate()
                .unwrap_or_else(|e| panic!("seed {seed} step {step}: {e}"));
            let text = host.layout_text();
            for id in &ids {
                let n = text.split_whitespace().filter(|w| w == id).count();
                let closed = text
                    .lines()
                    .any(|l| l.starts_with("closed") && l.split_whitespace().any(|w| w == *id));
                assert!(
                    n == 1 + usize::from(closed) || (n == 0 && !host.is_open(id)),
                    "seed {seed} step {step}: {id} {n} times in {text}"
                );
                assert!(!(closed && host.is_open(id)), "{text}");
                if host.is_open(id) {
                    assert_eq!(
                        r.tree()
                            .children(r.tree().parent(r.slot(id).unwrap()).unwrap())
                            .filter(|c| r.tree().local_key(*c) == Some(LocalKey::named(id)))
                            .count(),
                        1
                    );
                }
            }
            let mut again = crate::panel::PanelHost::new(crate::panels::builtin());
            again.load_layout(&text).unwrap();
            assert_eq!(again.layout_text(), text, "seed {seed} step {step}");
        }
    }
    assert!(r.studio().fault().is_none(), "{:?}", r.studio().fault());
}

/// The preview is above everything: a popup in the top layer, never hit, over the 3D picture.
#[test]
fn the_drop_preview_is_above_the_view() {
    let mut r = Rig::new("dock-layer");
    let view = r.studio().viewport_rect(r.tree()).unwrap();
    let (from, over) = (grip(&r, console::ID), at(card(&r, viewport::ID), 0.5, 0.5));
    drag_to(&mut r, from, over);
    let node = r.s.node(&["studio", "dockdrop"]).unwrap();
    let covers = crate::viewport::composite::overlay_rects(r.tree());
    let shown = r.tree().physical_rect(node).unwrap();
    assert!(covers.contains(&shown), "{covers:?} {shown:?}");
    let picture = crate::viewport::composite::fake_view(
        u32::try_from(view.w).unwrap(),
        u32::try_from(view.h).unwrap(),
    );
    let mut plain = r.s.host().surface().clone();
    crate::viewport::composite::under(
        &mut plain,
        view,
        &picture,
        u32::try_from(view.w).unwrap(),
        u32::try_from(view.h).unwrap(),
    );
    let (x, y) = (
        usize::try_from(view.x + view.w / 3).unwrap(),
        usize::try_from(view.y + view.h / 3).unwrap(),
    );
    let px = plain.pixel(u32::try_from(x).unwrap(), u32::try_from(y).unwrap());
    let at = ((y - usize::try_from(view.y).unwrap()) * usize::try_from(view.w).unwrap()
        + (x - usize::try_from(view.x).unwrap()))
        * 4;
    assert_ne!(px[..3], picture[at..at + 3], "the tint is over the picture");
    let panel = r.panel(viewport::ID).unwrap();
    let see = r.under(panel, &[viewport::VIEW]).unwrap();
    assert!(crate::viewport::composite::out_of_view_layer(r.tree(), see).is_empty());
    release(&mut r);
    let _ = key(PKey::Escape, true);
}

#[test]
fn a_drop_never_makes_a_pane_under_its_minimum() {
    let mut r = Rig::new("dock-least");
    r.events(&[PlatformEvent::Resized {
        width: 560,
        height: 420,
    }]);
    r.settle();
    // The view is too narrow to split: its side makes a tab.
    let view = card(&r, viewport::ID);
    assert!(view.w < 326.0, "{view:?}");
    let (from, over) = (grip(&r, files::ID), at(view, 0.06, 0.7));
    drag_to(&mut r, from, over);
    let drop = preview(&r).expect("a tab");
    assert!(near(drop.w, view.w), "the whole card: {drop:?}");
    r.key(PKey::Escape, &[]);
    release(&mut r);
    // No whole side either: a fourth column does not fit.
    let from = grip(&r, files::ID);
    let h = card(&r, hierarchy::ID);
    drag_to(&mut r, from, (2.0, h.y + h.h / 2.0));
    assert!(
        preview(&r).is_none_or(|d| d.h < h.h + 10.0),
        "{:?}",
        preview(&r)
    );
    r.key(PKey::Escape, &[]);
    release(&mut r);
}

#[test]
fn the_middle_of_its_own_stack_is_no_place_for_a_tab() {
    let mut r = Rig::new("dock-own");
    let target = [
        ("panel", files::ID),
        ("to", "tab"),
        ("target", hierarchy::ID),
    ];
    run(&mut r, "studio.panel.move", &target);
    let c = card(&r, files::ID);
    let from = grip(&r, files::ID);
    drag_to(&mut r, from, at(c, 0.5, 0.5));
    assert!(preview(&r).is_none());
    // Its edge splits it from the other tab.
    r.s.frame(&[to(c.x + c.w / 2.0, c.y + c.h * 0.9)], FRAME);
    r.s.frame(&[], FRAME);
    release(&mut r);
    assert!(card(&r, files::ID).y > card(&r, hierarchy::ID).y + 100.0);
}

#[test]
fn the_layout_of_a_run_that_fills_the_dock_is_not_written() {
    use crate::play::tests::{FakeLauncher, Shared as FakeState};
    let mut r = Rig::new("dock-run");
    run(&mut r, "studio.panel.toggle.files", &[]);
    let file = r.dir.path().join(LAYOUT_FILE);
    let kept = std::fs::read_to_string(&file).unwrap();
    r.s.app_mut().set_play_maximise(Some(true));
    let fake = FakeState::default();
    r.s.app_mut()
        .set_launcher(Box::new(FakeLauncher(fake.clone())));
    r.key(PKey::F(5), &[]);
    fake.borrow_mut()
        .pending
        .push("atlas run: started fixture scene scenes/main.atl entities 2".into());
    r.settle();
    assert_eq!(r.studio().panels().dock().panels().len(), 1, "it fills");
    run(&mut r, "studio.panel.toggle.console", &[]);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), kept);
}

#[test]
fn a_splitter_drag_at_200_percent_keeps_logical_pixels() {
    let dir = crate::studio_support::Folder::project("dock-scale", crate::studio_support::SCENE);
    let mut s = crate::session::Session::studio(
        crate::tests::bridge(),
        &crate::session::SessionOptions {
            size: (2560, 1440),
            scale: 2.0,
            lang: Lang::En,
            theme: ThemeChoice::Dark,
        },
    );
    s.app_mut()
        .set_components(crate::studio_support::components());
    s.app_mut().open(dir.path()).unwrap();
    let mut r = Rig { s, dir };
    r.settle();
    let divider =
        r.s.node(&["studio", crate::chrome::BODY, crate::chrome::DOCK, "d0"])
            .unwrap();
    let strip = r.centre(divider);
    let (x, y) = (strip.0 * 2.0, strip.1 * 2.0);
    r.s.frame(&[to(x, y), left(ButtonState::Pressed)], FRAME);
    r.s.frame(&[to(x + 60.0, y)], FRAME);
    release(&mut r);
    assert!(near(card(&r, hierarchy::ID).w, 300.0));
    assert!(near(card(&r, inspector::ID).w, 330.0));
}

/// A press on a grip takes the input back from the game, and the drag over its picture is the
/// Studio's to the end, for another panel and for the Game panel itself.
#[test]
fn a_panel_drags_over_the_game_that_has_the_input() {
    use crate::panels::game;
    use crate::play::tests::{FakeLauncher, Shared as FakeState};
    let mut r = Rig::new("dock-game-input");
    let fake = FakeState::default();
    r.s.app_mut()
        .set_launcher(Box::new(FakeLauncher(fake.clone())));
    r.key(PKey::F(5), &[]);
    fake.borrow_mut()
        .pending
        .push("atlas run: started fixture scene scenes/main.atl entities 2".into());
    r.settle();
    let (w, h) = *fake.borrow().sizes.last().unwrap();
    fake.borrow_mut().frames.push(crate::play::view::Frame {
        width: w,
        height: h,
        tick: 1,
        pixels: vec![9; usize::try_from(w * h * 4).unwrap()],
    });
    r.settle();
    for id in [console::ID, game::ID] {
        let picture = r.studio().game_rect(r.tree()).unwrap();
        let middle = (
            (picture.x + picture.w / 2) as f32,
            (picture.y + picture.h / 2) as f32,
        );
        r.events(&[
            to(middle.0, middle.1),
            left(ButtonState::Pressed),
            left(ButtonState::Released),
        ]);
        assert!(r.studio().game_has_input(), "{id}");
        let before = text(&r);
        let over = if id == console::ID {
            at(card(&r, game::ID), 0.1, 0.5)
        } else {
            at(card(&r, inspector::ID), 0.5, 0.9)
        };
        let from = grip(&r, id);
        drag_to(&mut r, from, middle);
        assert!(!r.studio().game_has_input(), "{id}: taken back");
        fake.borrow_mut().inputs.clear();
        r.s.frame(&[to(over.0, over.1)], FRAME);
        r.s.frame(&[], FRAME);
        assert!(preview(&r).is_some(), "{id}");
        assert!(fake.borrow().inputs.is_empty(), "nothing reaches the game");
        release(&mut r);
        assert!(preview(&r).is_none());
        assert_ne!(text(&r), before, "{id} moved");
        assert!(
            !r.studio().game_has_input(),
            "{id}: the release is not a press"
        );
    }
}
