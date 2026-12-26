//! `atlas-ci tunables`: every numeric constant in engine source says whether it is a setting or a
//! fixed value.
//!
//! A customisable engine needs a list of what is customisable. The check finds numeric `const`
//! items outside tests and requires one of these markers at the end of the same line or on the
//! comment lines directly above the constant:
//!
//! - `// tunable: some.key`: the value is (or must become) the default of a setting; the key must
//!   exist as a declared `Spec` in the crates;
//! - `// tunable: some.key (planned)`: same, but the setting is not declared yet;
//! - `// fixed: reason`: the value is part of a format, an algorithm or a layout.
//!
//! A file whose constants are all fixed may say so once in its first 40 lines with
//! `// fixed-constants: reason`. The number of planned tunables is a ratchet: it may not grow
//! beyond `scripts/tunables-baseline.txt`.
//!
//! Differences from `check-tunables.ps1`: constant names are matched case-sensitively (the script
//! matched case-insensitively, so a lowercase local `const` inside a function was reported), and
//! the key of `tunable:` and the reason of `fixed:` must be on the same line as the marker (the
//! script let whitespace run over line ends, so a bare `fixed:` took the next comment line as its
//! reason).

use std::collections::BTreeSet;

use crate::repo::{is_test_file, Repo};
use crate::report::Report;

/// The numeric types a constant can have.
const NUMERIC_TYPES: [&str; 12] = [
    "f64", "f32", "u8", "u16", "u32", "u64", "usize", "i8", "i16", "i32", "i64", "isize",
]; // fixed: the primitive numeric types of the language
/// The engine's own real-number alias.
const REAL_ALIAS: &str = "Real"; // fixed: name of the alias in the math crate
/// How many leading lines may carry `fixed-constants:`.
const HEAD_LINES: usize = 40; // fixed: the marker must be visible at the top of the file
/// The ratchet file.
const BASELINE_FILE: &str = "scripts/tunables-baseline.txt";

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// True when `line` declares a numeric constant: optional visibility, `const`, an upper-case name,
/// `:` and one of the numeric types.
pub fn is_numeric_const(line: &str) -> bool {
    let mut rest = line.trim_start();
    if let Some(after) = rest.strip_prefix("pub") {
        let after = match after.strip_prefix('(') {
            Some(inner) => {
                let Some(end) = inner.find(')') else {
                    return false;
                };
                let scope = &inner[..end];
                if scope.is_empty() || !scope.chars().all(|c| c.is_ascii_lowercase()) {
                    return false;
                }
                &inner[end + 1..]
            }
            None => after,
        };
        let trimmed = after.trim_start();
        if trimmed.len() == after.len() {
            return false; // `pub` must be followed by whitespace
        }
        rest = trimmed;
    }
    let Some(after) = rest.strip_prefix("const") else {
        return false;
    };
    let trimmed = after.trim_start();
    if trimmed.len() == after.len() {
        return false;
    }
    let mut chars = trimmed.char_indices();
    match chars.next() {
        Some((_, c)) if c.is_ascii_uppercase() => {}
        _ => return false,
    }
    let name_end = trimmed
        .char_indices()
        .find(|(_, c)| !(c.is_ascii_uppercase() || c.is_ascii_digit() || *c == '_'))
        .map_or(trimmed.len(), |(i, _)| i);
    let Some(after_colon) = trimmed[name_end..].trim_start().strip_prefix(':') else {
        return false;
    };
    let ty = after_colon.trim_start();
    NUMERIC_TYPES
        .iter()
        .chain(std::iter::once(&REAL_ALIAS))
        .any(|name| {
            ty.strip_prefix(name)
                .is_some_and(|after| !after.chars().next().is_some_and(is_word_char))
        })
}

/// The first `tunable:` marker in `text`: the key and whether it is marked planned.
pub fn find_tunable(text: &str) -> Option<(String, bool)> {
    let mut from = 0;
    while let Some(found) = text[from..].find("tunable:") {
        let start = from + found + "tunable:".len();
        let after = text[start..].trim_start_matches([' ', '\t']);
        let key: String = after
            .chars()
            .take_while(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '_' || *c == '.')
            .collect();
        if !key.is_empty() {
            let tail = after[key.len()..].trim_start_matches([' ', '\t']);
            return Some((key, tail.starts_with("(planned)")));
        }
        from = start;
    }
    None
}

/// True when `text` has `fixed:` followed by a reason on the same line.
pub fn has_fixed_reason(text: &str) -> bool {
    text.match_indices("fixed:").any(|(i, marker)| {
        text[i + marker.len()..]
            .chars()
            .take_while(|c| *c != '\n' && *c != '\r')
            .any(|c| !c.is_whitespace())
    })
}

/// The keys of the settings declared in `text`: the quoted first argument of a `Spec` constructor
/// call.
pub fn declared_keys(text: &str) -> Vec<String> {
    let needle = concat!("Spec::", "new(");
    let mut keys = Vec::new();
    let mut from = 0;
    while let Some(found) = text[from..].find(needle) {
        let start = from + found + needle.len();
        from = start;
        let Some(quoted) = text[start..].trim_start().strip_prefix('"') else {
            continue;
        };
        let key: String = quoted
            .chars()
            .take_while(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '_' || *c == '.')
            .collect();
        if !key.is_empty() && quoted[key.len()..].starts_with('"') {
            keys.push(key);
        }
    }
    keys
}

/// Runs the check on the repository.
///
/// # Errors
/// A message that says why the check could not run.
pub fn check(repo: &Repo) -> Result<Report, String> {
    let files: Vec<String> = repo
        .files_with_extension(&["crates"], &["rs"])
        .into_iter()
        .filter(|rel| !is_test_file(rel))
        .collect();
    let mut texts = Vec::new();
    let mut declared = BTreeSet::new();
    for rel in &files {
        let text = repo.read_text(rel)?;
        declared.extend(declared_keys(&text));
        texts.push(text);
    }

    let mut unclassified = Vec::new();
    let mut problems = Vec::new();
    let (mut fixed, mut declared_count, mut planned) = (0_usize, 0_usize, 0_usize);
    for (rel, text) in files.iter().zip(&texts) {
        let lines: Vec<&str> = text.lines().collect();
        let file_fixed = lines
            .iter()
            .take(HEAD_LINES)
            .any(|line| line.contains("fixed-constants:"));
        for (i, line) in lines.iter().enumerate() {
            if line.contains("#[cfg(test)]") {
                break;
            }
            if !is_numeric_const(line) {
                continue;
            }
            let place = format!("{rel}:{}", i + 1);
            let mut context = (*line).to_string();
            let mut j = i;
            while j > 0 && lines[j - 1].trim_start().starts_with("//") {
                context.push('\n');
                context.push_str(lines[j - 1]);
                j -= 1;
            }
            if let Some((key, is_planned)) = find_tunable(&context) {
                if is_planned {
                    planned += 1;
                } else if declared.contains(&key) {
                    declared_count += 1;
                } else {
                    problems.push(format!(
                        "{place} marks tunable '{key}' but no Spec::new(\"{key}\") exists (write (planned) or declare it)"
                    ));
                }
            } else if has_fixed_reason(&context) || file_fixed {
                fixed += 1;
            } else {
                unclassified.push(format!("{place}  {}", line.trim()));
            }
        }
    }

    let baseline: usize = repo
        .read_text(BASELINE_FILE)?
        .trim()
        .parse()
        .map_err(|_| format!("{BASELINE_FILE} must hold one number"))?;
    let mut report = Report::new();
    report.note(format!(
        "constants: {}  fixed: {fixed}  tunable declared: {declared_count}  tunable planned: {planned} (baseline {baseline})  unclassified: {}",
        fixed + declared_count + planned + unclassified.len(),
        unclassified.len()
    ));
    for line in &unclassified {
        report.finding(format!("unclassified constant: {line}"));
    }
    for line in &problems {
        report.finding(line.clone());
    }
    if planned > baseline {
        report.finding(format!(
            "planned tunables grew from {baseline} to {planned}; declare a Spec or mark the constant fixed"
        ));
    }
    if planned < baseline {
        report.note(format!(
            "note: planned tunables fell to {planned}; lower {BASELINE_FILE}"
        ));
    }
    if !report.failed() {
        report.note("tunables OK");
    }
    Ok(report)
}

/// The command entry point.
///
/// # Errors
/// A message that says why the check could not run.
pub fn run(repo: &Repo, _args: &[String]) -> Result<Report, String> {
    check(repo)
}
