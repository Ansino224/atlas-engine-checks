//! Multi-object editing in the inspector (QL-1 of qol-coverage, studio-panel-set section 3.1):
//! with several entities selected the inspector shows the components they all have, a mixed
//! value where they differ, and one change writes every selected entity as one undo step.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::time::{Duration, Instant};

use atlas_platform::Key as PKey;
use atlas_ui::UiNode;

use crate::panels::inspector::{self, common_rows, Mode, RowKind};
use crate::session::ThemeChoice;
use crate::strings::Lang;
use crate::studio_support::{Rig, CTRL, FRAME};

/// Three entities: `Health` on all, `Tag` on the first and the third, `pos` on the first two.
const SCENE: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_first\", name: \"One\", Health: { hp: 5, regen: 0.5 }, Tag: { label: \"a\" }, pos: [1.0, 2.0, 3.0] },
    { id: \"ent_second\", name: \"Two\", Health: { hp: 7, regen: 0.5 }, pos: [1.0, 9.0, 3.0] },
    { id: \"ent_third\", name: \"Three\", Health: { hp: 5, regen: 0.5 }, Tag: { label: \"b\" } },
  ],
}
";

fn rig(test: &str) -> Rig {
    Rig::with(test, SCENE, (1280, 720), Lang::En, ThemeChoice::Dark)
}

/// Selects `ids` by clicking the first row and `Ctrl`-clicking the others.
fn select(r: &mut Rig, ids: &[&str]) {
    for (i, id) in ids.iter().enumerate() {
        let held: &[PKey] = if i == 0 { &[] } else { &[CTRL] };
        r.click_row(id, held);
    }
}

fn grid_row(r: &Rig, row: &str) -> Option<UiNode> {
    let i = r.panel(inspector::ID)?;
    r.under(i, &[inspector::GRID, row])
}

fn field(r: &Rig, row: &str, field: &str) -> UiNode {
    let i = r.panel(inspector::ID).expect("inspector");
    r.under(i, &[inspector::GRID, row, field])
        .unwrap_or_else(|| panic!("no field {row}/{field}"))
}

/// The text a number box shows (the text of its field while it is typed into, as it stays
/// after `Enter`).
fn shown(r: &Rig, row: &str, id: &str) -> String {
    let b = field(r, row, id);
    match r.under(b, &["value"]) {
        Some(v) => r.tree().text(v).unwrap_or_default().to_owned(),
        None => r
            .studio()
            .fields_text_for_tests(r.tree(), b)
            .unwrap_or_default(),
    }
}

/// The number a box shows.
fn shown_number(r: &Rig, row: &str, id: &str) -> f64 {
    let t = shown(r, row, id);
    t.parse()
        .unwrap_or_else(|_| panic!("{row}/{id} shows {t:?}"))
}

fn mixed_text(r: &Rig) -> String {
    r.studio().shared().text("inspector.mixed", &[])
}

/// Double-clicks a number (it turns into a text field), types `value` and commits it.
fn type_into(r: &mut Rig, row: &str, id: &str, value: &str) {
    let n = field(r, row, id);
    r.click_node(n, &[]);
    let n = field(r, row, id);
    r.click_node(n, &[]);
    r.key(PKey::Char('A'), &[CTRL]);
    r.type_text(value);
    r.key(PKey::Enter, &[]);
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

#[test]
fn shows_only_components_all_selected_have() {
    let mut r = rig("multi-common");
    select(&mut r, &["ent_first", "ent_second"]);
    assert!(grid_row(&r, "c:Health").is_some(), "Health is on both");
    assert!(grid_row(&r, "f:Health.hp").is_some());
    assert!(grid_row(&r, "f:pos").is_some(), "pos is on both");
    assert!(grid_row(&r, "c:Tag").is_none(), "Tag is on the first only");
    assert!(grid_row(&r, "f:Tag.label").is_none());
    assert!(grid_row(&r, "r:add").is_some());

    select(&mut r, &["ent_first", "ent_third"]);
    assert!(grid_row(&r, "c:Tag").is_some(), "Tag is on both");
    assert!(grid_row(&r, "f:pos").is_none(), "pos is on the first only");

    // The rows without a window: the first entity's rows that every other one has too.
    let p = r.studio().shared().project.as_ref().unwrap();
    let scene = p.scene().unwrap();
    let all: Vec<_> = ["ent_first", "ent_second", "ent_third"]
        .iter()
        .map(|id| scene.entity(id).unwrap())
        .collect();
    let rows = common_rows(&all, p.components(), &BTreeSet::new(), Mode::Complete);
    let keys: Vec<&str> = rows.iter().map(|r| r.key.as_str()).collect();
    assert_eq!(
        keys,
        [
            "r:name",
            "c:Health",
            "f:Health.hp",
            "f:Health.regen",
            "r:add"
        ]
    );
}

#[test]
fn differing_values_show_as_mixed() {
    let mut r = rig("multi-mixed");
    select(&mut r, &["ent_first", "ent_second"]);
    let mixed = mixed_text(&r);
    assert_ne!(mixed, "inspector.mixed", "the catalogue has the mixed mark");
    assert_eq!(shown(&r, "f:Health.hp", "f:Health.hp"), mixed);
    assert_eq!(shown(&r, "f:Health.regen", "f:Health.regen"), "0.5");
    // A vector is mixed per axis.
    assert_eq!(shown(&r, "f:pos", "f:pos#0"), "1");
    assert_eq!(shown(&r, "f:pos", "f:pos#1"), mixed);
    assert_eq!(shown(&r, "f:pos", "f:pos#2"), "3");

    let p = r.studio().shared().project.as_ref().unwrap();
    let scene = p.scene().unwrap();
    let both = [
        scene.entity("ent_first").unwrap(),
        scene.entity("ent_second").unwrap(),
    ];
    let rows = common_rows(&both, p.components(), &BTreeSet::new(), Mode::Complete);
    let row = |k: &str| rows.iter().find(|r| r.key == k).unwrap();
    assert!(row("r:name").is_mixed(None), "the names differ");
    assert!(row("f:Health.hp").is_mixed(None));
    assert!(!row("f:Health.regen").is_mixed(None));
    assert!(!row("c:Health").is_mixed(None));
    let pos = row("f:pos");
    assert!(matches!(pos.kind, RowKind::Vector(_)));
    assert_eq!(
        [
            pos.is_mixed(Some(0)),
            pos.is_mixed(Some(1)),
            pos.is_mixed(Some(2))
        ],
        [false, true, false]
    );
    assert!(pos.is_mixed(None), "a vector with a mixed axis is mixed");
    // One entity alone is never mixed.
    let one = common_rows(&both[..1], p.components(), &BTreeSet::new(), Mode::Complete);
    assert!(one.iter().all(|r| !r.is_mixed(None)));
}

#[test]
fn multi_edit_sets_every_selected_entity_in_one_undo_step() {
    let mut r = rig("multi-undo");
    select(&mut r, &["ent_first", "ent_second", "ent_third"]);
    type_into(&mut r, "f:Health.regen", "f:Health.regen", "2");
    let text = r.scene_text();
    assert_eq!(text.matches("regen: 2.0").count(), 3, "{text}");
    assert!(!text.contains("regen: 0.5"), "{text}");
    // Every entity stays selected and the inspector shows the written value.
    assert_eq!(r.selected().len(), 3);
    assert!((shown_number(&r, "f:Health.regen", "f:Health.regen") - 2.0).abs() < 1e-9);
    // One undo takes back the whole change.
    undo(&mut r);
    assert_eq!(r.scene_text(), SCENE);

    // Adding and removing a component on all of them is one step each as well.
    select(&mut r, &["ent_first", "ent_second", "ent_third"]);
    let more = field(&r, "c:Health", inspector::MORE);
    r.click_node(more, &[]);
    let i = r.panel(inspector::ID).expect("inspector");
    let remove = r
        .under(i, &[inspector::ROW_MENU, "remove"])
        .expect("remove");
    r.click_node(remove, &[]);
    assert!(!r.scene_text().contains("Health"), "{}", r.scene_text());
    undo(&mut r);
    assert_eq!(r.scene_text(), SCENE);
}

#[test]
fn typing_into_a_mixed_field_sets_all() {
    let mut r = rig("multi-typing");
    select(&mut r, &["ent_first", "ent_second"]);
    type_into(&mut r, "f:Health.hp", "f:Health.hp", "9");
    let text = r.scene_text();
    assert!(
        text.contains("Health: { hp: 9, regen: 0.5 }, Tag"),
        "{text}"
    );
    assert!(text.contains("\"Two\", Health: { hp: 9,"), "{text}");
    assert!(
        text.contains("\"Three\", Health: { hp: 5,"),
        "not selected: {text}"
    );
    assert!((shown_number(&r, "f:Health.hp", "f:Health.hp") - 9.0).abs() < 1e-9);

    // One axis of a vector: that axis on every entity, the others kept per entity.
    type_into(&mut r, "f:pos", "f:pos#1", "4");
    let text = r.scene_text();
    assert_eq!(text.matches("pos: [1.0, 4.0, 3.0]").count(), 2, "{text}");

    // A mixed name is a text field like the others: the typed name goes to both.
    let name = {
        let i = r.panel(inspector::ID).expect("inspector");
        r.under(i, &[inspector::HEAD, inspector::NAME_ROW])
            .expect("the name field")
    };
    r.click_node(name, &[]);
    r.key(PKey::Char('A'), &[CTRL]);
    r.type_text("Same");
    r.key(PKey::Enter, &[]);
    assert_eq!(r.entity_name("ent_first").as_deref(), Some("Same"));
    assert_eq!(r.entity_name("ent_second").as_deref(), Some("Same"));
    assert_eq!(r.entity_name("ent_third").as_deref(), Some("Three"));
}

/// The fastest of `runs` timings of `f`.
fn fastest(runs: usize, mut f: impl FnMut() -> Duration) -> Duration {
    (0..runs).map(|_| f()).min().unwrap_or_default()
}

#[test]
fn thousand_selected_stays_under_the_frame_budget() {
    const COUNT: usize = 1000;
    let mut scene = String::from("//! atlas scene 1\n{\n  entities: [\n");
    for i in 0..COUNT {
        let _ = writeln!(
            scene,
            "    {{ id: \"ent_e{i:05}\", name: \"E{i}\", Health: {{ hp: {}, regen: 0.5 }} }},",
            i % 7
        );
    }
    scene.push_str("  ],\n}\n");
    let mut r = Rig::with(
        "multi-thousand",
        &scene,
        (1280, 720),
        Lang::En,
        ThemeChoice::Dark,
    );
    let ids: Vec<String> = (0..COUNT).map(|i| format!("ent_e{i:05}")).collect();
    // The frame that shows a selection of a thousand: the inspector reads every entity once.
    let show = fastest(3, || {
        r.s.app_mut().shared_mut().selection.clear();
        r.s.frame(&[], FRAME);
        let selection = &mut r.s.app_mut().shared_mut().selection;
        for id in &ids {
            selection.add(id);
        }
        let t = Instant::now();
        r.s.frame(&[], FRAME);
        t.elapsed()
    });
    assert!(grid_row(&r, "f:Health.hp").is_some());
    assert_eq!(shown(&r, "f:Health.hp", "f:Health.hp"), mixed_text(&r));
    // The edit: one typed value written to a thousand entities, one undo step. Measured like the
    // show, fastest of three (values 3, 4, 5): one edit measured once failed at 535.8 ms under
    // three agents' builds (2026-12-07); the regression it guards is slow every time.
    let mut value = 2;
    let edit = fastest(3, || {
        value += 1;
        let n = field(&r, "f:Health.regen", "f:Health.regen");
        r.click_node(n, &[]);
        let n = field(&r, "f:Health.regen", "f:Health.regen");
        r.click_node(n, &[]);
        r.key(PKey::Char('A'), &[CTRL]);
        r.type_text(&value.to_string());
        let t = Instant::now();
        r.key(PKey::Enter, &[]);
        let took = t.elapsed();
        let written = format!("regen: {value}.0");
        assert_eq!(r.scene_text().matches(&written).count(), COUNT, "{written}");
        took
    });
    eprintln!(
        "multi-edit of {COUNT}: show {:.1} ms, edit {:.1} ms",
        show.as_secs_f64() * 1e3,
        edit.as_secs_f64() * 1e3
    );
    // The budgets, for a debug build on a loaded machine (measured 2026-12-01, fastest of 3 each:
    // show 31.6 ms, edit 85.2 ms; a batch of one set per entity took 28 s): the frame that shows
    // the selection and the frame that writes it stay interactive, about six times the measure.
    assert!(
        show < Duration::from_millis(BUDGET_SHOW_MS),
        "show {show:?}"
    );
    assert!(
        edit < Duration::from_millis(BUDGET_EDIT_MS),
        "edit {edit:?}"
    );
}

/// What showing a thousand selected may take (ms).
const BUDGET_SHOW_MS: u64 = 200;
/// What writing one value to a thousand selected may take (ms).
const BUDGET_EDIT_MS: u64 = 500;
