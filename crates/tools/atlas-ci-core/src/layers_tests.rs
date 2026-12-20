use crate::layers::{
    check_packages, external_dependencies, folder_of_tier, mentions_editor_feature, parse_metadata,
    Date, Dep, Package,
};
use crate::test_support::{lines_of, Fixture};

const TODAY: Date = Date {
    year: 2026,
    month: 10,
    day: 10,
};

fn package(name: &str, tier: i64, manifest: &str) -> Package {
    Package {
        name: name.to_string(),
        manifest: manifest.to_string(),
        tier: Some(tier),
        family: "service".to_string(),
        status: "experimental".to_string(),
        ..Package::default()
    }
}

fn dep(name: &str, kind: Option<&str>) -> Dep {
    Dep {
        name: name.to_string(),
        kind: kind.map(str::to_string),
    }
}

/// A repository with the files every rule looks at, for the given packages.
fn base(packages: &[Package]) -> Fixture {
    let mut fixture = Fixture::new()
        .with("Cargo.toml", "[workspace]\n\n[workspace.dependencies]\n")
        .with("docs/dependencies.md", "# Dependencies\n");
    for package in packages {
        fixture = fixture.with(&format!("docs/modules/{}.md", package.name), "x\n");
    }
    fixture
}

fn run(fixture: &Fixture, packages: &[Package]) -> Vec<String> {
    check_packages(&fixture.repo(), packages, TODAY)
        .unwrap()
        .lines()
        .to_vec()
}

fn failures(fixture: &Fixture, packages: &[Package]) -> Vec<String> {
    let lines = run(fixture, packages);
    assert_eq!(lines[0], "layer check FAILED:", "{lines:?}");
    lines[1..]
        .iter()
        .map(|l| l.trim_start_matches("  - ").to_string())
        .collect()
}

#[test]
fn a_consistent_workspace_passes() {
    let packages = [
        package("atlas-core", 0, "crates/core/atlas-core/Cargo.toml"),
        Package {
            deps: vec![dep("atlas-core", None)],
            ..package("atlas-sim", 3, "crates/framework/atlas-sim/Cargo.toml")
        },
    ];
    let fixture = base(&packages);
    assert_eq!(
        run(&fixture, &packages),
        ["layers OK (2 crates, 0 warnings)"]
    );
}

#[test]
fn only_atlas_and_example_crates_are_ours() {
    let packages = [
        package("atlas-a", 0, "crates/core/atlas-a/Cargo.toml"),
        package("example-b", 9, "examples/b/Cargo.toml"),
        package("other", 0, "somewhere/Cargo.toml"),
    ];
    let fixture = base(&packages);
    assert_eq!(
        run(&fixture, &packages),
        ["layers OK (2 crates, 0 warnings)"]
    );
}

#[test]
fn missing_tier_or_family_is_reported_and_stops_the_other_rules_for_that_crate() {
    let mut no_family = package("atlas-a", 0, "elsewhere/Cargo.toml");
    no_family.family.clear();
    let mut no_tier = package("atlas-b", 0, "elsewhere/Cargo.toml");
    no_tier.tier = None;
    let packages = [no_family, no_tier];
    let fixture = Fixture::new()
        .with("Cargo.toml", "")
        .with("docs/dependencies.md", "");
    assert_eq!(
        failures(&fixture, &packages),
        [
            "atlas-a : missing [package.metadata.atlas] tier/family",
            "atlas-b : missing [package.metadata.atlas] tier/family"
        ]
    );
}

#[test]
fn an_upward_normal_or_build_dependency_fails_and_a_dev_one_warns() {
    let mut low = package("atlas-low", 1, "crates/platform/atlas-low/Cargo.toml");
    low.deps = vec![
        dep("atlas-high", None),
        dep("atlas-high", Some("build")),
        dep("atlas-high", Some("dev")),
        dep("atlas-same", None),
        dep("not-ours", None),
    ];
    let packages = [
        low,
        package("atlas-high", 3, "crates/framework/atlas-high/Cargo.toml"),
        package("atlas-same", 1, "crates/platform/atlas-same/Cargo.toml"),
    ];
    let fixture = base(&packages);
    let lines = run(&fixture, &packages);
    assert_eq!(
        lines,
        [
            "warning: atlas-low (tier 1) has a dev-dependency on higher tier atlas-high (tier 3)",
            "layer check FAILED:",
            "  - atlas-low (tier 1) depends upward on atlas-high (tier 3)",
            "  - atlas-low (tier 1) depends upward on atlas-high (tier 3)"
        ]
    );
}

#[test]
fn a_dependency_on_a_crate_without_a_tier_is_not_judged() {
    let mut a = package("atlas-a", 0, "crates/core/atlas-a/Cargo.toml");
    a.deps = vec![dep("atlas-b", None)];
    let mut b = package("atlas-b", 5, "crates/tools/atlas-b/Cargo.toml");
    b.family.clear();
    let packages = [a, b];
    let fixture = base(&packages);
    assert_eq!(
        failures(&fixture, &packages),
        ["atlas-b : missing [package.metadata.atlas] tier/family"]
    );
}

#[test]
fn the_status_must_be_a_known_label() {
    let mut a = package("atlas-a", 0, "crates/core/atlas-a/Cargo.toml");
    a.status = "wip".to_string();
    let packages = [a];
    let fixture = base(&packages);
    assert_eq!(
        failures(&fixture, &packages),
        ["atlas-a : status must be one of experimental, preview, stable, deprecated, got 'wip'"]
    );
}

#[test]
fn a_preview_crate_needs_a_review_date_that_has_not_passed() {
    let manifest = "crates/core/atlas-a/Cargo.toml";
    for (review_by, expected) in [
        ("", Some("atlas-a : a preview crate needs review_by = 'YYYY-MM-DD'")),
        ("soon", Some("atlas-a : a preview crate needs review_by = 'YYYY-MM-DD'")),
        ("2026-02-30", Some("atlas-a : a preview crate needs review_by = 'YYYY-MM-DD'")),
        (
            "2026-10-09",
            Some("atlas-a : review_by 2026-10-09 has passed: promote, extend with a reason, or remove"),
        ),
        ("2026-10-10", None),
        ("2026-10-11", None),
        ("2027-01-01", None),
    ] {
        let mut a = package("atlas-a", 0, manifest);
        a.status = "preview".to_string();
        a.review_by = review_by.to_string();
        let packages = [a];
        let fixture = base(&packages);
        let lines = run(&fixture, &packages);
        match expected {
            Some(message) => assert_eq!(lines, ["layer check FAILED:".to_string(), format!("  - {message}")], "{review_by}"),
            None => assert_eq!(lines, ["layers OK (1 crates, 0 warnings)"], "{review_by}"),
        }
    }
}

#[test]
fn a_deprecated_crate_needs_both_removal_and_replacement() {
    for (removal, replaced, ok) in [
        ("0.3", "atlas-b", true),
        ("", "atlas-b", false),
        ("0.3", "", false),
    ] {
        let mut a = package("atlas-a", 0, "crates/core/atlas-a/Cargo.toml");
        a.status = "deprecated".to_string();
        a.removal_in = removal.to_string();
        a.replaced_by = replaced.to_string();
        let packages = [a];
        let fixture = base(&packages);
        let lines = run(&fixture, &packages);
        if ok {
            assert_eq!(lines, ["layers OK (1 crates, 0 warnings)"]);
        } else {
            assert_eq!(
                lines[1],
                "  - atlas-a : a deprecated crate needs removal_in and replaced_by"
            );
        }
    }
}

#[test]
fn a_stable_crate_depends_only_on_stable_crates_through_normal_dependencies() {
    let mut stable = package("atlas-s", 3, "crates/framework/atlas-s/Cargo.toml");
    stable.status = "stable".to_string();
    stable.deps = vec![
        dep("atlas-e", None),
        dep("atlas-e", Some("dev")),
        dep("atlas-e", Some("build")),
        dep("atlas-ok", None),
    ];
    let mut ok = package("atlas-ok", 0, "crates/core/atlas-ok/Cargo.toml");
    ok.status = "stable".to_string();
    let packages = [
        stable,
        package("atlas-e", 0, "crates/core/atlas-e/Cargo.toml"),
        ok,
    ];
    let fixture = base(&packages);
    assert_eq!(
        failures(&fixture, &packages),
        ["atlas-s (stable) depends on atlas-e which is experimental"]
    );
}

#[test]
fn a_crate_must_live_in_the_folder_of_its_tier() {
    let packages = [
        package("atlas-a", 2, "crates/core/atlas-a/Cargo.toml"),
        package("atlas-b", 7, "crates/core/atlas-b/Cargo.toml"),
        package("atlas-c", 5, "crates/tools/atlas-c/Cargo.toml"),
        package("example-d", 9, "examples/d/Cargo.toml"),
    ];
    let fixture = base(&packages);
    assert_eq!(
        failures(&fixture, &packages),
        [
            "atlas-a (tier 2) lives in 'crates/core/atlas-a/Cargo.toml' but tier 2 crates belong under 'crates/services/'",
            "atlas-b (tier 7) lives in 'crates/core/atlas-b/Cargo.toml' but tier 7 crates belong under ''"
        ]
    );
}

#[test]
fn every_tier_has_its_folder() {
    let expected = [
        (0, "crates/core/"),
        (1, "crates/platform/"),
        (2, "crates/services/"),
        (3, "crates/framework/"),
        (4, "crates/runtime/"),
        (5, "crates/tools/"),
        (6, "packages/"),
        (9, "examples/"),
    ];
    for (tier, folder) in expected {
        assert_eq!(folder_of_tier(tier), Some(folder));
    }
    assert_eq!(folder_of_tier(7), None);
    assert_eq!(folder_of_tier(-1), None);
}

#[test]
fn the_module_document_is_required() {
    let packages = [package("atlas-a", 0, "crates/core/atlas-a/Cargo.toml")];
    let fixture = Fixture::new()
        .with("Cargo.toml", "")
        .with("docs/dependencies.md", "");
    assert_eq!(
        failures(&fixture, &packages),
        ["atlas-a : missing docs/modules/atlas-a.md"]
    );
}

#[test]
fn source_files_have_a_soft_cap_and_a_hard_limit_and_blank_lines_do_not_count() {
    let packages = [package("atlas-a", 0, "crates/core/atlas-a/Cargo.toml")];
    let fixture = base(&packages)
        .with("crates/core/atlas-a/src/soft.rs", &lines_of(1501))
        .with("crates/core/atlas-a/src/edge.rs", &lines_of(1500))
        .with("crates/core/atlas-a/src/hard.rs", &lines_of(3001))
        .with("crates/core/atlas-a/src/blank.rs", &"\n".repeat(5000))
        .with("crates/core/atlas-a/src/limit.rs", &lines_of(3000))
        .with("crates/core/atlas-a/target/gen.rs", &lines_of(4000))
        .with("crates/core/atlas-a/tests/it.rs", &lines_of(3100));
    let lines = run(&fixture, &packages);
    assert_eq!(
        lines,
        [
            "warning: crates/core/atlas-a/src/limit.rs : 3000 lines (soft cap 1500)",
            "warning: crates/core/atlas-a/src/soft.rs : 1501 lines (soft cap 1500)",
            "layer check FAILED:",
            "  - crates/core/atlas-a/src/hard.rs : 3001 lines (limit 3000)",
            "  - crates/core/atlas-a/tests/it.rs : 3100 lines (limit 3000)"
        ]
    );
}

#[test]
fn the_editor_feature_is_forbidden_up_to_tier_four_only() {
    let source = "#[cfg(feature = \"editor\")]\nfn x() {}\n";
    let packages = [
        package("atlas-a", 4, "crates/runtime/atlas-a/Cargo.toml"),
        package("atlas-b", 5, "crates/tools/atlas-b/Cargo.toml"),
    ];
    let fixture = base(&packages)
        .with("crates/runtime/atlas-a/src/lib.rs", source)
        .with("crates/tools/atlas-b/src/lib.rs", source);
    assert_eq!(
        failures(&fixture, &packages),
        ["crates/runtime/atlas-a/src/lib.rs : cfg(feature = \"editor\") is not allowed in tiers 0-4"]
    );
}

#[test]
fn editor_feature_detection_tolerates_spacing_and_rejects_other_features() {
    assert!(mentions_editor_feature("feature=\"editor\""));
    assert!(mentions_editor_feature("feature   =   \"editor\""));
    assert!(mentions_editor_feature(
        "x feature = \"other\" feature = \"editor\""
    ));
    assert!(!mentions_editor_feature("feature = \"editors\""));
    assert!(!mentions_editor_feature("feature = \"other\""));
    assert!(!mentions_editor_feature("features = \"editor\" and editor"));
    assert!(!mentions_editor_feature("feature \"editor\""));
    assert!(!mentions_editor_feature(""));
}

#[test]
fn external_dependencies_are_the_non_atlas_entries_of_the_workspace_section() {
    let manifest = "[package]\nserde = \"1\"\n\n[workspace.dependencies]\natlas-core = { path = \"x\" }\nglam = \"=0.30\"\nwgpu = { version = \"1\" }\n# comment\n  indented = \"1\"\nbad line\nlong-name_2 = \"1\"\n\n[profile.dev]\nopt = 1\n";
    assert_eq!(
        external_dependencies(manifest),
        ["glam", "wgpu", "long-name_2"]
    );
    assert_eq!(
        external_dependencies("[workspace.dependencies]\nfoo=1\n"),
        ["foo"]
    );
}

#[test]
fn every_external_dependency_needs_a_section_in_the_ledger() {
    let fixture = Fixture::new()
        .with(
            "Cargo.toml",
            "[workspace.dependencies]\nglam = \"1\"\nwgpu = \"1\"\nrayon = \"1\"\nserde = \"1\"\n",
        )
        .with(
            "docs/dependencies.md",
            "## glam\ntext\n## wgpu   \n### rayon\n## rayon-extra\n## serde 1\n",
        );
    assert_eq!(
        failures(&fixture, &[]),
        [
            "docs/dependencies.md : no section for external dependency 'rayon'",
            "docs/dependencies.md : no section for external dependency 'serde'"
        ]
    );
}

#[test]
fn the_summary_counts_warnings() {
    let packages = [package("atlas-a", 0, "crates/core/atlas-a/Cargo.toml")];
    let fixture = base(&packages).with("crates/core/atlas-a/src/lib.rs", &lines_of(1600));
    assert_eq!(
        run(&fixture, &packages),
        [
            "warning: crates/core/atlas-a/src/lib.rs : 1600 lines (soft cap 1500)",
            "layers OK (1 crates, 1 warnings)"
        ]
    );
}

#[test]
fn dates_parse_strictly() {
    assert_eq!(Date::parse("2026-10-10"), Some(TODAY));
    for bad in [
        "",
        "2026-1-10",
        "2026/10/10",
        "26-10-10",
        "2026-13-01",
        "2026-00-10",
        "2026-04-31",
        "2025-02-29",
        "2026-10-00",
        "2026-10-1x",
        " 2026-10-10",
        "+026-10-10",
    ] {
        assert_eq!(Date::parse(bad), None, "{bad}");
    }
    assert!(Date::parse("2028-02-29").is_some());
    assert!(Date::parse("2000-02-29").is_some());
    assert!(Date::parse("1900-02-29").is_none());
    assert!(Date::parse("2026-12-31").is_some());
    assert!(Date::parse("2026-04-30").is_some());
}

#[test]
fn dates_compare_by_year_then_month_then_day() {
    let early = Date::parse("2026-01-31").unwrap();
    let late = Date::parse("2026-02-01").unwrap();
    assert!(early < late);
    assert!(Date::parse("2025-12-31").unwrap() < early);
}

#[test]
fn days_since_the_epoch_become_calendar_dates() {
    let cases = [
        (0, "1970-01-01"),
        (59, "1970-03-01"),
        (365, "1971-01-01"),
        (11_016, "2000-02-29"),
        (11_017, "2000-03-01"),
        (20_000, "2024-10-04"),
        (20_736, "2026-10-10"),
    ];
    for (days, text) in cases {
        assert_eq!(Date::from_days(days), Date::parse(text).unwrap(), "{days}");
    }
    assert!(Date::today().year >= 2026);
}

const METADATA: &str = r#"{"packages":[
 {"name":"atlas-a","manifest_path":"C:\\work\\repo\\crates\\core\\atlas-a\\Cargo.toml",
  "dependencies":[{"name":"serde","kind":null},{"name":"atlas-b","kind":"dev"},{"name":"atlas-c","kind":"build"}],
  "metadata":{"atlas":{"tier":0,"family":"core","status":"preview","review_by":"2027-01-01","removal_in":"1.0","replaced_by":"x"}}},
 {"name":"other","manifest_path":"/elsewhere/Cargo.toml","dependencies":[],"metadata":null}
],"workspace_root":"x"}"#;

#[test]
fn metadata_is_read_with_relative_manifests_and_the_atlas_table() {
    let packages = parse_metadata(METADATA, "c:\\work\\repo").unwrap();
    assert_eq!(packages.len(), 2);
    let a = &packages[0];
    assert_eq!(a.name, "atlas-a");
    assert_eq!(a.manifest, "crates/core/atlas-a/Cargo.toml");
    assert_eq!(a.tier, Some(0));
    assert_eq!(a.family, "core");
    assert_eq!(a.status, "preview");
    assert_eq!(a.review_by, "2027-01-01");
    assert_eq!(a.removal_in, "1.0");
    assert_eq!(a.replaced_by, "x");
    assert_eq!(
        a.deps,
        [
            dep("serde", None),
            dep("atlas-b", Some("dev")),
            dep("atlas-c", Some("build"))
        ]
    );
    let other = &packages[1];
    assert_eq!(other.manifest, "/elsewhere/Cargo.toml");
    assert_eq!(other.tier, None);
    assert!(other.family.is_empty());
}

#[test]
fn metadata_that_is_not_metadata_is_an_error() {
    assert!(parse_metadata("not json", "/r").is_err());
    assert!(parse_metadata("{}", "/r").is_err());
    assert!(parse_metadata("{\"packages\": 3}", "/r").is_err());
}

#[test]
fn a_root_with_a_trailing_slash_still_makes_manifests_relative() {
    let packages = parse_metadata(METADATA, "C:/work/repo/").unwrap();
    assert_eq!(packages[0].manifest, "crates/core/atlas-a/Cargo.toml");
}
