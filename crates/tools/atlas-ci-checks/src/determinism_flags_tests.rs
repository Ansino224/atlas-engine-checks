use crate::determinism_flags::run;
use crate::report::Report;
use crate::test_support::{real_repo, Fixture};

const ROOT: &str = "[workspace]\nmembers = [\"crates/*/*\"]\n\n[workspace.dependencies]\nglam = \"=0.30.10\"\nrapier3d = { version = \"=0.36.1\", default-features = false, features = [\"dim3\", \"enhanced-determinism\"] }\n\n[profile.release]\nlto = \"fat\"\n";

fn report(fixture: &Fixture) -> Report {
    run(&fixture.repo(), &[]).unwrap()
}

fn has(report: &Report, needle: &str) -> bool {
    report.lines().iter().any(|line| line.contains(needle))
}

#[test]
fn a_clean_tree_passes() {
    let fixture = Fixture::new()
        .with("Cargo.toml", ROOT)
        .with(
            ".cargo/config.toml",
            "[build]\njobs = 6\n# never: rustflags = [\"-C\", \"target-cpu=native\"]\n",
        )
        .with(
            "crates/services/p/Cargo.toml",
            "[package]\nname = \"p\"\n[dependencies]\nrapier3d = { workspace = true, optional = true }\nrapier3d-f64.workspace = true\n",
        );
    let report = report(&fixture);
    assert!(!report.failed(), "{:?}", report.lines());
}

#[test]
fn fma_target_feature_is_refused() {
    let fixture = Fixture::new().with("Cargo.toml", ROOT).with(
        ".cargo/config.toml",
        "[target.x86_64-pc-windows-msvc]\nrustflags = [\"-C\", \"target-feature=+avx2,+fma\"]\n",
    );
    let report = report(&fixture);
    assert!(report.failed());
    assert!(has(&report, ".cargo/config.toml:2"), "{:?}", report.lines());
    assert!(has(&report, "+fma"), "{:?}", report.lines());
}

#[test]
fn target_cpu_native_is_refused() {
    let fixture = Fixture::new()
        .with("Cargo.toml", ROOT)
        .with(
            ".github/workflows/ci.yml",
            "jobs:\n  test:\n    env:\n      RUSTFLAGS: -C target-cpu=native\n",
        )
        .with(
            "scripts/ci.sh",
            "#!/bin/sh\nexport RUSTFLAGS='-Ctarget-cpu=native'\n",
        );
    let report = report(&fixture);
    assert!(report.failed());
    assert!(
        has(&report, ".github/workflows/ci.yml:4"),
        "{:?}",
        report.lines()
    );
    assert!(has(&report, "scripts/ci.sh:2"), "{:?}", report.lines());
    assert!(has(&report, "target-cpu=native"));
}

#[test]
fn fast_math_style_flags_are_refused() {
    let root = format!(
        "{ROOT}rustflags = [\"-C\", \"llvm-args=-fp-contract=fast\"]\n[profile.dev]\nopt-level = 1\n"
    );
    let fixture = Fixture::new()
        .with("Cargo.toml", &root)
        .with(
            "crates/core/m/Cargo.toml",
            "[package]\nname = \"m\"\n[dependencies]\nglam = { workspace = true, features = [\"fast-math\"] }\n",
        )
        .with(
            "scripts/ci.ps1",
            "$env:RUSTFLAGS = \"-C llvm-args=-enable-unsafe-fp-math\"\n",
        );
    let report = report(&fixture);
    assert!(report.failed());
    assert!(has(&report, "Cargo.toml:10"), "{:?}", report.lines());
    assert!(
        has(&report, "crates/core/m/Cargo.toml:4"),
        "{:?}",
        report.lines()
    );
    assert!(has(&report, "scripts/ci.ps1:1"), "{:?}", report.lines());
}

#[test]
fn rapier_without_enhanced_determinism_is_refused() {
    let root = "[workspace]\n[workspace.dependencies]\nrapier3d = { version = \"=0.36.1\", features = [\"dim3\"] }\n";
    let fixture = Fixture::new()
        .with("Cargo.toml", root)
        .with(
            "crates/services/a/Cargo.toml",
            "[package]\nname = \"a\"\n[dependencies]\nrapier2d = \"0.36\"\n",
        )
        .with(
            "crates/services/b/Cargo.toml",
            "[package]\nname = \"b\"\n\n[dependencies.rapier3d-f64]\nversion = \"=0.36.1\"\nfeatures = [\"dim3\"]\n",
        )
        .with(
            "examples/e/Cargo.toml",
            "[package]\nname = \"e\"\n[target.'cfg(windows)'.dependencies]\nphysics = { package = \"rapier3d\", version = \"=0.36.1\" }\n",
        );
    let report = report(&fixture);
    assert!(report.failed());
    for place in [
        "Cargo.toml:3",
        "crates/services/a/Cargo.toml:4",
        "crates/services/b/Cargo.toml:4",
        "examples/e/Cargo.toml:4",
    ] {
        assert!(
            report
                .lines()
                .iter()
                .any(|line| line.contains("enhanced-determinism") && line.contains(place)),
            "{place}: {:?}",
            report.lines()
        );
    }
}

#[test]
fn rapier_with_enhanced_determinism_on_any_form_passes() {
    let root = "[workspace]\n[workspace.dependencies]\nrapier3d = { version = \"=0.36.1\", features = [\n    \"dim3\",\n    \"enhanced-determinism\",\n] }\nrapier2d = { version = \"=0.36.1\" , features = [\"enhanced-determinism\"] }\n";
    let fixture = Fixture::new().with("Cargo.toml", root).with(
        "crates/services/b/Cargo.toml",
        "[package]\nname = \"b\"\n[dependencies.rapier3d-f64]\nversion = \"=0.36.1\"\nfeatures = [\"enhanced-determinism\"]\n[features]\nrapier = [\"dep:rapier3d-f64\"]\n",
    );
    let report = report(&fixture);
    assert!(!report.failed(), "{:?}", report.lines());
}

#[test]
fn a_flag_after_a_comment_mark_is_not_a_setting() {
    let fixture = Fixture::new().with("Cargo.toml", ROOT).with(
        ".cargo/config.toml",
        "[build]\njobs = 6 # not target-cpu=native: results would change\n",
    );
    assert!(!report(&fixture).failed());
}

#[test]
fn the_repository_passes_the_flags_check() {
    let report = run(&real_repo(), &[]).unwrap();
    assert!(!report.failed(), "{:?}", report.lines());
    assert!(
        report
            .lines()
            .iter()
            .any(|line| line.starts_with("determinism flags:")),
        "{:?}",
        report.lines()
    );
}
