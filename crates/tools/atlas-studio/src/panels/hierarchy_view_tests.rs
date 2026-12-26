//! The person's view of the hierarchy (HO-6): the sort modes order siblings only, the mode comes
//! back with the layout and the folds with the project, and none of it touches the scene.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use atlas_history::Hash;
use atlas_platform::Key as PKey;
use atlas_ui::UiNode;

use super::super::index::{IndexCache, TreeIndex};
use super::{holders, opens_first, Sort, FOLDS_FILE};
use crate::panels::hierarchy;
use crate::project::obj;
use crate::session::ThemeChoice;
use crate::shell::LAYOUT_FILE;
use crate::strings::{Lang, KEYS};
use crate::studio_support::{Rig, CTRL, SHIFT};
use crate::viewport::bridge_tests::SCENE;

/// Roots and children out of order, of several kinds; a group in a root folder, a group at the root.
const VIEWS: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_step10\", name: \"Step 10\", Look: { shape: \"cuboid\" } },
    { id: \"ent_step2\", name: \"step 2\" },
    { id: \"ent_world\", name: \"World\", Folder: {} },
    { id: \"ent_cart1\", name: \"Cart\", Group: {} },
    { id: \"ent_wheel2\", name: \"Wheel 2\" },
    { id: \"ent_wheel1\", name: \"Wheel 1\" },
    { id: \"ent_sled1\", name: \"Sled\", Group: {} },
    { id: \"ent_snow1\", name: \"Snow\" },
    { id: \"ent_lamp1\", name: \"Lamp\", Light: { kind: \"point\" } },
    { id: \"ent_eye01\", name: \"Eye\", Camera: { priority: 1 } },
  ],
  relations: [
    { kind: \"parent\", from: \"ent_cart1\", to: \"ent_world\" },
    { kind: \"parent\", from: \"ent_wheel2\", to: \"ent_cart1\" },
    { kind: \"parent\", from: \"ent_wheel1\", to: \"ent_cart1\" },
    { kind: \"parent\", from: \"ent_snow1\", to: \"ent_sled1\" },
  ],
}
";

fn rig(test: &str, scene: &str) -> Rig {
    Rig::with(test, scene, (1280, 1200), Lang::En, ThemeChoice::Dark)
}

fn twisty(r: &Rig, id: &str) -> UiNode {
    let row = r.row(id);
    r.under(row, &[hierarchy::TWISTY]).expect("a chevron")
}

fn fold(r: &mut Rig, id: &str) {
    let node = twisty(r, id);
    r.click_node(node, &[]);
}

/// Runs a command of the hierarchy as its menu does.
fn command(r: &mut Rig, id: &str) {
    let sent = r.s.app_mut().shared_mut().run(id, obj(&[]));
    sent.expect("a Studio command");
    r.settle();
}

fn reopen(r: &mut Rig) {
    let dir = r.dir.path().to_path_buf();
    r.s.app_mut().open(&dir).expect("opens again");
    r.settle();
}

fn folds(r: &Rig) -> Option<String> {
    std::fs::read_to_string(r.dir.path().join(FOLDS_FILE)).ok()
}

fn scene_state(r: &Rig) -> (Hash, u64, bool) {
    let p = r.studio().shared().project.as_ref().unwrap();
    let s = p.scene().unwrap();
    (s.content_hash(), s.revision(), s.is_dirty())
}

fn lines(r: &Rig) -> Vec<String> {
    let all = r.studio().shared().diagnostics.iter();
    all.map(|d| format!("{} {}", d.code, d.message)).collect()
}

/// The rows of the first open: the groups shut.
const NAMES: [&str; 7] = ["Step 10", "step 2", "World", "Cart", "Sled", "Lamp", "Eye"];

#[test]
fn sort_orders_siblings_only() {
    let mut r = rig("ho6-siblings", VIEWS);
    command(&mut r, "studio.hierarchy.expand_all");
    let ids = VIEWS.lines().filter_map(|l| l.split("id: \"").nth(1));
    let ids: Vec<&str> = ids.filter_map(|l| l.split('"').next()).collect();
    assert_eq!(ids.len(), 10);
    // The place of a chevron is the depth of its row.
    let tree = |r: &Rig| -> Vec<u32> {
        let x = |id: &&str| r.centre(twisty(r, id)).0.round() as u32;
        ids.iter().map(x).collect()
    };
    let before = tree(&r);
    for mode in Sort::ALL {
        command(&mut r, mode.command());
        assert_eq!(tree(&r), before, "{mode:?}: every row at its depth");
        // Every child is still right under its parent's branch.
        let names = r.names();
        let at = |n: &str| names.iter().position(|x| x == n).expect("shown");
        assert_eq!(at("Cart"), at("World") + 1, "{mode:?}");
        assert!(at("Wheel 1") > at("Cart") && at("Wheel 1") <= at("Cart") + 2);
        assert_eq!(at("Snow"), at("Sled") + 1, "{mode:?}");
    }
    // Folding and filtering keep the order.
    command(&mut r, Sort::Name.command());
    fold(&mut r, "ent_world");
    assert_eq!(
        r.names(),
        ["Eye", "Lamp", "Sled", "Snow", "step 2", "Step 10", "World"]
    );
    let mut cache = IndexCache::default();
    let p = r.studio().shared().project.as_ref().unwrap();
    let s = p.scene().unwrap();
    let none = BTreeMap::new();
    cache.sort(Sort::Name);
    let _ = cache.index(s.entities(), 0, s.content_hash(), &none);
    let found = cache.rows(&BTreeSet::new(), "heel");
    let found: Vec<String> = found.iter().map(|(r, _)| r.name.to_owned()).collect();
    let want = ["World", "Cart", "Wheel 1", "Wheel 2"];
    assert_eq!(found, want, "the matches and what is above them");
    for mode in [Sort::Kind, Sort::Scene, Sort::Name] {
        cache.sort(mode);
        let _ = cache.rows(&BTreeSet::new(), "");
        let _ = cache.index(s.entities(), 0, s.content_hash(), &none);
    }
    assert_eq!(cache.builds, 1, "a sort builds no index");
}

#[test]
fn name_sort_is_natural() {
    use std::cmp::Ordering::{Equal, Less};
    let natural = super::super::index::natural;
    for (a, b, want) in [
        ("step 2", "step 10", Less),
        ("step 02", "step 2", Equal),
        ("step 2 b", "step 10 a", Less),
        ("step", "step 1", Less),
        ("a1b2", "a1b10", Less),
        ("9", "a", Less),
        ("", "a", Less),
        ("x99999999999999999999998", "x99999999999999999999999", Less),
        ("\u{e1}1", "\u{e1}2", Less), // lang-ignore
        // The base letters first; an accent only breaks a tie.
        ("\u{e1}rbol", "barco", Less),      // lang-ignore
        ("arbol", "\u{e1}rbol", Less),      // lang-ignore
        ("\u{e1}rbol 2", "arbol 10", Less), // lang-ignore
        ("\u{e9}cran", "ecrou", Less),      // lang-ignore
        ("\u{142}uk", "mur", Less),         // lang-ignore
        ("a\u{301}rbol", "barco", Less),    // lang-ignore
        // The Spanish letter after n, whole or as a letter and its mark.
        ("nz", "\u{f1}a", Less),   // lang-ignore
        ("\u{f1}z", "oa", Less),   // lang-ignore
        ("nz", "n\u{303}a", Less), // lang-ignore
        ("n\u{303}z", "oa", Less), // lang-ignore
    ] {
        assert_eq!(natural(a, b), want, "{a} {b}");
        assert_eq!(natural(b, a), want.reverse(), "{b} {a}");
    }
    let mut r = rig("ho6-natural", VIEWS);
    command(&mut r, Sort::Name.command());
    assert_eq!(
        r.names(),
        ["Eye", "Lamp", "Sled", "step 2", "Step 10", "World", "Cart"],
        "numbers as numbers, any case"
    );
}

#[test]
fn kind_sort_follows_the_kind_order() {
    let mut r = rig("ho6-kind", VIEWS);
    command(&mut r, Sort::Kind.command());
    assert_eq!(
        r.names(),
        ["Lamp", "Eye", "Step 10", "World", "Cart", "Sled", "step 2"],
        "light, camera, drawn, folder, group, empty"
    );
}

#[test]
fn sort_mode_is_saved_with_the_layout() {
    let mut r = rig("ho6-layout", VIEWS);
    let file = r.dir.path().join(LAYOUT_FILE);
    let read = || std::fs::read_to_string(&file).unwrap_or_default();
    command(&mut r, Sort::Name.command());
    assert!(read().ends_with("sort name\n"), "{}", read());
    let sorts = |r: &Rig| -> Vec<bool> {
        let mut panels = r.studio().panels().panels();
        let panel = panels.find(|p| p.id() == hierarchy::ID).expect("it");
        let all = panel.menu(r.studio().shared()).expect("its menu");
        let of = |m: Sort| all.iter().find(|(id, _)| *id == m.command());
        let one = |m| of(m).and_then(|(_, t)| *t).expect("in the panel's menu");
        Sort::ALL.map(one).to_vec()
    };
    assert_eq!(sorts(&r), [false, true, false]);
    reopen(&mut r);
    assert_eq!(sorts(&r), [false, true, false], "{:?}", lines(&r));
    assert_eq!(r.names()[0], "Eye");
    // Another change of the layout keeps it, and it keeps the layout.
    crate::docking_tests::run(&mut r, "studio.panel.toggle.console", &[]);
    let with = read();
    assert!(with.starts_with("atlas-dock") && with.ends_with("sort name\n"));
    command(&mut r, Sort::Kind.command());
    assert_eq!(read(), with.replace("sort name", "sort kind"));
    reopen(&mut r);
    assert!(!r.studio().panels().is_open("atlas.console"));
    assert_eq!(sorts(&r), [false, false, true]);
    // A layout of before HO-6 has no such line and loads, in scene order.
    std::fs::write(&file, with.replace("sort name\n", "")).expect("written");
    reopen(&mut r);
    assert!(!r.studio().panels().is_open("atlas.console"));
    assert_eq!(sorts(&r), [true, false, false]);
    assert_eq!(r.names()[0], "Step 10");
    assert_eq!(lines(&r), Vec::<String>::new());
}

#[test]
fn first_open_uses_the_fold_defaults() {
    let r = rig("ho6-defaults", VIEWS);
    assert_eq!(r.names(), NAMES, "groups shut, the root folder open");
    assert_eq!(folds(&r), None, "looking writes nothing");
    // A row of more than 200 is folded, one of 200 is not, a root folder never is.
    let mut text = String::from("//! atlas scene 1\n{\n  entities: [\n");
    let mut up = String::new();
    for (root, count, extra) in [
        ("ent_many1", 201, ""),
        ("ent_some1", 200, ""),
        ("ent_fold1", 201, ", Folder: {}"),
    ] {
        let _ = writeln!(
            text,
            "    {{ id: \"{root}\", name: \"{root}\", on: true{extra} }},"
        );
        for i in 0..count {
            let id = format!("{root}x{i}");
            let _ = writeln!(text, "    {{ id: \"{id}\" }},");
            let _ = writeln!(
                up,
                "    {{ kind: \"parent\", from: \"{id}\", to: \"{root}\" }},"
            );
        }
    }
    let _ = write!(text, "  ],\n  relations: [\n{up}  ],\n}}\n");
    let r = rig("ho6-over", &text);
    let p = r.studio().shared().project.as_ref().unwrap();
    let index = TreeIndex::build(p.scene().unwrap().entities(), &BTreeMap::new());
    let opens: Vec<(&str, bool)> = holders(&index)
        .map(|n| (index.id(n), opens_first(n)))
        .collect();
    let want = [
        ("ent_many1", false),
        ("ent_some1", true),
        ("ent_fold1", true),
    ];
    assert_eq!(opens, want);
    assert_eq!(r.names()[..2], ["ent_many1", "ent_some1"], "shown so");
}

#[test]
fn folds_are_saved_per_person_and_reloaded() {
    let mut r = rig("ho6-folds", VIEWS);
    fold(&mut r, "ent_world");
    fold(&mut r, "ent_sled1");
    let want = "atlas-folds 1\nent_sled1 scenes/main.atl open\nent_world scenes/main.atl shut\n";
    assert_eq!(folds(&r).as_deref(), Some(want), "what differs, at once");
    let shown = ["Step 10", "step 2", "World", "Sled", "Snow", "Lamp", "Eye"];
    assert_eq!(r.names(), shown);
    reopen(&mut r);
    assert_eq!(r.names(), shown, "as it was left");
    // Back to the defaults leaves no line.
    fold(&mut r, "ent_world");
    fold(&mut r, "ent_sled1");
    assert_eq!(folds(&r).as_deref(), Some("atlas-folds 1\n"));
    // A pick in the viewport unfolds what holds it, and that is kept too.
    r.s.app_mut().shared_mut().reveal("ent_wheel1");
    r.settle();
    assert!(r.names().contains(&"Wheel 1".to_owned()));
    assert_eq!(
        folds(&r).as_deref(),
        Some("atlas-folds 1\nent_cart1 scenes/main.atl open\n")
    );
    assert_eq!(lines(&r), Vec::<String>::new());
}

#[test]
fn save_scene_as_keeps_the_folds() {
    let mut r = rig("sf1-save-as", VIEWS);
    fold(&mut r, "ent_world");
    fold(&mut r, "ent_sled1");
    let shown = r.names();
    let save_as = |r: &mut Rig, path: &str| {
        let args = obj(&[("path", crate::project::text(path))]);
        let sent = r.s.app_mut().shared_mut().run("studio.scene.save_as", args);
        sent.expect("a Studio command");
        r.settle();
        assert_eq!(lines(r), Vec::<String>::new());
    };
    save_as(&mut r, "scenes/copy.atl");
    assert_eq!(r.names(), shown, "the copy opens as it was seen");
    let want = "atlas-folds 1\nent_sled1 scenes/copy.atl open\nent_sled1 scenes/main.atl open\n\
                ent_world scenes/copy.atl shut\nent_world scenes/main.atl shut\n";
    let mut kept: Vec<String> = folds(&r).unwrap().lines().map(str::to_owned).collect();
    kept[1..].sort();
    assert_eq!(kept, want.lines().collect::<Vec<_>>(), "for both files");
    reopen(&mut r);
    assert_eq!(r.names(), shown);
    // Each file has its own folds from then on.
    fold(&mut r, "ent_world");
    let both = folds(&r).unwrap();
    assert!(both.contains("ent_world scenes/main.atl shut"), "{both}");
    assert!(!both.contains("ent_world scenes/copy.atl"), "{both}");
    // Another scene with a group of the same id is another scene: its own defaults.
    let other = VIEWS.replace("ent_step10", "ent_step11");
    std::fs::write(r.dir.path().join("scenes/other.atl"), other).unwrap();
    let args = obj(&[("path", crate::project::text("scenes/other.atl"))]);
    let sent = r.s.app_mut().shared_mut().run("studio.scene.open", args);
    sent.expect("a Studio command");
    r.settle();
    assert_eq!(r.names(), NAMES);
}

#[test]
fn a_group_made_now_stays_open_when_reopened() {
    let mut r = rig("ho6-new-group", VIEWS);
    r.click_row("ent_step2", &[]);
    r.key(PKey::Char('G'), &[CTRL]);
    r.settle();
    assert!(r.names().contains(&"step 2".to_owned()), "shown in it");
    r.key(PKey::Char('S'), &[CTRL]);
    r.settle();
    reopen(&mut r);
    assert!(r.names().contains(&"step 2".to_owned()), "{:?}", folds(&r));
}

#[test]
fn folds_of_deleted_entities_are_pruned_on_save() {
    let mut r = rig("ho6-prune", VIEWS);
    fold(&mut r, "ent_sled1");
    fold(&mut r, "ent_cart1");
    r.click_row("ent_sled1", &[]);
    r.key(PKey::Delete, &[]);
    r.settle();
    let both = "atlas-folds 1\nent_cart1 scenes/main.atl open\nent_sled1 scenes/main.atl open\n";
    assert_eq!(
        folds(&r).as_deref(),
        Some(both),
        "an undo may bring it back"
    );
    // Another fold before the save keeps the line too.
    fold(&mut r, "ent_cart1");
    let one = "atlas-folds 1\nent_sled1 scenes/main.atl open\n";
    assert_eq!(folds(&r).as_deref(), Some(one));
    r.key(PKey::Char('S'), &[CTRL]);
    r.settle();
    assert_eq!(folds(&r).as_deref(), Some("atlas-folds 1\n"));
}

#[test]
fn view_state_never_changes_the_scene_hash() {
    let mut r = rig("ho6-hash", VIEWS);
    let before = scene_state(&r);
    let check = |r: &Rig, what: &str| {
        assert_eq!(scene_state(r), before, "{what}");
        assert_eq!(r.scene_text(), VIEWS, "{what}");
        let undo = r
            .studio()
            .context_for_tests()
            .get(crate::commands::UNDO_ANY);
        let some = atlas_ui::commands::ContextValue::Bool(true);
        assert_ne!(undo, Some(&some), "{what}: no undo step");
    };
    for mode in [Sort::Name, Sort::Kind, Sort::Scene] {
        command(&mut r, mode.command());
        check(&r, mode.word());
    }
    fold(&mut r, "ent_world");
    check(&r, "a fold");
    let node = twisty(&r, "ent_world");
    r.click_node(node, &[SHIFT]);
    check(&r, "a branch");
    for id in ["collapse_all", "expand_all"] {
        command(&mut r, &format!("studio.hierarchy.{id}"));
        check(&r, id);
    }
    for part in [hierarchy::EYE, hierarchy::LOCK] {
        let row = r.row("ent_lamp1");
        let node = r.under(row, &[part]).expect("on the row");
        r.click_node(node, &[]);
        check(&r, part);
    }
    r.s.app_mut().shared_mut().reveal("ent_wheel2");
    r.settle();
    check(&r, "a pick");
    let disk = std::fs::read_to_string(r.dir.path().join("scenes/main.atl")).expect("the scene");
    assert_eq!(disk, VIEWS);
}

#[test]
fn old_folds_fixtures_load() {
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/formats/folds/v1/studio-folds.atl");
    let mut r = rig("ho6-fixture", SCENE);
    assert!(r.names().contains(&"Arm".to_owned()));
    let file = r.dir.path().join(FOLDS_FILE);
    std::fs::create_dir_all(file.parent().unwrap()).expect("the person's folder");
    std::fs::copy(fixture, &file).expect("the fixture");
    reopen(&mut r);
    assert!(!r.names().contains(&"Arm".to_owned()), "its crate is shut");
    // Another version or a damaged file folds nothing, and the project opens.
    for damaged in [
        "atlas-folds 9\nent_crate scenes/main.atl shut\n",
        "\u{0}",
        "",
    ] {
        std::fs::write(&file, damaged).expect("written");
        reopen(&mut r);
        assert!(r.names().contains(&"Arm".to_owned()));
    }
    // Lines that do not read are passed over.
    let odd = "atlas-folds 1\n\nent_crate\nent_crate shut\nent_crate scenes/main.atl maybe\n";
    std::fs::write(&file, odd).expect("written");
    reopen(&mut r);
    assert!(r.names().contains(&"Arm".to_owned()));
}

#[test]
fn sort_strings_exist_in_en_and_es() {
    for lang in [Lang::En, Lang::Es] {
        let r = Rig::with("ho6-strings", SCENE, (1280, 720), lang, ThemeChoice::Dark);
        for mode in Sort::ALL {
            let key = format!("cmd.{}", mode.command());
            assert!(KEYS.contains(&key.as_str()), "{key}");
            assert_ne!(r.studio().shared().text(&key, &[]), key, "{lang:?}");
        }
    }
}

#[test]
fn a_newer_folds_file_is_kept_aside_before_a_fold_writes_over_it() {
    let mut r = rig("ho6-kept", VIEWS);
    let file = r.dir.path().join(FOLDS_FILE);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "atlas-folds 9\nent_world scenes/main.atl open\n").unwrap();
    fold(&mut r, "ent_world");
    let kept = std::fs::read_to_string(format!("{}.bad", file.display())).ok();
    let want = "atlas-folds 9\nent_world scenes/main.atl open\n";
    assert_eq!(kept.as_deref(), Some(want));
    assert!(folds(&r).is_some_and(|t| t.starts_with("atlas-folds 1\n")));
}
