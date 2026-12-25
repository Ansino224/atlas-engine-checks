use crate::api_style::{
    allowed_rule, breaks_naming, check_packages, check_text, has_fast_path, has_float_function,
    has_print_macro, has_reordered_float, has_std_hash_collection,
};
use crate::layers::Package;
use crate::test_support::Fixture;

#[test]
fn naming_rule_catches_the_three_prefixes_on_public_functions() {
    for name in ["can_jump", "enable_x", "set_enable_x", "can_", "enable_"] {
        assert!(breaks_naming(&format!("pub fn {name}() {{}}")), "{name}");
        assert!(
            breaks_naming(&format!("    pub const fn {name}(&self) -> bool")),
            "{name}"
        );
        assert!(breaks_naming(&format!("pub   fn   {name}()")), "{name}");
    }
}

#[test]
fn naming_rule_leaves_everything_else_alone() {
    assert!(!breaks_naming("fn can_jump() {}"));
    assert!(!breaks_naming("pub(crate) fn can_jump() {}"));
    assert!(!breaks_naming("pub fn cannot() {}"));
    assert!(!breaks_naming("pub fn is_enabled() {}"));
    assert!(!breaks_naming("pub fn set_enabled(x: bool) {}"));
    assert!(!breaks_naming("pub fncan_x() {}"));
    assert!(!breaks_naming("pubfn can_x() {}"));
    assert!(!breaks_naming("pub const can_x: u32 = 1;"));
    assert!(!breaks_naming("pub fn candidate() {}"));
    assert!(!breaks_naming(""));
}

#[test]
fn print_rule_finds_the_three_macros_at_a_word_boundary() {
    assert!(has_print_macro("println!(\"x\");"));
    assert!(has_print_macro("    eprintln!(\"x\");"));
    assert!(has_print_macro("let v = dbg!(x);"));
    assert!(has_print_macro("(println!(\"x\"))"));
    assert!(!has_print_macro("myprintln!(\"x\")"));
    assert!(!has_print_macro("my_dbg!(x)"));
    assert!(!has_print_macro("println(\"x\")"));
    assert!(!has_print_macro("format!(\"x\")"));
}

#[test]
fn hash_rule_looks_for_the_collections_in_a_std_path() {
    assert!(has_std_hash_collection("use std::collections::HashMap;"));
    assert!(has_std_hash_collection(
        "use std::collections::{BTreeMap, HashSet};"
    ));
    assert!(has_std_hash_collection(
        "let m: std::collections::HashMap<u32, u32>;"
    ));
    assert!(!has_std_hash_collection("use std::collections::BTreeMap;"));
    assert!(!has_std_hash_collection("use std::collections::MyHashMap;"));
    assert!(!has_std_hash_collection(
        "use std::collections::BTreeMap; // HashMap"
    ));
    assert!(!has_std_hash_collection("use other::HashMap;"));
    assert!(!has_std_hash_collection("let m = HashMap::new();"));
}

#[test]
fn fast_rule_needs_the_path_to_start_at_a_word_boundary() {
    assert!(has_fast_path("let x = fast::sqrt(y);"));
    assert!(has_fast_path("use atlas_math::{fast::sqrt};"));
    assert!(has_fast_path("(fast::inv(x))"));
    assert!(!has_fast_path("let x = breakfast::sqrt(y);"));
    assert!(!has_fast_path("let x = my_fast::sqrt(y);"));
    assert!(!has_fast_path("fast(x)"));
}

#[test]
fn float_rule_finds_method_calls_of_every_listed_function() {
    for name in [
        "sin", "cos", "tan", "asin", "acos", "atan", "atan2", "exp", "exp2", "ln", "log2", "log10",
        "powf", "powi", "sinh", "cosh", "tanh", "mul_add",
    ] {
        assert!(
            has_float_function(&format!("let y = x.{name}(1.0);")),
            "{name}"
        );
    }
}

#[test]
fn float_rule_ignores_other_calls_and_non_calls() {
    assert!(!has_float_function("let y = x.sqrt();"));
    assert!(!has_float_function("let y = x.sin;"));
    assert!(!has_float_function("let y = x.sine(1.0);"));
    assert!(!has_float_function("let y = x.asin2(1.0);"));
    assert!(!has_float_function("let y = sin(1.0);"));
    assert!(!has_float_function("let y = x.abs();"));
    assert!(!has_float_function("let y = x.sin (1.0);"));
    assert!(!has_float_function("let y = x.expm1(1.0);"));
    assert!(!has_float_function("let y = x.mul_add_x(1.0);"));
}

#[test]
fn opt_out_marker_names_one_rule_and_needs_a_reason() {
    assert_eq!(
        allowed_rule("x // api-style: allow(print) why"),
        Some("print")
    );
    assert_eq!(allowed_rule("x //api-style:allow(hash) why"), Some("hash"));
    assert_eq!(
        allowed_rule("x //   api-style:   allow(float)   why more"),
        Some("float")
    );
    assert_eq!(
        allowed_rule("x // api-style: allow(naming) r"),
        Some("naming")
    );
    assert_eq!(allowed_rule("x // api-style: allow(fast) r"), Some("fast"));
    assert_eq!(allowed_rule("x // api-style: allow(print)"), None);
    assert_eq!(allowed_rule("x // api-style: allow(print)   "), None);
    assert_eq!(allowed_rule("x // api-style: allow(print)why"), None);
    assert_eq!(allowed_rule("x // api-style: allow(other) why"), None);
    assert_eq!(allowed_rule("x // allow(print) why"), None);
    assert_eq!(allowed_rule("x api-style: allow(print) why"), None);
    assert_eq!(allowed_rule("x // api-style allow(print) why"), None);
    assert_eq!(allowed_rule("x // api-style: allow print why"), None);
    assert_eq!(allowed_rule(""), None);
}

#[test]
fn a_marker_after_an_unrelated_double_slash_is_still_found() {
    assert_eq!(
        allowed_rule("let u = \"a//b\"; // api-style: allow(hash) why"),
        Some("hash")
    );
}

fn lines(simulation: bool, name: &str, text: &str) -> Vec<String> {
    check_text(name, simulation, "crates/a/src/lib.rs", text)
}

#[test]
fn every_rule_has_its_message_and_place() {
    let text = "pub fn can_x() {}\nprintln!(\"x\");\nuse std::collections::HashMap;\nlet a = fast::f(1.0);\nlet b = x.sin();\n";
    let found = lines(true, "atlas-a", text);
    assert_eq!(
        found,
        [
            "crates/a/src/lib.rs:1 : R1 name breaks the style guide (use is_/has_, set_x, x): pub fn can_x() {}",
            "crates/a/src/lib.rs:2 : R2 print macro in library code (use atlas_core::log): println!(\"x\");",
            "crates/a/src/lib.rs:3 : R3 std hash collection on the simulation path (use BTreeMap, IndexMap or a fixed hasher, or add 'api-style: allow(hash) <reason>'): use std::collections::HashMap;",
            "crates/a/src/lib.rs:4 : R5 approximate fast:: function on the simulation path (it promises no bits; use det:: or the standard function): let a = fast::f(1.0);",
            "crates/a/src/lib.rs:5 : R4 platform float function on the deterministic path (ADR 0025): let b = x.sin();"
        ]
    );
}

#[test]
fn outside_the_simulation_path_only_naming_and_print_apply() {
    let text = "pub fn can_x() {}\nprintln!(\"x\");\nuse std::collections::HashMap;\nlet a = fast::f(1.0);\nlet b = x.sin();\n";
    assert_eq!(lines(false, "atlas-a", text).len(), 2);
}

#[test]
fn the_renderer_may_use_float_functions_and_the_math_crates_may_use_fast() {
    let text = "let a = fast::f(1.0);\nlet b = x.sin();\n";
    assert!(lines(true, "atlas-render", text).is_empty());
    assert_eq!(lines(true, "atlas-math", text).len(), 1);
    assert!(lines(true, "atlas-math", text)[0].contains("R4"));
    assert_eq!(lines(true, "atlas-other", text).len(), 2);
}

#[test]
fn a_marker_opts_out_of_exactly_its_rule() {
    let text = "println!(\"x\"); // api-style: allow(print) a tool prints\nprintln!(\"y\"); // api-style: allow(hash) wrong rule\n";
    let found = lines(false, "atlas-a", text);
    assert_eq!(found.len(), 1);
    assert!(found[0].contains(":2 :"));
}

#[test]
fn comment_lines_are_skipped_and_the_test_module_ends_the_scan() {
    let text = "// println!(\"x\");\n    /// pub fn can_x()\nfn ok() {}\n#[cfg(test)]\nmod tests {\n    fn t() { println!(\"x\"); }\n}\n";
    assert!(lines(true, "atlas-a", text).is_empty());
    let indented = "fn ok() {}\n    #[cfg(test)]\nprintln!(\"x\");\n";
    assert!(lines(true, "atlas-a", indented).is_empty());
}

#[test]
fn a_trailing_comment_does_not_hide_the_code_before_it() {
    let found = lines(false, "atlas-a", "println!(\"x\"); // fine\n");
    assert_eq!(found.len(), 1);
}

fn package(name: &str, tier: i64, family: &str, manifest: &str) -> Package {
    Package {
        name: name.to_string(),
        manifest: manifest.to_string(),
        tier: Some(tier),
        family: family.to_string(),
        status: "experimental".to_string(),
        ..Package::default()
    }
}

#[test]
fn packages_are_scanned_in_name_order_and_only_atlas_tiers_zero_to_five() {
    let bad = "println!(\"x\");\n";
    let fixture = Fixture::new()
        .with("crates/core/atlas-b/src/lib.rs", bad)
        .with("crates/core/atlas-a/src/lib.rs", bad)
        .with("examples/e/src/main.rs", bad)
        .with("packages/p/src/lib.rs", bad)
        .with("crates/core/other/src/lib.rs", bad);
    let packages = [
        package("atlas-b", 0, "core", "crates/core/atlas-b/Cargo.toml"),
        package("atlas-a", 0, "core", "crates/core/atlas-a/Cargo.toml"),
        package("example-e", 9, "example", "examples/e/Cargo.toml"),
        package("atlas-p", 6, "package", "packages/p/Cargo.toml"),
        package("other", 0, "core", "crates/core/other/Cargo.toml"),
    ];
    let report = check_packages(&fixture.repo(), &packages).unwrap();
    assert!(report.failed());
    assert_eq!(report.lines().len(), 3);
    assert_eq!(report.lines()[0], "api style check FAILED:");
    assert!(report.lines()[1].starts_with("  - crates/core/atlas-a/src/lib.rs:1 : R2"));
    assert!(report.lines()[2].starts_with("  - crates/core/atlas-b/src/lib.rs:1 : R2"));
}

#[test]
fn a_package_without_a_tier_is_skipped_and_tier_five_is_included() {
    let bad = "println!(\"x\");\n";
    let fixture = Fixture::new()
        .with("crates/tools/atlas-t/src/lib.rs", bad)
        .with("crates/core/atlas-n/src/lib.rs", bad);
    let mut none = package("atlas-n", 0, "core", "crates/core/atlas-n/Cargo.toml");
    none.tier = None;
    let packages = [
        none,
        package("atlas-t", 5, "tool", "crates/tools/atlas-t/Cargo.toml"),
    ];
    let report = check_packages(&fixture.repo(), &packages).unwrap();
    assert_eq!(report.lines().len(), 2);
    assert!(report.lines()[1].contains("atlas-t"));
}

#[test]
fn test_files_and_other_folders_of_a_package_are_not_scanned_and_clean_code_passes() {
    let bad = "println!(\"x\");\n";
    let fixture = Fixture::new()
        .with("crates/core/atlas-a/src/tests.rs", bad)
        .with("crates/core/atlas-a/src/x_tests.rs", bad)
        .with("crates/core/atlas-a/tests/it.rs", bad)
        .with("crates/core/atlas-a/benches/b.rs", bad)
        .with("crates/core/atlas-a/src/sub/deep.rs", "fn ok() {}\n")
        .with("crates/core/atlas-a/src/lib.rs", "fn ok() {}\n");
    let packages = [package(
        "atlas-a",
        0,
        "core",
        "crates/core/atlas-a/Cargo.toml",
    )];
    let report = check_packages(&fixture.repo(), &packages).unwrap();
    assert!(!report.failed());
    assert_eq!(report.lines(), ["api style OK (2 files)"]);
}

#[test]
fn the_simulation_families_are_core_service_and_framework() {
    let bad = "use std::collections::HashMap;\n";
    for (family, fails) in [
        ("core", true),
        ("service", true),
        ("framework", true),
        ("tool", false),
        ("platform", false),
    ] {
        let fixture = Fixture::new().with("crates/core/atlas-a/src/lib.rs", bad);
        let packages = [package(
            "atlas-a",
            0,
            family,
            "crates/core/atlas-a/Cargo.toml",
        )];
        let report = check_packages(&fixture.repo(), &packages).unwrap();
        assert_eq!(report.failed(), fails, "{family}");
    }
}

/// The report of one library file of the package `name` in `family`.
fn checked(name: &str, family: &str, text: &str) -> Vec<String> {
    let manifest = format!("crates/x/{name}/Cargo.toml");
    let fixture = Fixture::new().with(&format!("crates/x/{name}/src/lib.rs"), text);
    let packages = [package(name, 2, family, &manifest)];
    let report = check_packages(&fixture.repo(), &packages).unwrap();
    assert_eq!(report.failed(), report.lines().len() > 1);
    report.lines().to_vec()
}

#[test]
fn an_algebraic_call_in_a_simulation_crate_fails() {
    for call in [
        "let y = x.algebraic_add(1.0);",
        "let y = x.algebraic_mul (z);",
        "let y = f64::algebraic_sub(x, z);",
        "let y = xs.reduce(f32::algebraic_add);",
    ] {
        assert!(has_reordered_float(call), "{call}");
        for family in ["core", "service", "framework"] {
            let lines = checked("atlas-a", family, call);
            assert_eq!(lines.len(), 2, "{family}: {lines:?}");
            assert!(lines[1].contains("lib.rs:1 : R4 float call the compiler may reorder"));
        }
        assert_eq!(checked("atlas-a", "tool", call).len(), 1, "{call}");
    }
    for other in ["let y = non_algebraic_add(x);", "let algebraic = 1.0;"] {
        assert!(!has_reordered_float(other), "{other}");
    }
}

#[test]
fn the_renderer_may_use_it() {
    let call = "let y = x.algebraic_add(1.0);";
    assert_eq!(checked("atlas-render", "service", call).len(), 1);
    // The math crate is on the simulation path.
    assert_eq!(checked("atlas-math", "core", call).len(), 2);
}

#[test]
fn an_allowed_line_needs_a_reason() {
    let line = |marker: &str| {
        let text = format!("let y = x.algebraic_add(1.0); // api-style: {marker}");
        checked("atlas-a", "service", &text).len()
    };
    assert_eq!(line("allow(float) sound only, measured"), 1);
    assert_eq!(line("allow(float)"), 2);
    assert_eq!(line("allow(fast) another rule"), 2);
}
