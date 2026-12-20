//! `atlas-ci quarantine`: the dated list of tests that are allowed to fail for a short time
//! ([ci-pipeline](../../../../docs/design/foundations/ci-pipeline.md) section 9).
//!
//! The rules, all enforced by this T0 check:
//! 1. an entry carries a reason, an owner, the date it was opened and an expiry date at most
//!    [`MAX_DAYS`] days after it;
//! 2. an expired entry fails the check, so a quarantine cannot become permanent;
//! 3. determinism tests (tier, replay, headless, hash, `det_`) are **never** quarantinable: a flaky
//!    determinism test is a determinism bug;
//! 4. a quarantined test still runs; [`gate`] shows how a failure is split into the ones that fail
//!    the gate and the ones that are only reported. A rerun may classify a failure
//!    ([`classify`]) but never turns a red into a green.
//!
//! The list is `scripts/ci-quarantine.txt`, one entry per line, fields separated by `|`:
//! `test id | reason | owner | opened (yyyy-MM-dd) | expires (yyyy-MM-dd)`; `#` starts a comment.
//! A missing file is an empty list. The runner that applies [`gate`] to test results (a native
//! test runner, slice S8 of the design) does not exist yet; the data format and the check do.

use crate::layers::Date;
use crate::repo::Repo;
use crate::report::Report;

/// The list file.
pub const FILE: &str = "scripts/ci-quarantine.txt"; // fixed: the committed quarantine list
/// The longest time an entry may stay in the list.
pub const MAX_DAYS: i64 = 14; // fixed: policy of the CI design (decision D7)
/// Words in a test id that make it a determinism test.
const DETERMINISM_WORDS: [&str; 7] = [
    "determinism",
    "replay",
    "tier_",
    "_tier",
    "headless",
    "hash",
    "det_",
]; // fixed: the names of the determinism tests

/// One quarantined test.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The test id (a full test path or a name).
    pub test: String,
    /// Why it is quarantined.
    pub reason: String,
    /// Who fixes it.
    pub owner: String,
    /// When it was quarantined.
    pub opened: Date,
    /// When the quarantine ends; after this day the check fails.
    pub expires: Date,
    /// 1-based line in the file.
    pub line: usize,
}

/// Reads the list.
///
/// # Errors
/// A message naming the line that is malformed.
pub fn parse(source: &str) -> Result<Vec<Entry>, String> {
    let mut entries = Vec::new();
    for (index, raw) in source.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let number = index + 1;
        let fields: Vec<&str> = line.split('|').map(str::trim).collect();
        let [test, reason, owner, opened, expires] = fields.as_slice() else {
            return Err(format!(
                "{FILE}:{number}: expected 'test | reason | owner | opened | expires', found {} fields",
                fields.len()
            ));
        };
        if test.is_empty() || reason.is_empty() || owner.is_empty() {
            return Err(format!(
                "{FILE}:{number}: test, reason and owner must not be empty"
            ));
        }
        let date = |name: &str, text: &str| {
            Date::parse(text).ok_or_else(|| {
                format!("{FILE}:{number}: {name} '{text}' is not a date (yyyy-MM-dd)")
            })
        };
        entries.push(Entry {
            test: (*test).to_string(),
            reason: (*reason).to_string(),
            owner: (*owner).to_string(),
            opened: date("opened", opened)?,
            expires: date("expires", expires)?,
            line: number,
        });
    }
    Ok(entries)
}

/// True for a test that must never be quarantined.
pub fn never_quarantinable(test: &str) -> bool {
    let lower = test.to_ascii_lowercase();
    DETERMINISM_WORDS.iter().any(|word| lower.contains(word))
}

/// Everything wrong with the list on the day `today`, one line each.
pub fn problems(entries: &[Entry], today: Date) -> Vec<String> {
    let mut found = Vec::new();
    for (index, entry) in entries.iter().enumerate() {
        let at = format!("{FILE}:{}: '{}'", entry.line, entry.test);
        if never_quarantinable(&entry.test) {
            found.push(format!(
                "{at} is a determinism test and cannot be quarantined"
            ));
        }
        let span = entry.expires.to_days() - entry.opened.to_days();
        if span < 0 {
            found.push(format!("{at} expires before it was opened"));
        } else if span > MAX_DAYS {
            found.push(format!("{at} stays {span} days; the limit is {MAX_DAYS}"));
        }
        if entry.expires < today {
            found.push(format!(
                "{at} expired on {:04}-{:02}-{:02}: fix the test or remove the entry",
                entry.expires.year, entry.expires.month, entry.expires.day
            ));
        }
        if entries[..index].iter().any(|e| e.test == entry.test) {
            found.push(format!("{at} is listed twice"));
        }
    }
    found
}

/// What a rerun of a failed test says about the failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    /// It failed again: a real failure.
    Real,
    /// It passed the second time: unstable. Still a failure of the run.
    Unstable,
}

/// Classifies a failure from the result of one rerun. A rerun only labels the failure; both
/// labels fail the run.
pub fn classify(rerun_passed: bool) -> Class {
    if rerun_passed {
        Class::Unstable
    } else {
        Class::Real
    }
}

/// Splits failed test ids into those that fail the gate and those that are quarantined (and so
/// only reported). A quarantined entry that is expired or not allowed never tolerates anything.
pub fn gate(failed: &[String], entries: &[Entry], today: Date) -> (Vec<String>, Vec<String>) {
    let mut blocking = Vec::new();
    let mut tolerated = Vec::new();
    for test in failed {
        let allowed = entries
            .iter()
            .any(|e| e.test == *test && e.expires >= today && !never_quarantinable(&e.test));
        if allowed {
            tolerated.push(test.clone());
        } else {
            blocking.push(test.clone());
        }
    }
    (blocking, tolerated)
}

/// The check on a list as text and a date.
///
/// # Errors
/// A message naming the line that is malformed.
pub fn check_text(source: &str, today: Date) -> Result<Report, String> {
    let entries = parse(source)?;
    let mut report = Report::new();
    for line in problems(&entries, today) {
        report.finding(line);
    }
    report.note(format!(
        "quarantine: {} entries, {} findings",
        entries.len(),
        report.lines().len()
    ));
    Ok(report)
}

/// The command entry point.
///
/// # Errors
/// A message when the list is unreadable or malformed.
pub fn run(repo: &Repo, _args: &[String]) -> Result<Report, String> {
    let text = if repo.is_file(FILE) {
        repo.read_text(FILE)?
    } else {
        String::new()
    };
    check_text(&text, Date::today())
}
