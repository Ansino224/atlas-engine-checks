use crate::metadata::parse;

const SAMPLE: &str = r#"{"packages":[{"name":"a","manifest_path":"/r/crates/core/a/Cargo.toml","dependencies":[{"name":"b","kind":"dev"}],"metadata":{"atlas":{"tier":0,"family":"core","status":"experimental"}}}],"target_directory":"/r/target","workspace_root":"/r"}"#;

#[test]
fn packages_and_the_target_folder_come_from_one_document() {
    let meta = parse(SAMPLE, "/r").unwrap();
    assert_eq!(meta.packages.len(), 1);
    assert_eq!(meta.packages[0].manifest, "crates/core/a/Cargo.toml");
    assert_eq!(meta.target_directory, std::path::PathBuf::from("/r/target"));
}

#[test]
fn a_document_without_a_target_folder_is_refused() {
    let without = SAMPLE.replace(",\"target_directory\":\"/r/target\"", "");
    assert!(parse(&without, "/r")
        .unwrap_err()
        .contains("target_directory"));
    assert!(parse("not json", "/r").is_err());
}

/// 2026-12-19: a test of `atlas-runtime` was green with the crate's own features and red with the
/// ones the workspace turns on (`debug-overlay`, from the Studio).
#[test]
fn the_features_are_the_ones_the_whole_workspace_turns_on() {
    use crate::metadata::{load_features, parse_features};
    let text = "a v0.1.0 (C:\\x (1)\\a)|default,window\nb v0.1.0 (C:\\x\\b)|\n";
    assert_eq!(parse_features(text), ["a/default", "a/window"]);
    let real = load_features(&crate::test_support::real_repo()).unwrap();
    assert!(
        real.contains(&"atlas-runtime/debug-overlay".to_string()),
        "{real:?}"
    );
}
