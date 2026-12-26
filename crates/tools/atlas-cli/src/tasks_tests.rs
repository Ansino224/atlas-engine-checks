//! Tests of the tasks: what runs, what is reused and what is written.

use std::collections::BTreeMap;
use std::fs;

use atlas_assets::Project;
use atlas_history::{Hash, Store};
use proptest::prelude::*;

use crate::testutil::{doc, layer, Scratch};
use crate::{run, Mode, Summary};

fn go(dir: &Scratch, mode: Mode) -> Summary {
    run(&Project::open(dir.path()).unwrap(), mode).unwrap()
}

/// A project: a base, a layer on it, a scene on the layer, and an unrelated document.
fn project() -> Scratch {
    let dir = Scratch::new();
    dir.write("base.atl", &doc("id: \"bas_aaaaa\", hp: 1"));
    dir.write("mid.atl", &layer("base.atl", "hp: 2"));
    dir.write("scene.atl", &layer("mid.atl", "name: \"scene\""));
    dir.write("alone.atl", &doc("id: \"alo_bbbbb\", n: 1"));
    dir
}

#[test]
fn a_first_check_runs_everything_and_a_second_runs_nothing() {
    let dir = project();
    let first = go(&dir, Mode::Check);
    assert!(first.ok(), "{first:?}");
    assert_eq!((first.documents, first.ran, first.cached), (4, 4, 0));
    let second = go(&dir, Mode::Check);
    assert!(second.ok());
    assert_eq!((second.documents, second.ran, second.cached), (4, 0, 4));
}

#[test]
fn editing_a_parent_reruns_the_documents_that_read_it_and_no_other() {
    let dir = project();
    go(&dir, Mode::Check);
    dir.write("mid.atl", &layer("base.atl", "hp: 3"));
    let after = go(&dir, Mode::Check);
    // `mid` itself and `scene` (which extends it); `base` and `alone` did not read `mid`.
    assert_eq!((after.ran, after.cached), (2, 2), "{after:?}");
    let again = go(&dir, Mode::Check);
    assert_eq!((again.ran, again.cached), (0, 4));
}

#[test]
fn editing_the_base_reruns_the_whole_chain() {
    let dir = project();
    go(&dir, Mode::Check);
    dir.write("base.atl", &doc("id: \"bas_aaaaa\", hp: 9"));
    let after = go(&dir, Mode::Check);
    assert_eq!((after.ran, after.cached), (3, 1));
}

#[test]
fn touching_a_file_without_changing_it_reruns_nothing() {
    let dir = project();
    go(&dir, Mode::Check);
    let same = dir.read("mid.atl");
    dir.write("mid.atl", &same);
    assert_eq!(go(&dir, Mode::Check).ran, 0);
}

#[test]
fn a_new_document_runs_alone() {
    let dir = project();
    go(&dir, Mode::Check);
    dir.write("new.atl", &doc("n: 5"));
    let after = go(&dir, Mode::Check);
    assert_eq!((after.documents, after.ran, after.cached), (5, 1, 4));
}

#[test]
fn a_document_with_an_error_is_reported_and_the_others_still_pass() {
    let dir = project();
    dir.write("broken.atl", "this is not a document");
    let result = go(&dir, Mode::Check);
    assert!(!result.ok());
    assert_eq!(result.failures.len(), 1);
    assert_eq!(result.failures[0].0, "broken.atl");
    assert!(result.failures[0].1.contains("ATL-FORMAT-"), "{result:?}");
    assert_eq!(
        result.ran, 5,
        "all five ran: the four good ones passed, the broken one failed"
    );
    let error = result.into_result().unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-CLI-0002");
    assert!(error.to_string().contains("1 of 5"));
}

#[test]
fn a_failure_is_never_cached_and_fixing_the_parent_clears_it() {
    let dir = project();
    dir.write("child.atl", &layer("missing.atl", "x: 1"));
    let first = go(&dir, Mode::Check);
    assert_eq!(first.failures.len(), 1);
    assert!(first.failures[0].1.contains("ATL-FORMAT-0014"), "{first:?}");
    let second = go(&dir, Mode::Check);
    assert_eq!(second.failures.len(), 1);
    assert_eq!(
        second.ran, 1,
        "the failing document runs again, the rest is cached"
    );
    dir.write("missing.atl", &doc("y: 2"));
    let fixed = go(&dir, Mode::Check);
    assert!(fixed.ok(), "{fixed:?}");
}

#[test]
fn an_error_found_after_resolving_is_cached_and_follows_its_inputs() {
    let dir = Scratch::new();
    dir.write("base.atl", &doc("a: { id: \"ent_aaaaa\" }"));
    dir.write("top.atl", &layer("base.atl", "b: { id: \"ent_ccccc\" }"));
    assert!(go(&dir, Mode::Check).ok());
    // The child now repeats an identifier of its parent: only the resolved document shows it.
    dir.write("top.atl", &layer("base.atl", "b: { id: \"ent_aaaaa\" }"));
    let bad = go(&dir, Mode::Check);
    assert_eq!(bad.failures.len(), 1, "{bad:?}");
    assert_eq!(bad.failures[0].0, "top.atl");
    assert!(bad.failures[0].1.contains("ATL-FORMAT-0019"), "{bad:?}");
    let again = go(&dir, Mode::Check);
    assert_eq!(again.failures.len(), 1);
    assert_eq!(again.ran, 0, "the cached verdict is reused");
    dir.write("base.atl", &doc("a: { id: \"ent_bbbbb\" }"));
    let fixed = go(&dir, Mode::Check);
    assert!(
        fixed.ok(),
        "changing the parent re-judged the child: {fixed:?}"
    );
}

#[test]
fn two_documents_with_one_id_fail_the_project() {
    let dir = project();
    dir.write("copy.atl", &doc("id: \"alo_bbbbb\", n: 2"));
    let result = go(&dir, Mode::Check);
    assert_eq!(result.failures.len(), 1);
    assert_eq!(result.failures[0].0, "(project)");
    assert!(result.failures[0].1.contains("ATL-ASSET-0001"));
}

#[test]
fn the_cache_lives_under_dot_atlas_and_nothing_else_is_written() {
    let dir = project();
    let before = dir.snapshot();
    go(&dir, Mode::Check);
    go(&dir, Mode::Build);
    assert_eq!(
        dir.snapshot(),
        before,
        "no project file was created or changed"
    );
    assert!(dir.path().join(".atlas/cache/actions.txt").is_file());
    assert!(dir.path().join(".atlas/build/manifest.txt").is_file());
}

#[test]
fn a_build_stores_every_resolved_document_in_the_store() {
    let dir = project();
    let result = go(&dir, Mode::Build);
    assert!(result.ok());
    assert_eq!(result.outputs.len(), 4);
    let store = Store::open(dir.path().join(".atlas/cache")).unwrap();
    let stored = String::from_utf8(store.get(&result.outputs["scene.atl"]).unwrap()).unwrap();
    assert!(stored.starts_with("ok\n//! atlas scene 1\n"), "{stored}");
    assert!(
        stored.contains("hp: 2") && stored.contains("name: \"scene\""),
        "{stored}"
    );
    let manifest = dir.read(".atlas/build/manifest.txt");
    let mut lines = manifest.lines();
    assert_eq!(lines.next(), Some("atlas-manifest 1"));
    let rest: Vec<_> = lines.collect();
    assert_eq!(rest.len(), 4);
    assert!(rest[0].starts_with("alone.atl\t"), "{rest:?}");
    for (name, hash) in &result.outputs {
        assert!(manifest.contains(&format!("{name}\t{hash}")));
    }
}

/// The cook step (EX-2) reads what a build wrote: the manifest and the built text of each
/// document, without the status line.
#[test]
fn the_cook_reads_the_products_a_build_wrote() {
    use atlas_assets::{BuildProducts, Products, ProjectPath};
    let dir = project();
    let result = go(&dir, Mode::Build);
    let project = Project::open(dir.path()).unwrap();
    let products = BuildProducts::open(
        &project,
        &dir.path().join(".atlas/cache"),
        &dir.path().join(".atlas/build/manifest.txt"),
    )
    .unwrap();
    let scene = ProjectPath::new("scene.atl").unwrap();
    let text = String::from_utf8(products.product(&scene).unwrap().unwrap()).unwrap();
    assert!(text.starts_with("//! atlas scene 1\n"), "{text}");
    assert!(
        text.contains("hp: 2") && text.contains("name: \"scene\""),
        "{text}"
    );
    assert_eq!(result.outputs.len(), 4);
}

#[test]
fn a_second_build_runs_nothing_and_gives_the_same_manifest() {
    let dir = project();
    go(&dir, Mode::Build);
    let first = dir.read(".atlas/build/manifest.txt");
    let again = go(&dir, Mode::Build);
    assert_eq!((again.ran, again.cached), (0, 4));
    assert_eq!(dir.read(".atlas/build/manifest.txt"), first);
}

#[test]
fn a_check_and_a_build_do_not_share_results() {
    let dir = project();
    go(&dir, Mode::Check);
    let build = go(&dir, Mode::Build);
    assert_eq!(build.ran, 4);
}

#[test]
fn an_edit_that_does_not_change_the_resolved_document_gives_the_same_output() {
    let dir = project();
    let before = go(&dir, Mode::Build).outputs;
    // A comment and other spacing: the file differs, the resolved document does not.
    dir.write(
        "mid.atl",
        "//! atlas scene 1\nextends \"base.atl\"\n// a note\n{   hp:   2   }\n",
    );
    let after = go(&dir, Mode::Build);
    assert_eq!(after.ran, 2, "mid and scene read the changed file");
    assert_eq!(
        after.outputs, before,
        "the outputs are byte for byte the same"
    );
}

#[test]
fn a_failed_build_leaves_the_last_manifest_alone() {
    let dir = project();
    go(&dir, Mode::Build);
    let good = dir.read(".atlas/build/manifest.txt");
    // One document changes for the better and another breaks: the manifest would differ if it
    // were written, and a half-built set must not replace the last good one.
    dir.write("alone.atl", &doc("id: \"alo_bbbbb\", n: 99"));
    dir.write("broken.atl", "nope");
    let result = go(&dir, Mode::Build);
    assert!(!result.ok());
    assert_eq!(dir.read(".atlas/build/manifest.txt"), good);
}

#[test]
fn a_deleted_cache_folder_only_costs_time() {
    let dir = project();
    let first = go(&dir, Mode::Build);
    fs::remove_dir_all(dir.path().join(".atlas")).unwrap();
    let again = go(&dir, Mode::Build);
    assert_eq!(again.ran, 4);
    assert_eq!(again.outputs, first.outputs);
}

#[test]
fn a_tampered_stored_object_is_rebuilt_not_trusted() {
    let dir = project();
    let first = go(&dir, Mode::Build);
    let hash = first.outputs["alone.atl"];
    let hex = hash.to_string();
    let object = dir
        .path()
        .join(".atlas/cache/objects")
        .join(&hex[..2])
        .join(&hex[2..]);
    fs::write(object, b"forged").unwrap();
    let again = go(&dir, Mode::Build);
    assert_eq!((again.ran, again.cached), (1, 3));
    assert_eq!(again.outputs, first.outputs);
}

#[test]
fn a_damaged_table_is_reported_and_rebuilt() {
    let dir = project();
    go(&dir, Mode::Check);
    fs::write(dir.path().join(".atlas/cache/actions.txt"), "junk").unwrap();
    let again = go(&dir, Mode::Check);
    assert_eq!(again.ran, 4);
    assert!(
        again.notes.iter().any(|n| n.contains("ATL-CLI-0003")),
        "{again:?}"
    );
    assert!(
        go(&dir, Mode::Check).notes.is_empty(),
        "the table was rewritten"
    );
}

#[test]
fn a_damaged_table_is_rewritten_even_when_there_is_nothing_to_record() {
    let dir = Scratch::new();
    fs::create_dir_all(dir.path().join(".atlas/cache")).unwrap();
    fs::write(dir.path().join(".atlas/cache/actions.txt"), "junk").unwrap();
    let first = go(&dir, Mode::Check);
    assert_eq!(first.documents, 0);
    assert!(
        first.notes.iter().any(|n| n.contains("ATL-CLI-0003")),
        "{first:?}"
    );
    assert!(
        go(&dir, Mode::Check).notes.is_empty(),
        "the damaged table was replaced"
    );
}

#[test]
fn the_state_folder_is_not_scanned_as_documents() {
    let dir = project();
    go(&dir, Mode::Build);
    fs::write(dir.path().join(".atlas/stray.atl"), "garbage").unwrap();
    assert!(go(&dir, Mode::Check).ok());
}

#[derive(Clone, Debug)]
enum Edit {
    Base(u8),
    Mid(u8),
    Scene(u8),
    Alone(u8),
    Remove(usize),
    Run,
}

fn edit() -> impl Strategy<Value = Edit> {
    prop_oneof![
        (0_u8..3).prop_map(Edit::Base),
        (0_u8..3).prop_map(Edit::Mid),
        (0_u8..3).prop_map(Edit::Scene),
        (0_u8..3).prop_map(Edit::Alone),
        (0_usize..4).prop_map(Edit::Remove),
        Just(Edit::Run),
    ]
}

const NAMES: [&str; 4] = ["base.atl", "mid.atl", "scene.atl", "alone.atl"];

fn write_edit(dir: &Scratch, edit: &Edit) {
    match edit {
        Edit::Base(v) => dir.write("base.atl", &doc(&format!("id: \"bas_aaaaa\", hp: {v}"))),
        Edit::Mid(v) => dir.write("mid.atl", &layer("base.atl", &format!("hp: {v}"))),
        Edit::Scene(v) => dir.write("scene.atl", &layer("mid.atl", &format!("name: \"s{v}\""))),
        Edit::Alone(v) => dir.write("alone.atl", &doc(&format!("id: \"alo_bbbbb\", n: {v}"))),
        Edit::Remove(n) => {
            let _ = fs::remove_file(dir.path().join(NAMES[*n]));
        }
        Edit::Run => {}
    }
}

/// The result of building a copy of the project from nothing.
fn clean_build(dir: &Scratch) -> (BTreeMap<String, Hash>, Vec<String>) {
    let copy = Scratch::new();
    for (name, bytes) in dir.snapshot() {
        copy.write(&name, &String::from_utf8(bytes).unwrap());
    }
    let result = go(&copy, Mode::Build);
    let mut failed: Vec<String> = result.failures.iter().map(|(p, _)| p.clone()).collect();
    failed.sort();
    (result.outputs, failed)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    /// After any sequence of edits and runs, an incremental build equals a clean build of the
    /// same files: the same outputs and the same documents in error.
    #[test]
    fn an_incremental_build_equals_a_clean_build(edits in prop::collection::vec(edit(), 1..14)) {
        let dir = project();
        for step in &edits {
            write_edit(&dir, step);
            if matches!(step, Edit::Run) {
                go(&dir, Mode::Build);
            }
        }
        let incremental = go(&dir, Mode::Build);
        let mut failed: Vec<String> = incremental.failures.iter().map(|(p, _)| p.clone()).collect();
        failed.sort();
        let (outputs, clean_failed) = clean_build(&dir);
        prop_assert_eq!(incremental.outputs, outputs);
        prop_assert_eq!(failed, clean_failed);
    }
}

#[test]
fn a_folder_without_documents_gets_no_state_folder() {
    let dir = Scratch::new();
    dir.write("notes.txt", "nothing to check");
    go(&dir, Mode::Check);
    assert!(
        !dir.path()
            .join(".atlas")
            .join("cache")
            .join("stat.txt")
            .exists(),
        "the file table is written only when there is something to remember"
    );
}
