//! `atlas-ci new-error-code`: adds one error code to the registry of a crate and to the sample
//! table of `atlas-explain`, then runs `regen`.
//!
//! ```text
//! atlas-ci new-error-code --crate atlas-render --domain RENDER --name BAD_THING \
//!     --kind Usage --severity Error --message "Bad thing `{what}`" --hint "Do the other thing." \
//!     [--number N] [--no-sample "reason"] [--no-regen]
//! ```
//!
//! Decisions (also in `docs/modules/atlas-ci.md`):
//! - **Number**: one more than the highest number the domain has anywhere in the workspace or in
//!   `docs/errors/retired.txt`, so numbers only grow and a retired number is never reused. A domain
//!   that another crate already uses is refused; a new domain in an existing registry starts at 1.
//!   `--number N` takes a free number instead (a design that reserves numbers); a taken or retired
//!   one is refused.
//! - **Validation** is the rule set of `atlas_core::validate_registry` (template placeholders,
//!   non-empty message, unique code) plus: unique constant name, a hint for every code a user can
//!   act on (`atlas_explain::needs_hint`), and strings that fit a Rust literal (ASCII, no quote or
//!   backslash). A test compares the template check with `atlas_core` on a corpus.
//! - **Sample**: with `--no-sample <reason>` the code goes into `NO_SAMPLE` with that reason. Without
//!   it the code goes into `NO_SAMPLE` with the constant `TODO_SAMPLE`: the build stays green (a
//!   compiled stub that fails by design, or one that cannot raise the code, is not possible), the
//!   generated page says the example is still to be written, and the "error registry" step prints a
//!   warning for every such code on every run, so it cannot be forgotten silently.
//! - **A crate without `errors.rs`** is refused with the steps to take by hand: creating the module
//!   would also change `lib.rs`, the dependency list of `atlas-explain`, `Cargo.lock` and the layer
//!   ledger, which is a review, not a scaffold.
//! - Only lines are inserted; every other byte of both files stays, including the line-ending style.

use std::collections::BTreeSet;

use crate::repo::Repo;
use crate::report::Report;

/// The sample table file.
pub const SAMPLES_FILE: &str = "crates/tools/atlas-explain/src/samples.rs"; // fixed: path of the sample table
const EXPLAIN_LIB: &str = "crates/tools/atlas-explain/src/lib.rs"; // fixed: path of the registry list
const RETIRED: &str = "docs/errors/retired.txt"; // fixed: path of the retired codes
const KINDS: [&str; 5] = ["Bug", "Usage", "Content", "Environment", "External"]; // fixed: the variants of atlas_core::Kind
const SEVERITIES: [&str; 4] = ["Info", "Warning", "Error", "Fatal"]; // fixed: the variants of atlas_core::Severity
const MAX_NUMBER: u16 = 9999; // fixed: four digits in a code

/// The command line, parsed.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Spec {
    /// The crate package name.
    pub krate: String,
    /// The domain (`RENDER`).
    pub domain: String,
    /// The constant name.
    pub name: String,
    /// `Usage`, `Content`, ...
    pub kind: String,
    /// `Error`, `Warning`, ...
    pub severity: String,
    /// The message template.
    pub message: String,
    /// The hint (may be empty when no hint is needed).
    pub hint: String,
    /// The reason there is no sample, if given.
    pub no_sample: Option<String>,
    /// Skip the `regen` run (tests, or when it is run separately).
    pub no_regen: bool,
    /// `--number`: a free number chosen by hand (a design that reserves numbers, L-ci-18).
    pub number: Option<u16>,
}

/// Parses the arguments (`--flag value` or `--flag=value`).
///
/// # Errors
/// An unknown flag, a flag without value or a missing required flag.
pub fn parse_args(rest: &[String]) -> Result<Spec, String> {
    let mut spec = Spec::default();
    let mut seen = BTreeSet::new();
    let mut iter = rest.iter();
    while let Some(arg) = iter.next() {
        if arg == "--no-regen" {
            spec.no_regen = true;
            continue;
        }
        let (flag, inline) = match arg.split_once('=') {
            Some((f, v)) if f.starts_with("--") => (f, Some(v.to_string())),
            _ => (arg.as_str(), None),
        };
        let slot = match flag {
            "--crate" => &mut spec.krate,
            "--domain" => &mut spec.domain,
            "--name" => &mut spec.name,
            "--kind" => &mut spec.kind,
            "--severity" => &mut spec.severity,
            "--message" => &mut spec.message,
            "--hint" => &mut spec.hint,
            "--no-sample" => {
                let value = inline
                    .or_else(|| iter.next().cloned())
                    .ok_or("--no-sample needs a reason")?;
                spec.no_sample = Some(value);
                continue;
            }
            "--number" => {
                let value = inline
                    .or_else(|| iter.next().cloned())
                    .ok_or("--number needs a value")?;
                spec.number = Some(
                    value
                        .trim()
                        .parse::<u16>()
                        .ok()
                        .filter(|n| (1..=MAX_NUMBER).contains(n))
                        .ok_or_else(|| format!("--number '{value}' must be 1 to {MAX_NUMBER}"))?,
                );
                continue;
            }
            other => return Err(format!("unknown argument '{other}'")),
        };
        let value = inline
            .or_else(|| iter.next().cloned())
            .ok_or_else(|| format!("{flag} needs a value"))?;
        *slot = value;
        seen.insert(flag.to_string());
    }
    for required in [
        "--crate",
        "--domain",
        "--name",
        "--kind",
        "--severity",
        "--message",
    ] {
        if !seen.contains(required) {
            return Err(format!("{required} is required"));
        }
    }
    Ok(spec)
}

/// The placeholder rules of `atlas_core::validate_registry` for one message template.
///
/// # Errors
/// The first problem, worded like the registry check.
pub fn check_template(template: &str) -> Result<(), String> {
    let mut chars = template.chars();
    while let Some(c) = chars.next() {
        match c {
            '{' => {
                let name: String = chars.by_ref().take_while(|&c| c != '}').collect();
                let valid = !name.is_empty()
                    && name
                        .chars()
                        .next()
                        .is_some_and(|c| c.is_ascii_lowercase() || c == '_')
                    && name
                        .chars()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
                if !valid || !template.contains(&format!("{{{name}}}")) {
                    return Err(format!("malformed placeholder `{{{name}`"));
                }
            }
            '}' => return Err("unmatched `}`".to_string()),
            _ => {}
        }
    }
    Ok(())
}

fn literal_ok(what: &str, text: &str) -> Result<(), String> {
    if text
        .chars()
        .all(|c| (' '..='~').contains(&c) && c != '"' && c != '\\')
    {
        Ok(())
    } else {
        Err(format!(
            "{what} must be printable ASCII without a double quote or backslash"
        ))
    }
}

fn is_ident(text: &str) -> bool {
    text.chars().next().is_some_and(|c| c.is_ascii_uppercase())
        && text
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

/// Validates everything that does not need the repository.
///
/// # Errors
/// The first problem.
pub fn validate(spec: &Spec) -> Result<(), String> {
    if !is_ident(&spec.name) {
        return Err(format!("--name '{}' must be UPPER_SNAKE_CASE", spec.name));
    }
    if spec.domain.is_empty()
        || spec.domain.len() > 8 // fixed: ErrorCode::parse allows 8 characters
        || !spec
            .domain
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
    {
        return Err(format!(
            "--domain '{}' must be 1 to 8 uppercase ASCII letters or digits",
            spec.domain
        ));
    }
    if !KINDS.contains(&spec.kind.as_str()) {
        return Err(format!(
            "--kind '{}' must be one of {}",
            spec.kind,
            KINDS.join(", ")
        ));
    }
    if !SEVERITIES.contains(&spec.severity.as_str()) {
        return Err(format!(
            "--severity '{}' must be one of {}",
            spec.severity,
            SEVERITIES.join(", ")
        ));
    }
    if spec.message.is_empty() {
        return Err("the message is empty".to_string());
    }
    literal_ok("--message", &spec.message)?;
    literal_ok("--hint", &spec.hint)?;
    check_template(&spec.message).map_err(|e| format!("--message: {e}"))?;
    let needs_hint = spec.kind != "Bug" && spec.severity != "Info";
    if needs_hint && spec.hint.is_empty() {
        return Err(format!(
            "a {} {} needs a --hint: a user can act on it",
            spec.kind, spec.severity
        ));
    }
    if let Some(reason) = &spec.no_sample {
        if reason.trim().is_empty() {
            return Err("--no-sample needs a reason".to_string());
        }
        literal_ok("--no-sample", reason)?;
    }
    Ok(())
}

/// A code found in an `errors.rs`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Defined {
    /// The constant name.
    pub name: String,
    /// The domain.
    pub domain: String,
    /// The number.
    pub number: u16,
}

/// Reads one entry line of a `define_errors!` list (`NAME = "DOM", 7, ...`).
pub fn parse_entry_line(line: &str) -> Option<Defined> {
    let (name, rest) = line.trim().split_once(" = ")?;
    if !is_ident(name) {
        return None;
    }
    let (domain, rest) = rest.strip_prefix('"')?.split_once("\", ")?;
    let (number, _) = rest.split_once(',')?;
    Some(Defined {
        name: name.to_string(),
        domain: domain.to_string(),
        number: number.trim().parse().ok()?,
    })
}

/// Every entry of a file.
pub fn parse_entries(text: &str) -> Vec<Defined> {
    text.lines().filter_map(parse_entry_line).collect()
}

/// The retired numbers of a domain (`ATL-DOM-0007  # why` lines).
pub fn retired_numbers(text: &str, domain: &str) -> Vec<u16> {
    text.lines()
        .filter_map(|line| {
            let code = line.split('#').next()?.trim();
            let mut parts = code.split('-');
            let (Some("ATL"), Some(d), Some(n), None) =
                (parts.next(), parts.next(), parts.next(), parts.next())
            else {
                return None;
            };
            if d == domain {
                n.parse().ok()
            } else {
                None
            }
        })
        .collect()
}

/// The next free number of `domain`: above every defined and every retired one.
///
/// # Errors
/// The domain is full (9999).
pub fn next_number(domain: &str, all: &[Defined], retired: &[u16]) -> Result<u16, String> {
    let highest = all
        .iter()
        .filter(|d| d.domain == domain)
        .map(|d| d.number)
        .chain(retired.iter().copied())
        .max()
        .unwrap_or(0);
    if highest >= MAX_NUMBER {
        return Err(format!("domain {domain} has no free number left"));
    }
    Ok(highest + 1)
}

/// The number of a new code of `domain`: `chosen` (from `--number`) when it is free, otherwise
/// [`next_number`].
///
/// # Errors
/// The chosen number is out of range, taken or retired, or the domain is full.
pub fn number_for(
    domain: &str,
    chosen: Option<u16>,
    all: &[Defined],
    retired: &[u16],
) -> Result<u16, String> {
    let Some(number) = chosen else {
        return next_number(domain, all, retired);
    };
    let code = code_text(domain, number);
    if !(1..=MAX_NUMBER).contains(&number) {
        return Err(format!("--number must be 1 to {MAX_NUMBER}"));
    }
    if all.iter().any(|d| d.domain == domain && d.number == number) {
        return Err(format!("{code} is taken"));
    }
    if retired.contains(&number) {
        return Err(format!("{code} is retired and never reused"));
    }
    Ok(number)
}

/// The text of the entry line for `spec` with `number`.
pub fn entry_line(spec: &Spec, number: u16) -> String {
    format!(
        "    {} = \"{}\", {}, {}, {}, \"{}\", \"{}\";",
        spec.name, spec.domain, number, spec.kind, spec.severity, spec.message, spec.hint
    )
}

/// The code as text (`ATL-RENDER-0007`).
pub fn code_text(domain: &str, number: u16) -> String {
    format!("ATL-{domain}-{number:04}")
}

fn eol_of(text: &str) -> &'static str {
    if text.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    }
}

fn join(lines: &[String]) -> String {
    lines.concat()
}

fn lines_of(text: &str) -> Vec<String> {
    text.split_inclusive('\n').map(str::to_string).collect()
}

fn bare(line: &str) -> &str {
    line.trim_end_matches(['\r', '\n'])
}

/// Inserts the entry into the `define_errors!` block of an `errors.rs`: after the last entry of
/// the same domain, else at the end of the block.
///
/// # Errors
/// No `define_errors!` block, or the constant name is taken.
pub fn insert_entry(text: &str, spec: &Spec, number: u16) -> Result<String, String> {
    let mut lines = lines_of(text);
    let start = lines
        .iter()
        .position(|l| l.trim_start().starts_with("define_errors!"))
        .ok_or("errors.rs has no define_errors! block")?;
    let end = lines[start..]
        .iter()
        .position(|l| bare(l) == "}")
        .map(|i| i + start)
        .ok_or("the define_errors! block has no closing brace")?;
    let mut at = end;
    for (i, line) in lines.iter().enumerate().take(end).skip(start) {
        if let Some(d) = parse_entry_line(line) {
            if d.name == spec.name {
                return Err(format!("the constant {} already exists", spec.name));
            }
            if d.domain == spec.domain {
                at = i + 1;
            }
        }
    }
    let eol = eol_of(text);
    lines.insert(at, format!("{}{eol}", entry_line(spec, number)));
    Ok(join(&lines))
}

/// Adds the code to the `NO_SAMPLE` table of the sample file, in code order.
///
/// # Errors
/// The table or the `TODO_SAMPLE` constant is missing, or the code is already in the file.
pub fn insert_sample(text: &str, spec: &Spec, number: u16) -> Result<String, String> {
    let code = code_text(&spec.domain, number);
    if text.contains(&format!("\"{code}\"")) {
        return Err(format!("{SAMPLES_FILE} already mentions {code}"));
    }
    if spec.no_sample.is_none() && !text.contains("const TODO_SAMPLE") {
        return Err(format!("{SAMPLES_FILE} has no TODO_SAMPLE constant"));
    }
    let mut lines = lines_of(text);
    let start = lines
        .iter()
        .position(|l| l.starts_with("pub const NO_SAMPLE"))
        .ok_or("the sample file has no NO_SAMPLE table")?;
    let end = lines[start..]
        .iter()
        .position(|l| bare(l) == "];")
        .map(|i| i + start)
        .ok_or("the NO_SAMPLE table has no end")?;
    let mut at = end;
    for (i, line) in lines.iter().enumerate().take(end).skip(start) {
        let existing = line
            .trim_start()
            .strip_prefix("(\"")
            .and_then(|r| r.split('"').next());
        if existing.is_some_and(|e| e > code.as_str()) {
            at = i;
            break;
        }
    }
    let reason = spec
        .no_sample
        .as_deref()
        .map_or_else(|| "TODO_SAMPLE".to_string(), |r| format!("\"{r}\""));
    let eol = eol_of(text);
    lines.insert(at, format!("    (\"{code}\", {reason}),{eol}"));
    Ok(join(&lines))
}

/// Everything the command will write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scaffold {
    /// The new code.
    pub code: String,
    /// Path of the registry file.
    pub errors_path: String,
    /// New text of the registry file.
    pub errors_text: String,
    /// New text of the sample file.
    pub samples_text: String,
}

fn registries_of(repo: &Repo) -> Vec<(String, String)> {
    repo.files_with_extension(&["crates"], &["rs"])
        .into_iter()
        .filter(|p| p.ends_with("/src/errors.rs") && p.split('/').count() == 5) // fixed: crates/<tier>/<crate>/src/errors.rs
        .collect::<Vec<_>>()
        .into_iter()
        .filter_map(|p| {
            let krate = p.split('/').nth(2)?.to_string();
            Some((krate, p))
        })
        .collect()
}

/// Works out the new texts without writing anything.
///
/// # Errors
/// Any validation problem, an unknown crate or domain clash, with what to do about it.
pub fn scaffold(repo: &Repo, spec: &Spec) -> Result<Scaffold, String> {
    validate(spec)?;
    let registries = registries_of(repo);
    let Some((_, errors_path)) = registries.iter().find(|(k, _)| *k == spec.krate) else {
        return Err(format!(
            "crate '{}' has no src/errors.rs registry. Add it by hand: `pub mod errors;` in lib.rs with a define_errors! list, the crate in the dependencies of atlas-explain and in registries() of {EXPLAIN_LIB}; then run this command (a registry is not created automatically because it also changes Cargo.lock and the layer ledger)",
            spec.krate
        ));
    };
    let listed = repo
        .read_text(EXPLAIN_LIB)
        .map(|t| t.contains(&format!("(\"{}\",", spec.krate)))?;
    if !listed {
        return Err(format!(
            "crate '{}' is not listed in registries() of {EXPLAIN_LIB}",
            spec.krate
        ));
    }
    let mut all = Vec::new();
    for (krate, path) in &registries {
        let text = repo.read_text(path)?;
        for d in parse_entries(&text) {
            if d.domain == spec.domain && *krate != spec.krate {
                return Err(format!(
                    "domain {} already belongs to crate '{krate}'",
                    spec.domain
                ));
            }
            all.push(d);
        }
    }
    let retired = repo.read_text(RETIRED).unwrap_or_default();
    let number = number_for(
        &spec.domain,
        spec.number,
        &all,
        &retired_numbers(&retired, &spec.domain),
    )?;
    let errors_text = insert_entry(&repo.read_text(errors_path)?, spec, number)?;
    let samples_text = insert_sample(&repo.read_text(SAMPLES_FILE)?, spec, number)?;
    Ok(Scaffold {
        code: code_text(&spec.domain, number),
        errors_path: errors_path.clone(),
        errors_text,
        samples_text,
    })
}

/// What is left to do for a code added without a sample: the files of today (a program in a
/// `samples/programs_*.rs`, its row in `samples/rows_<domain>.rs`, since 2026-11-29) and the
/// regeneration of the pages after it (L-ci-28).
pub fn todo_note(code: &str, domain: &str) -> String {
    format!(
        "TODO: {code} is in NO_SAMPLE as TODO_SAMPLE; write its sample (a program in crates/tools/atlas-explain/src/samples/programs_*.rs and its sample! row in samples/rows_{}.rs, then remove the NO_SAMPLE row and run atlas-ci regen) or give a reason; the error registry step warns until then",
        domain.to_ascii_lowercase()
    )
}

/// The `new-error-code` command.
///
/// # Errors
/// Bad arguments, a refusal from [`scaffold`], an unwritable file or a failed `regen`.
pub fn run(repo: &Repo, rest: &[String]) -> Result<Report, String> {
    let spec = parse_args(rest)?;
    let plan = scaffold(repo, &spec)?;
    for (path, text) in [
        (plan.errors_path.as_str(), &plan.errors_text),
        (SAMPLES_FILE, &plan.samples_text),
    ] {
        std::fs::write(repo.path(path), text).map_err(|e| format!("cannot write {path}: {e}"))?;
    }
    let mut report = Report::new();
    report.note(format!("added {} to {}", plan.code, plan.errors_path));
    if spec.no_sample.is_some() {
        report.note(format!("added {} to NO_SAMPLE with your reason", plan.code));
    } else {
        report.note(todo_note(&plan.code, &spec.domain));
    }
    if !spec.no_regen {
        let regen = crate::regen::run(repo, &[])?;
        for line in regen.lines() {
            report.note(line.clone());
        }
    }
    Ok(report)
}
