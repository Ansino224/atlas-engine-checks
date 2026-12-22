//! Guarantee checked in CI: every workspace crate has a module document and appears in the
//! `docs.crates` tool, with its tier, family and status.
#![expect(
    clippy::expect_used,
    clippy::panic,
    reason = "a test may panic with a message"
)]

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::process::Command;

use atlas_mcp::{crates, parse, DocsRoot, Json};

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

/// The package names `cargo metadata` reports, an independent source of truth.
fn workspace_packages() -> BTreeSet<String> {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let out = Command::new(cargo)
        .args([
            "metadata",
            "--format-version",
            "1",
            "--no-deps",
            "--offline",
        ])
        .current_dir(repo())
        .output()
        .expect("run cargo metadata");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let json = parse(&String::from_utf8(out.stdout).expect("utf-8")).expect("metadata is JSON");
    let Some(Json::Array(packages)) = json.get("packages") else {
        panic!("no packages in the metadata");
    };
    packages
        .iter()
        .filter_map(|p| match p.get("name") {
            Some(Json::Str(name)) => Some(name.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn every_workspace_crate_is_in_docs_crates_with_a_module_document() {
    let docs = DocsRoot::open(&repo().join("docs")).expect("open docs");
    let listed = crates(&docs).expect("docs.crates");
    let in_tool: BTreeSet<String> = listed.iter().map(|c| c.name.clone()).collect();
    let expected = workspace_packages();
    assert!(
        expected.len() > 25,
        "only {} packages found",
        expected.len()
    );
    let missing: Vec<_> = expected.difference(&in_tool).collect();
    assert!(missing.is_empty(), "not in docs.crates: {missing:?}");
    let extra: Vec<_> = in_tool.difference(&expected).collect();
    assert!(
        extra.is_empty(),
        "docs.crates lists unknown crates: {extra:?}"
    );
    for c in &listed {
        assert!(
            c.module.is_some(),
            "{} has no docs/modules/{}.md",
            c.name,
            c.name
        );
        assert!(c.tier.is_some(), "{} has no tier", c.name);
        assert!(c.family.is_some(), "{} has no family", c.name);
        assert!(c.status.is_some(), "{} has no status", c.name);
    }
}
