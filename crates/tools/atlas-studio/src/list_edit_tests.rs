//! The inspector's list editor and add menu (L-studio-37): a list of structs or of text is
//! edited item by item (add, remove, move, each field), each change one undo step; the add
//! component menu scrolls and filters by a search field.

use atlas_platform::Key as PKey;
use atlas_ui::UiNode;

use crate::panels::inspector::{self, RowKind};
use crate::session::ThemeChoice;
use crate::strings::Lang;
use crate::studio_support::{Rig, CTRL};

/// A body with two collider parts (radius 0.5 and 0.25) and an unregistered list of text.
const SCENE: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_solid\", name: \"Body\", Colliders: { parts: [{ shape: \"box\", half_extents: { x: 0.5, y: 0.5, z: 0.5 }, radius: 0.5, half_height: 0.0, position: { x: 0.0, y: 0.0, z: 0.0 }, rotation: { x: 0.0, y: 0.0, z: 0.0, w: 1.0 }, friction: 0.5, restitution: 0.0, density: 1000.0, sensor: false, layers: \"\", mask: \"\" }, { shape: \"sphere\", half_extents: { x: 0.5, y: 0.5, z: 0.5 }, radius: 0.25, half_height: 0.0, position: { x: 0.0, y: 1.0, z: 0.0 }, rotation: { x: 0.0, y: 0.0, z: 0.0, w: 1.0 }, friction: 0.5, restitution: 0.0, density: 1000.0, sensor: true, layers: \"\", mask: \"\" }] } },
    { id: \"ent_names\", name: \"Names\", Names: { list: [\"a\", \"b\", \"c\"] } },
    { id: \"ent_gamma\", name: \"Gamma\" },
  ],
}
";

fn rig(test: &str, size: (u32, u32)) -> Rig {
    Rig::with(test, SCENE, size, Lang::En, ThemeChoice::Dark)
}

fn node(r: &Rig, path: &[&str]) -> UiNode {
    let i = r.panel(inspector::ID).expect("inspector");
    let mut full = vec![inspector::GRID];
    full.extend_from_slice(path);
    r.under(i, &full)
        .unwrap_or_else(|| panic!("no node {path:?}"))
}

fn type_into(r: &mut Rig, path: &[&str], value: &str) {
    let n = node(r, path);
    r.click_node(n, &[]);
    let n = node(r, path);
    r.click_node(n, &[]);
    r.key(PKey::Char('A'), &[CTRL]);
    r.type_text(value);
    r.key(PKey::Enter, &[]);
}

/// Undoes one step from the hierarchy and checks the scene is `want` again.
fn undo_to(r: &mut Rig, row: &str, want: &str) {
    // What the Edit menu's Undo runs (a click on a row right after a click elsewhere would be
    // a double click, which renames the row in place).
    {
        let shared = r.s.app_mut().shared_mut();
        let done = shared.project.as_mut().map(crate::project::Project::undo);
        assert!(matches!(done, Some(Ok(true))), "{done:?}");
        shared.changed = true;
    }
    r.settle();
    assert_eq!(r.scene_text(), want, "one undo step");
    assert_eq!(r.selected(), [row], "the entity stays selected");
}

/// The radius of each part, in order, as the scene text has them.
fn radii(r: &Rig) -> Vec<String> {
    r.scene_text()
        .split("radius: ")
        .skip(1)
        .map(|s| s.split(',').next().unwrap_or_default().to_owned())
        .collect()
}

#[test]
fn a_list_of_structs_is_edited_item_by_item_in_one_undo_step() {
    let mut r = rig("list-structs", (1280, 1080));
    r.click_row("ent_solid", &[]);
    let rows = r.inspector_rows();
    let list = rows
        .iter()
        .find(|row| row.key == "f:Colliders.parts")
        .expect("the list row");
    assert!(
        matches!(list.kind, RowKind::List { len: 2, .. }),
        "{list:?}"
    );
    assert!(rows.iter().any(|row| row.key == "f:Colliders.parts[1]"));
    let radius = rows
        .iter()
        .find(|row| row.key == "f:Colliders.parts[1].radius")
        .expect("a field of the second part");
    assert_eq!(radius.path().as_deref(), Some("Colliders.parts[1].radius"));
    assert_eq!(radius.number(None), Some(0.25));
    // The fields of a part are edited by their kind, like a component's.
    assert!(rows
        .iter()
        .any(|row| row.key == "f:Colliders.parts[0].position"
            && matches!(row.kind, RowKind::Vector(_))));
    assert!(rows
        .iter()
        .any(|row| row.key == "f:Colliders.parts[0].sensor"
            && matches!(row.kind, RowKind::Scalar(atlas_reflect::Value::Bool(false)))));

    // One field of one item: one command, one undo step.
    let start = r.scene_text();
    let id = "f:Colliders.parts[1].radius";
    type_into(&mut r, &[id, id], "2");
    assert_eq!(radii(&r), ["0.5", "2.0"]);
    undo_to(&mut r, "ent_solid", &start);

    // Add duplicates the last item.
    let add = node(&r, &["f:Colliders.parts", "item_add"]);
    r.click_node(add, &[]);
    assert_eq!(radii(&r), ["0.5", "0.25", "0.25"]);
    undo_to(&mut r, "ent_solid", &start);

    // Move the second item up.
    let up = node(&r, &["f:Colliders.parts[1]", "item_up"]);
    r.click_node(up, &[]);
    assert_eq!(radii(&r), ["0.25", "0.5"]);
    undo_to(&mut r, "ent_solid", &start);

    // Move the first item down.
    let down = node(&r, &["f:Colliders.parts[0]", "item_down"]);
    r.click_node(down, &[]);
    assert_eq!(radii(&r), ["0.25", "0.5"]);
    undo_to(&mut r, "ent_solid", &start);

    // Remove the first item.
    let remove = node(&r, &["f:Colliders.parts[0]", "item_remove"]);
    r.click_node(remove, &[]);
    assert_eq!(radii(&r), ["0.25"]);
    undo_to(&mut r, "ent_solid", &start);
}

#[test]
fn a_list_of_text_is_edited_item_by_item() {
    let mut r = rig("list-text", (1280, 720));
    r.click_row("ent_names", &[]);
    let start = r.scene_text();
    let item = "f:Names.list[1]";
    let field = node(&r, &[item, item]);
    r.click_node(field, &[]);
    r.key(PKey::Char('A'), &[CTRL]);
    r.type_text("z");
    r.key(PKey::Enter, &[]);
    assert!(
        r.scene_text().contains("list: [\"a\", \"z\", \"c\"]"),
        "{}",
        r.scene_text()
    );
    undo_to(&mut r, "ent_names", &start);

    let remove = node(&r, &["f:Names.list[0]", "item_remove"]);
    r.click_node(remove, &[]);
    assert!(
        r.scene_text().contains("list: [\"b\", \"c\"]"),
        "{}",
        r.scene_text()
    );
    undo_to(&mut r, "ent_names", &start);

    let down = node(&r, &["f:Names.list[1]", "item_down"]);
    r.click_node(down, &[]);
    assert!(
        r.scene_text().contains("list: [\"a\", \"c\", \"b\"]"),
        "{}",
        r.scene_text()
    );
    undo_to(&mut r, "ent_names", &start);
    // The last item has no way down and the first none up.
    let i = r.panel(inspector::ID).unwrap();
    assert!(r
        .under(i, &[inspector::GRID, "f:Names.list[2]", "item_down"])
        .is_none());
    assert!(r
        .under(i, &[inspector::GRID, "f:Names.list[0]", "item_up"])
        .is_none());
}

#[test]
fn add_menu_scrolls_and_filters() {
    let (w, h) = (1280, 720);
    let mut r = rig("add-menu", (w, h));
    r.click_row("ent_gamma", &[]);
    let add = node(&r, &["r:add", "add"]);
    r.click_node(add, &[]);
    let i = r.panel(inspector::ID).unwrap();
    let menu = r.under(i, &[inspector::ADD_MENU]).expect("the add menu");
    let rect = r.tree().layout_abs_rect(menu).unwrap();
    assert_eq!(r.tree().is_visible(menu), Some(true), "the menu is open");
    #[expect(clippy::cast_precision_loss, reason = "a window size")]
    let (w, h) = (w as f32, h as f32);
    assert!(
        rect.y >= 0.0 && rect.y + rect.h <= h && rect.x + rect.w <= w,
        "the menu fits the window: {rect:?}"
    );
    let list = r
        .under(menu, &[inspector::ADD_BOX, inspector::ADD_LIST])
        .expect("the list of the menu");
    let max = r.tree().scroll_max(list).unwrap_or([0.0, 0.0]);
    assert!(max[1] > 0.0, "more components than fit: the list scrolls");
    let all = r.tree().children(list).count();

    // Typing filters: the search field has the focus when the menu opens.
    r.type_text("tag");
    let menu = r.under(i, &[inspector::ADD_MENU]).unwrap();
    let list = r
        .under(menu, &[inspector::ADD_BOX, inspector::ADD_LIST])
        .unwrap();
    let shown = r.tree().children(list).count();
    assert!(shown >= 1 && shown < all, "{shown} of {all}");
    assert!(r.under(list, &["Health"]).is_none(), "filtered out");
    let item = r.under(list, &["Tag"]).expect("Tag matches");
    r.click_node(item, &[]);
    assert!(r.scene_text().contains("Tag"), "{}", r.scene_text());
    let menu = r.under(i, &[inspector::ADD_MENU]).unwrap();
    assert_eq!(
        r.tree().is_visible(menu),
        Some(false),
        "a choice closes the menu"
    );
}
