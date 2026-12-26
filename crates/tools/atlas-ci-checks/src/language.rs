//! `atlas-ci language`: source, documentation and scripts are English
//! (`docs/adr/0018-english-internal-studio-en-es.md`). Flags accented Spanish letters and common
//! Spanish words.
//!
//! A line containing the marker `lang-ignore` is skipped (intentional non-English test data).
//! Rules for one line, in a file of any kind:
//! 1. an accented letter or inverted punctuation mark is a hit;
//! 2. the line contains a stem of a Spanish word that appears inside identifiers, in any case and
//!    anywhere in the line, so a CamelCase identifier built on such a stem is caught;
//! 3. in prose (every line of a document, script or manifest; only the comment lines of Rust and
//!    HTML files) a whole word from the list of common Spanish function words, matched in
//!    lower case only.
//!
//! The word lists are spelled out on lines that carry the marker themselves.

use crate::repo::Repo;
use crate::report::Report;

/// The accented letters and marks, as code points so this file stays ASCII.
const ACCENTED: [u32; 16] = [
    0xE1, 0xE9, 0xED, 0xF3, 0xFA, 0xF1, 0xC1, 0xC9, 0xCD, 0xD3, 0xDA, 0xD1, 0xBF, 0xA1, 0xFC, 0xDC,
]; // fixed: the Latin-1 code points of the Spanish letters and marks
/// How many findings are printed before the summary.
const MAX_PRINTED: usize = 80; // fixed: keeps the output readable on a bad day

/// Whole words that are Spanish function words (matched in lower case), separated by spaces.
const WORDS: &str = "los las para una unos del como pero cuando"; // lang-ignore
/// More of the same list.
const WORDS_MORE: &str = "donde esto esta este sobre desde hasta entre"; // lang-ignore
/// Stems of Spanish words found inside identifiers (ASCII spelling), separated by spaces.
const STEMS: &str = "estadistic jugador enemigo velocidad posicion tamano archivo"; // lang-ignore
/// More of the same list.
const STEMS_MORE: &str = "carpeta usuario configuracion mensaje pantalla ejemplo funcion"; // lang-ignore
/// The last of the same list.
const STEMS_LAST: &str = "contrasena nombre"; // lang-ignore

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// True when the line has an accented Spanish letter or mark.
pub fn has_accent(line: &str) -> bool {
    line.chars()
        .any(|c| ACCENTED.iter().any(|code| char::from_u32(*code) == Some(c)))
}

/// True when the line has a whole Spanish function word (lower case).
pub fn has_spanish_word(line: &str) -> bool {
    line.split(|c: char| !is_word_char(c)).any(|token| {
        WORDS
            .split(' ')
            .chain(WORDS_MORE.split(' '))
            .any(|word| word == token)
    })
}

/// True when the line contains a stem of a Spanish identifier word, in any case.
pub fn has_identifier_stem(line: &str) -> bool {
    let lower = line.to_lowercase();
    [STEMS, STEMS_MORE, STEMS_LAST]
        .iter()
        .flat_map(|list| list.split(' '))
        .any(|stem| lower.contains(stem))
}

/// Whether the line is a hit, for a file with the given extension (without the dot).
pub fn line_hit(extension: &str, line: &str) -> bool {
    if line.contains("lang-ignore") {
        return false;
    }
    let is_prose =
        (extension != "rs" && extension != "html") || line.trim_start().starts_with("//");
    has_accent(line) || (is_prose && has_spanish_word(line)) || has_identifier_stem(line)
}

/// The files the policy covers, in the order the findings are listed.
pub fn policy_files(repo: &Repo) -> Vec<String> {
    let mut files = Vec::new();
    for folder in ["crates", "docs", "scripts"] {
        files.extend(repo.files_with_extension(&[folder], &["rs", "md", "ps1", "toml", "html"]));
    }
    files.extend(repo.files(&["CLAUDE.md", "CONTRIBUTING.md"]));
    files
}

/// Runs the check on the repository.
///
/// # Errors
/// A message that says why the check could not run.
pub fn check(repo: &Repo) -> Result<Report, String> {
    let files = policy_files(repo);
    let mut hits = Vec::new();
    for rel in &files {
        if rel.rsplit('/').next() == Some("check-language.ps1") {
            continue;
        }
        let extension = rel.rsplit_once('.').map_or("", |(_, e)| e);
        let text = repo.read_text(rel)?;
        for (index, line) in text.lines().enumerate() {
            if line_hit(extension, line) {
                hits.push(format!("{rel}:{}: {}", index + 1, line.trim()));
            }
        }
    }
    let mut report = Report::new();
    if hits.is_empty() {
        report.note(format!("language check OK ({} files)", files.len()));
        return Ok(report);
    }
    for hit in hits.iter().take(MAX_PRINTED) {
        report.finding(format!("non-English text: {hit}"));
    }
    report.finding(format!("{} line(s) with non-English text", hits.len()));
    Ok(report)
}

/// The command entry point.
///
/// # Errors
/// A message that says why the check could not run.
pub fn run(repo: &Repo, _args: &[String]) -> Result<Report, String> {
    check(repo)
}
