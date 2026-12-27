//! Cross-document references and file references in `check`.

use std::collections::BTreeSet;

use atlas_assets::Project;
use proptest::prelude::*;

use crate::testutil::{doc, Scratch};
use crate::{execute, run, Mode, Summary};

const UNKNOWN_ID: &str = "ATL-ASSET-0008";
const MISSING_FILE: &str = "ATL-ASSET-0009";

fn go(dir: &Scratch) -> Summary {
    run(&Project::open(dir.path()).unwrap(), Mode::Check).unwrap()
}

fn texture(dir: &Scratch, id: &str) {
    dir.write(&format!("tex/{id}.atl"), &doc(&format!("id: \"{id}\"")));
}

fn messages(summary: &Summary, path: &str) -> Vec<String> {
    summary
        .failures
        .iter()
        .filter(|(name, _)| name == path)
        .map(|(_, message)| message.clone())
        .collect()
}

#[test]
fn check_resolves_a_reference_to_a_registered_asset() {
    let dir = Scratch::new();
    texture(&dir, "tex_aaaaa");
    dir.write(
        "mat.atl",
        &doc("id: \"mat_bbbbb\", map: { ref: \"tex_aaaaa\" }"),
    );
    std::fs::write(
        dir.path().join("tex/logo.png"),
        atlas_image::encode_png(2, 2, &[7; 16]).unwrap(),
    )
    .unwrap();
    dir.write("logo.atl", &doc("logo: { ref: \"tex/logo.png\" }"));
    let summary = go(&dir);
    assert!(summary.ok(), "{summary:?}");
}

#[test]
fn check_reports_an_unknown_reference_with_document_and_id() {
    let dir = Scratch::new();
    texture(&dir, "tex_aaaaa");
    dir.write(
        "mat.atl",
        &doc("id: \"mat_bbbbb\", map: { ref: \"tex_zzzzz\" }"),
    );
    let summary = go(&dir);
    let found = messages(&summary, "mat.atl");
    assert_eq!(found.len(), 1, "{summary:?}");
    assert!(found[0].contains(UNKNOWN_ID), "{}", found[0]);
    assert!(found[0].contains("tex_zzzzz"), "{}", found[0]);
    assert!(found[0].contains("mat.atl"), "{}", found[0]);
    assert!(found[0].contains("map"), "{}", found[0]);
}

#[test]
fn check_reports_a_missing_file_reference_with_document_and_path() {
    let dir = Scratch::new();
    dir.write("scene.atl", &doc("sky: { ref: \"tex/sky.png\" }"));
    let summary = go(&dir);
    let found = messages(&summary, "scene.atl");
    assert_eq!(found.len(), 1, "{summary:?}");
    assert!(found[0].contains(MISSING_FILE), "{}", found[0]);
    assert!(found[0].contains("tex/sky.png"), "{}", found[0]);
    assert!(found[0].contains("scene.atl"), "{}", found[0]);
}

#[test]
fn the_command_line_prints_each_code_with_the_document() {
    let dir = Scratch::new();
    texture(&dir, "tex_aaaaa");
    dir.write("ok.atl", &doc("map: { ref: \"tex_aaaaa\" }"));
    let cwd = dir.path();
    let args = |items: &[&str]| items.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
    let passed = execute(&args(&["check", "."]), cwd);
    assert_eq!(passed.code, 0, "{:?}", passed.stdout);
    dir.write(
        "bad.atl",
        &doc("a: { ref: \"tex_zzzzz\" }, b: { ref: \"gone.png\" }"),
    );
    let failed = execute(&args(&["check", "."]), cwd);
    assert_eq!(failed.code, 1);
    let text = failed.stdout.join("\n");
    assert!(
        text.contains("error: bad.atl: ") && text.contains(UNKNOWN_ID),
        "{text}"
    );
    assert!(
        text.contains(MISSING_FILE) && text.contains("gone.png"),
        "{text}"
    );
}

#[test]
fn check_reports_every_problem_not_only_the_first() {
    let dir = Scratch::new();
    dir.write(
        "mat.atl",
        &doc("a: { ref: \"tex_aaaaa\" }, b: { ref: \"tex_bbbbb\" }, c: { ref: \"no.png\" }"),
    );
    let summary = go(&dir);
    let found = messages(&summary, "mat.atl");
    assert_eq!(found.len(), 3, "{summary:?}");
    assert!(found.iter().any(|m| m.contains("tex_aaaaa")));
    assert!(found.iter().any(|m| m.contains("tex_bbbbb")));
    assert!(found.iter().any(|m| m.contains("no.png")));
}

#[test]
fn a_reference_inside_nested_values_is_found() {
    let dir = Scratch::new();
    dir.write(
        "mat.atl",
        &doc("layers: [ { name: \"a\", inner: { deep: [ { ref: \"tex_deepx\" } ] } } ]"),
    );
    let summary = go(&dir);
    let found = messages(&summary, "mat.atl");
    assert_eq!(found.len(), 1, "{summary:?}");
    assert!(found[0].contains("tex_deepx"), "{}", found[0]);
}

#[test]
fn a_reference_in_a_document_that_is_not_indexed_is_still_checked() {
    let dir = Scratch::new();
    texture(&dir, "tex_aaaaa");
    dir.write(
        "noid.atl",
        &doc("a: { ref: \"tex_aaaaa\" }, b: { ref: \"tex_nopexx\" }"),
    );
    let summary = go(&dir);
    let found = messages(&summary, "noid.atl");
    assert_eq!(found.len(), 1, "{summary:?}");
    assert!(found[0].contains("tex_nopexx"), "{}", found[0]);
}

#[test]
fn a_reference_to_an_element_of_the_same_document_still_resolves() {
    let dir = Scratch::new();
    dir.write(
        "scene.atl",
        &doc(
            "cam: { id: \"ent_cam01\", look: { ref: \"ent_sun01\" } }, sun: { id: \"ent_sun01\" }",
        ),
    );
    let summary = go(&dir);
    assert!(summary.ok(), "{summary:?}");
}

#[test]
fn check_is_deterministic_in_the_order_of_problems() {
    let dir = Scratch::new();
    dir.write(
        "b.atl",
        &doc("x: { ref: \"tex_bbbbb\" }, y: { ref: \"tex_aaaaa\" }"),
    );
    dir.write("a.atl", &doc("x: { ref: \"zzz/missing.png\" }"));
    let first = go(&dir);
    let again = go(&dir);
    assert_eq!(first.failures, again.failures);
    assert_eq!(first.failures.len(), 3, "{first:?}");
    let mut sorted = first.failures.clone();
    sorted.sort();
    assert_eq!(first.failures, sorted);
    assert_eq!(first.failures[0].0, "a.atl");
}

#[test]
fn reference_check_is_part_of_the_cached_check_task() {
    let dir = Scratch::new();
    dir.write(
        "mat.atl",
        &doc("map: { ref: \"tex_aaaaa\" }, f: { ref: \"f.png\" }"),
    );
    let first = go(&dir);
    assert_eq!(first.failures.len(), 2, "{first:?}");
    let second = go(&dir);
    assert_eq!((second.ran, second.cached), (0, 1), "{second:?}");
    assert_eq!(second.failures, first.failures);
    // The texture appears: the document did not change but its answer does.
    texture(&dir, "tex_aaaaa");
    let third = go(&dir);
    assert_eq!(messages(&third, "mat.atl").len(), 1, "{third:?}");
    // The file appears.
    std::fs::write(
        dir.path().join("f.png"),
        atlas_image::encode_png(2, 2, &[7; 16]).unwrap(),
    )
    .unwrap();
    let fourth = go(&dir);
    assert!(fourth.ok(), "{fourth:?}");
    assert_eq!(go(&dir).ran, 0);
    // The texture goes away again.
    std::fs::remove_file(dir.path().join("tex/tex_aaaaa.atl")).unwrap();
    let fifth = go(&dir);
    assert_eq!(messages(&fifth, "mat.atl").len(), 1, "{fifth:?}");
}

#[test]
fn an_id_is_compared_whole_not_by_prefix() {
    let dir = Scratch::new();
    texture(&dir, "tex_aaaaab");
    dir.write("mat.atl", &doc("map: { ref: \"tex_aaaaa\" }"));
    let summary = go(&dir);
    assert_eq!(messages(&summary, "mat.atl").len(), 1, "{summary:?}");
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    #[test]
    fn exactly_the_unresolved_references_are_reported(
        registered in proptest::collection::btree_set(0usize..8, 0..8),
        used in proptest::collection::vec(0usize..8, 0..10),
    ) {
        let name = |n: usize| format!("tex_aaaa{}", (b'a' + n as u8) as char);
        let dir = Scratch::new();
        for &n in &registered {
            texture(&dir, &name(n));
        }
        let refs: Vec<String> = used.iter().map(|&n| format!("{{ ref: \"{}\" }}", name(n))).collect();
        dir.write("user.atl", &doc(&format!("list: [ {} ]", refs.join(", "))));
        let summary = go(&dir);
        let expected: Vec<usize> = used.iter().copied().filter(|n| !registered.contains(n)).collect();
        let found = messages(&summary, "user.atl");
        prop_assert_eq!(found.len(), expected.len());
        let reported: BTreeSet<usize> = (0..8).filter(|&n| found.iter().any(|m| m.contains(&name(n)))).collect();
        let wanted: BTreeSet<usize> = expected.into_iter().collect();
        prop_assert_eq!(reported, wanted);
    }

    #[test]
    fn arbitrary_documents_never_panic_the_check(text in "\\PC{0,200}", body in "[ -~]{0,120}") {
        let dir = Scratch::new();
        dir.write("raw.atl", &text);
        dir.write("shaped.atl", &doc(&body));
        dir.write("refs.atl", &doc(&format!("a: {{ ref: \"{}\" }}", body.replace('"', ""))));
        let project = Project::open(dir.path()).unwrap();
        let _ = run(&project, Mode::Check);
        let _ = run(&project, Mode::Check);
    }
}
