//! Tests of `atlas feedback push` with a fake `gh` (no network): one issue per unsent note with
//! its labels, the note marked sent with the issue number, no duplicates, the notes kept local
//! when `gh` cannot be used, the project setting that turns it off, and the push at the end of
//! an MCP session.

use std::io::{self, Cursor};
use std::path::Path;

use atlas_core::Environment;
use atlas_mcp::{feedback_of, feedback_text, Feedback, FEEDBACK_FOLDER};

use crate::feedback::{gh_ready, issue_body, push, GhOutput, GhRunner};
use crate::mcp::mcp_serve_with;
use crate::testutil::Scratch;
use crate::{create_from_template, parse_args, Command};

/// A `gh` that answers from memory and records every call.
struct FakeGh {
    missing: bool,
    logged_in: bool,
    permission: &'static str,
    /// Issues already in the repository: (note id in the body, number).
    existing: Vec<(String, u64)>,
    next: u64,
    calls: Vec<Vec<String>>,
}

impl FakeGh {
    fn new() -> Self {
        Self {
            missing: false,
            logged_in: true,
            permission: "WRITE",
            existing: Vec::new(),
            next: 100,
            calls: Vec::new(),
        }
    }

    /// The calls that start with `first second`.
    fn calls_of(&self, first: &str, second: &str) -> Vec<&Vec<String>> {
        self.calls
            .iter()
            .filter(|c| c.first().map(String::as_str) == Some(first))
            .filter(|c| c.get(1).map(String::as_str) == Some(second))
            .collect()
    }
}

fn ok(stdout: &str) -> GhOutput {
    GhOutput {
        ok: true,
        stdout: stdout.to_owned(),
    }
}

/// Sets up a fake `gh` for one case.
type Setup = fn(&mut FakeGh);

/// The value after `option` in `args`.
fn option<'a>(args: &'a [String], option: &str) -> Option<&'a str> {
    let at = args.iter().position(|a| a == option)?;
    args.get(at + 1).map(String::as_str)
}

/// Every value after `option` in `args`.
fn options(args: &[String], option: &str) -> Vec<String> {
    args.windows(2)
        .filter(|w| w[0] == option)
        .map(|w| w[1].clone())
        .collect()
}

impl GhRunner for FakeGh {
    fn gh(&mut self, args: &[&str]) -> io::Result<GhOutput> {
        let owned: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
        self.calls.push(owned.clone());
        if self.missing {
            return Err(io::Error::new(io::ErrorKind::NotFound, "program not found"));
        }
        match args {
            ["auth", "status", ..] => Ok(GhOutput {
                ok: self.logged_in,
                stdout: String::new(),
            }),
            ["repo", "view", ..] => Ok(ok(&format!("{}\n", self.permission))),
            ["label", "create", ..] => Ok(ok("")),
            ["issue", "list", ..] => {
                let search = option(&owned, "--search").unwrap_or_default();
                let found: Vec<String> = self
                    .existing
                    .iter()
                    .filter(|(id, _)| search.contains(id.as_str()))
                    .map(|(_, n)| n.to_string())
                    .collect();
                Ok(ok(&found.join("\n")))
            }
            ["issue", "create", ..] => {
                let n = self.next;
                self.next += 1;
                let repo = option(&owned, "--repo").unwrap_or_default();
                Ok(ok(&format!("https://github.com/{repo}/issues/{n}\n")))
            }
            _ => Ok(GhOutput::default()),
        }
    }
}

fn note(id: &str, kind: &str, title: &str, sent: bool) -> Feedback {
    Feedback {
        id: id.to_owned(),
        time: "2026-11-30T09:00:00Z".to_owned(),
        actor: "agent:mcp-claude".to_owned(),
        kind: kind.to_owned(),
        title: title.to_owned(),
        body: format!("Body of {title}.\n\n- step one"),
        sent,
        issue: sent.then_some(7),
    }
}

/// A new data project with `notes` under `.atlas/feedback/` and `settings` as its settings body.
fn project(notes: &[Feedback], settings: Option<&str>) -> Scratch {
    let dir = Scratch::new();
    create_from_template(dir.path(), "data", None, None).unwrap();
    for n in notes {
        dir.write(
            &format!("{FEEDBACK_FOLDER}/{}.atl", n.id),
            &feedback_text(n).unwrap(),
        );
    }
    if let Some(body) = settings {
        dir.write("settings.atl", &format!("//! atlas settings 1\n{body}\n"));
    }
    dir
}

fn read_note(dir: &Scratch, id: &str) -> Feedback {
    let rel = format!("{FEEDBACK_FOLDER}/{id}.atl");
    feedback_of(&rel, &dir.read(&rel)).unwrap()
}

fn three_notes() -> Vec<Feedback> {
    vec![
        note("f-000000000000000a", "bug", "Crash on save", false),
        note("f-000000000000000b", "idea", "List prefabs", false),
        note("f-000000000000000c", "praise", "Fast check", true),
    ]
}

#[test]
fn push_creates_one_issue_per_unsent_note_with_labels() {
    let dir = project(&three_notes(), None);
    let mut gh = FakeGh::new();
    let outcome = push(dir.path(), &mut gh);
    assert_eq!(outcome.code, 0, "{outcome:?}");
    let created = gh.calls_of("issue", "create");
    assert_eq!(
        created.len(),
        2,
        "one issue per unsent note: {:?}",
        gh.calls
    );
    let titles: Vec<&str> = created
        .iter()
        .filter_map(|c| option(c, "--title"))
        .collect();
    assert_eq!(titles, ["Crash on save", "List prefabs"]);
    for (call, kind) in created.iter().zip(["bug", "idea"]) {
        assert_eq!(option(call, "--repo"), Some("Ansino224/Atlas-Engine"));
        assert_eq!(
            options(call, "--label"),
            ["agent-feedback".to_owned(), format!("feedback-{kind}")]
        );
    }
    let labels: Vec<String> = gh
        .calls_of("label", "create")
        .iter()
        .map(|c| c[2].clone())
        .collect();
    assert_eq!(labels, ["agent-feedback", "feedback-bug", "feedback-idea"]);
    for call in gh.calls_of("label", "create") {
        assert_eq!(option(call, "--repo"), Some("Ansino224/Atlas-Engine"));
        assert!(call.contains(&"--force".to_owned()), "{call:?}");
    }
    let shown = outcome.stdout.join("\n");
    assert!(shown.contains("#100") && shown.contains("#101"), "{shown}");
}

#[test]
fn push_marks_notes_sent_with_the_issue_number() {
    let dir = project(&three_notes(), None);
    let mut gh = FakeGh::new();
    let _ = push(dir.path(), &mut gh);
    let a = read_note(&dir, "f-000000000000000a");
    assert!(a.sent);
    assert_eq!(a.issue, Some(100));
    let b = read_note(&dir, "f-000000000000000b");
    assert!(b.sent);
    assert_eq!(b.issue, Some(101));
    assert_eq!(
        b.body, "Body of List prefabs.\n\n- step one",
        "the note is kept"
    );
    assert_eq!(read_note(&dir, "f-000000000000000c").issue, Some(7));

    // Nothing is left to send: the next push calls no `gh` at all.
    let mut again = FakeGh::new();
    let outcome = push(dir.path(), &mut again);
    assert_eq!(outcome.code, 0);
    assert!(again.calls.is_empty(), "{:?}", again.calls);
    assert_eq!(
        outcome.stdout.len() + outcome.stderr.len(),
        1,
        "{outcome:?}"
    );
}

#[test]
fn push_finds_an_existing_issue_by_id_and_does_not_duplicate() {
    let dir = project(&three_notes(), None);
    let mut gh = FakeGh::new();
    gh.existing.push(("f-000000000000000a".to_owned(), 9));
    let outcome = push(dir.path(), &mut gh);
    assert_eq!(outcome.code, 0, "{outcome:?}");
    let searches = gh.calls_of("issue", "list");
    assert_eq!(searches.len(), 2, "each unsent note is searched first");
    for call in &searches {
        assert_eq!(option(call, "--repo"), Some("Ansino224/Atlas-Engine"));
        assert_eq!(option(call, "--state"), Some("all"));
    }
    let created = gh.calls_of("issue", "create");
    assert_eq!(created.len(), 1, "the found note is not created again");
    assert_eq!(option(created[0], "--title"), Some("List prefabs"));
    let a = read_note(&dir, "f-000000000000000a");
    assert!(a.sent);
    assert_eq!(a.issue, Some(9));
    assert_eq!(read_note(&dir, "f-000000000000000b").issue, Some(100));
}

#[test]
fn push_without_gh_keeps_notes_local_with_one_line() {
    let cases: [(&str, Setup); 3] = [
        ("not installed", |g| g.missing = true),
        ("gh auth login", |g| g.logged_in = false),
        ("cannot write", |g| g.permission = "READ"),
    ];
    for (reason, setup) in cases {
        let notes = three_notes();
        let dir = project(&notes, None);
        let before = dir.snapshot();
        let mut gh = FakeGh::new();
        setup(&mut gh);
        let outcome = push(dir.path(), &mut gh);
        assert_eq!(outcome.code, 0, "{reason}: {outcome:?}");
        let lines: Vec<&String> = outcome.stdout.iter().chain(&outcome.stderr).collect();
        assert_eq!(lines.len(), 1, "{reason}: {lines:?}");
        assert!(lines[0].starts_with("warning: ATL-CLI-0005"), "{lines:?}");
        assert!(lines[0].contains(reason), "{reason}: {lines:?}");
        assert!(gh.calls_of("issue", "create").is_empty());
        assert!(gh.calls_of("label", "create").is_empty());
        assert_eq!(dir.snapshot(), before, "{reason}: the project is unchanged");
        for n in &notes {
            assert_eq!(
                read_note(&dir, &n.id),
                *n,
                "{reason}: the note is unchanged"
            );
        }
    }
}

#[test]
fn gh_ready_names_why_it_cannot_send() {
    let mut gh = FakeGh::new();
    assert!(gh_ready("o/r", &mut gh).is_ok());
    assert_eq!(gh.calls[0], ["auth", "status"]);
    assert_eq!(
        gh.calls[1],
        [
            "repo",
            "view",
            "o/r",
            "--json",
            "viewerPermission",
            "--jq",
            ".viewerPermission"
        ]
    );
    for permission in ["ADMIN", "MAINTAIN", "WRITE"] {
        let mut gh = FakeGh::new();
        gh.permission = permission;
        assert!(gh_ready("o/r", &mut gh).is_ok(), "{permission}");
    }
    for permission in ["READ", "TRIAGE", "", "write"] {
        let mut gh = FakeGh::new();
        gh.permission = permission;
        let error = gh_ready("o/r", &mut gh).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-CLI-0005", "{permission}");
        assert!(error.to_string().contains("o/r"), "{error}");
    }
}

#[test]
fn upload_off_in_settings_sends_nothing() {
    let notes = three_notes();
    let dir = project(&notes, Some("{ feedback: { upload: false } }"));
    let before = dir.snapshot();
    let mut gh = FakeGh::new();
    let outcome = push(dir.path(), &mut gh);
    assert_eq!(outcome.code, 0, "{outcome:?}");
    assert!(gh.calls.is_empty(), "no gh call at all: {:?}", gh.calls);
    assert_eq!(
        outcome.stdout.len() + outcome.stderr.len(),
        1,
        "{outcome:?}"
    );
    assert!(outcome.stdout[0].contains("feedback.upload"), "{outcome:?}");
    assert_eq!(dir.snapshot(), before);
    for n in &notes {
        assert_eq!(read_note(&dir, &n.id), *n);
    }
}

#[test]
fn push_uses_the_repository_of_the_settings_and_refuses_a_bad_one() {
    let dir = project(
        &three_notes(),
        Some("{ feedback: { repository: \"studio-x/engine-fork\" } }"),
    );
    let mut gh = FakeGh::new();
    let outcome = push(dir.path(), &mut gh);
    assert_eq!(outcome.code, 0, "{outcome:?}");
    for call in gh.calls.iter().skip(1) {
        assert!(
            call.contains(&"studio-x/engine-fork".to_owned()),
            "{call:?}"
        );
    }

    let dir = project(
        &three_notes(),
        Some("{ feedback: { repository: \"--web\" } }"),
    );
    let mut gh = FakeGh::new();
    let outcome = push(dir.path(), &mut gh);
    assert_eq!(outcome.code, 2, "{outcome:?}");
    assert!(
        outcome.stderr[0].contains("ATL-PROJECT-0030"),
        "{outcome:?}"
    );
    assert!(gh.calls.is_empty());
}

#[test]
fn the_issue_body_has_no_project_files() {
    let notes = three_notes();
    let dir = project(&notes, None);
    dir.write("scenes/secret.atl", "SECRET-SCENE-TEXT");
    dir.write("scripts/secret.as", "SECRET-SCRIPT-TEXT");
    let mut gh = FakeGh::new();
    let _ = push(dir.path(), &mut gh);
    let created = gh.calls_of("issue", "create");
    assert_eq!(created.len(), 2);
    let project_path = dir.path().display().to_string();
    for (call, n) in created.iter().zip(&notes) {
        let body = option(call, "--body").unwrap();
        assert_eq!(body, issue_body(n));
        let named: Vec<&String> = call.iter().filter(|a| a.starts_with("--")).collect();
        assert_eq!(
            named,
            ["--repo", "--title", "--body", "--label", "--label"],
            "no file, attachment or editor option: {call:?}"
        );
        for word in &**call {
            assert!(!word.contains("SECRET"), "{word}");
            assert!(!word.contains(&project_path), "{word}");
            assert!(!word.contains("settings.atl"), "{word}");
        }
    }
    let body = issue_body(&notes[0]);
    assert!(
        body.starts_with("Body of Crash on save.\n\n- step one\n"),
        "{body}"
    );
    assert!(body.contains("bug"), "{body}");
    assert!(body.contains("agent:mcp-claude"), "{body}");
    assert!(body.contains("2026-11-30T09:00:00Z"), "{body}");
    assert!(
        body.ends_with("<!-- atlas-feedback-id: f-000000000000000a -->\n"),
        "{body}"
    );
}

#[test]
fn feedback_push_parses_with_an_optional_folder() {
    let args = |items: &[&str]| -> Vec<String> { items.iter().map(|s| (*s).to_owned()).collect() };
    assert_eq!(
        parse_args(&args(&["feedback", "push"])).unwrap(),
        Command::FeedbackPush { folder: ".".into() }
    );
    assert_eq!(
        parse_args(&args(&["feedback", "push", "game"])).unwrap(),
        Command::FeedbackPush {
            folder: "game".into()
        }
    );
    for bad in [
        &["feedback"][..],
        &["feedback", "pull"],
        &["feedback", "push", "--all"],
        &["feedback", "push", "a", "b"],
    ] {
        let error = parse_args(&args(bad)).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-CLI-0001", "{bad:?}");
    }
}

/// Serves an MCP session on the project in `dir` with only the handshake, with `gh`; the system
/// temporary folder is one that does not hold `dir`.
fn session(dir: &Path, gh: &mut FakeGh) -> crate::Outcome {
    session_in(dir, gh, &dir.join("not-the-temp-folder"))
}

/// [`session`] with `temp` as the system temporary folder.
fn session_in(dir: &Path, gh: &mut FakeGh, temp: &Path) -> crate::Outcome {
    let input = concat!(
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"test","version":"1"}}}"#,
        "\n"
    );
    let args: Vec<String> = ["mcp", "serve", "--project", "."]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
    let mut written: Vec<u8> = Vec::new();
    mcp_serve_with(
        &args,
        dir,
        Environment::default(),
        Cursor::new(input.as_bytes().to_vec()),
        &mut written,
        gh,
        temp,
    )
}

/// MF-1 (owner decision 2026-12-04): a project under the engine repository's `samples/` folder
/// publishes nothing at the end of a session, even with upload on.
#[test]
fn a_sample_session_pushes_nothing() {
    let repo = Scratch::new();
    repo.write("Cargo.toml", "[workspace]\n");
    repo.write("crates/README.md", "crates\n");
    let sample = repo.path().join("samples/demo");
    create_from_template(&sample, "data", None, None).unwrap();
    let rel = format!("samples/demo/{FEEDBACK_FOLDER}/f-000000000000000a.atl");
    repo.write(
        &rel,
        &feedback_text(&note("f-000000000000000a", "bug", "Crash", false)).unwrap(),
    );
    let mut gh = FakeGh::new();
    let outcome = session_in(&sample, &mut gh, &repo.path().join("elsewhere"));
    assert_eq!(outcome.code, 0, "{outcome:?}");
    assert!(gh.calls.is_empty(), "no gh call at all: {:?}", gh.calls);
    assert!(outcome.stderr.is_empty(), "{outcome:?}");
    assert!(!feedback_of(&rel, &repo.read(&rel)).unwrap().sent);
}

/// MF-1: a project in the system temporary folder (a scratch copy) publishes nothing.
#[test]
fn a_temp_copy_session_pushes_nothing() {
    let dir = project(&three_notes(), None);
    let temp = dir.path().parent().unwrap().to_path_buf();
    let mut gh = FakeGh::new();
    let outcome = session_in(dir.path(), &mut gh, &temp);
    assert_eq!(outcome.code, 0, "{outcome:?}");
    assert!(gh.calls.is_empty(), "no gh call at all: {:?}", gh.calls);
    assert!(outcome.stderr.is_empty(), "{outcome:?}");
    assert!(!read_note(&dir, "f-000000000000000a").sent);
}

/// MF-1: upload stays on by default for a real project (decision of 2026-11-29), and a folder
/// named `samples` outside the engine repository is a real project.
#[test]
fn a_real_project_still_pushes_by_default() {
    let dir = project(&three_notes(), None);
    let mut gh = FakeGh::new();
    let outcome = session(dir.path(), &mut gh);
    assert_eq!(outcome.code, 0, "{outcome:?}");
    assert_eq!(gh.calls_of("issue", "create").len(), 2);

    let mine = Scratch::new();
    let game = mine.path().join("samples/game");
    create_from_template(&game, "data", None, None).unwrap();
    let rel = format!("samples/game/{FEEDBACK_FOLDER}/f-000000000000000a.atl");
    mine.write(
        &rel,
        &feedback_text(&note("f-000000000000000a", "bug", "Crash", false)).unwrap(),
    );
    let mut gh = FakeGh::new();
    let outcome = session_in(&game, &mut gh, &mine.path().join("elsewhere"));
    assert_eq!(outcome.code, 0, "{outcome:?}");
    assert_eq!(gh.calls_of("issue", "create").len(), 1, "{:?}", gh.calls);
}

#[test]
fn mcp_session_end_pushes_when_on() {
    let dir = project(&three_notes(), None);
    let mut gh = FakeGh::new();
    let outcome = session(dir.path(), &mut gh);
    assert_eq!(outcome.code, 0, "{outcome:?}");
    assert_eq!(gh.calls_of("issue", "create").len(), 2);
    assert_eq!(read_note(&dir, "f-000000000000000a").issue, Some(100));
    assert!(
        outcome.stdout.is_empty(),
        "standard output is the protocol's"
    );

    // Off: the session ends without a gh call.
    let dir = project(&three_notes(), Some("{ feedback: { upload: false } }"));
    let mut gh = FakeGh::new();
    let outcome = session(dir.path(), &mut gh);
    assert_eq!(outcome.code, 0, "{outcome:?}");
    assert!(gh.calls.is_empty(), "{:?}", gh.calls);

    // Best effort: without gh the session still ends well, with one warning line.
    let dir = project(&three_notes(), None);
    let mut gh = FakeGh::new();
    gh.missing = true;
    let outcome = session(dir.path(), &mut gh);
    assert_eq!(outcome.code, 0, "{outcome:?}");
    assert_eq!(outcome.stderr.len(), 1, "{outcome:?}");
    assert!(outcome.stderr[0].contains("ATL-CLI-0005"), "{outcome:?}");
}
