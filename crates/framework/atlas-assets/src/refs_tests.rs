//! Tests of reference resolution against the index and the project folder.

use atlas_format::{parse, Limits, StableId};
use atlas_history::Hash;

use crate::testutil::{doc, Scratch};
use crate::{check_references, input_hash, AssetEntry, AssetIndex, Project, ProjectPath, RefCheck};

fn index() -> AssetIndex {
    AssetIndex::from_entries([AssetEntry {
        id: StableId::parse("tex_aaaaa").unwrap(),
        path: ProjectPath::new("tex/a.atl").unwrap(),
        hash: Hash::of(b"a"),
    }])
    .unwrap()
}

fn check(dir: &Scratch, index: Option<&AssetIndex>, body: &str) -> RefCheck {
    let project = Project::open(dir.path()).unwrap();
    let document = parse("d.atl", &doc(body), &Limits::default()).unwrap();
    check_references(&project, index, "d.atl", &document.value).unwrap()
}

#[test]
fn problems_come_in_document_order() {
    let dir = Scratch::new();
    let body = "a: { ref: \"tex_zzzzz\" }, b: { ref: \"no/b.png\" }, c: { ref: \"tex_yyyyy\" }";
    let found = check(&dir, Some(&index()), body);
    let texts: Vec<String> = found.problems.iter().map(ToString::to_string).collect();
    assert_eq!(texts.len(), 3);
    assert!(texts[0].contains("tex_zzzzz"), "{texts:?}");
    assert!(texts[1].contains("no/b.png"), "{texts:?}");
    assert!(texts[2].contains("tex_yyyyy"), "{texts:?}");
}

#[test]
fn a_file_is_looked_up_from_the_project_folder_and_a_folder_is_not_a_file() {
    let dir = Scratch::new();
    dir.write("tex/sky.png", "x");
    let found = check(
        &dir,
        None,
        "a: { ref: \"tex/sky.png\" }, b: { ref: \"tex/sky.png/x\" }",
    );
    assert_eq!(found.problems.len(), 1);
    let project = Project::open(dir.path()).unwrap();
    let there = ProjectPath::new("tex/sky.png").unwrap();
    assert!(project.exists(&there));
    assert!(!project.exists(&ProjectPath::new("tex").unwrap()));
}

#[test]
fn without_an_index_only_files_are_checked() {
    let dir = Scratch::new();
    let found = check(&dir, None, "a: { ref: \"tex_zzzzz\" }");
    assert!(found.problems.is_empty() && found.inputs.is_empty());
}

#[test]
fn inputs_say_what_the_answer_depends_on_and_track_it() {
    let dir = Scratch::new();
    let index = index();
    let found = check(
        &dir,
        Some(&index),
        "a: { ref: \"tex_aaaaa\" }, b: { ref: \"f.bin\" }",
    );
    assert_eq!(found.inputs.len(), 2);
    let project = Project::open(dir.path()).unwrap();
    for (name, hash) in &found.inputs {
        assert_eq!(
            input_hash(&project, Some(&index), name),
            Some(*hash),
            "{name}"
        );
    }
    dir.write("f.bin", "x");
    assert_ne!(
        input_hash(&project, Some(&index), "ref-file:f.bin"),
        found.inputs.get("ref-file:f.bin").copied()
    );
    assert_eq!(input_hash(&project, Some(&index), "other.atl"), None);
    assert_eq!(input_hash(&project, None, "ref-id:tex_aaaaa"), None);
}
