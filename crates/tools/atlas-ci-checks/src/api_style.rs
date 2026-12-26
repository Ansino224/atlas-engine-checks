//! `atlas-ci api-style`: the machine-checkable rules of the API style guide
//! (`docs/design/foundations/api-style-guide.md`) on library code of the engine tiers 0 to 5.
//!
//! - **R1 naming**: no public function named `can_*`, `enable_*` or `set_enable_*`;
//! - **R2 print**: no print macros (`println!`, `eprintln!`, `dbg!`) in library code;
//! - **R3 hash**: simulation-path crates (families `core`, `service`, `framework`) use no standard
//!   hash collections (random iteration order);
//! - **R4 float**: simulation-path crates other than the renderer use no platform transcendental
//!   float function, `mul_add` or `algebraic_*` function, which the compiler may reorder
//!   (ADR 0025);
//! - **R5 fast**: simulation-path crates other than the math and render crates do not use the
//!   approximate `fast::` functions (they promise no bits).
//!
//! Test code is ignored: files named `tests.rs` or `*_tests.rs` and everything after the first
//! `#[cfg(test)]` of a file; comment lines are ignored. A line opts out of one rule with
//! `// api-style: allow(<rule>) <reason>` where the rule is `naming`, `print`, `hash`, `float` or
//! `fast`; the reason is mandatory.
//!
//! Differences from `check-api-style.ps1`: packages are visited in name order and files in path
//! order, so the report is the same on every run.

use crate::layers::{load_packages, Package};
use crate::repo::Repo;
use crate::report::Report;

/// The platform float functions that are not allowed on the deterministic path.
const FLOAT_FUNCTIONS: &str =
    "sin cos tan asin acos atan atan2 exp exp2 ln log2 log10 powf powi sinh cosh tanh mul_add"; // fixed: the list of ADR 0025
/// The start of the names of the float functions whose operations the compiler may reorder, so
/// two builds may give two results (`algebraic_add` and the others, stable from Rust 1.98).
const REORDERED_PREFIX: &str = "algebraic_"; // fixed: the names of the standard library
/// The print macros of rule R2.
const PRINT_MACROS: [&str; 3] = ["println!", "eprintln!", "dbg!"]; // api-style: allow(print) the names of the macros the rule looks for
/// The families on the simulation path.
const SIMULATION_FAMILIES: [&str; 3] = ["core", "service", "framework"]; // fixed: the families of the repository layout
/// The highest tier the rules apply to.
const LAST_TIER: i64 = 5; // fixed: tiers 0 to 5 are library code, 6 and above are packages and examples
/// The rule names an opt-out marker may carry.
const RULES: [&str; 5] = ["naming", "print", "hash", "float", "fast"]; // fixed: the rules of the style guide

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The rule an opt-out marker on the line names (the first marker), if the marker is well formed.
pub fn allowed_rule(line: &str) -> Option<&'static str> {
    for (start, _) in line.match_indices("//") {
        let rest = line[start + 2..].trim_start();
        let Some(rest) = rest.strip_prefix("api-style:") else {
            continue;
        };
        let Some(rest) = rest.trim_start().strip_prefix("allow(") else {
            continue;
        };
        for rule in RULES {
            let Some(after) = rest.strip_prefix(rule).and_then(|r| r.strip_prefix(')')) else {
                continue;
            };
            let reason = after.trim_start();
            if reason.len() < after.len() && !reason.is_empty() {
                return Some(rule);
            }
        }
    }
    None
}

/// R1: a public function named `can_*`, `enable_*` or `set_enable_*`.
pub fn breaks_naming(line: &str) -> bool {
    line.match_indices("pub").any(|(i, word)| {
        let mut rest = &line[i + word.len()..];
        let trimmed = rest.trim_start();
        if trimmed.len() == rest.len() {
            return false;
        }
        rest = trimmed;
        if let Some(after) = rest.strip_prefix("const") {
            let trimmed = after.trim_start();
            if trimmed.len() == after.len() {
                return false;
            }
            rest = trimmed;
        }
        let Some(after) = rest.strip_prefix("fn") else {
            return false;
        };
        let name = after.trim_start();
        name.len() < after.len()
            && ["can_", "enable_", "set_enable_"]
                .iter()
                .any(|prefix| name.starts_with(prefix))
    })
}

fn word_boundary_before(line: &str, index: usize) -> bool {
    !line[..index].chars().next_back().is_some_and(is_word_char)
}

/// R2: a print macro.
pub fn has_print_macro(line: &str) -> bool {
    PRINT_MACROS.iter().any(|mac| {
        line.match_indices(mac)
            .any(|(i, _)| word_boundary_before(line, i))
    })
}

/// R3: a standard hash collection named in a `std::collections::` path before the next `;`.
pub fn has_std_hash_collection(line: &str) -> bool {
    line.match_indices("std::collections::").any(|(i, path)| {
        let rest = &line[i + path.len()..];
        let rest = rest.split(';').next().unwrap_or("");
        rest.split(|c: char| !is_word_char(c))
            .any(|token| token == "HashMap" || token == "HashSet")
    })
}

/// R5: a use of `fast::` as a whole path start.
pub fn has_fast_path(line: &str) -> bool {
    line.match_indices("fast::")
        .any(|(i, _)| word_boundary_before(line, i))
}

/// R4: a method call of a platform float function, such as `.sin(`.
pub fn has_float_function(line: &str) -> bool {
    line.match_indices('.').any(|(i, _)| {
        let rest = &line[i + 1..];
        let name: String = rest.chars().take_while(|c| is_word_char(*c)).collect();
        rest[name.len()..].starts_with('(') && FLOAT_FUNCTIONS.split(' ').any(|f| f == name)
    })
}

/// R4: a name that starts with `algebraic_`, called or handed on (`reduce(f32::algebraic_add)`).
pub fn has_reordered_float(line: &str) -> bool {
    line.match_indices(REORDERED_PREFIX)
        .any(|(i, _)| word_boundary_before(line, i))
}

/// The violations in the text of one library file of a package.
pub fn check_text(package_name: &str, simulation_path: bool, rel: &str, text: &str) -> Vec<String> {
    let mut violations = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("#[cfg(test)]") {
            break;
        }
        if trimmed.starts_with("//") {
            continue;
        }
        let allowed = allowed_rule(line);
        let place = format!("{rel}:{}", index + 1);
        let shown = line.trim();
        if breaks_naming(line) && allowed != Some("naming") {
            violations.push(format!(
                "{place} : R1 name breaks the style guide (use is_/has_, set_x, x): {shown}"
            ));
        }
        if has_print_macro(line) && allowed != Some("print") {
            violations.push(format!(
                "{place} : R2 print macro in library code (use atlas_core::log): {shown}"
            ));
        }
        if !simulation_path {
            continue;
        }
        if has_std_hash_collection(line) && allowed != Some("hash") {
            violations.push(format!(
                "{place} : R3 std hash collection on the simulation path (use BTreeMap, IndexMap or a fixed hasher, or add 'api-style: allow(hash) <reason>'): {shown}"
            ));
        }
        if package_name != "atlas-math"
            && package_name != "atlas-render"
            && has_fast_path(line)
            && allowed != Some("fast")
        {
            violations.push(format!(
                "{place} : R5 approximate fast:: function on the simulation path (it promises no bits; use det:: or the standard function): {shown}"
            ));
        }
        if package_name == "atlas-render" || allowed == Some("float") {
            continue;
        }
        if has_float_function(line) {
            violations.push(format!(
                "{place} : R4 platform float function on the deterministic path (ADR 0025): {shown}"
            ));
        }
        if has_reordered_float(line) {
            violations.push(format!(
                "{place} : R4 float call the compiler may reorder on the deterministic path (ADR 0025): {shown}"
            ));
        }
    }
    violations
}

/// Runs the rules on already-read packages.
///
/// # Errors
/// A source file cannot be read.
pub fn check_packages(repo: &Repo, packages: &[Package]) -> Result<Report, String> {
    let mut sorted: Vec<&Package> = packages.iter().collect();
    sorted.sort_by(|a, b| a.name.cmp(&b.name));
    let mut violations = Vec::new();
    let mut checked = 0_usize;
    for package in sorted {
        if !package.name.starts_with("atlas-") {
            continue;
        }
        let Some(tier) = package.tier else {
            continue;
        };
        if tier > LAST_TIER {
            continue;
        }
        let simulation_path = SIMULATION_FAMILIES.contains(&package.family.as_str());
        let folder = package.manifest.rsplit_once('/').map_or("", |(f, _)| f);
        let source = if folder.is_empty() {
            "src".to_string()
        } else {
            format!("{folder}/src")
        };
        for rel in repo.files_with_extension(&[source.as_str()], &["rs"]) {
            let name = rel.rsplit('/').next().unwrap_or("");
            if name == "tests.rs" || name.ends_with("_tests.rs") {
                continue;
            }
            checked += 1;
            let text = repo.read_text(&rel)?;
            violations.extend(check_text(&package.name, simulation_path, &rel, &text));
        }
    }
    let mut report = Report::new();
    if violations.is_empty() {
        report.note(format!("api style OK ({checked} files)"));
    } else {
        report.finding("api style check FAILED:");
        for violation in &violations {
            report.finding(format!("  - {violation}"));
        }
    }
    Ok(report)
}

/// Runs the check on the real repository.
///
/// # Errors
/// `cargo metadata` fails or a file cannot be read.
pub fn check(repo: &Repo) -> Result<Report, String> {
    check_packages(repo, &load_packages(repo)?)
}

/// The command entry point.
///
/// # Errors
/// See [`check`].
pub fn run(repo: &Repo, _args: &[String]) -> Result<Report, String> {
    check(repo)
}
