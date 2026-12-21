//! The folder rules of the paths an MCP client gives: below the served folder, after `..`, with
//! the existing part resolved by the platform.

use std::path::PathBuf;

use crate::served_paths::{below, new_project_path};
use crate::test_support::TempTree;

/// A served folder `served` and a sibling `served2` whose name starts the same, both canonical.
fn tree() -> (TempTree, PathBuf) {
    let t = TempTree::new();
    t.file("served/a/keep.txt", "x")
        .file("served2/keep.txt", "x");
    let root = std::fs::canonicalize(t.path().join("served")).unwrap();
    (t, root)
}

#[test]
fn a_folder_below_is_resolved_to_its_full_path() {
    let (_t, root) = tree();
    assert_eq!(below(&root, "out", "dist").unwrap(), root.join("dist"));
    assert_eq!(below(&root, "out", "a").unwrap(), root.join("a"));
    assert_eq!(below(&root, "out", "./a/b/../c").unwrap(), root.join("a/c"));
    assert_eq!(below(&root, "out", "x/y/z").unwrap(), root.join("x/y/z"));
    let absolute = root.join("abs").display().to_string();
    assert_eq!(below(&root, "out", &absolute).unwrap(), root.join("abs"));
}

#[test]
fn the_served_folder_itself_and_everything_outside_are_refused() {
    let (t, root) = tree();
    let sibling = t.path().join("served2/new").display().to_string();
    let up = root.join("..").join("x").display().to_string();
    for path in [
        "",
        ".",
        "a/..",
        "..",
        "../x",
        "a/../../x",
        "../served2/new",
        &sibling,
        &up,
    ] {
        let error = below(&root, "out", path).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-MCP-0007", "{path}: {error}");
        assert!(error.to_string().contains("out"), "{error}");
    }
}

#[test]
fn a_new_project_takes_plain_relative_parts_only() {
    let (_t, root) = tree();
    let made = new_project_path(&root, "levels/demo").unwrap();
    let expected = root.join("levels/demo").display().to_string();
    assert_eq!(made, atlas_reflect::Value::Str(expected));
    let inside = root.join("x").display().to_string();
    for path in ["", "./x", "a/../x", "../x", &inside] {
        let error = new_project_path(&root, path).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-MCP-0007", "{path}: {error}");
    }
}
