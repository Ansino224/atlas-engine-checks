//! One selection and one hover in three places (studio-ux-v2 IC-1, section 5.1): the hierarchy
//! row, the viewport outline and name label, the inspector. Hover is shared both ways, a pick in
//! the view scrolls to and unfolds its row, the primary selection differs from the others, and a
//! name label shows only on hover and selection.

#![expect(
    clippy::float_cmp,
    reason = "the colours compared are the same constants"
)]

use std::fmt::Write as _;

use atlas_math::Vec3;
use atlas_platform::{Key as PKey, PlatformEvent};
use atlas_ui_style::ColorRole;

use super::bridge_tests::SCENE;
use super::composite::out_of_view_layer;
use super::gizmo_panel_tests::{at, mouse, screen, view_rect};
use super::overlay::{marks, Mark};
use super::panel::{label_name, view_node, ID};
use crate::session::ThemeChoice;
use crate::strings::Lang;
use crate::studio_support::Rig;

fn rig(test: &str, scene: &str) -> Rig {
    Rig::with(test, scene, (1280, 720), Lang::En, ThemeChoice::Dark)
}

fn hovered(r: &Rig) -> Option<String> {
    r.studio().shared().view.hovered().map(str::to_owned)
}

/// The marks of the viewport outline pass, by entity.
fn marked(r: &Rig) -> Vec<(String, Mark)> {
    marks(&r.studio().shared().view)
        .into_iter()
        .map(|m| (m.entity, m.mark))
        .collect()
}

fn point(r: &mut Rig, p: (f64, f64)) {
    r.events(&[at(p.0, p.1)]);
}

fn click_view(r: &mut Rig, world: Vec3, held: &[PKey]) {
    let p = screen(r, world);
    let mut ev: Vec<PlatformEvent> = held
        .iter()
        .map(|k| crate::studio_support::key(*k, true))
        .collect();
    ev.extend([at(p.0, p.1), mouse(true), mouse(false)]);
    ev.extend(held.iter().map(|k| crate::studio_support::key(*k, false)));
    r.events(&ev);
}

fn row_bg(r: &Rig, id: &str) -> atlas_ui_style::Rgba {
    r.tree().style(r.row(id)).expect("styled").bg
}

fn theme(r: &Rig) -> atlas_ui_style::Theme {
    *r.tree().style_context().theme()
}

/// The texts of `node` and everything under it, depth first.
fn texts(tree: &atlas_ui::UiTree, node: atlas_ui::UiNode) -> Vec<String> {
    let mut out: Vec<String> = tree
        .text(node)
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
        .into_iter()
        .collect();
    for child in tree.children(node) {
        out.extend(texts(tree, child));
    }
    out
}

/// The names of the labels over the view (marks of the view's layer), sorted.
fn labels(r: &Rig) -> Vec<String> {
    let content = r.panel(ID).expect("viewport");
    let view = view_node(r.tree(), content).expect("view node");
    let tree = r.tree();
    let mut out: Vec<String> = [
        "ent_sphere",
        "ent_crate",
        "ent_lever",
        "ent_ground",
        "ent_empty",
    ]
    .iter()
    .filter(|id| {
        r.under(view, &[&label_name(id)])
            .is_some_and(|n| tree.is_visible(n) == Some(true))
    })
    .map(|id| (*id).to_owned())
    .collect();
    out.sort();
    assert!(
        out_of_view_layer(tree, view).is_empty(),
        "a label over the picture is a mark of the view's layer, not an overlay node"
    );
    out
}

#[test]
fn hover_is_shared_between_hierarchy_and_viewport() {
    let mut r = rig("ic-hover", SCENE);
    assert_eq!(hovered(&r), None);
    // The pointer over a hierarchy row outlines that entity in the view, in the hover colour.
    let crate_row = r.row("ent_crate");
    let c = r.centre(crate_row);
    point(&mut r, (f64::from(c.0), f64::from(c.1)));
    assert_eq!(hovered(&r).as_deref(), Some("ent_crate"));
    assert_eq!(marked(&r), [("ent_crate".to_owned(), Mark::Hover)]);
    // The pointer over an entity in the view fills its row with `bg_hover`.
    let ball = screen(&r, Vec3::new(2.0, 1.0, 0.0));
    point(&mut r, ball);
    assert_eq!(hovered(&r).as_deref(), Some("ent_sphere"));
    assert_eq!(marked(&r), [("ent_sphere".to_owned(), Mark::Hover)]);
    let hover = theme(&r).color(ColorRole::BgHover);
    assert_eq!(row_bg(&r, "ent_sphere"), hover);
    assert_ne!(
        row_bg(&r, "ent_crate"),
        hover,
        "the old row lost the hover fill"
    );
    // Over the sky, and out of the view: nothing is hovered.
    let rect = view_rect(&r);
    point(
        &mut r,
        (f64::from(rect.x + rect.w / 2.0), f64::from(rect.y) + 4.0),
    );
    assert_eq!(hovered(&r), None);
    point(&mut r, ball);
    assert_eq!(hovered(&r).as_deref(), Some("ent_sphere"));
    point(
        &mut r,
        (f64::from(rect.x + rect.w) + 40.0, f64::from(rect.y) + 40.0),
    );
    assert_eq!(hovered(&r), None, "leaving the view clears the hover");
    assert!(marked(&r).is_empty());
}

/// A scene whose `Crate` and its child `Arm` come after many rows, far below the first screen
/// of the hierarchy.
fn long_scene() -> String {
    let mut s = String::from("//! atlas scene 1\n{\n  entities: [\n");
    for i in 0..60 {
        let _ = writeln!(s, "    {{ id: \"ent_fill{i:02}\", name: \"Fill{i:02}\" }},");
    }
    s.push_str(
        "    { id: \"ent_crate\", name: \"Crate\", transform: { position: [-2.0, 0.5, 1.0] },
      Look: { r: 0.6, g: 0.4, b: 0.2, sx: 1.0, sy: 1.0, sz: 1.0 } },
    { id: \"ent_lever\", name: \"Arm\", transform: { position: [1.0, 0.0, 0.0] },
      Look: { r: 0.9, g: 0.9, b: 0.9, sx: 2.0, sy: 0.5, sz: 0.5 } },
  ],
  relations: [
    { kind: \"parent\", from: \"ent_lever\", to: \"ent_crate\" },
  ],
}
",
    );
    s
}

/// Whether the row of `id` is declared and drawn inside the hierarchy list.
fn row_in_view(r: &Rig, id: &str) -> bool {
    let h = r.panel(crate::panels::hierarchy::ID).expect("hierarchy");
    let list = r.under(h, &["list"]).expect("list");
    let Some(row) = r.under(list, &[id]) else {
        return false;
    };
    let shown = r.tree().scrolled_rect(row).expect("laid out");
    let clip = r.tree().clip_rect(list).expect("laid out");
    shown.y >= clip.y - 0.5 && shown.y + shown.h <= clip.y + clip.h + 0.5
}

#[test]
fn pick_scrolls_and_unfolds_the_row() {
    let mut r = rig("ic-reveal", &long_scene());
    assert!(
        !row_in_view(&r, "ent_crate"),
        "the crate starts below the list"
    );
    // A pick of the crate (its part the arm does not cover) scrolls its row into view.
    click_view(&mut r, Vec3::new(-2.35, 0.5, 1.0), &[]);
    assert_eq!(r.selected(), ["ent_crate"]);
    assert!(row_in_view(&r, "ent_crate"));
    // Fold the crate from the hierarchy (a click where its row is drawn): the arm's row goes.
    let shown = r.tree().scrolled_rect(r.row("ent_crate")).unwrap();
    let (x, y) = (shown.x + shown.w / 2.0, shown.y + shown.h / 2.0);
    r.events(&[at(f64::from(x), f64::from(y)), mouse(true), mouse(false)]);
    r.key(PKey::Left, &[]);
    assert!(!r.names().iter().any(|n| n == "Arm"), "{:?}", r.names());
    // A pick of the arm unfolds its parent and shows its row.
    click_view(&mut r, Vec3::new(-0.3, 0.5, 1.0), &[]);
    assert_eq!(r.selected(), ["ent_lever"]);
    assert!(r.names().iter().any(|n| n == "Arm"), "{:?}", r.names());
    assert!(row_in_view(&r, "ent_lever"));
}

#[test]
fn primary_and_secondary_selection_differ() {
    let mut r = rig("ic-primary", SCENE);
    r.click_row("ent_crate", &[]);
    click_view(&mut r, Vec3::new(2.0, 1.0, 0.0), &[PKey::Control]);
    assert_eq!(r.selected(), ["ent_crate", "ent_sphere"]);
    assert_eq!(r.studio().shared().selection.primary(), Some("ent_sphere"));
    // The outline pass: the primary last (drawn over the others), thicker than a secondary.
    assert_eq!(
        marked(&r),
        [
            ("ent_crate".to_owned(), Mark::Secondary),
            ("ent_sphere".to_owned(), Mark::Primary)
        ]
    );
    assert!(Mark::Primary.width() > Mark::Secondary.width());
    assert_eq!(Mark::Primary.color(), Mark::Secondary.color());
    assert_ne!(Mark::Hover.color(), Mark::Primary.color());
    // The rows: the primary has the full selected fill, a secondary a lighter one.
    let primary = row_bg(&r, "ent_sphere");
    let secondary = row_bg(&r, "ent_crate");
    let plain = row_bg(&r, "ent_empty");
    assert_ne!(primary, secondary);
    assert_ne!(secondary, plain);
    assert!(
        secondary.a < primary.a || primary.a == 255,
        "{primary:?} {secondary:?}"
    );
}

#[test]
fn name_label_on_hover_and_selection_only() {
    let mut r = rig("ic-labels", SCENE);
    assert!(
        labels(&r).is_empty(),
        "nothing hovered or selected: no label"
    );
    let ball = screen(&r, Vec3::new(2.0, 1.0, 0.0));
    point(&mut r, ball);
    assert_eq!(labels(&r), ["ent_sphere"]);
    let content = r.panel(ID).unwrap();
    let view = view_node(r.tree(), content).unwrap();
    let label = r.under(view, &[&label_name("ent_sphere")]).unwrap();
    assert_eq!(texts(r.tree(), label), ["Ball"]);
    // The label stands above the entity, inside the view.
    let placed = r.tree().layout_abs_rect(label).unwrap();
    assert!(
        f64::from(placed.y + placed.h) <= ball.1,
        "{placed:?} {ball:?}"
    );
    // Selected: the label stays when the pointer leaves; a second entity hovered adds its own.
    r.events(&[mouse(true), mouse(false)]);
    let c = r.centre(r.row("ent_crate"));
    point(&mut r, (f64::from(c.0), f64::from(c.1)));
    assert_eq!(labels(&r), ["ent_crate", "ent_sphere"]);
    // Nothing selected, nothing hovered: no label.
    let rect = view_rect(&r);
    let sky = (f64::from(rect.x + rect.w / 2.0), f64::from(rect.y) + 4.0);
    r.events(&[at(sky.0, sky.1), mouse(true), mouse(false)]);
    assert!(r.selected().is_empty());
    assert!(labels(&r).is_empty());
}

#[test]
fn one_selection_in_three_places_matches_its_golden() {
    let mut r = rig("ic-golden", SCENE);
    r.click_row("ent_crate", &[]);
    click_view(&mut r, Vec3::new(2.0, 1.0, 0.0), &[PKey::Control]);
    let c = r.centre(r.row("ent_lever"));
    point(&mut r, (f64::from(c.0), f64::from(c.1)));
    let png = crate::cli::picture(&r.s, Some(super::composite::fake_view)).unwrap();
    crate::tests::golden("studio_selection_three_places_en_dark", &png);
}
