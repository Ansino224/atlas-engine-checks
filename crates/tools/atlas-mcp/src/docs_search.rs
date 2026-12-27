//! Ranked search over document titles and bodies, and line ranges of one document.
//!
//! Matching is a case-insensitive substring search (ASCII letters fold; other characters must
//! match exactly, which keeps byte offsets stable). Every term of the query must appear in the
//! title, the path or the body. Results are ordered by score, then by path, so the same query
//! on the same folder always gives the same answer.

use atlas_core::{err, Result};

use crate::docs_fs::{DocInfo, DocKind, DocsRoot};
use crate::errors::TOOL_ARGUMENT;

// fixed: safety limit of the read-only docs server, not a project setting
const MAX_TERMS: usize = 8;
// fixed: safety limit of the read-only docs server, not a project setting
const MAX_TERM_LEN: usize = 64;
// fixed: safety limit of the read-only docs server, not a project setting
const SNIPPET_BYTES: usize = 160;
// fixed: safety limit of the read-only docs server, not a project setting
const SNIPPET_LEAD: usize = 60;
// fixed: safety limit of the read-only docs server, not a project setting
const OCCURRENCE_CAP: usize = 10;

/// One search result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    /// Relative path.
    pub path: String,
    /// Path without extension.
    pub id: String,
    /// Title.
    pub title: String,
    /// Kind.
    pub kind: DocKind,
    /// Higher is better.
    pub score: u32,
    /// 1-based line of the snippet.
    pub line: usize,
    /// Text around the match.
    pub snippet: String,
}

fn argument(name: &str, why: &str) -> atlas_core::AtlasError {
    err!(TOOL_ARGUMENT, name = name, why = why)
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn is_whole_word(text: &str, at: usize, len: usize) -> bool {
    let before = text[..at].chars().next_back();
    let after = text[at + len..].chars().next();
    !before.is_some_and(is_word_char) && !after.is_some_and(is_word_char)
}

/// `(occurrences, any of them is a whole word)` of `term` in `text`.
fn occurrences(text: &str, term: &str) -> (usize, bool) {
    let mut count = 0;
    let mut whole = false;
    let mut from = 0;
    while let Some(found) = text[from..].find(term) {
        let at = from + found;
        count += 1;
        whole |= is_whole_word(text, at, term.len());
        from = at + term.len();
    }
    (count, whole)
}

/// The part of `line` around byte `at`, trimmed and cut to about [`SNIPPET_BYTES`] bytes.
#[must_use]
pub fn snippet_around(line: &str, at: usize) -> String {
    let trimmed = line.trim();
    if trimmed.len() <= SNIPPET_BYTES {
        return trimmed.to_owned();
    }
    let mut start = at.saturating_sub(SNIPPET_LEAD).min(line.len());
    while !line.is_char_boundary(start) {
        start -= 1;
    }
    let mut end = (start + SNIPPET_BYTES).min(line.len());
    while !line.is_char_boundary(end) {
        end -= 1;
    }
    let mut out = String::new();
    if start > 0 {
        out.push('…');
    }
    out.push_str(line[start..end].trim());
    if end < line.len() {
        out.push('…');
    }
    out
}

/// Scores one document: `(score, line, snippet)`, or `None` if a term is missing.
/// The terms must already be lower case.
#[must_use]
pub fn score_doc(info: &DocInfo, body: &str, terms: &[String]) -> Option<(u32, usize, String)> {
    let title = info.title.to_ascii_lowercase();
    let path = info.path.to_ascii_lowercase();
    let text = body.to_ascii_lowercase();
    let mut score = 0_u32;
    let mut earliest: Option<usize> = None;
    for term in terms {
        let in_title = occurrences(&title, term);
        let in_path = path.contains(term.as_str());
        let (n, whole) = occurrences(&text, term);
        if in_title.0 == 0 && !in_path && n == 0 {
            return None;
        }
        if in_title.0 > 0 {
            score += 20 + if in_title.1 { 10 } else { 0 };
        }
        if in_path {
            score += 8;
        }
        score += 2 * u32::try_from(n.min(OCCURRENCE_CAP)).unwrap_or(0);
        if whole {
            score += 3;
        }
        if let Some(pos) = text.find(term.as_str()) {
            earliest = Some(earliest.map_or(pos, |e| e.min(pos)));
        }
    }
    let (line, snippet) = match earliest {
        Some(pos) => {
            let line_start = text[..pos].rfind('\n').map_or(0, |i| i + 1);
            let line_end = text[pos..].find('\n').map_or(text.len(), |i| pos + i);
            (
                text[..pos].matches('\n').count() + 1,
                snippet_around(&body[line_start..line_end], pos - line_start),
            )
        }
        None => body
            .lines()
            .enumerate()
            .find(|(_, l)| !l.trim().is_empty())
            .map_or((1, String::new()), |(i, l)| (i + 1, snippet_around(l, 0))),
    };
    Some((score, line, snippet))
}

fn parse_terms(query: &str) -> Result<Vec<String>> {
    let mut terms: Vec<String> = Vec::new();
    for word in query.split_whitespace() {
        let word = word.to_ascii_lowercase();
        if word.len() > MAX_TERM_LEN {
            return Err(argument("query", "a word is longer than 64 bytes"));
        }
        if !terms.contains(&word) {
            terms.push(word);
        }
    }
    if terms.is_empty() {
        return Err(argument("query", "it is empty"));
    }
    if terms.len() > MAX_TERMS {
        return Err(argument("query", "it has more than 8 different words"));
    }
    Ok(terms)
}

/// Searches every document.
///
/// # Errors
/// `ATL-MCP-0007` for an empty or oversized query, `ATL-MCP-0006` if the folder cannot be read.
pub fn search(
    root: &DocsRoot,
    query: &str,
    kind: Option<DocKind>,
    limit: usize,
) -> Result<Vec<Hit>> {
    let terms = parse_terms(query)?;
    let mut hits: Vec<Hit> = Vec::new();
    for (info, body) in root.load()? {
        if kind.is_some_and(|k| k != info.kind) {
            continue;
        }
        if let Some((score, line, snippet)) = score_doc(&info, &body, &terms) {
            hits.push(Hit {
                path: info.path,
                id: info.id,
                title: info.title,
                kind: info.kind,
                score,
                line,
                snippet,
            });
        }
    }
    hits.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.path.cmp(&b.path)));
    hits.truncate(limit);
    Ok(hits)
}

/// A range of lines of one document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Slice {
    /// The text, with its line breaks.
    pub text: String,
    /// First line returned (1-based).
    pub first_line: usize,
    /// Last line returned.
    pub last_line: usize,
    /// Lines in the whole document.
    pub total_lines: usize,
    /// True if the byte cap stopped the read.
    pub truncated: bool,
    /// Where to continue when the read stopped before the requested end.
    pub next_line: Option<usize>,
}

/// Returns lines `start..=end` (1-based; no `end` means the last line), at most `max_bytes`.
///
/// # Errors
/// `ATL-MCP-0007` if `start` is 0 or past the last line, or `end` is before `start`.
pub fn slice_lines(
    body: &str,
    start: usize,
    end: Option<usize>,
    max_bytes: usize,
) -> Result<Slice> {
    let total = body.split_inclusive('\n').count();
    if start == 0 {
        return Err(argument("start_line", "lines are numbered from 1"));
    }
    if start > total.max(1) {
        return Err(argument("start_line", "it is past the last line"));
    }
    let last_wanted = end.map_or(total, |e| e.min(total));
    if end.is_some_and(|e| e < start) {
        return Err(argument("end_line", "it is before start_line"));
    }
    let mut text = String::new();
    let mut last = start - 1;
    let mut truncated = false;
    for (i, line) in body
        .split_inclusive('\n')
        .enumerate()
        .skip(start - 1)
        .take(last_wanted + 1 - start)
    {
        if text.len() + line.len() > max_bytes {
            truncated = true;
            if text.is_empty() {
                let mut cut = max_bytes.min(line.len());
                while !line.is_char_boundary(cut) {
                    cut -= 1;
                }
                text.push_str(&line[..cut]);
                last = i + 1;
            }
            break;
        }
        text.push_str(line);
        last = i + 1;
    }
    let next_line = (last < last_wanted).then_some(last + 1);
    Ok(Slice {
        text,
        first_line: start,
        last_line: last,
        total_lines: total,
        truncated,
        next_line,
    })
}
