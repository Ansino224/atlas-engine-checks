//! The hierarchy's filter, eye and fill (studio-ux-v2 CG-3, canvas row 6): typing keeps the
//! matching rows and their parents, the eye hides an entity in the viewport only (an editor
//! state of the person, saved in the person's layer and never in the scene), the selected row
//! is filled with the accent, and a cube's icon takes the colour of its look.

use std::collections::BTreeSet;

use atlas_math::Vec3;
use atlas_project::{ComponentTypes, SceneDoc};
use atlas_ui_style::{ColorRole, Rgba, StudioIcon, Theme};

use crate::panels::hierarchy::{self, filtered};
use crate::project::Project;
use crate::session::ThemeChoice;
use crate::shared::HIDDEN_FILE;
use crate::strings::Lang;
use crate::studio_support::{Folder, Rig};
use crate::viewport::bridge_tests::SCENE;
use crate::viewport::gizmo_panel_tests::{at, mouse, screen};

fn rig(test: &str) -> Rig {
    Rig::with(test, SCENE, (1280, 720), Lang::En, ThemeChoice::Dark)
}

/// The fixture's project (its folder kept while the project is read).
fn project(test: &str) -> (Folder, Project) {
    let dir = Folder::project(test, SCENE);
    let project = Project::open(dir.path(), ComponentTypes::default()).expect("opens");
    (dir, project)
}

fn scene(p: &Project) -> &SceneDoc {
    p.scene().expect("a scene")
}

fn ids(rows: &[hierarchy::Row]) -> Vec<&str> {
    rows.iter().map(|r| r.id.as_str()).collect()
}

/// The eye of the row of `id`.
fn eye(r: &Rig, id: &str) -> atlas_ui::UiNode {
    r.under(r.row(id), &[hierarchy::EYE])
        .unwrap_or_else(|| panic!("no eye on {id}"))
}

fn drawn(r: &Rig, id: &str) -> bool {
    let view = &r.studio().shared().view;
    !view.draw.of(id).is_empty() && view.draw.items().any(|i| i.entity == id)
}

fn click_at(r: &mut Rig, p: (f64, f64)) {
    r.events(&[at(p.0, p.1), mouse(true), mouse(false)]);
}

fn revision(r: &Rig) -> u64 {
    let p = r.studio().shared().project.as_ref().expect("a project");
    p.scene().expect("a scene").revision()
}

#[test]
fn filter_keeps_matches_and_parents() {
    let (_dir, p) = project("cg3-filter-rows");
    let doc = scene(&p);
    // The function: a match keeps its parents (unfolded), the rest go; case does not matter,
    // and an id matches as a name does.
    let rows = filtered(doc.entities(), "aRm");
    assert_eq!(ids(&rows), ["ent_crate", "ent_lever"]);
    assert_eq!(rows[1].depth, 1, "the child keeps its depth");
    assert!(rows[0].expanded);
    assert_eq!(ids(&filtered(doc.entities(), "ent_sph")), ["ent_sphere"]);
    assert!(filtered(doc.entities(), "nothing like it").is_empty());
    assert_eq!(
        filtered(doc.entities(), "").len(),
        hierarchy::rows(doc.entities(), &BTreeSet::new()).len(),
        "an empty filter keeps every row"
    );
    // The panel: the field is at the top of the hierarchy; typing filters the list, even under
    // a folded parent.
    let mut r = rig("cg3-filter");
    r.click_row("ent_crate", &[]);
    r.key(atlas_platform::Key::Left, &[]);
    assert!(!r.names().iter().any(|n| n == "Arm"), "{:?}", r.names());
    let h = r.panel(hierarchy::ID).expect("hierarchy");
    let field = r
        .under(h, &[hierarchy::filter::BAR, hierarchy::FILTER])
        .expect("a filter field");
    r.click_node(field, &[]);
    r.type_text("arm");
    assert_eq!(r.names(), ["Crate", "Arm"]);
    r.type_text("zz");
    assert!(r.names().is_empty(), "{:?}", r.names());
}

#[test]
fn eye_hides_in_viewport_only() {
    let mut r = rig("cg3-eye");
    let ball = screen(&r, Vec3::new(2.0, 1.0, 0.0));
    // Before: the ball is drawn and a click on it picks it.
    assert!(drawn(&r, "ent_sphere"));
    click_at(&mut r, ball);
    assert_eq!(r.selected(), ["ent_sphere"]);
    r.key(atlas_platform::Key::Escape, &[]);
    let (text, rev) = (r.scene_text(), revision(&r));
    let before = r.selected();
    // The eye hides it in the view: not drawn, not picked, the selection untouched.
    r.click_node(eye(&r, "ent_sphere"), &[]);
    assert_eq!(r.selected(), before, "the eye does not select");
    assert!(!drawn(&r, "ent_sphere"));
    assert!(r.studio().shared().view.draw.is_hidden("ent_sphere"));
    click_at(&mut r, ball);
    assert!(
        !r.selected().iter().any(|s| s == "ent_sphere"),
        "a hidden entity is not picked: {:?}",
        r.selected()
    );
    // Only the view: the scene, its revision and the hierarchy row stay; the row still selects.
    assert_eq!(r.scene_text(), text, "nothing is written in the scene");
    assert_eq!(revision(&r), rev, "no command ran");
    assert!(r.names().iter().any(|n| n == "Ball"));
    r.click_row("ent_sphere", &[]);
    assert_eq!(r.selected(), ["ent_sphere"]);
    // A hidden parent hides what is under it; the other entities stay drawn.
    r.click_node(eye(&r, "ent_crate"), &[]);
    assert!(!drawn(&r, "ent_crate") && !drawn(&r, "ent_lever"));
    assert!(drawn(&r, "ent_ground"));
    // The eye again shows them.
    r.click_node(eye(&r, "ent_crate"), &[]);
    r.click_node(eye(&r, "ent_sphere"), &[]);
    assert!(drawn(&r, "ent_sphere") && drawn(&r, "ent_lever"));
    assert_eq!(r.scene_text(), text);
}

#[test]
fn hidden_row_shows_the_hidden_eye() {
    // ICN-1: a hidden entity's eye is the eye with a slash, not a dimmer open eye.
    let mut r = rig("icn1-hidden-eye");
    let shown = |r: &Rig, id: &str| r.tree().text(eye(r, id)).unwrap_or_default().to_owned();
    assert_eq!(shown(&r, "ent_sphere"), "", "nothing at rest");
    r.click_node(eye(&r, "ent_sphere"), &[]);
    assert_eq!(shown(&r, "ent_sphere"), "hidden");
    assert_eq!(shown(&r, "ent_crate"), "", "only that row");
    r.click_node(eye(&r, "ent_sphere"), &[]);
    assert_eq!(shown(&r, "ent_sphere"), "visible", "under the pointer");
}

#[test]
fn light_kinds_show_sun_and_spot() {
    // ICN-2: a light's kind picks its icon; the 2D and effect components have their own.
    use atlas_reflect::Value;
    let one = |component: &str, fields: &[(&str, &str)]| {
        let inner = fields
            .iter()
            .map(|(n, v)| ((*n).to_owned(), Value::Str((*v).to_owned())))
            .collect();
        hierarchy::role_icon(&[(component.to_owned(), Value::Struct(inner))]).name()
    };
    assert_eq!(one("Light", &[("kind", "point")]), "light");
    assert_eq!(one("Light", &[]), "light");
    assert_eq!(one("Light", &[("kind", "spot")]), "spot");
    assert_eq!(one("Light", &[("kind", "directional")]), "sun");
    assert_eq!(one("DirectionalLight", &[]), "sun");
    assert_eq!(one("SpotLight", &[]), "spot");
    assert_eq!(one("ParticleEmitter", &[]), "particles");
    assert_eq!(one("Sprite", &[]), "sprite");
    assert_eq!(one("TileMap", &[]), "tilemap");
    assert_eq!(one("Tilemap", &[]), "tilemap");
}

#[test]
fn hidden_state_is_saved_per_person() {
    let mut r = rig("cg3-saved");
    let text = r.scene_text();
    r.click_node(eye(&r, "ent_sphere"), &[]);
    // Saved at once in the person's layer of the project folder, never in the scene.
    let file = r.dir.path().join(HIDDEN_FILE);
    let saved = std::fs::read_to_string(&file).expect("the person's file");
    assert!(saved.contains("ent_sphere"), "{saved}");
    assert!(HIDDEN_FILE.starts_with(".atlas/"));
    assert_eq!(r.scene_text(), text);
    // Opened again, the person's view keeps it hidden.
    let dir = r.dir.path().to_path_buf();
    r.s.app_mut().open(&dir).expect("opens again");
    r.settle();
    assert!(r.studio().shared().view.draw.is_hidden("ent_sphere"));
    assert!(!drawn(&r, "ent_sphere"));
    // Shown again: the file says so and the next open draws it.
    r.click_node(eye(&r, "ent_sphere"), &[]);
    r.s.app_mut().open(&dir).expect("opens again");
    r.settle();
    assert!(drawn(&r, "ent_sphere"));
    // A damaged file hides nothing and opens.
    std::fs::write(&file, "not the file\nent_ground scene.atl\n").expect("written");
    r.s.app_mut().open(&dir).expect("opens again");
    r.settle();
    assert!(drawn(&r, "ent_ground"));
}

#[test]
fn selected_row_is_filled_with_the_accent() {
    let mut r = rig("cg3-fill");
    r.click_row("ent_crate", &[]);
    let theme = Theme::studio();
    let accent = theme.color(ColorRole::Accent);
    let style = r.tree().style(r.row("ent_crate")).expect("styled");
    assert_eq!(
        style.bg,
        Rgba { a: 0x42, ..accent }.over(theme.color(ColorRole::BgPanel)),
        "the accent at 26 percent over the panel"
    );
    assert_eq!(style.border, style.bg, "a fill, not an outlined box");
    let plain = r.tree().style(r.row("ent_empty")).expect("styled");
    assert_ne!(plain.bg, style.bg);
}

#[test]
fn cube_icons_take_their_look_colour() {
    let (_dir, p) = project("cg3-tint");
    let doc = scene(&p);
    let rows = hierarchy::rows(doc.entities(), &BTreeSet::new());
    let row = |id: &str| rows.iter().find(|r| r.id == id).expect("a row");
    // The ball (linear 1.0, 0.2, 0.1) shows its colour in sRGB.
    assert_eq!(row("ent_sphere").icon, StudioIcon::Entity);
    assert_eq!(row("ent_sphere").tint, Some(Rgba::rgb(255, 124, 89)));
    // An entity with no look keeps the neutral icon colour.
    assert_eq!(row("ent_empty").tint, None);
}
