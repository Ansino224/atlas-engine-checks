//! `atlas-ci docs`: every relative link to a local `.md` or `.html` file in the documentation
//! resolves, and so does its `#anchor` when it points into a Markdown page.
//!
//! Scope: every `.md` file under `docs`, plus `CLAUDE.md` and `CONTRIBUTING.md` when they exist.
//! A link is `[text](target)`, `[text](target#fragment)` or `[text](#fragment)`; the target ends
//! at the first space, `#` or `)`. Links with a scheme (`https:`), absolute links (starting with
//! `/`) and links to other kinds of file are not checked. A target is resolved from the folder of
//! the document. A fragment must name a heading of the page by GitHub's slug rules ([`slug`]) or an
//! `<a id>` / `<a name>` in it; fragments into `.html` files are not checked (the cleanup audit of
//! 2026-11-30 found a broken heading link that the file check could not see).
//!
//! The command also fails on an orphan page (a page under `docs/` that no other document links to,
//! outside `docs/archive/`, `docs/plans/` and `docs/README.md`) and on a design page under
//! `docs/design/` that `docs/design-map.md` does not link (L-ci-28).

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::repo::Repo;
use crate::report::Report;

/// A link target found in a document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    /// The part before `#`; empty for a same-page `#fragment` link.
    pub target: String,
    /// The part after `#`; empty when there is none.
    pub fragment: String,
}

/// Every `](target)`, `](target#fragment)` or `](#fragment)` in the text, in order of appearance.
pub fn links(text: &str) -> Vec<Link> {
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(offset) = text[from..].find("](") {
        let start = from + offset + 2;
        let rest = &text[start..];
        let target_end = rest
            .find(|c: char| c == ')' || c == '#' || c.is_whitespace())
            .unwrap_or(rest.len());
        let after_target = &rest[target_end..];
        let (closing, fragment) = if let Some(fragment) = after_target.strip_prefix('#') {
            let end = fragment
                .find(|c: char| c == ')' || c.is_whitespace())
                .unwrap_or(fragment.len());
            (
                fragment[end..]
                    .starts_with(')')
                    .then_some(target_end + 1 + end),
                &fragment[..end],
            )
        } else {
            (after_target.starts_with(')').then_some(target_end), "")
        };
        match closing {
            Some(close) if target_end > 0 || !fragment.is_empty() => {
                found.push(Link {
                    target: rest[..target_end].to_string(),
                    fragment: fragment.to_string(),
                });
                from = start + close + 1;
            }
            _ => from = start,
        }
    }
    found
}

/// The anchor GitHub gives a heading: lower case, the text of inline links kept and their targets
/// dropped, every character other than a letter, a digit, `-`, `_` or a space removed, and each
/// space turned into `-`.
pub fn slug(heading: &str) -> String {
    let mut out = String::new();
    let mut rest = heading;
    while !rest.is_empty() {
        // `[text](target)`: keep the text, skip the target.
        if let Some(after) = rest.strip_prefix("](") {
            rest = after.find(')').map_or("", |end| &after[end + 1..]);
            continue;
        }
        let mut chars = rest.chars();
        let Some(c) = chars.next() else { break };
        rest = chars.as_str();
        if c == ' ' {
            out.push('-');
        } else if c.is_alphanumeric() || c == '-' || c == '_' {
            out.extend(c.to_lowercase());
        }
    }
    out
}

/// The text of an ATX heading line (`#` to `######`, then a space), without closing `#`s.
fn heading_text(line: &str) -> Option<&str> {
    let trimmed = line.trim_start();
    let level = trimmed.chars().take_while(|c| *c == '#').count();
    if !(1..=6).contains(&level) {
        return None;
    }
    let text = trimmed[level..].strip_prefix([' ', '\t'])?;
    Some(text.trim().trim_end_matches('#').trim_end())
}

/// The value of every `id="..."` or `name="..."` attribute of an `<a` tag on the line.
fn html_anchors(line: &str) -> Vec<&str> {
    let mut found = Vec::new();
    for tag in line.split("<a ").skip(1) {
        for key in ["id=\"", "name=\""] {
            if let Some(value) = tag.split_once(key).and_then(|(_, v)| v.split_once('"')) {
                found.push(value.0);
            }
        }
    }
    found
}

/// The anchors of a Markdown document: one per heading outside fenced code (a repeated slug gets
/// `-1`, `-2`, ... like on GitHub) and every explicit `<a id>` or `<a name>`.
pub fn anchors(text: &str) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    let mut fence: Option<&str> = None;
    for line in text.lines() {
        let trimmed = line.trim_start();
        let marker = ["```", "~~~"].into_iter().find(|m| trimmed.starts_with(m));
        match (fence, marker) {
            (None, Some(m)) => {
                fence = Some(m);
                continue;
            }
            (Some(open), Some(m)) if open == m => {
                fence = None;
                continue;
            }
            (Some(_), _) => continue,
            (None, None) => {}
        }
        found.extend(html_anchors(line).into_iter().map(str::to_string));
        if let Some(heading) = heading_text(line) {
            let base = slug(heading);
            let count = seen.entry(base.clone()).or_insert(0);
            found.insert(if *count == 0 {
                base
            } else {
                format!("{base}-{count}")
            });
            *count += 1;
        }
    }
    found
}

/// True when the link points to a local document the check looks at: no scheme, not absolute,
/// ends in `.md` or `.html` (any case).
pub fn is_local_document(target: &str) -> bool {
    let scheme = target.split_once(':').is_some_and(|(scheme, _)| {
        !scheme.is_empty() && scheme.chars().all(|c| c.is_ascii_alphabetic())
    });
    if scheme || target.starts_with('/') {
        return false;
    }
    std::path::Path::new(target)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("md") || ext.eq_ignore_ascii_case("html"))
}

/// A `/` path with its `.` and `..` segments folded, so one page is read once.
fn normalise(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." if parts.last().is_some_and(|p| *p != "..") => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}

/// Runs the check on the repository.
///
/// # Errors
/// A message that says why the check could not run.
pub fn check(repo: &Repo) -> Result<Report, String> {
    let mut files = repo.files_with_extension(&["docs"], &["md"]);
    files.extend(repo.files(&["CLAUDE.md", "CONTRIBUTING.md"]));
    let mut report = Report::new();
    let mut known: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for rel in &files {
        let text = repo.read_text(rel)?;
        let folder = rel.rsplit_once('/').map_or("", |(folder, _)| folder);
        for link in links(&text) {
            let joined = if link.target.is_empty() {
                rel.clone()
            } else if !is_local_document(&link.target) {
                continue;
            } else if folder.is_empty() {
                link.target.replace('\\', "/")
            } else {
                format!("{folder}/{}", link.target.replace('\\', "/"))
            };
            let path = repo.path(&joined);
            if !path.exists() {
                report.finding(format!("broken link: {rel}: {}", link.target));
                continue;
            }
            let markdown = Path::new(&joined)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("md"));
            if link.fragment.is_empty() || !markdown || !path.is_file() {
                continue;
            }
            let key = normalise(&joined);
            if !known.contains_key(&key) {
                known.insert(key.clone(), anchors(&repo.read_text(&joined)?));
            }
            if !known.get(&key).is_some_and(|a| a.contains(&link.fragment)) {
                report.finding(format!(
                    "broken anchor: {rel}: {}#{}",
                    link.target, link.fragment
                ));
            }
        }
    }
    if !report.failed() {
        report.note(format!("documentation links OK ({} files)", files.len()));
    }
    Ok(report)
}

/// The folders whose pages need no inbound link: the archive and the dated working plans are
/// records, reached through their indexes, the ledgers or the history.
const RECORD_FOLDERS: [&str; 2] = ["docs/archive/", "docs/plans/"]; // fixed: the record folders of docs/README.md
/// The entry page of the documentation, which nothing has to link to.
const ENTRY_PAGE: &str = "docs/README.md"; // fixed: the documentation's front page
/// The page that maps every design to a roadmap phase.
const DESIGN_MAP: &str = "docs/design-map.md"; // fixed: the path of the design map
/// The folder of the design pages the map covers.
const DESIGN_FOLDER: &str = "docs/design/"; // fixed: the designs of docs/design-map.md

/// The Markdown pages a document at `rel` links to, as normalised repository paths.
fn linked_pages(rel: &str, text: &str) -> Vec<String> {
    let folder = rel.rsplit_once('/').map_or("", |(folder, _)| folder);
    links(text)
        .into_iter()
        .filter(|link| is_local_document(&link.target))
        .filter(|link| {
            Path::new(&link.target)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("md"))
        })
        .map(|link| normalise(&format!("{folder}/{}", link.target.replace('\\', "/"))))
        .collect()
}

/// The pages under `docs/` that no other document links to, outside the record folders and the
/// entry page (the cleanup audit of 2026-11-30 found nine by hand).
///
/// # Errors
/// A document that cannot be read.
pub fn orphans(repo: &Repo) -> Result<Vec<String>, String> {
    let pages = repo.files_with_extension(&["docs"], &["md"]);
    let mut sources = pages.clone();
    sources.extend(repo.files(&["CLAUDE.md", "CONTRIBUTING.md", "README.md"]));
    let mut inbound = BTreeSet::new();
    for rel in &sources {
        for page in linked_pages(rel, &repo.read_text(rel)?) {
            if page != *rel {
                inbound.insert(page);
            }
        }
    }
    Ok(pages
        .into_iter()
        .filter(|p| p != ENTRY_PAGE && !RECORD_FOLDERS.iter().any(|f| p.starts_with(f)))
        .filter(|p| !inbound.contains(p))
        .collect())
}

/// The design pages without a link in the design map (cleanup C4 gave each of 67 a row and a
/// phase on 2026-11-30). Empty when the tree has no design map.
///
/// # Errors
/// The design map cannot be read.
pub fn unmapped_designs(repo: &Repo) -> Result<Vec<String>, String> {
    if !repo.path(DESIGN_MAP).is_file() {
        return Ok(Vec::new());
    }
    let mapped: BTreeSet<String> = linked_pages(DESIGN_MAP, &repo.read_text(DESIGN_MAP)?)
        .into_iter()
        .collect();
    Ok(repo
        .files_with_extension(&["docs"], &["md"])
        .into_iter()
        .filter(|p| p.starts_with(DESIGN_FOLDER) && !mapped.contains(p))
        .collect())
}

/// The command entry point: the links, then the orphan pages and the design-map coverage.
///
/// # Errors
/// A message that says why the check could not run.
pub fn run(repo: &Repo, _args: &[String]) -> Result<Report, String> {
    let mut report = check(repo)?;
    for page in orphans(repo)? {
        report.finding(format!("orphan page (nothing links to it): {page}"));
    }
    for page in unmapped_designs(repo)? {
        report.finding(format!("design page without a row in {DESIGN_MAP}: {page}"));
    }
    Ok(report)
}
