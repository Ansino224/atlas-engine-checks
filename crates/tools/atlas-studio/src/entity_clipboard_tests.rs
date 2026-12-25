//! Several entities at once (package SA-11, findings 19, 20 and 44 of the Studio audit of
//! 2026-12-02): delete, duplicate and reparent are one undo step, copies end selected, the undo
//! of a delete selects what it restores, and entities are copied, cut, pasted and selected with
//! the usual keys, only where no text field has the focus.

use atlas_platform::{ButtonState, Key as PKey, MouseButton, PlatformEvent};
use atlas_project::EntityRow;
use atlas_ui::LocalKey;

use crate::panels::hierarchy;
use crate::studio_support::{Rig, CTRL, SCENE};

fn press(r: &mut Rig, c: char) {
    r.key(PKey::Char(c), &[CTRL]);
    r.settle();
}

fn undo(r: &mut Rig) {
    press(r, 'Z');
}

fn select(r: &mut Rig, ids: &[&str]) {
    for (i, id) in ids.iter().enumerate() {
        let held: &[PKey] = if i == 0 { &[] } else { &[CTRL] };
        r.click_row(id, held);
    }
    assert_eq!(r.selected().len(), ids.len());
}

fn rows(r: &Rig) -> Vec<EntityRow> {
    let p = r.studio().shared().project.as_ref().unwrap();
    p.scene().unwrap().entities().to_vec()
}

fn row(r: &Rig, id: &str) -> EntityRow {
    rows(r).into_iter().find(|e| e.id == id).expect(id)
}

fn codes(r: &Rig) -> Vec<String> {
    let said = &r.studio().shared().diagnostics;
    said.iter().map(|d| d.code.clone()).collect()
}

fn mouse(button: MouseButton, down: bool) -> PlatformEvent {
    PlatformEvent::MouseButton {
        button,
        state: if down {
            ButtonState::Pressed
        } else {
            ButtonState::Released
        },
    }
}

fn to(at: (f32, f32)) -> PlatformEvent {
    PlatformEvent::MouseMove {
        x: f64::from(at.0),
        y: f64::from(at.1),
    }
}

fn name_at(r: &Rig, id: &str) -> (f32, f32) {
    let node = r.row(id);
    r.centre(r.under(node, &[hierarchy::NAME]).unwrap())
}

/// Drags the name of `from` onto the row `onto`.
fn drag(r: &mut Rig, from: &str, onto: &str) {
    let (a, b) = (name_at(r, from), name_at(r, onto));
    r.events(&[to(a), mouse(MouseButton::Left, true)]);
    for i in 1..=6 {
        #[expect(clippy::cast_precision_loss, reason = "a small step count")]
        let t = i as f32 / 6.0;
        r.events(&[to((a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t))]);
    }
    r.events(&[mouse(MouseButton::Left, false)]);
    r.settle();
}

/// Opens the context menu of a row and clicks one of its items.
fn menu(r: &mut Rig, id: &str, item: &str) {
    let at = name_at(r, id);
    r.events(&[
        to(at),
        mouse(MouseButton::Right, true),
        mouse(MouseButton::Right, false),
    ]);
    r.settle();
    let h = r.panel(hierarchy::ID).unwrap();
    let node = r.under(h, &[hierarchy::MENU, item]).expect(item);
    r.click_node(node, &[]);
    r.settle();
}

#[test]
fn deleting_several_is_one_undo_step() {
    let mut r = Rig::new("delete_several");
    // A child of a selected one goes with it, once.
    select(&mut r, &["ent_gamma", "ent_alpha", "ent_bravo"]);
    r.key(PKey::Delete, &[]);
    r.settle();
    assert_eq!(r.entity_count(), 1, "{:?}", codes(&r));
    undo(&mut r);
    assert_eq!(r.scene_text(), SCENE, "one undo brings all of them back");
    select(&mut r, &["ent_world", "ent_alpha", "ent_gamma"]);
    r.key(PKey::Delete, &[]);
    r.settle();
    assert_eq!(r.entity_count(), 0, "{:?}", codes(&r));
    assert_eq!(codes(&r), Vec::<String>::new());
    undo(&mut r);
    assert_eq!(r.scene_text(), SCENE);
}

#[test]
fn duplicating_several_selects_every_copy() {
    let mut r = Rig::new("duplicate_several");
    select(&mut r, &["ent_gamma", "ent_alpha"]);
    press(&mut r, 'D');
    let copies = r.selected();
    assert_eq!(copies.len(), 2, "{copies:?}");
    let mut names: Vec<_> = copies.iter().map(|id| row(&r, id).name.unwrap()).collect();
    names.sort();
    assert_eq!(names, ["Alpha (2)", "Gamma (2)"]);
    undo(&mut r);
    assert_eq!(r.scene_text(), SCENE, "one undo takes every copy back");
}

#[test]
fn two_selected_entities_are_duplicated_as_one_copy_and_one_undo_step() {
    let scene = "//! atlas scene 1
{
  entities: [
    { id: \"ent_door1\", name: \"Door\", Door: { lever: { ref: \"ent_lever1\" } } },
    { id: \"ent_lever1\", name: \"Lever\" },
  ],
}
";
    let mut r = Rig::with(
        "duplicate_linked",
        scene,
        (1280, 720),
        crate::strings::Lang::En,
        crate::session::ThemeChoice::Dark,
    );
    select(&mut r, &["ent_lever1", "ent_door1"]);
    press(&mut r, 'D');
    let copies = r.selected();
    assert_eq!(copies.len(), 2, "{:?}", codes(&r));
    let lever_of = |r: &Rig, id: &str| {
        let fields = row(r, id).fields;
        let (_, door) = fields.into_iter().find(|(n, _)| n == "Door").unwrap();
        door.field("lever").unwrap().field("ref").cloned()
    };
    let named = |id: &str| Some(atlas_reflect::Value::Str(id.to_owned()));
    let door = copies
        .iter()
        .find(|id| !row(&r, id).fields.is_empty())
        .unwrap();
    let lever = copies.iter().find(|id| *id != door).unwrap();
    assert_eq!(lever_of(&r, door), named(lever), "the copied lever");
    assert_eq!(lever_of(&r, "ent_door1"), named("ent_lever1"));
    undo(&mut r);
    assert_eq!(r.scene_text(), scene, "one undo takes both back");
    r.click_row("ent_door1", &[]);
    press(&mut r, 'D');
    let alone = r.selected();
    assert_eq!(lever_of(&r, &alone[0]), named("ent_lever1"));
}

#[test]
fn reparenting_several_is_one_undo_step() {
    let mut r = Rig::new("reparent_several");
    select(&mut r, &["ent_alpha", "ent_bravo"]);
    drag(&mut r, "ent_bravo", "ent_gamma");
    for id in ["ent_alpha", "ent_bravo"] {
        assert_eq!(row(&r, id).parent.as_deref(), Some("ent_gamma"), "{id}");
    }
    undo(&mut r);
    assert_eq!(r.scene_text(), SCENE);
    // A row that is not of the selection moves alone.
    select(&mut r, &["ent_alpha", "ent_bravo"]);
    drag(&mut r, "ent_gamma", "ent_alpha");
    assert_eq!(row(&r, "ent_gamma").parent.as_deref(), Some("ent_alpha"));
    assert_eq!(row(&r, "ent_bravo").parent.as_deref(), Some("ent_world"));
    undo(&mut r);
    // None of the selected ones is a place to drop the selection, nor is what is under them.
    select(&mut r, &["ent_gamma", "ent_world"]);
    drag(&mut r, "ent_gamma", "ent_alpha");
    assert_eq!(r.scene_text(), SCENE);
    assert_eq!(codes(&r), Vec::<String>::new());
}

#[test]
fn the_reparent_menu_moves_the_whole_selection() {
    let mut r = Rig::new("reparent_menu_several");
    select(&mut r, &["ent_alpha", "ent_bravo"]);
    menu(&mut r, "ent_bravo", "reparent");
    let h = r.panel(hierarchy::ID).unwrap();
    for id in ["ent_alpha", "ent_bravo"] {
        assert!(
            r.under(h, &[hierarchy::TARGETS, "box", "picks", id])
                .is_none(),
            "{id}"
        );
    }
    let target = r
        .under(h, &[hierarchy::TARGETS, "box", "picks", "ent_gamma"])
        .unwrap();
    r.click_node(target, &[]);
    r.settle();
    for id in ["ent_alpha", "ent_bravo"] {
        assert_eq!(row(&r, id).parent.as_deref(), Some("ent_gamma"), "{id}");
    }
    undo(&mut r);
    assert_eq!(r.scene_text(), SCENE);
    menu(&mut r, "ent_bravo", "reparent");
    let h = r.panel(hierarchy::ID).unwrap();
    let root = r
        .under(h, &[hierarchy::TARGETS, "box", "picks", hierarchy::ROOT])
        .unwrap();
    r.click_node(root, &[]);
    r.settle();
    for id in ["ent_alpha", "ent_bravo"] {
        assert_eq!(row(&r, id).parent, None, "{id}");
    }
}

#[test]
fn undo_of_a_delete_selects_what_it_restores() {
    let mut r = Rig::new("undo_delete_selects");
    select(&mut r, &["ent_gamma", "ent_world"]);
    r.key(PKey::Delete, &[]);
    r.settle();
    assert_eq!(r.selected(), Vec::<String>::new());
    undo(&mut r);
    assert_eq!(
        r.selected(),
        ["ent_world", "ent_gamma"],
        "what was deleted, not what is under it"
    );
    // An undo that restores nothing leaves the selection as it is.
    r.click_row("ent_alpha", &[]);
    press(&mut r, 'D');
    r.click_row("ent_gamma", &[]);
    undo(&mut r);
    assert_eq!(r.selected(), ["ent_gamma"]);
}

#[test]
fn entities_copy_and_paste_with_new_ids_and_their_relations() {
    let mut r = Rig::new("copy_paste");
    select(&mut r, &["ent_gamma", "ent_world"]);
    press(&mut r, 'C');
    assert_eq!(r.scene_text(), SCENE, "a copy changes nothing");
    r.click_row("ent_alpha", &[]);
    press(&mut r, 'V');
    assert_eq!(r.entity_count(), 8, "{:?}", codes(&r));
    let pasted = r.selected();
    assert_eq!(pasted.len(), 2, "every pasted root is selected: {pasted:?}");
    let old: Vec<String> = ["ent_world", "ent_alpha", "ent_bravo", "ent_gamma"]
        .map(str::to_owned)
        .to_vec();
    assert!(pasted.iter().all(|id| !old.contains(id)));
    for id in &pasted {
        // Beside the selected entity: under its parent, right after it.
        assert_eq!(row(&r, id).parent.as_deref(), Some("ent_world"));
    }
    let all = rows(&r);
    let at = |id: &str| all.iter().position(|e| e.id == id).unwrap();
    assert_eq!(at(&pasted[0]), at("ent_alpha") + 1);
    let world = row(&r, &pasted[0]);
    assert_eq!(world.name.as_deref(), Some("World"));
    let mut under: Vec<_> = all
        .iter()
        .filter(|e| e.parent.as_deref() == Some(world.id.as_str()))
        .map(|e| e.name.clone().unwrap())
        .collect();
    under.sort();
    assert_eq!(under, ["Alpha", "Beta"], "the relations inside the copy");
    let copy = all
        .iter()
        .find(|e| e.parent.as_deref() == Some(world.id.as_str()) && !e.fields.is_empty())
        .unwrap();
    assert_eq!(copy.fields, row(&r, "ent_alpha").fields);
    undo(&mut r);
    assert_eq!(r.scene_text(), SCENE, "one undo takes the paste back");

    // Another scene of the project, and nothing selected: the last root.
    let text = r.s.app_mut().clipboard_for_tests().unwrap();
    let mut other = Rig::with(
        "copy_paste_other",
        "//! atlas scene 1\n{\n  entities: [\n    { id: \"ent_alone\", name: \"Alone\" },\n  ],\n}\n",
        (1280, 720),
        crate::strings::Lang::En,
        crate::session::ThemeChoice::Dark,
    );
    other.s.app_mut().copy(&text);
    other.click_row("ent_alone", &[]);
    other.s.app_mut().shared_mut().selection.clear();
    press(&mut other, 'V');
    assert_eq!(other.entity_count(), 5, "{:?}", codes(&other));
    assert_eq!(rows(&other)[0].id, "ent_alone");
    assert_eq!(other.selected().len(), 2);
}

#[test]
fn cut_takes_the_selection_away_as_one_undo_step_and_paste_puts_it_back() {
    let mut r = Rig::new("cut");
    select(&mut r, &["ent_gamma", "ent_bravo"]);
    press(&mut r, 'X');
    assert_eq!(r.entity_count(), 2, "{:?}", codes(&r));
    press(&mut r, 'V');
    assert_eq!(r.entity_count(), 4);
    undo(&mut r);
    undo(&mut r);
    assert_eq!(r.scene_text(), SCENE);
    // With nothing selected the keys do nothing and say nothing.
    r.s.app_mut().shared_mut().selection.clear();
    r.settle();
    press(&mut r, 'X');
    press(&mut r, 'C');
    assert_eq!(r.scene_text(), SCENE);
    assert_eq!(codes(&r), Vec::<String>::new());
}

#[test]
fn the_row_menu_cuts_copies_pastes_and_selects_all() {
    let mut r = Rig::new("clip_menu");
    menu(&mut r, "ent_alpha", "copy");
    menu(&mut r, "ent_gamma", "paste");
    assert_eq!(r.entity_count(), 5, "{:?}", codes(&r));
    let copy = r.selected();
    assert_eq!(row(&r, &copy[0]).name.as_deref(), Some("Alpha"));
    assert_eq!(row(&r, &copy[0]).parent, None);
    menu(&mut r, "ent_gamma", "cut");
    assert_eq!(r.entity_count(), 4);
    menu(&mut r, "ent_world", "select_all");
    assert_eq!(r.selected().len(), 4);
}

#[test]
fn the_palette_lists_the_clipboard_commands_and_pastes() {
    let mut r = Rig::new("clip_palette");
    r.click_row("ent_gamma", &[]);
    press(&mut r, 'C');
    press(&mut r, 'K');
    r.type_text("Paste");
    r.settle();
    let found = r.studio().palette_results().to_vec();
    assert!(
        found.iter().any(|id| id == "scene.entity.paste"),
        "{found:?}"
    );
    let at = found
        .iter()
        .position(|id| id == "scene.entity.paste")
        .unwrap();
    for _ in 0..at {
        r.key(PKey::Down, &[]);
    }
    r.key(PKey::Enter, &[]);
    r.settle();
    assert_eq!(r.entity_count(), 5, "{:?}", codes(&r));
}

#[test]
fn select_all_takes_every_entity_or_the_rows_the_filter_shows() {
    let mut r = Rig::new("select_all");
    r.click_row("ent_gamma", &[]);
    press(&mut r, 'A');
    assert_eq!(
        r.selected(),
        ["ent_world", "ent_alpha", "ent_bravo", "ent_gamma"]
    );
    assert_eq!(
        r.studio().shared().selection.primary(),
        Some("ent_gamma"),
        "the inspector stays on what it showed"
    );
    // The view has the focus.
    r.s.app_mut().shared_mut().selection.clear();
    let content = r.panel(crate::viewport::panel::ID).unwrap();
    let view = crate::viewport::panel::view_node(r.tree(), content).unwrap();
    r.click_node(view, &[]);
    r.s.app_mut().shared_mut().selection.clear();
    press(&mut r, 'A');
    assert_eq!(r.selected().len(), 4);
    // A filter: what it shows, and its text keeps the key while it has the focus.
    let h = r.panel(hierarchy::ID).unwrap();
    let filter = r
        .under(h, &[hierarchy::filter::BAR, hierarchy::FILTER])
        .unwrap();
    r.click_node(filter, &[]);
    r.s.app_mut().shared_mut().selection.clear();
    r.type_text("gam");
    r.settle();
    press(&mut r, 'A');
    assert_eq!(r.selected(), Vec::<String>::new(), "the field's own key");
    r.click_row("ent_gamma", &[]);
    press(&mut r, 'A');
    assert_eq!(r.selected(), ["ent_gamma"]);
}

#[test]
fn the_keys_are_of_the_field_and_of_the_other_panels_too() {
    let mut r = Rig::new("clip_keys");
    r.click_row("ent_gamma", &[]);
    // Renaming: the field's text is cut, not the entity.
    r.key(PKey::F(2), &[]);
    r.settle();
    press(&mut r, 'A');
    press(&mut r, 'X');
    assert_eq!(r.entity_count(), 4);
    assert_eq!(
        r.s.app_mut().clipboard_for_tests().as_deref(),
        Some("Gamma")
    );
    r.key(PKey::Escape, &[]);
    r.settle();
    // A press in the inspector: its keys are not the hierarchy's.
    let i = r.slot(crate::panels::inspector::ID).unwrap();
    let content = r
        .tree()
        .children(i)
        .find(|c| r.tree().local_key(*c) == Some(LocalKey::named(crate::panel::CONTENT)))
        .unwrap();
    r.click_node(content, &[]);
    press(&mut r, 'X');
    assert_eq!(r.entity_count(), 4);
}

#[test]
fn pasting_damaged_text_is_refused_with_a_code() {
    let mut r = Rig::new("paste_damaged");
    r.click_row("ent_gamma", &[]);
    for text in [
        "hello",
        "//! atlas component 1\n{ Health: { hp: 1 } }\n",
        "//! atlas entities 1\n{ entities: [ { id: \"ent_aaaaa\", name: \"\" } ] }\n",
    ] {
        r.s.app_mut().copy(text);
        let before = codes(&r).len();
        press(&mut r, 'V');
        assert_eq!(codes(&r)[before..], ["ATL-PROJECT-0033"], "{text}");
        assert_eq!(r.scene_text(), SCENE);
        assert_eq!(r.selected(), ["ent_gamma"]);
    }
    let said = r.studio().shared().diagnostics.last().unwrap();
    assert!(said.fix.is_some(), "it says what to do");
}
