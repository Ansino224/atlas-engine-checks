//! The inspector of the approved canvas (CG-5 of studio-ux-v2, rows 8 to 10): a header with the
//! entity's icon tile, its name, its id in the mono face and a lock; a property filter; a slider
//! beside a field with a declared range; `-` and `+` steppers on a single number; a value
//! outside its range shown with its code as a link to the console line; numbers in the mono
//! face.

use atlas_platform::{ButtonState, Key as PKey, MouseButton, PlatformEvent};
use atlas_ui::{LocalKey, UiNode};
use atlas_ui_style::tokens::FontFamily;

use crate::panels::inspector;
use crate::session::{Session, ThemeChoice};
use crate::strings::Lang;
use crate::studio_support::{components, options, Folder, Rig, CTRL};

/// A component with ranges: two small ones (sliders) and a wide one with a unit (steppers).
#[derive(Default)]
pub struct Grip {
    friction: f64,
    bounce: f64,
    mass: f64,
}
atlas_reflect::reflect!(Grip {
    friction: f64[range(0.0, 1.0), step(0.01)],
    bounce: f64[range(0.0, 1.0), step(0.01)],
    mass: f64[range(0.0, 1.0e4), step(0.1), unit("kg")]
});

/// One entity whose `bounce` is outside its range, and another one to select.
const SCENE: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_crate\", name: \"Crate\", transform: { position: [0.0, 3.0, 0.0] }, Grip: { friction: 0.5, bounce: -0.2, mass: 1.0 }, Health: { hp: 5, regen: 0.5 } },
    { id: \"ent_other\", name: \"Other\", Health: { hp: 2, regen: 0.0 } },
  ],
}
";

fn rig(test: &str, lang: Lang) -> Rig {
    let mut types = components();
    types.register::<Grip>();
    let dir = Folder::project(test, SCENE);
    let mut s = Session::studio(
        crate::tests::bridge(),
        // Tall enough for the whole inspector, its add button included.
        &options((1280, 860), lang, ThemeChoice::Dark),
    );
    s.app_mut().set_components(types);
    s.app_mut().open(dir.path()).unwrap();
    let mut r = Rig { s, dir };
    r.settle();
    r.click_row("ent_crate", &[]);
    r
}

/// The node at `path` under the inspector's content.
fn at(r: &Rig, path: &[&str]) -> Option<UiNode> {
    let insp = r.panel(inspector::ID)?;
    r.under(insp, path)
}

fn node(r: &Rig, path: &[&str]) -> UiNode {
    at(r, path).unwrap_or_else(|| panic!("no node {path:?}"))
}

/// The keys of the rows the grid shows, top to bottom.
fn grid_keys(r: &Rig) -> Vec<String> {
    let grid = node(r, &[inspector::GRID]);
    let rows = r.inspector_rows();
    r.tree()
        .children(grid)
        .filter_map(|c| {
            let k = r.tree().local_key(c)?;
            rows.iter()
                .map(|row| row.key.clone())
                .find(|name| LocalKey::named(name) == k)
        })
        .collect()
}

/// The number of a row in the scene now.
fn number(r: &Rig, key: &str) -> f64 {
    let rows = r.inspector_rows();
    let row = rows.iter().find(|row| row.key == key).expect(key);
    row.number(None).expect("a number")
}

/// What the Edit menu's Undo runs.
fn undo(r: &mut Rig) {
    {
        let shared = r.s.app_mut().shared_mut();
        let done = shared.project.as_mut().map(crate::project::Project::undo);
        assert!(matches!(done, Some(Ok(true))), "{done:?}");
        shared.changed = true;
    }
    r.settle();
}

fn press_drag_release(r: &mut Rig, from: (f32, f32), to: (f32, f32)) {
    let move_to = |(x, y): (f32, f32)| PlatformEvent::MouseMove {
        x: f64::from(x),
        y: f64::from(y),
    };
    let button = |state| PlatformEvent::MouseButton {
        button: MouseButton::Left,
        state,
    };
    r.events(&[move_to(from), button(ButtonState::Pressed)]);
    r.events(&[move_to((f32::midpoint(from.0, to.0), to.1))]);
    r.events(&[move_to(to)]);
    r.events(&[button(ButtonState::Released)]);
}

#[test]
fn header_shows_icon_name_id_and_lock() {
    let mut r = rig("canvas_head", Lang::En);
    // The tile shows the entity's icon (a plain entity: the cube).
    let icon = node(&r, &[inspector::HEAD, inspector::TILE, "icon"]);
    assert_eq!(r.tree().text(icon), Some("entity"));
    // The name is a field in the header, no longer a row of the grid.
    let name = node(&r, &[inspector::HEAD, inspector::NAME_ROW]);
    assert_eq!(
        r.studio().fields_text_for_tests(r.tree(), name).as_deref(),
        Some("Crate")
    );
    assert!(at(&r, &[inspector::GRID, inspector::NAME_ROW]).is_none());
    // The id under it, in the mono face, among all there is to see: not in Simple.
    assert!(at(&r, &[inspector::HEAD, inspector::ENTITY_ID]).is_none());
    let all = node(&r, &[inspector::HEAD, inspector::MODE, inspector::COMPLETE]);
    r.click_node(all, &[]);
    let id = node(&r, &[inspector::HEAD, inspector::ENTITY_ID]);
    assert_eq!(r.tree().text(id), Some("ent_crate"));
    assert_eq!(r.tree().style(id).unwrap().font_family, FontFamily::Mono);
    // The lock keeps the inspector on its entity while the selection moves.
    let lock = node(&r, &[inspector::HEAD, inspector::LOCK]);
    r.click_node(lock, &[]);
    r.click_row("ent_other", &[]);
    assert_eq!(r.selected(), ["ent_other"]);
    let id = node(&r, &[inspector::HEAD, inspector::ENTITY_ID]);
    assert_eq!(r.tree().text(id), Some("ent_crate"));
    assert!(at(&r, &[inspector::GRID, "c:Grip"]).is_some());
    // Unlocked, it follows the selection again.
    let lock = node(&r, &[inspector::HEAD, inspector::LOCK]);
    r.click_node(lock, &[]);
    let id = node(&r, &[inspector::HEAD, inspector::ENTITY_ID]);
    assert_eq!(r.tree().text(id), Some("ent_other"));
    assert!(at(&r, &[inspector::GRID, "c:Grip"]).is_none());
}

#[test]
fn property_filter_hides_other_rows() {
    let mut r = rig("canvas_filter", Lang::En);
    let all = grid_keys(&r);
    for key in ["c:transform", "c:Grip", "f:Grip.friction", "f:Health.hp"] {
        assert!(all.iter().any(|k| k == key), "{key} in {all:?}");
    }
    let filter = node(&r, &[inspector::HEAD, inspector::FILTER]);
    r.click_node(filter, &[]);
    r.type_text("fric");
    // A matching field keeps its component's header; every other row is hidden.
    assert_eq!(grid_keys(&r), ["c:Grip", "f:Grip.friction"]);
    // A component's name keeps all its fields.
    r.key(PKey::Char('A'), &[CTRL]);
    r.type_text("health");
    assert_eq!(grid_keys(&r), ["c:Health", "f:Health.hp", "f:Health.regen"]);
    // An empty filter shows every row again.
    r.key(PKey::Char('A'), &[CTRL]);
    r.key(PKey::Backspace, &[]);
    assert_eq!(grid_keys(&r), all);
}

#[test]
fn range_field_has_a_slider() {
    let mut r = rig("canvas_slider", Lang::En);
    // A small declared range gets a slider beside its number; a range that only guards the
    // value (mass, up to 10 000) and a field with none do not.
    let slider = node(&r, &[inspector::GRID, "f:Grip.friction", inspector::SLIDER]);
    assert!(at(&r, &[inspector::GRID, "f:Grip.friction", "f:Grip.friction"]).is_some());
    assert!(at(&r, &[inspector::GRID, "f:Grip.mass", inspector::SLIDER]).is_none());
    assert!(at(&r, &[inspector::GRID, "f:Health.hp", inspector::SLIDER]).is_none());
    // A drag along the track sets the value where it is released, as one command: the thumb's
    // centre ends under the pointer.
    let rect = r.tree().layout_abs_rect(slider).unwrap();
    let y = rect.y + rect.h / 2.0;
    let release = rect.x + rect.w * 0.75;
    press_drag_release(&mut r, (rect.x + rect.w * 0.25, y), (release, y));
    let v = number(&r, "f:Grip.friction");
    assert!(v > 0.7 && v < 0.8, "{v}");
    let thumb = node(
        &r,
        &[
            inspector::GRID,
            "f:Grip.friction",
            inspector::SLIDER,
            "thumb",
        ],
    );
    let t = r.tree().layout_abs_rect(thumb).unwrap();
    assert!(
        (t.x + t.w / 2.0 - release).abs() < 1.5,
        "thumb at {} for {release}",
        t.x + t.w / 2.0
    );
    undo(&mut r);
    assert!((number(&r, "f:Grip.friction") - 0.5).abs() < 1e-9);
    assert!(
        r.scene_text().contains("friction: 0.5,"),
        "{}",
        r.scene_text()
    );
}

#[test]
fn stepper_changes_by_one_step() {
    let mut r = rig("canvas_stepper", Lang::En);
    // A whole number steps by one.
    let up = node(&r, &[inspector::GRID, "f:Health.hp", inspector::STEP_UP]);
    r.click_node(up, &[]);
    assert!((number(&r, "f:Health.hp") - 6.0).abs() < 1e-9);
    let down = node(&r, &[inspector::GRID, "f:Health.hp", inspector::STEP_DOWN]);
    r.click_node(down, &[]);
    r.click_node(down, &[]);
    assert!((number(&r, "f:Health.hp") - 4.0).abs() < 1e-9);
    // Each press is one undo step.
    undo(&mut r);
    assert!((number(&r, "f:Health.hp") - 5.0).abs() < 1e-9);
    // A declared step (0.1 kg), the unit beside the number.
    assert!(at(&r, &[inspector::GRID, "f:Grip.mass", inspector::UNIT]).is_some());
    let up = node(&r, &[inspector::GRID, "f:Grip.mass", inspector::STEP_UP]);
    r.click_node(up, &[]);
    assert!((number(&r, "f:Grip.mass") - 1.1).abs() < 1e-9);
    // A slider's field has no steppers.
    assert!(at(
        &r,
        &[inspector::GRID, "f:Grip.friction", inspector::STEP_UP]
    )
    .is_none());
}

#[test]
fn out_of_range_shows_code_link() {
    let mut r = rig("canvas_range", Lang::En);
    let code = crate::errors::FIELD_OUT_OF_RANGE.code.to_string();
    // The line under the field names the range and links its code.
    let hint = format!("h:{}", "f:Grip.bounce");
    let link = node(&r, &[inspector::GRID, &hint, inspector::LINK]);
    assert_eq!(r.tree().text(link), Some(code.as_str()));
    assert!(at(&r, &[inspector::GRID, "h:f:Grip.friction"]).is_none());
    // The link writes the problem as one console line naming the entity and selects it; a
    // second press (after showing another entity) selects the same line, no new one.
    let lines = |r: &Rig| -> Vec<u64> {
        r.studio()
            .shared()
            .diagnostics
            .iter()
            .filter(|d| d.code == code && d.entity.as_deref() == Some("ent_crate"))
            .map(|d| d.id)
            .collect()
    };
    assert!(lines(&r).is_empty());
    for _ in 0..2 {
        let link = node(&r, &[inspector::GRID, &hint, inspector::LINK]);
        r.click_node(link, &[]);
        let found = lines(&r);
        assert_eq!(found.len(), 1, "{found:?}");
        let focus = *r.studio().shared().console_focus;
        assert_eq!(focus.map(|(_, i)| i), Some(found[0]));
        r.click_row("ent_other", &[]);
        r.click_row("ent_crate", &[]);
    }
    // A value put back inside the range drops the line under the field.
    let bounce = node(&r, &[inspector::GRID, "f:Grip.bounce", "f:Grip.bounce"]);
    r.click_node(bounce, &[]);
    r.key(PKey::Up, &[]);
    assert!(at(&r, &[inspector::GRID, &hint]).is_none());
    assert!(number(&r, "f:Grip.bounce") >= 0.0);
}

#[test]
fn number_fields_use_the_mono_face() {
    let r = rig("canvas_mono", Lang::En);
    for (row, id) in [
        ("f:Health.hp", "f:Health.hp"),
        ("f:transform.position", "f:transform.position#1"),
        ("f:Grip.friction", "f:Grip.friction"),
    ] {
        let value = node(&r, &[inspector::GRID, row, id, "value"]);
        let style = r.tree().style(value).unwrap();
        assert_eq!(style.font_family, FontFamily::Mono, "{id}");
        assert!(style.tabular, "{id}");
        assert_eq!(style.font_size, 13, "{id}");
    }
    // Labels stay in the interface face.
    let label = node(&r, &[inspector::GRID, "f:Health.hp", "label"]);
    assert_eq!(r.tree().style(label).unwrap().font_family, FontFamily::Ui);
}

#[test]
fn the_inspector_matches_the_canvas_goldens() {
    use crate::tests::golden;
    for (lang, tag) in [(Lang::En, "en"), (Lang::Es, "es")] {
        let r = rig(&format!("canvas_golden_{tag}"), lang);
        golden(&format!("studio_inspector_canvas_{tag}_dark"), &r.s.png());
    }
}
