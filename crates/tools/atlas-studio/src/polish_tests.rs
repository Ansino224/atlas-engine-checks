//! The look of the Studio: panel headers with a title and a tab, the states of a widget in the
//! paint, and the empty state of each panel (an action or a shape, never text).

use atlas_platform::{Key as PKey, PlatformEvent};
use atlas_ui::commands::{Availability, CommandCatalog, Context};
use atlas_ui::layout::{Avail, Constraint, MeasureCall, PhysRect};
use atlas_ui::{LocalKey, NodeKind, UiNode};
use atlas_ui_style::component::StateFlags;
use atlas_ui_style::Component;
use atlas_ui_text::NodeText;

use crate::viewport::composite::{self, fake_view};

use crate::panels::{console, hierarchy, inspector};
use crate::session::ThemeChoice;
use crate::strings::Lang;
use crate::studio_support::Rig;
use crate::viewport::panel as viewport;

const EMPTY: &str = "//! atlas scene 1\n{\n  entities: [],\n  relations: [],\n}\n";

fn texts(r: &Rig, root: UiNode, out: &mut Vec<String>) {
    let tree = r.tree();
    if let Some(t) = tree.text(root) {
        if !t.is_empty() {
            out.push(t.to_owned());
        }
    }
    for c in tree.children(root) {
        texts(r, c, out);
    }
}

#[test]
fn panel_header_shows_title_and_tab() {
    let r = Rig::new("polish-header");
    for (id, title) in [
        (hierarchy::ID, "Hierarchy"),
        // The viewport's tab is the open scene (CG-2, studio-ux-v2 section 6 row 5).
        (viewport::ID, "main.atl"),
        (inspector::ID, "Inspector"),
        (console::ID, "Console"),
    ] {
        let slot = r.slot(id).unwrap_or_else(|| panic!("no slot {id}"));
        let header = r.under(slot, &["header"]).expect("a header");
        let tab = r.under(header, &[&format!("tab:{id}")]).expect("a tab");
        let name = r.under(tab, &["name"]).expect("a title");
        assert_eq!(r.tree().text(name), Some(title));
        assert_eq!(r.tree().component(tab), Some(Component::DockTab));
        let flags = r.tree().flags(tab).unwrap();
        assert!(
            flags.contains(StateFlags::SELECTED),
            "{id}: the tab is the active one"
        );
        // The content is still there, below the header.
        assert!(r.panel(id).is_some());
    }
}

#[test]
fn hover_focus_selection_states_differ_in_paint() {
    let mut r = Rig::new("polish-states");
    let bg = |r: &Rig, id: &str| r.tree().style(r.row(id)).unwrap().bg;
    let rest = bg(&r, "ent_bravo");
    // Hover.
    let name = r.under(r.row("ent_bravo"), &["name"]).unwrap();
    let (x, y) = r.centre(name);
    r.events(&[PlatformEvent::MouseMove {
        x: f64::from(x),
        y: f64::from(y),
    }]);
    let hover = bg(&r, "ent_bravo");
    assert_ne!(rest, hover, "hover changes the paint");
    // Selection: another fill than rest and hover, the accent at 26 percent over the panel and
    // an edge of the same colour (studio-ux-v2 CG-3: a filled row, not an outlined box).
    r.click_row("ent_alpha", &[]);
    r.events(&[PlatformEvent::MouseMove { x: 600.0, y: 600.0 }]);
    let selected = bg(&r, "ent_alpha");
    assert_ne!(selected, rest);
    assert_ne!(selected, hover);
    let edge = *r.tree().style(r.row("ent_alpha")).unwrap();
    let theme = atlas_ui_style::Theme::studio();
    let role = |r| theme.color(r);
    let accent = atlas_ui_style::Rgba {
        a: 0x42,
        ..role(atlas_ui_style::theme::ColorRole::Accent)
    };
    assert_eq!(
        edge.bg,
        accent.over(role(atlas_ui_style::theme::ColorRole::BgPanel))
    );
    assert_eq!(edge.border, edge.bg, "{edge:?}");
    let other = *r.tree().style(r.row("ent_bravo")).unwrap();
    assert_ne!(other.bg, edge.bg, "only the selected row has the fill");
    // Focus: the name field of the inspector shows the ring and an accent edge.
    let inspector = r.panel(inspector::ID).unwrap();
    let field = r
        .under(inspector, &[inspector::HEAD, inspector::NAME_ROW])
        .expect("name field");
    let unfocused = *r.tree().style(field).unwrap();
    assert_eq!(unfocused.focus_ring_width, 0);
    r.click_node(field, &[]);
    let focused = *r.tree().style(field).unwrap();
    assert!(focused.focus_ring_width > 0, "focus shows a ring");
    assert_ne!(focused.border, unfocused.border);
}

fn no_sentences_under(r: &Rig, panel: &str) {
    let content = r.panel(panel).unwrap();
    let empty = r
        .under(content, &["empty"])
        .unwrap_or_else(|| panic!("{panel}: no empty state"));
    let mut all = Vec::new();
    texts(r, empty, &mut all);
    assert!(
        all.iter().all(|t| t.chars().count() <= 2),
        "{panel}: an empty state has no sentences: {all:?}"
    );
}

#[test]
fn empty_panel_shows_action_not_text() {
    let mut r = Rig::with(
        "polish-empty",
        EMPTY,
        (1280, 720),
        Lang::En,
        ThemeChoice::Dark,
    );
    no_sentences_under(&r, hierarchy::ID);
    no_sentences_under(&r, inspector::ID);
    no_sentences_under(&r, console::ID);
    // The hierarchy offers one action, and it creates an entity.
    let content = r.panel(hierarchy::ID).unwrap();
    let action = r.under(content, &["empty", "create"]).expect("an action");
    assert_eq!(r.tree().kind(action), Some(NodeKind::Button));
    r.click_node(action, &[]);
    assert_eq!(r.entity_count(), 1);
    let content = r.panel(hierarchy::ID).unwrap();
    assert!(r.under(content, &["empty"]).is_none());
}

/// The rectangle of the shown popup `name`.
fn shown_popup(r: &Rig, name: &str) -> PhysRect {
    let tree = r.tree();
    let mut stack: Vec<UiNode> = tree.root().into_iter().collect();
    while let Some(n) = stack.pop() {
        if tree.kind(n) == Some(NodeKind::Popup)
            && tree.local_key(n) == Some(LocalKey::named(name))
            && tree.is_visible(n) == Some(true)
        {
            return tree.physical_rect(n).unwrap();
        }
        stack.extend(tree.children(n));
    }
    panic!("no shown popup {name}")
}

fn inside(r: PhysRect, x: i32, y: i32) -> bool {
    x >= r.x && y >= r.y && x < r.x + r.w && y < r.y + r.h
}

fn overlap(a: PhysRect, b: PhysRect) -> Option<PhysRect> {
    let (x0, y0) = (a.x.max(b.x), a.y.max(b.y));
    let (x1, y1) = ((a.x + a.w).min(b.x + b.w), (a.y + a.h).min(b.y + b.h));
    (x1 > x0 && y1 > y0).then_some(PhysRect {
        x: x0,
        y: y0,
        w: x1 - x0,
        h: y1 - y0,
    })
}

fn px(v: i32) -> u32 {
    u32::try_from(v).unwrap()
}

/// Whether `(x, y)` lies in a corner square of `r` of side `side` (where a rounded corner leaves
/// pixels partly transparent).
pub(crate) fn in_corner(r: PhysRect, x: i32, y: i32, side: i32) -> bool {
    let near_x = x < r.x + side || x >= r.x + r.w - side;
    let near_y = y < r.y + side || y >= r.y + r.h - side;
    near_x && near_y
}

/// The side of a popup's corner square in physical pixels: larger than any menu radius.
pub(crate) const CORNER: i32 = 16;

/// Every opaque pixel of the popup is the interface's, over the stand-in 3D picture (nothing of
/// the view covers it); only its rounded corners let the picture through; the view outside it
/// is the picture.
fn popup_whole_over_the_view(r: &Rig, popup: &str) {
    let view = r.studio().viewport_rect(r.tree()).expect("a viewport");
    let menu = shown_popup(r, popup);
    let both = overlap(view, menu).unwrap_or_else(|| panic!("{popup} does not cross the view"));
    let ui = r.s.host().surface();
    let shown = crate::cli::composed(&r.s, Some(fake_view)).unwrap();
    let (mx, my) = (both.x + both.w / 2, both.y + both.h / 2);
    assert_eq!(
        ui.pixel(px(mx), px(my))[3],
        255,
        "{popup}: its body is opaque"
    );
    let (mut covered, mut see_through) = (0, 0);
    for y in both.y..both.y + both.h {
        for x in both.x..both.x + both.w {
            let mine = ui.pixel(px(x), px(y));
            if mine[3] < 255 {
                if !in_corner(menu, x, y, CORNER) {
                    see_through += 1;
                }
            } else if shown.pixel(px(x), px(y)) != mine {
                covered += 1;
            }
        }
    }
    assert_eq!(covered, 0, "{popup}: {covered} pixels covered by the view");
    assert_eq!(
        see_through, 0,
        "{popup}: {see_through} holes outside its corners"
    );
    let fake = fake_view(px(view.w), px(view.h));
    // Inside the view's rounded corner (the card's, CG-2).
    let (x, y) = (view.x + view.w - CORNER, view.y + view.h - CORNER);
    assert!(!inside(menu, x, y));
    let at = usize::try_from(((y - view.y) * view.w + (x - view.x)) * 4).unwrap();
    assert_eq!(
        shown.pixel(px(x), px(y)),
        fake[at..at + 4],
        "{popup}: the view shows"
    );
}

fn open_menu(r: &mut Rig, name: &str) {
    let title = r.s.node(&["studio", "header", "menubar", name]).unwrap();
    r.click_node(title, &[]);
}

/// The owner's report (2026-12-02): the layer order was not kept. A dropdown over the viewport
/// is above the picture whole, its shadow included: the shadow falls on the picture (it used to
/// fall into the hole and vanish). The Add menu of the toolbar row opens over the hierarchy in
/// this layout, so the View menu, which reaches over the view, stands for every dropdown.
#[test]
fn a_dropdown_over_the_viewport_draws_above_it() {
    let mut r = Rig::new("bug-dropdown");
    open_menu(&mut r, "view");
    popup_whole_over_the_view(&r, "view_menu");
    let view = r.studio().viewport_rect(r.tree()).unwrap();
    let menu = shown_popup(&r, "view_menu");
    // Under the part of the menu that crosses the view (its left part may be over the hierarchy).
    let both = overlap(view, menu).expect("the menu crosses the view");
    let (x, y) = (both.x + both.w / 2, menu.y + menu.h + 3);
    assert!(inside(view, x, y), "the shadow falls on the view");
    let shown = crate::cli::composed(&r.s, Some(fake_view)).unwrap();
    let fake = fake_view(px(view.w), px(view.h));
    let at = usize::try_from(((y - view.y) * view.w + (x - view.x)) * 4).unwrap();
    let sum = |p: &[u8]| p[..3].iter().map(|c| u32::from(*c)).sum::<u32>();
    assert!(
        sum(&shown.pixel(px(x), px(y))) < sum(&fake[at..at + 4]),
        "the menu's shadow darkens the picture under it"
    );
}

#[test]
fn overlay_menu_view_open_is_not_covered_by_view() {
    let mut r = Rig::new("overlay-view");
    open_menu(&mut r, "view");
    popup_whole_over_the_view(&r, "view_menu");
}

#[test]
fn overlay_menu_run_open_is_not_covered_by_view() {
    let mut r = Rig::new("overlay-run");
    open_menu(&mut r, "run");
    popup_whole_over_the_view(&r, "run_menu");
}

#[test]
fn overlay_palette_open_is_not_covered_by_view() {
    let mut r = Rig::new("overlay-palette");
    r.key(
        PKey::Char('P'),
        &[crate::studio_support::CTRL, crate::studio_support::SHIFT],
    );
    assert!(r.studio().palette_open());
    popup_whole_over_the_view(&r, "palette");
}

#[test]
fn ui_image_has_transparent_hole_over_viewport() {
    let mut r = Rig::new("overlay-hole");
    let view = r.studio().viewport_rect(r.tree()).unwrap();
    let image = composite::ui_image(r.s.host().surface(), r.tree(), view);
    let (cx, cy) = (px(view.x + view.w / 2), px(view.y + view.h / 2));
    assert_eq!(image.pixel(cx, cy), [0, 0, 0, 0], "the hole is transparent");
    assert_eq!(
        image.pixel(0, image.height - 1)[3],
        255,
        "the rest is opaque"
    );
    assert_eq!(
        image.pixel(px(view.x - 1), cy)[3],
        255,
        "the hole ends at the view"
    );
    open_menu(&mut r, "view");
    let menu = shown_popup(&r, "view_menu");
    let both = overlap(view, menu).unwrap();
    let image = composite::ui_image(r.s.host().surface(), r.tree(), view);
    let (mx, my) = (px(both.x + both.w / 2), px(both.y + both.h / 2));
    assert_eq!(image.pixel(mx, my), r.s.host().surface().pixel(mx, my));
    assert_eq!(
        image.pixel(mx, my)[3],
        255,
        "a menu over the view is not a hole"
    );
}

#[test]
fn the_window_image_follows_the_damage_and_reholes_when_an_overlay_moves() {
    let mut r = Rig::new("overlay-holed");
    let view = r.studio().viewport_rect(r.tree()).unwrap();
    let mut holed = composite::HoledImage::default();
    let bounds = r.s.host().surface().bounds();
    let (_, damage) = holed.update(r.s.host().surface(), &[], r.tree(), view);
    assert_eq!(damage, [bounds], "the first image is uploaded whole");
    let small = PhysRect {
        x: 0,
        y: 0,
        w: 4,
        h: 4,
    };
    let (_, damage) = holed.update(r.s.host().surface(), &[small], r.tree(), view);
    assert_eq!(damage, [small], "then only the damage");
    open_menu(&mut r, "view");
    let menu = shown_popup(&r, "view_menu");
    let (image, damage) = holed.update(r.s.host().surface(), &[], r.tree(), view);
    assert_eq!(damage, [bounds], "a new overlay re-holes the whole image");
    let both = overlap(view, menu).unwrap();
    let (mx, my) = (px(both.x + both.w / 2), px(both.y + both.h / 2));
    assert_eq!(image.pixel(mx, my), r.s.host().surface().pixel(mx, my));
    let (cx, cy) = (px(view.x + view.w - CORNER), px(view.y + view.h - CORNER));
    assert_eq!(image.pixel(cx, cy), [0, 0, 0, 0]);
    assert!(holed.reset(), "it had an image");
    let (_, damage) = holed.update(r.s.host().surface(), &[], r.tree(), view);
    assert_eq!(
        damage,
        [bounds],
        "after a reset the image is uploaded whole"
    );
}

#[test]
fn play_disabled_when_runner_missing() {
    let mut r = Rig::new("overlay-no-runner");
    let exe = r.dir.path().join("no-such-folder").join("atlas.exe");
    r.s.app_mut()
        .set_launcher(Box::new(crate::play::ProcessLauncher::new(exe)));
    r.settle();
    let state = r.studio().shared().play.state();
    let mut ctx = Context::new();
    ctx.set_bool(crate::commands::PROJECT_OPEN, true);
    ctx.set_str(crate::commands::PLAY_STATE, state.key());
    let catalog = r.studio().catalog_for_tests();
    assert_ne!(
        catalog.availability(crate::commands::PLAY, &ctx),
        Availability::Enabled,
        "Play is disabled in {state:?}"
    );
    let codes: Vec<String> = r
        .studio()
        .shared()
        .diagnostics
        .iter()
        .map(|d| d.code.clone())
        .collect();
    assert_eq!(codes, ["ATL-RUN-0005"], "one console error with its fix");
    r.key(PKey::F(5), &[]);
    assert_eq!(r.studio().shared().play.state(), state, "F5 does nothing");
}

#[test]
fn layout_no_text_run_wider_than_box_unless_ellipsised() {
    let r = Rig::new("overlay-text-fit");
    let tree = r.tree();
    let mut text = crate::tests::bridge();
    let mut wide = Vec::new();
    let mut stack: Vec<UiNode> = tree.root().into_iter().collect();
    while let Some(n) = stack.pop() {
        stack.extend(tree.children(n));
        let (Some(kind), Some(t), Some(style), Some(rect)) = (
            tree.kind(n),
            tree.text(n),
            tree.style(n),
            tree.layout_abs_rect(n),
        ) else {
            continue;
        };
        if t.is_empty()
            || tree.is_visible(n) != Some(true)
            || !matches!(kind, NodeKind::Label | NodeKind::Button)
        {
            continue;
        }
        let call = MeasureCall {
            node: n,
            kind,
            text: t,
            constraint: Constraint {
                known_w: None,
                known_h: None,
                avail_w: Avail::MaxContent,
                avail_h: Avail::MaxContent,
            },
        };
        // The run starts after the left padding (the painter's text offset). No widget
        // ellipsises yet (AU-09), so no run may pass the right edge of its box.
        let run = text.measure_node(&call, NodeText::of(style)).w;
        let room = rect.w - f32::from(style.pad_x);
        if run > room + 0.5 {
            wide.push(format!("{t:?} in {rect:?}: {run} > {room}"));
        }
    }
    assert!(wide.is_empty(), "text wider than its box: {wide:?}");
}
