//! `atlas-ci doctests`: a library that turns its doc tests off (`doctest = false` in `[lib]`)
//! has no documentation example rustdoc would run, so turning them off loses no check.
//!
//! `cargo test` starts rustdoc once per library to look for doc tests, and a library without any
//! example paid for that start (and for rustdoc reading the whole crate) for nothing: 39 of the 53
//! libraries had no example on 2026-12-01 (ci-speed). Those turn the doc tests off in their
//! manifests; this T0 check fails when one of them gains an example, so no example is silently
//! skipped. The scan is lexical: a fenced block (three backticks or tildes) in a `///` or `//!`
//! comment whose info string rustdoc reads as Rust and does not ignore, or documentation pulled
//! in with `doc = include_str!`. Test and benchmark files are not part of the documented crate.
//!
//! The same holds for binaries (ci-speed-3, audit G4): a `[[bin]]` with `test = false` builds and
//! links no test harness in `cargo test`, so its source and the modules it declares must hold no
//! `#[test]` and no `cfg(test)`; this check fails on one, so no test is silently skipped.

use crate::layers;
use crate::repo::{is_test_file, Repo};
use crate::report::Report;
use crate::select::Workspace;

/// The words of a fence's info string that rustdoc reads as attributes of a Rust block.
const RUST_WORDS: [&str; 6] = [
    "rust",
    "should_panic",
    "no_run",
    "compile_fail",
    "test_harness",
    "standalone_crate",
]; // fixed: rustdoc's code-block attributes (the edition and error-code words are matched by prefix)

/// True when the manifest text turns the library's doc tests off: `doctest = false` inside the
/// `[lib]` table.
pub fn doc_tests_off(manifest: &str) -> bool {
    let mut in_lib = false;
    for line in manifest.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.starts_with('[') {
            in_lib = line == "[lib]";
            continue;
        }
        if !in_lib {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            if key.trim() == "doctest" && value.trim() == "false" {
                return true;
            }
        }
    }
    false
}

/// True when rustdoc treats a block with this info string as a Rust doc test that it runs or
/// compiles (`ignore` blocks are listed but neither).
fn runs_as_rust(info: &str) -> bool {
    let words: Vec<&str> = info
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|w| !w.is_empty())
        .collect();
    if words.contains(&"ignore") {
        return false;
    }
    let rust_word = |w: &&str| {
        RUST_WORDS.contains(w)
            || w.starts_with("edition")
            || (w.starts_with('E') && w.len() == 5 && w[1..].chars().all(|c| c.is_ascii_digit()))
    };
    // Another language's name makes it not Rust, unless a Rust word is there too.
    words.iter().all(rust_word) || words.iter().any(rust_word)
}

/// The 1-based lines of the documentation examples rustdoc would run in a source file.
pub fn runnable_examples(text: &str) -> Vec<usize> {
    let mut found = Vec::new();
    let mut open: Option<char> = None;
    for (index, line) in text.lines().enumerate() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("#![doc = include_str!")
            || trimmed.starts_with("#[doc = include_str!")
        {
            found.push(index + 1);
            continue;
        }
        let Some(doc) = trimmed
            .strip_prefix("///")
            .or_else(|| trimmed.strip_prefix("//!"))
        else {
            continue;
        };
        let doc = doc.trim_start();
        let Some(mark) = [('`', "```"), ('~', "~~~")]
            .into_iter()
            .find(|(_, fence)| doc.starts_with(fence))
            .map(|(mark, _)| mark)
        else {
            continue;
        };
        match open {
            Some(current) if current == mark => open = None,
            Some(_) => {}
            None => {
                open = Some(mark);
                if runs_as_rust(doc.trim_start_matches(mark)) {
                    found.push(index + 1);
                }
            }
        }
    }
    found
}

/// The check on a package graph.
pub fn check_with(repo: &Repo, ws: &Workspace) -> Report {
    let mut report = Report::new();
    let mut off = 0;
    let mut bins = 0;
    for pkg in &ws.pkgs {
        let manifest = format!("{}/Cargo.toml", pkg.dir);
        let Ok(text) = repo.read_text(&manifest) else {
            continue;
        };
        for (name, path) in test_free_bins(&text, &pkg.name) {
            bins += 1;
            check_test_free_bin(repo, &format!("{}/{path}", pkg.dir), &name, &mut report);
        }
        if !doc_tests_off(&text) {
            continue;
        }
        off += 1;
        for file in repo.files_with_extension(&[pkg.dir.as_str()], &["rs"]) {
            let inner = file.strip_prefix(&format!("{}/", pkg.dir)).unwrap_or(&file);
            if is_test_file(inner) {
                continue;
            }
            let Ok(source) = repo.read_text(&file) else {
                continue;
            };
            for line in runnable_examples(&source) {
                report.finding(format!(
                    "{file}:{line}: a documentation example, but {manifest} has doctest = false in [lib]; remove that line so the example runs",
                ));
            }
        }
    }
    report.note(format!(
        "doc tests: {off} libraries turn them off; {bins} binaries build no test harness"
    ));
    report
}

/// The binaries of a manifest that build no test harness (`test = false` in their `[[bin]]`),
/// each with its source path relative to the package (cargo's default when `path` is absent:
/// `src/main.rs` for the binary named like the package, `src/bin/<name>.rs` otherwise).
pub fn test_free_bins(manifest: &str, package: &str) -> Vec<(String, String)> {
    let mut found = Vec::new();
    // name, path, test = false, of the [[bin]] table being read
    let mut current: Option<(String, String, bool)> = None;
    let mut finish = |bin: Option<(String, String, bool)>| {
        if let Some((name, path, true)) = bin {
            let path = if !path.is_empty() {
                path
            } else if name == package {
                "src/main.rs".to_string()
            } else {
                format!("src/bin/{name}.rs")
            };
            found.push((name, path));
        }
    };
    for line in manifest.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.starts_with('[') {
            finish(current.take());
            if line == "[[bin]]" {
                current = Some((String::new(), String::new(), false));
            }
            continue;
        }
        let (Some(bin), Some((key, value))) = (current.as_mut(), line.split_once('=')) else {
            continue;
        };
        let value = value.trim().trim_matches('"').to_string();
        match key.trim() {
            "name" => bin.0 = value,
            "path" => bin.1 = value,
            "test" => bin.2 = value == "false",
            _ => {}
        }
    }
    finish(current);
    found
}

/// A `test = false` binary would skip a test silently: its root file and the modules it
/// declares (`mod x;`, read from `x.rs` or `x/mod.rs` beside it) hold no `#[test]` and no
/// `cfg(test)`.
fn check_test_free_bin(repo: &Repo, root: &str, name: &str, report: &mut Report) {
    let mut files = vec![root.to_string()];
    let mut index = 0;
    while let Some(file) = files.get(index).cloned() {
        index += 1;
        let Ok(source) = repo.read_text(&file) else {
            continue;
        };
        // a module's own modules sit in a folder named after it, the root's beside it
        let base = match file.rsplit_once('/') {
            Some((dir, leaf)) if file == root || leaf == "mod.rs" => dir.to_string(),
            Some((dir, leaf)) => format!("{dir}/{}", leaf.trim_end_matches(".rs")),
            None => String::new(),
        };
        for (number, line) in source.lines().enumerate() {
            let code = line.trim_start();
            let names_test = code
                .split(|c: char| !c.is_alphanumeric() && c != '_')
                .any(|word| word == "test");
            if code.starts_with("#[test]") || (code.starts_with("#[cfg(") && names_test) {
                report.finding(format!(
                    "{file}:{}: a test in the binary {name}, which has test = false in its [[bin]]; remove that line so the test runs",
                    number + 1
                ));
            }
            let declared = code
                .strip_prefix("pub ")
                .unwrap_or(code)
                .strip_prefix("mod ")
                .and_then(|rest| rest.strip_suffix(';'));
            if let Some(module) = declared {
                let module = module.trim();
                let flat = format!("{base}/{module}.rs");
                let nested = format!("{base}/{module}/mod.rs");
                files.push(if repo.read_text(&flat).is_ok() {
                    flat
                } else {
                    nested
                });
            }
        }
    }
}

/// The command entry point.
///
/// # Errors
/// `cargo metadata` fails.
pub fn run(repo: &Repo, _args: &[String]) -> Result<Report, String> {
    let ws = Workspace::from_packages(&layers::load_packages(repo)?);
    Ok(check_with(repo, &ws))
}
