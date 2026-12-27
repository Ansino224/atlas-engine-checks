use std::path::PathBuf;

use crate::choose::choose_from;
use crate::layers::Package;
use crate::metadata::Metadata;
use crate::select::{ExtraInput, Selection};

fn meta() -> Metadata {
    Metadata {
        packages: vec![
            Package {
                name: "a".into(),
                manifest: "crates/core/a/Cargo.toml".into(),
                ..Package::default()
            },
            Package {
                name: "b".into(),
                manifest: "crates/core/b/Cargo.toml".into(),
                ..Package::default()
            },
        ],
        target_directory: PathBuf::from("target"),
    }
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "the shape of the changes argument"
)]
fn paths(list: &[&str]) -> Result<Vec<String>, String> {
    Ok(list.iter().map(|p| (*p).to_string()).collect())
}

#[test]
fn a_normal_change_gives_a_package_set() {
    let m = meta();
    let s = choose_from(
        paths(&["crates/core/a/src/lib.rs"]),
        Ok(&m),
        Ok(vec![]),
        &[],
    );
    assert_eq!(s.names(), Some(vec!["a".to_string()]));
}

#[test]
fn every_failure_to_compute_an_input_gives_a_full_run_with_the_reason() {
    let m = meta();
    let bad = "boom".to_string();
    let cases = [
        (
            choose_from(paths(&["x"]), Err(&bad), Ok(vec![]), &[]),
            "cannot read the package graph: boom",
        ),
        (
            choose_from(Err("no base".into()), Ok(&m), Ok(vec![]), &[]),
            "cannot compute the changes: no base",
        ),
        (
            choose_from(paths(&[]), Ok(&m), Ok(vec![]), &[]),
            "nothing to select",
        ),
        (
            choose_from(
                paths(&["crates/core/a/src/lib.rs"]),
                Ok(&m),
                Err("bad line".into()),
                &[],
            ),
            "cannot read the extra inputs: bad line",
        ),
    ];
    for (selection, reason) in cases {
        assert!(selection.is_full(), "{reason}");
        assert!(
            selection.explain().iter().any(|l| l.contains(reason)),
            "{reason}: {:?}",
            selection.explain()
        );
    }
}

#[test]
fn extras_and_drafted_packages_are_used() {
    let m = meta();
    let extras = vec![ExtraInput {
        package: "b".into(),
        glob: "docs/**".into(),
        tests_only: false,
    }];
    let s = choose_from(paths(&["docs/x.md"]), Ok(&m), Ok(extras), &[]);
    assert_eq!(s.names(), Some(vec!["b".to_string()]));
    let s = choose_from(
        paths(&["docs/x.md"]),
        Ok(&m),
        Ok(vec![]),
        &["a".to_string()],
    );
    assert!(matches!(&s, Selection::Packages(set) if set.contains_key("a")));
}
