//! The table of commands. Each check lives in its own module and is listed here.

use crate::{
    api_style, bench, beta, build_time, ci_budget, content_loss, coverage, determinism_flags, docs,
    doctests, exact_versions, flakes, formats, genericity, hand_mutants, inputs, language, last,
    layers, locked, loop_times, machine_load, mutants, new_error_code, nightly, quarantine, regen,
    release_size, root_files, run, size, tools, train_host, tunables, Command,
};

/// Every command; the usage text lists them sorted by name.
pub const COMMANDS: &[Command] = &[
    Command {
        name: "api-style",
        summary: "naming, print macros, hash collections and float functions in library code",
        run: api_style::run,
    },
    Command {
        name: "bench",
        summary: "benchmark regression gate against scripts/bench-baseline.json (--update, --only, --runs, --self-check)",
        run: bench::run,
    },
    Command {
        name: "beta",
        summary: "the beta release: --version 0.1.0-beta.<n> builds, stamps and writes the payload, the setup and channel.atl into dist/beta/",
        run: beta::run,
    },
    Command {
        name: "build-time",
        summary: "build-time budget against scripts/build-budget.json (--update)",
        run: build_time::run,
    },
    Command {
        name: "ci-budget",
        summary: "duration regression gate of the CI against scripts/ci-budget.json (--tier, --runs, --update)",
        run: ci_budget::run,
    },
    Command {
        name: "content-loss",
        summary: "a tracked file that lost more than half of its lines (accidental overwrite; --base <rev> compares with its merge base)",
        run: content_loss::run,
    },
    Command {
        name: "coverage",
        summary: "line coverage per crate with cargo llvm-cov (--floor N, --exempt a,b)",
        run: coverage::run,
    },
    Command {
        name: "determinism-flags",
        summary: "no build setting that changes float results (target-cpu=native, +fma, fast-math); Rapier keeps enhanced-determinism",
        run: determinism_flags::run,
    },
    Command {
        name: "docs",
        summary: "relative links between documents and their #anchors resolve",
        run: docs::run,
    },
    Command {
        name: "doctests",
        summary: "a library with doctest = false has no documentation example rustdoc would run",
        run: doctests::run,
    },
    Command {
        name: "inputs",
        summary: "files read from outside their package are declared in scripts/ci-extra-inputs.txt",
        run: inputs::run,
    },
    Command {
        name: "versions",
        summary: "every dependency of the workspace has an exact version",
        run: exact_versions::run,
    },
    Command {
        name: "flakes",
        summary: "the tests runs of this checkout found unstable (red, then green on the rerun), most frequent first",
        run: flakes::run,
    },
    Command {
        name: "formats",
        summary: "every persisted format keeps a fixture of each readable version (docs/reference/formats.toml)",
        run: formats::run,
    },
    Command {
        name: "genericity",
        summary: "no game vocabulary in engine crates",
        run: genericity::run,
    },
    Command {
        name: "hand-mutants",
        summary: "hand-mutants <list>: break the code as the list says, one change at a time, and name the test that notices",
        run: hand_mutants::run,
    },
    Command {
        name: "language",
        summary: "English and ASCII-friendly text in code, documents and scripts",
        run: language::run,
    },
    Command {
        name: "last",
        summary: "verdict of the last run from target/ci/report.json: [--head] [--tier T] [--report PATH]; or --history DAYS, the times of the full runs; exit 0 passed, 1 failed, 2 no report, 3 stale",
        run: last::run,
    },
    Command {
        name: "layers",
        summary: "crate tiers, folders, lifecycle and the dependency ledger",
        run: layers::run,
    },
    Command {
        name: "lock",
        summary: "who holds each permit of the build lock (--break-stale removes stale ones, --owner away|here sets 2 or 1 permits, --permits N any count)",
        run: locked::run_status,
    },
    Command {
        name: "locked",
        summary: "locked -- <command...>: run a command under the build lock (ATLAS_LOW=1 for idle priority)",
        run: locked::run_locked,
    },
    Command {
        name: "loop-times",
        summary: "edit-and-rebuild loop timings (--only, --runs, --env, --json, --edit, --ci)",
        run: loop_times::run,
    },
    Command {
        name: "machine-load",
        summary: "how busy the whole machine is (--seconds N)",
        run: machine_load::run,
    },
    Command {
        name: "mutants",
        summary: "mutation testing per crate with cargo mutants (--package a,b | --all, --max-survivors N)",
        run: mutants::run,
    },
    Command {
        name: "new-error-code",
        summary: "scaffold an error code: --crate --domain --name --kind --severity --message --hint [--no-sample REASON]",
        run: new_error_code::run,
    },
    Command {
        name: "nightly",
        summary: "the slow checks: benchmark gate, build-time budget, coverage floor",
        run: nightly::run,
    },
    Command {
        name: "quarantine",
        summary: "the dated list of quarantined tests: expiry, 14-day limit, no determinism tests",
        run: quarantine::run,
    },
    Command {
        name: "regen",
        summary: "regenerate every generated document the CI checks (error codes, pages, settings); --check lists stale files",
        run: regen::run,
    },
    Command {
        name: "release-size",
        summary: "the release size of the minimal and the shipped runner, and what each crate takes (--crates N rows; a fat-LTO build each)",
        run: release_size::run,
    },
    Command {
        name: "root-files",
        summary: "the repository root tracks only the allowed files and folders",
        run: root_files::run,
    },
    Command {
        name: "run",
        summary: "the CI run by tier: --tier t0..t3 (default t2), --list, --only <step>, --explain, --audit-selection, --timings-json <path>",
        run: run::run,
    },
    Command {
        name: "size",
        summary: "file-size budget for source files (warn above 800 lines, fail above 1000)",
        run: size::run,
    },
    Command {
        name: "tools",
        summary: "project-local tools from scripts/tools.toml: tools [status|install] (explicit, official release, SHA-256 checked)",
        run: tools::run,
    },
    Command {
        name: "train",
        summary: "train <branch>...: merge up to four green-T1 branches, one T2, land on green, name the culprit on red (--dry-run, --notes DIR)",
        run: train_host::run,
    },
    Command {
        name: "tunables",
        summary: "every numeric constant is classified as tunable or fixed",
        run: tunables::run,
    },
];
