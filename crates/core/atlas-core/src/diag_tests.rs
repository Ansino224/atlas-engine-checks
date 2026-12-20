//! Tests of `diag`.

use super::{validate_registry, Diagnostic, ErrorCode, ErrorInfo, Kind, Severity};
use crate::{AtlasError, Result};

define_errors! {
    TEST_REGISTRY;
    IMPORT_FAILED = "ASSET", 12, Content, Error, "Could not import `{path}`: {reason}", "Check the format.";
    EMPTY_PATH = "ASSET", 13, Usage, Warning, "The path is empty", "";
    BROKEN = "CORE", 9, Bug, Fatal, "Invariant `{what}` broken", "";
}

#[test]
fn code_displays_with_zero_padding() {
    assert_eq!(ErrorCode::new("CORE", 7).to_string(), "ATL-CORE-0007");
    assert_eq!(IMPORT_FAILED.code.to_string(), "ATL-ASSET-0012");
}

#[test]
fn code_parse_round_trips_and_rejects_garbage() {
    let code = ErrorCode::parse("ATL-RENDER-0123").unwrap();
    assert_eq!(code, ErrorCode::new("RENDER", 123));
    assert_eq!(code.to_string(), "ATL-RENDER-0123");
    for bad in [
        "",
        "ATL-CORE",
        "CORE-0001",
        "ATL-core-0001",
        "ATL--0001",
        "ATL-CORE-x",
        "ATL-CORE-12345",
        "ATL-CORE-0001-9",
    ] {
        assert!(ErrorCode::parse(bad).is_err(), "`{bad}` should be rejected");
    }
}

#[test]
fn registry_validation_accepts_good_tables_and_rejects_bad_ones() {
    validate_registry(TEST_REGISTRY).unwrap();
    assert!(
        validate_registry(&[IMPORT_FAILED, IMPORT_FAILED]).is_err(),
        "duplicate code"
    );
    let unbalanced = ErrorInfo {
        message: "oops {path",
        ..EMPTY_PATH
    };
    assert!(validate_registry(&[unbalanced]).is_err());
    let bad_name = ErrorInfo {
        message: "oops {pa th}",
        ..EMPTY_PATH
    };
    assert!(validate_registry(&[bad_name]).is_err());
    let empty = ErrorInfo {
        message: "",
        ..EMPTY_PATH
    };
    assert!(validate_registry(&[empty]).is_err());
}

#[test]
fn diagnostic_renders_its_template() {
    let d = Diagnostic::new(
        &IMPORT_FAILED,
        &[("path", "a.png".into()), ("reason", "bad header".into())],
    );
    assert_eq!(d.message, "Could not import `a.png`: bad header");
    assert_eq!(d.code, IMPORT_FAILED.code);
    assert_eq!(d.kind, Kind::Content);
    assert_eq!(d.severity, Severity::Error);
    assert_eq!(d.hints, ["Check the format."]);
    assert_eq!(
        d.to_string(),
        "ATL-ASSET-0012: Could not import `a.png`: bad header"
    );
}

#[test]
fn missing_arguments_stay_visible_and_empty_hints_are_skipped() {
    let d = Diagnostic::new(&IMPORT_FAILED, &[("path", "a.png".into())]);
    assert_eq!(d.message, "Could not import `a.png`: {reason}");
    assert!(Diagnostic::new(&BROKEN, &[("what", "x".into())])
        .hints
        .is_empty());
}

#[test]
fn builders_accumulate_context() {
    let d = Diagnostic::new(&EMPTY_PATH, &[])
        .with_subject("asset:ui/logo")
        .with_cause("os error 2")
        .with_hint("pick a file")
        .with_context("tick", "42");
    assert_eq!(d.subject.as_deref(), Some("asset:ui/logo"));
    assert_eq!(d.causes, ["os error 2"]);
    assert_eq!(d.hints, ["pick a file"]);
    assert_eq!(d.context, [("tick".to_string(), "42".to_string())]);
}

#[test]
fn severities_are_ordered() {
    assert!(Severity::Info < Severity::Warning);
    assert!(Severity::Warning < Severity::Error);
    assert!(Severity::Error < Severity::Fatal);
}

fn load(path: &str) -> Result<()> {
    ensure!(!path.is_empty(), EMPTY_PATH);
    bail!(IMPORT_FAILED, path = path, reason = "unsupported");
}

#[test]
fn err_macros_build_coded_errors_with_engine_location() {
    let AtlasError::Coded(d) = load("x.png").unwrap_err() else {
        panic!("expected a coded error")
    };
    assert_eq!(d.code, IMPORT_FAILED.code);
    assert_eq!(d.message, "Could not import `x.png`: unsupported");
    let loc = d.location.as_ref().unwrap();
    assert!(loc.file.ends_with("diag_tests.rs"), "{}", loc.file);
    assert!(loc.line > 0);
    let AtlasError::Coded(e) = load("").unwrap_err() else {
        panic!("expected a coded error")
    };
    assert_eq!(e.code, EMPTY_PATH.code);
    assert_eq!(
        err!(EMPTY_PATH).to_string(),
        "ATL-ASSET-0013: The path is empty"
    );
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "ATL-CORE-0009")]
fn atlas_bug_stops_development_builds() {
    let _ = atlas_bug!(BROKEN, what = "ring is never empty");
}

#[test]
fn legacy_errors_map_to_core_codes() {
    let cases = [
        (AtlasError::InvalidArgument("a".into()), "ATL-CORE-0001"),
        (AtlasError::NotFound("b".into()), "ATL-CORE-0002"),
        (AtlasError::DuplicateModule("m"), "ATL-CORE-0003"),
        (
            AtlasError::MissingDependency {
                module: "a",
                missing: "b",
            },
            "ATL-CORE-0004",
        ),
        (AtlasError::DependencyCycle("c"), "ATL-CORE-0005"),
        (AtlasError::Internal("d".into()), "ATL-CORE-0007"),
    ];
    for (error, code) in cases {
        assert_eq!(error.code().to_string(), code);
        let d = error.to_diagnostic();
        assert_eq!(d.code.to_string(), code);
        assert!(!d.message.is_empty());
    }
    let io = AtlasError::from(std::io::Error::other("disk"));
    assert_eq!(io.code().to_string(), "ATL-CORE-0006");
    assert!(io.to_diagnostic().message.contains("disk"));
}

#[test]
fn core_registry_is_valid() {
    validate_registry(crate::errors::REGISTRY).unwrap();
}
