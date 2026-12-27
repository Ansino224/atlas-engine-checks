//! `atlas feedback push`: sends the agents' unsent notes of `.atlas/feedback/` (written by
//! `feedback.write`, atlas-mcp) as GitHub issues, through the person's own `gh` session, then
//! marks each note sent with its issue number (L-mcp-12, owner decisions of 2026-11-29).
//!
//! - **On by default.** A project turns it off with `feedback.upload = false` and points it at
//!   another repository with `feedback.repository` (atlas-project, `ProjectFeedback`).
//! - **No token.** Every call is a `gh` subprocess through one [`GhRunner`]; when `gh` is
//!   missing, not logged in or the account cannot write to the repository, the notes stay local
//!   and one coded warning line (`ATL-CLI-0005`) says why; the exit code stays 0.
//! - **Never twice.** The issue body ends with a hidden marker naming the note id; before it
//!   creates an issue, the push searches the repository's issues for that marker and, when one
//!   is there, marks the note sent with its number.
//! - **Only the note.** An issue holds the note's title and body (redacted by `feedback.write`),
//!   its kind, actor and time; no project file is read or attached.
//!
//! The end of an `atlas mcp serve` session calls the same push (best effort, never failing the
//! session), except on a sample of the engine repository or a copy under the system temporary
//! folder, which publish nothing (owner decision 2026-12-04).

use std::io;
use std::path::Path;
use std::process::Stdio;

use atlas_core::{err, AtlasError, Result};
use atlas_mcp::{feedback_of, feedback_text, Feedback, FEEDBACK_FOLDER};
use atlas_project::errors::{NO_MANIFEST, PROJECT_IO};
use atlas_project::{
    feedback_settings, in_engine_folder, is_scratch_folder, Manifest, MANIFEST_FILE,
};

use crate::cli::{refused, Outcome};
use crate::errors::FEEDBACK_KEPT_LOCAL;

/// The label every uploaded note gets.
const LABEL: &str = "agent-feedback"; // fixed: the label the lead reads at each queue review
/// The kinds of note, the colour of their label and its description.
const KINDS: [(&str, &str, &str); 4] = [
    ("bug", "d73a4a", "Agent feedback: a bug"),
    ("idea", "a2eeef", "Agent feedback: an idea"),
    ("missing", "fbca04", "Agent feedback: something missing"),
    ("praise", "0e8a16", "Agent feedback: praise"),
]; // fixed: the kinds of feedback.write and their labels
/// The start of the hidden line that names the note in an issue body.
const MARKER: &str = "<!-- atlas-feedback-id: "; // fixed: the search key that prevents duplicates
/// The permissions of `gh repo view` that may create issues and labels.
const WRITERS: [&str; 3] = ["ADMIN", "MAINTAIN", "WRITE"]; // fixed: GitHub's viewerPermission values with write access
/// The prefix of every line the command prints.
const PREFIX: &str = "atlas feedback push:"; // fixed: the shape of the command's report lines

/// What one `gh` call gave.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GhOutput {
    /// The process ended with exit code 0.
    pub ok: bool,
    /// Its standard output.
    pub stdout: String,
}

/// Runs the GitHub CLI; the tests give a fake one, so they need no network.
pub trait GhRunner {
    /// Runs `gh` with `args` and waits for it.
    ///
    /// # Errors
    /// The error of starting the process (`NotFound` when `gh` is not installed).
    fn gh(&mut self, args: &[&str]) -> io::Result<GhOutput>;
}

/// The person's own `gh`, as a subprocess: no prompt, no update notice, no standard input.
#[derive(Clone, Copy, Debug, Default)]
pub struct ProcessGh;

impl GhRunner for ProcessGh {
    fn gh(&mut self, args: &[&str]) -> io::Result<GhOutput> {
        let out = std::process::Command::new("gh")
            .args(args)
            .env("GH_PROMPT_DISABLED", "1")
            .env("GH_NO_UPDATE_NOTIFIER", "1")
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()?;
        Ok(GhOutput {
            ok: out.status.success(),
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        })
    }
}

fn kept(reason: impl Into<String>) -> AtlasError {
    err!(FEEDBACK_KEPT_LOCAL, reason = reason.into())
}

/// The issue body of `note`: its body, a line with its kind, actor and time, and the hidden
/// marker with its id. Nothing else of the project.
#[must_use]
pub fn issue_body(note: &Feedback) -> String {
    format!(
        "{}\n\n---\nKind: {}. Actor: {}. Written: {} (UTC).\n\n{MARKER}{} -->\n",
        note.body.trim_end(),
        note.kind,
        note.actor,
        note.time,
        note.id
    )
}

/// Checks that `gh` can create issues in `repository`: it starts, it is logged in, and the
/// account can write to the repository.
///
/// # Errors
/// `ATL-CLI-0005` (a warning) naming why the notes stay local.
pub fn gh_ready(repository: &str, gh: &mut dyn GhRunner) -> Result<()> {
    match gh.gh(&["auth", "status"]) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return Err(kept("the GitHub CLI `gh` is not installed"));
        }
        Err(_) => return Err(kept("the GitHub CLI `gh` could not start")),
        Ok(out) if !out.ok => {
            return Err(kept("`gh` is not logged in (run `gh auth login`)"));
        }
        Ok(_) => {}
    }
    let view = gh
        .gh(&[
            "repo",
            "view",
            repository,
            "--json",
            "viewerPermission",
            "--jq",
            ".viewerPermission",
        ])
        .map_err(|_| kept("the GitHub CLI `gh` could not start"))?;
    if view.ok && WRITERS.contains(&view.stdout.trim()) {
        Ok(())
    } else {
        Err(kept(format!(
            "the `gh` account cannot write to {repository}"
        )))
    }
}

/// The number at the end of the first line of `text` that holds one (`12`, or an issue address
/// `https://github.com/o/r/issues/12`).
fn number_in(text: &str) -> Option<u64> {
    text.lines()
        .filter_map(|line| line.trim().rsplit('/').next())
        .find_map(|word| word.parse().ok())
}

/// Whether `note` can be sent: an id of `f-` and 16 hexadecimal digits (it goes into a search)
/// and a known kind (it names a label).
fn sendable(note: &Feedback) -> bool {
    let hex = note.id.strip_prefix("f-").unwrap_or_default();
    hex.len() == 16
        && hex.bytes().all(|b| b.is_ascii_hexdigit())
        && KINDS.iter().any(|(kind, ..)| *kind == note.kind)
}

/// The unsent notes of the project in `dir`, by file name, with their paths; a note that
/// cannot be read or sent is a warning line in `warnings`.
fn unsent_notes(
    dir: &Path,
    warnings: &mut Vec<String>,
) -> Result<Vec<(std::path::PathBuf, Feedback)>> {
    let folder = dir.join(FEEDBACK_FOLDER);
    let entries = match std::fs::read_dir(&folder) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => {
            return Err(err!(
                PROJECT_IO,
                action = "read",
                path = folder.display(),
                reason = e
            ))
        }
    };
    let mut paths: Vec<_> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "atl"))
        .collect();
    paths.sort();
    let mut notes = Vec::new();
    for path in paths {
        let file = format!(
            "{FEEDBACK_FOLDER}/{}",
            path.file_name().unwrap_or_default().to_string_lossy()
        );
        let note = std::fs::read_to_string(&path)
            .map_err(|e| err!(PROJECT_IO, action = "read", path = file, reason = e))
            .and_then(|text| feedback_of(&file, &text));
        match note {
            Ok(note) if note.sent => {}
            Ok(note) if sendable(&note) => notes.push((path, note)),
            Ok(_) => warnings.push(format!(
                "warning: {PREFIX} {file} has an unknown id or kind and stays local"
            )),
            Err(error) => warnings.push(format!("warning: {error}")),
        }
    }
    Ok(notes)
}

/// The manifest of the project in `dir`.
fn manifest(dir: &Path) -> Result<Manifest> {
    let path = dir.join(MANIFEST_FILE);
    match std::fs::read_to_string(&path) {
        Ok(text) => Manifest::parse(MANIFEST_FILE, &text),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            Err(err!(NO_MANIFEST, path = path.display()))
        }
        Err(e) => Err(err!(
            PROJECT_IO,
            action = "read",
            path = path.display(),
            reason = e
        )),
    }
}

/// Creates the labels `notes` need (`--force` updates one that exists).
fn ensure_labels(
    repository: &str,
    notes: &[(std::path::PathBuf, Feedback)],
    gh: &mut dyn GhRunner,
) -> io::Result<()> {
    let mut labels = vec![(
        LABEL.to_owned(),
        "5319e7",
        "Feedback an agent wrote with feedback.write",
    )];
    for (kind, colour, description) in KINDS {
        if notes.iter().any(|(_, n)| n.kind == kind) {
            labels.push((format!("feedback-{kind}"), colour, description));
        }
    }
    for (name, colour, description) in &labels {
        gh.gh(&[
            "label",
            "create",
            name,
            "--repo",
            repository,
            "--color",
            colour,
            "--description",
            description,
            "--force",
        ])?;
    }
    Ok(())
}

/// The issue of `note` in `repository`: an existing one with its marker, or a new one.
fn issue_of(repository: &str, note: &Feedback, gh: &mut dyn GhRunner) -> Result<(u64, bool)> {
    let fail = |what: &str| kept(format!("`gh` could not {what} the issue of {}", note.id));
    let search = format!("\"{}\" in:body", note.id);
    let filter = format!(
        ".[] | select(.body | contains(\"{MARKER}{} -->\")) | .number",
        note.id
    );
    let found = gh
        .gh(&[
            "issue",
            "list",
            "--repo",
            repository,
            "--state",
            "all",
            "--search",
            &search,
            "--json",
            "number,body",
            "--jq",
            &filter,
        ])
        .map_err(|_| fail("search for"))?;
    if !found.ok {
        return Err(fail("search for"));
    }
    if let Some(number) = number_in(&found.stdout) {
        return Ok((number, false));
    }
    let label = format!("feedback-{}", note.kind);
    let body = issue_body(note);
    let created = gh
        .gh(&[
            "issue",
            "create",
            "--repo",
            repository,
            "--title",
            &note.title,
            "--body",
            &body,
            "--label",
            LABEL,
            "--label",
            &label,
        ])
        .map_err(|_| fail("create"))?;
    match number_in(&created.stdout) {
        Some(number) if created.ok => Ok((number, true)),
        _ => Err(fail("create")),
    }
}

fn lines(code: u8, stdout: Vec<String>, stderr: Vec<String>) -> Outcome {
    Outcome {
        code,
        stdout,
        stderr,
    }
}

/// `atlas feedback push` on the project in `dir`: sends every unsent note as an issue and marks
/// it sent. Exit code 0 when everything was sent, there was nothing to send, the upload is off,
/// or `gh` cannot be used (one warning line); 1 when an issue or a note could not be written; 2
/// when the project or its settings cannot be read.
pub fn push(dir: &Path, gh: &mut dyn GhRunner) -> Outcome {
    push_with(dir, gh, false)
}

/// The push at the end of an MCP session: [`push`] without the lines that say nothing was done.
/// A project that is not a person's own sends nothing ([`is_throwaway`], owner decision
/// 2026-12-04): its notes stay in `.atlas/feedback/` for `atlas feedback push`.
pub(crate) fn push_at_session_end(dir: &Path, gh: &mut dyn GhRunner, temp: &Path) -> Vec<String> {
    if is_throwaway(dir, temp) {
        return Vec::new();
    }
    let outcome = push_with(dir, gh, true);
    outcome.stdout.into_iter().chain(outcome.stderr).collect()
}

/// Whether the project in `dir` is a copy no person owns: a scratch copy (the shared rule
/// [`is_scratch_folder`]: under the system temporary folder `temp` or an engine repository's
/// `target/`) or a sample of the engine repository (its `samples/` folder).
fn is_throwaway(dir: &Path, temp: &Path) -> bool {
    is_scratch_folder(dir, Some(temp)) || in_engine_folder(dir, "samples")
}

fn push_with(dir: &Path, gh: &mut dyn GhRunner, quiet: bool) -> Outcome {
    let settings = match manifest(dir).and_then(|m| feedback_settings(dir, &m)) {
        Ok(settings) => settings,
        Err(error) => return refused(&error),
    };
    if !settings.upload {
        let off = format!("{PREFIX} upload is off for this project (feedback.upload = false)");
        return lines(0, if quiet { Vec::new() } else { vec![off] }, Vec::new());
    }
    let mut warnings = Vec::new();
    let notes = match unsent_notes(dir, &mut warnings) {
        Ok(notes) => notes,
        Err(error) => return refused(&error),
    };
    if notes.is_empty() {
        let none = format!("{PREFIX} no unsent notes");
        return lines(0, if quiet { Vec::new() } else { vec![none] }, warnings);
    }
    let repository = settings.repository.as_str();
    if let Err(error) = gh_ready(repository, gh) {
        warnings.push(format!("warning: {error}"));
        return lines(0, Vec::new(), warnings);
    }
    if ensure_labels(repository, &notes, gh).is_err() {
        warnings.push(format!(
            "warning: {}",
            kept("the GitHub CLI `gh` could not start")
        ));
        return lines(0, Vec::new(), warnings);
    }
    let mut stdout = Vec::new();
    for (path, note) in notes {
        let (number, created) = match issue_of(repository, &note, gh) {
            Ok(found) => found,
            Err(error) => {
                warnings.push(format!("warning: {error}"));
                return lines(1, stdout, warnings);
            }
        };
        let sent = Feedback {
            sent: true,
            issue: Some(number),
            ..note
        };
        let written = feedback_text(&sent).and_then(|text| {
            std::fs::write(&path, text).map_err(|e| {
                err!(
                    PROJECT_IO,
                    action = "write",
                    path = path.display(),
                    reason = e
                )
            })
        });
        if let Err(error) = written {
            warnings.push(format!("error: {error}"));
            return lines(1, stdout, warnings);
        }
        let verb = if created { "sent as" } else { "was already" };
        stdout.push(format!(
            "{PREFIX} {} {verb} issue #{number} of {repository}",
            sent.id
        ));
    }
    lines(0, stdout, warnings)
}
