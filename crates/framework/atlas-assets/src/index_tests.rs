//! Tests of the id-to-path index and of scanning a project folder.

use std::fs;

use atlas_format::{Limits, StableId, Target};
use atlas_history::Hash;
use proptest::prelude::*;

use crate::testutil::{doc, Scratch};
use crate::{declared_id, read_documents, scan, AssetEntry, AssetIndex, Project, ProjectPath};

fn path(text: &str) -> ProjectPath {
    ProjectPath::new(text).unwrap()
}

fn id(text: &str) -> StableId {
    StableId::parse(text).unwrap()
}

fn entry(id_text: &str, at: &str) -> AssetEntry {
    AssetEntry {
        id: id(id_text),
        path: path(at),
        hash: Hash::of(at.as_bytes()),
    }
}

fn code(error: &atlas_core::AtlasError) -> String {
    error.code().to_string()
}

fn declared(text: &str) -> atlas_core::Result<Option<StableId>> {
    declared_id("x.atl", text, &Limits::default())
}

#[test]
fn a_document_declares_its_id_with_a_top_level_id_field() {
    let text = doc("id: \"mat_9q2x8\", name: \"rock\"");
    assert_eq!(declared(&text).unwrap(), Some(id("mat_9q2x8")));
}

#[test]
fn a_layer_that_extends_another_can_declare_an_id_too() {
    let text = "//! atlas scene 1\nextends \"base.atl\"\n{ id: \"mat_bbbbb\" }\n";
    assert_eq!(declared(text).unwrap(), Some(id("mat_bbbbb")));
}

#[test]
fn ids_that_are_not_stable_ids_or_not_at_the_top_are_not_asset_ids() {
    for body in [
        "name: \"rock\"",
        "id: \"rock1\"",
        "id: 5",
        "inner: { id: \"ent_aaaaa\" }",
        "list: [{ id: \"ent_aaaaa\" }]",
        "inner.id: \"ent_aaaaa\"",
        "unset id",
    ] {
        assert_eq!(declared(&doc(body)).unwrap(), None, "{body}");
    }
}

#[test]
fn a_replacing_edit_declares_the_id_too() {
    let text = "//! atlas scene 1
extends \"base.atl\"
{ replace id: \"mat_bbbbb\" }
";
    assert_eq!(declared(text).unwrap(), Some(id("mat_bbbbb")));
}

#[test]
fn an_unreadable_document_is_an_error() {
    let error = declared("not a document").unwrap_err();
    assert_eq!(code(&error), "ATL-FORMAT-0003");
}

#[test]
fn the_index_finds_paths_by_id_and_ids_by_path() {
    let index =
        AssetIndex::from_entries([entry("tex_aaaaa", "a/t.atl"), entry("mat_bbbbb", "m.atl")])
            .unwrap();
    assert_eq!(index.len(), 2);
    assert_eq!(index.path_of(&id("mat_bbbbb")).unwrap(), &path("m.atl"));
    assert_eq!(index.id_at(&path("a/t.atl")), Some(&id("tex_aaaaa")));
    assert_eq!(index.id_at(&path("nope.atl")), None);
    assert_eq!(
        index.get(&id("tex_aaaaa")).unwrap().hash,
        Hash::of(b"a/t.atl")
    );
}

#[test]
fn an_unknown_id_is_an_error_that_names_it() {
    let index = AssetIndex::from_entries([entry("tex_aaaaa", "t.atl")]).unwrap();
    let error = index.path_of(&id("tex_zzzzz")).unwrap_err();
    assert_eq!(code(&error), "ATL-ASSET-0002");
    assert!(error.to_string().contains("tex_zzzzz"));
}

#[test]
fn two_documents_with_one_id_are_refused_naming_both() {
    let error =
        AssetIndex::from_entries([entry("tex_aaaaa", "z.atl"), entry("tex_aaaaa", "b.atl")])
            .unwrap_err();
    assert_eq!(code(&error), "ATL-ASSET-0001");
    let text = error.to_string();
    assert!(
        text.contains("`b.atl`") && text.contains("`z.atl`"),
        "{text}"
    );
    let first = text.find("`b.atl`").unwrap();
    let second = text.find("`z.atl`").unwrap();
    assert!(first < second, "the smaller path is named first: {text}");
}

#[test]
fn one_path_under_two_ids_is_a_caller_bug() {
    let error =
        AssetIndex::from_entries([entry("tex_aaaaa", "t.atl"), entry("mat_bbbbb", "t.atl")])
            .unwrap_err();
    assert!(error.to_string().contains("t.atl"));
}

#[test]
fn a_target_resolves_to_a_project_path() {
    let index = AssetIndex::from_entries([entry("tex_aaaaa", "a/t.atl")]).unwrap();
    assert_eq!(
        index.resolve(&Target::Id(id("tex_aaaaa"))).unwrap(),
        path("a/t.atl")
    );
    assert_eq!(
        index.resolve(&Target::File("x/y.atl".into())).unwrap(),
        path("x/y.atl")
    );
    let escape = index.resolve(&Target::File("../y.atl".into())).unwrap_err();
    assert_eq!(code(&escape), "ATL-ASSET-0003");
    let unknown = index.resolve(&Target::Id(id("tex_zzzzz"))).unwrap_err();
    assert_eq!(code(&unknown), "ATL-ASSET-0002");
}

fn arbitrary_entries() -> impl Strategy<Value = Vec<AssetEntry>> {
    // Unique ids and unique paths, so the only variable is the order.
    prop::collection::btree_set(0_u32..500, 0..24).prop_map(|numbers| {
        numbers
            .into_iter()
            .map(|n| entry(&format!("ast_{n:05}"), &format!("dir{}/f{n}.atl", n % 4)))
            .collect()
    })
}

proptest! {
    /// The index is the same whatever order the documents were found in.
    #[test]
    fn the_index_does_not_depend_on_the_order(entries in arbitrary_entries(), seed in any::<u64>()) {
        let straight = AssetIndex::from_entries(entries.clone()).unwrap();
        let mut shuffled = entries;
        // A deterministic shuffle from the seed (no external randomness).
        let mut state = seed | 1;
        for i in (1..shuffled.len()).rev() {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            shuffled.swap(i, usize::try_from(state % (i as u64 + 1)).unwrap());
        }
        prop_assert_eq!(AssetIndex::from_entries(shuffled).unwrap(), straight);
    }

    /// A duplicate is reported the same way whatever the order.
    #[test]
    fn a_duplicate_error_does_not_depend_on_the_order(extra in 0_usize..3) {
        let mut entries = vec![
            entry("dup_aaaaa", "m/two.atl"),
            entry("dup_aaaaa", "a/one.atl"),
            entry("dup_aaaaa", "z/three.atl"),
        ];
        let forward = AssetIndex::from_entries(entries.clone()).unwrap_err().to_string();
        entries.rotate_left(extra);
        let rotated = AssetIndex::from_entries(entries.clone()).unwrap_err().to_string();
        entries.reverse();
        let reversed = AssetIndex::from_entries(entries).unwrap_err().to_string();
        prop_assert_eq!(&forward, &rotated);
        prop_assert_eq!(&forward, &reversed);
    }
}

#[test]
fn scanning_a_folder_indexes_every_document_with_an_id() {
    let dir = Scratch::new();
    dir.write("tex/rock.atl", &doc("id: \"tex_aaaaa\""));
    dir.write(
        "mat/rock.atl",
        &doc("id: \"mat_bbbbb\", texture: { ref: \"tex_aaaaa\" }"),
    );
    dir.write("notes.atl", &doc("note: \"no id here\""));
    dir.write("readme.txt", "ignored");
    let project = Project::open(dir.path()).unwrap();
    let found = scan(&project, &Limits::default()).unwrap();
    assert_eq!(found.index.len(), 2);
    assert_eq!(
        found.index.path_of(&id("tex_aaaaa")).unwrap(),
        &path("tex/rock.atl")
    );
    assert_eq!(
        found.documents.len(),
        3,
        "every document is hashed, with or without an id"
    );
    assert!(found.problems.is_empty());
    let text = fs::read_to_string(dir.path().join("tex/rock.atl")).unwrap();
    assert_eq!(
        found.documents[&path("tex/rock.atl")],
        Hash::of(text.as_bytes())
    );
}

#[test]
fn moving_a_file_keeps_its_id_and_changes_only_the_path() {
    let dir = Scratch::new();
    dir.write("old/rock.atl", &doc("id: \"tex_aaaaa\""));
    let project = Project::open(dir.path()).unwrap();
    let before = scan(&project, &Limits::default()).unwrap();
    fs::create_dir_all(dir.path().join("new")).unwrap();
    fs::rename(
        dir.path().join("old/rock.atl"),
        dir.path().join("new/stone.atl"),
    )
    .unwrap();
    let after = scan(&project, &Limits::default()).unwrap();
    assert_eq!(
        before.index.path_of(&id("tex_aaaaa")).unwrap(),
        &path("old/rock.atl")
    );
    assert_eq!(
        after.index.path_of(&id("tex_aaaaa")).unwrap(),
        &path("new/stone.atl")
    );
    assert_eq!(
        before.index.get(&id("tex_aaaaa")).unwrap().hash,
        after.index.get(&id("tex_aaaaa")).unwrap().hash,
        "the content did not change"
    );
}

#[test]
fn a_broken_document_is_a_problem_and_the_others_are_still_indexed() {
    let dir = Scratch::new();
    dir.write("good.atl", &doc("id: \"tex_aaaaa\""));
    dir.write("bad.atl", "this is not a document");
    let project = Project::open(dir.path()).unwrap();
    let found = scan(&project, &Limits::default()).unwrap();
    assert_eq!(found.index.len(), 1);
    assert_eq!(found.problems.len(), 1);
    assert_eq!(found.problems[0].0, path("bad.atl"));
    assert_eq!(found.problems[0].1.code().to_string(), "ATL-FORMAT-0003");
}

#[test]
fn a_duplicate_id_between_files_fails_the_scan() {
    let dir = Scratch::new();
    dir.write("a.atl", &doc("id: \"tex_aaaaa\""));
    dir.write("copy/a.atl", &doc("id: \"tex_aaaaa\""));
    let project = Project::open(dir.path()).unwrap();
    let error = scan(&project, &Limits::default()).unwrap_err();
    assert_eq!(code(&error), "ATL-ASSET-0001");
    assert!(error.to_string().contains("`a.atl`") && error.to_string().contains("`copy/a.atl`"));
}

#[test]
fn the_text_limits_apply_to_every_scanned_document() {
    let dir = Scratch::new();
    dir.write("big.atl", &doc("id: \"tex_aaaaa\""));
    let project = Project::open(dir.path()).unwrap();
    let tight = Limits {
        max_bytes: 8,
        ..Limits::default()
    };
    let found = scan(&project, &tight).unwrap();
    assert_eq!(found.index.len(), 0);
    assert_eq!(found.problems.len(), 1);
    assert_eq!(found.problems[0].1.code().to_string(), "ATL-FORMAT-0002");
}

#[test]
fn two_scans_of_one_folder_give_the_same_result() {
    let dir = Scratch::new();
    for n in 0..20 {
        dir.write(
            &format!("d{}/f{n}.atl", n % 3),
            &doc(&format!("id: \"ast_{n:05}\"")),
        );
    }
    let project = Project::open(dir.path()).unwrap();
    let first = scan(&project, &Limits::default()).unwrap();
    let second = scan(&project, &Limits::default()).unwrap();
    assert_eq!(first.index, second.index);
    assert_eq!(first.documents, second.documents);
}

#[test]
fn reading_the_documents_does_not_refuse_a_duplicate_id() {
    let dir = Scratch::new();
    dir.write("a.atl", &doc("id: \"tex_aaaaa\""));
    dir.write("b.atl", &doc("id: \"tex_aaaaa\""));
    dir.write("c.atl", &doc("name: \"none\""));
    let project = Project::open(dir.path()).unwrap();
    let read = read_documents(&project, &Limits::default()).unwrap();
    assert_eq!(
        read.entries.len(),
        2,
        "both claims are returned for the caller to judge"
    );
    assert_eq!(read.documents.len(), 3);
    assert!(read.problems.is_empty());
}
