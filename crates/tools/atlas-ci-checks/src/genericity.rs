//! `atlas-ci genericity`: engine crates use only domain-neutral vocabulary; genre or game content
//! lives in optional packages or in game projects
//! (`docs/design/strategy/v1-scope-and-genericity.md`).
//!
//! Every line of every `.rs` and `.toml` file under `crates` is searched for a banned word,
//! matched as a whole word in any case. A line with the marker `genericity-ignore` is skipped.

use crate::repo::Repo;
use crate::report::Report;

/// The banned words (singular and plural), separated by spaces.
const BANNED: &str = "player players enemy enemies weapon weapons bullet bullets ammo"; // genericity-ignore
/// More of the same list.
const BANNED_MORE: &str = "inventory quest quests boss loot"; // genericity-ignore

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The banned word on the line, if any (lower case), the first one in the line.
pub fn banned_word(line: &str) -> Option<String> {
    line.split(|c: char| !is_word_char(c)).find_map(|token| {
        let lower = token.to_lowercase();
        BANNED
            .split(' ')
            .chain(BANNED_MORE.split(' '))
            .any(|word| word == lower)
            .then_some(lower)
    })
}

/// Runs the check on the repository.
///
/// # Errors
/// A message that says why the check could not run.
pub fn check(repo: &Repo) -> Result<Report, String> {
    let mut report = Report::new();
    for rel in repo.files_with_extension(&["crates"], &["rs", "toml"]) {
        let text = repo.read_text(&rel)?;
        for (index, line) in text.lines().enumerate() {
            if line.contains("genericity-ignore") {
                continue;
            }
            if banned_word(line).is_some() {
                report.finding(format!(
                    "game-specific term: {rel}:{}: {}",
                    index + 1,
                    line.trim()
                ));
            }
        }
    }
    if !report.failed() {
        report.note("genericity check OK");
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
