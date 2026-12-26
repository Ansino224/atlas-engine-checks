//! Tests of project paths: the confinement rules for names that come from untrusted text.

use atlas_format::join_path;
use proptest::prelude::*;

use crate::ProjectPath;

fn refused(text: &str) -> String {
    let error = ProjectPath::new(text).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-ASSET-0003", "for {text:?}");
    error.to_string()
}

#[test]
fn plain_relative_paths_are_accepted() {
    for text in [
        "a.atl",
        "assets/rock.atl",
        "a b/c d.atl",
        "x/.hidden.atl",
        "a/b/c/d.atl",
    ] {
        let path = ProjectPath::new(text).unwrap();
        assert_eq!(path.as_str(), text);
        assert_eq!(path.to_string(), text);
    }
}

#[test]
fn names_that_leave_or_confuse_the_project_are_refused() {
    let bad = [
        "",
        "/abs.atl",
        "../x.atl",
        "a/../b.atl",
        "a/..",
        "a/./b.atl",
        "./a.atl",
        "a//b.atl",
        "a/",
        "a\\b.atl",
        "C:/x.atl",
        "c:x.atl",
        "a:b",
        "a\0b",
        "a\tb",
        "a\nb",
        "a\u{7f}b",
        ".atlas",
        ".atlas/cache/x",
        "a/b.",
        "a/b ",
        "con",
        "a/CON.atl",
        "a/nul.txt",
        "lpt1.atl",
        "COM9",
    ];
    for text in bad {
        let _ = refused(text);
    }
}

#[test]
fn the_reasons_say_what_is_wrong() {
    assert!(refused("a/../b.atl").contains("`..`"));
    assert!(refused("/abs.atl").contains("absolute"));
    assert!(refused("a\\b.atl").contains("backslash"));
    assert!(refused("a:b").contains("colon"));
    assert!(refused("a/con.atl").contains("device"));
    assert!(refused(".atlas/x").contains("machine state"));
    assert!(refused("").contains("empty"));
}

#[test]
fn the_dot_atlas_rule_only_applies_to_the_first_segment() {
    assert!(ProjectPath::new("sub/.atlas/x.atl").is_ok());
    assert!(ProjectPath::new(".atlasx/x.atl").is_ok());
}

#[test]
fn the_atlas_folder_guard_ignores_case() {
    // Windows opens the same folder for every one of these.
    for text in [".ATLAS", ".Atlas/cache/x", ".aTLas/x.atl"] {
        assert!(refused(text).contains("machine state"), "{text}");
    }
    assert!(ProjectPath::new("sub/.ATLAS/x.atl").is_ok());
}

#[test]
fn a_path_that_is_too_long_is_refused() {
    let long = "a/".repeat(600) + "b.atl";
    assert!(refused(&long).contains("long"));
    let at_limit = "a".repeat(1024);
    assert!(ProjectPath::new(&at_limit).is_ok());
    assert!(ProjectPath::new(&"a".repeat(1025)).is_err());
}

#[test]
fn paths_sort_by_text() {
    let mut paths: Vec<_> = ["b.atl", "a/z.atl", "a.atl"]
        .iter()
        .map(|t| ProjectPath::new(t).unwrap())
        .collect();
    paths.sort();
    let texts: Vec<_> = paths.iter().map(ProjectPath::as_str).collect();
    assert_eq!(texts, ["a.atl", "a/z.atl", "b.atl"]);
}

proptest! {
    /// Whatever text is given, an accepted path is relative, normal and agrees with the
    /// composition rule of the format crate.
    #[test]
    fn accepted_paths_are_confined(text in "[a-zA-Z0-9_./\\\\: ]{0,40}") {
        if let Ok(path) = ProjectPath::new(&text) {
            let s = path.as_str();
            prop_assert!(!s.starts_with('/'));
            prop_assert!(s.split('/').all(|seg| !seg.is_empty() && seg != "." && seg != ".."));
            prop_assert!(!s.contains(['\\', ':', '\0']));
            prop_assert_eq!(join_path("", s).unwrap(), s.to_owned());
        }
    }

    /// `..` anywhere never works.
    #[test]
    fn dotdot_is_never_accepted(prefix in "[a-z]{1,5}", suffix in "[a-z]{1,5}") {
        let text = format!("{prefix}/../{suffix}");
        prop_assert!(ProjectPath::new(&text).is_err());
    }
}
