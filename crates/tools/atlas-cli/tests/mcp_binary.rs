//! The standalone `atlas-mcp` binary is the same entry as `atlas mcp serve` (L-mcp-10): it serves
//! the same tools and commands, over real pipes, and refuses the same command lines.
#![expect(
    clippy::expect_used,
    clippy::panic,
    reason = "a test may panic with a message"
)]

use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use atlas_core::Environment;
use atlas_mcp::{parse, Json};

/// A folder of its own, removed at the end of the test.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("atlas-mcp-bin-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("make the folder");
        Self(dir)
    }

    fn text(&self) -> &str {
        self.0.to_str().expect("utf-8 path")
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn run(args: &[&str], input: &str) -> (std::process::ExitStatus, String, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_atlas-mcp"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start the server");
    let mut stdin = child.stdin.take().expect("stdin");
    let bytes = input.as_bytes().to_vec();
    let writer = std::thread::spawn(move || {
        // The server may exit before it reads everything (bad arguments): ignore a closed pipe.
        let _ = stdin.write_all(&bytes);
    });
    let out = child.wait_with_output().expect("wait for the server");
    writer.join().expect("writer thread");
    (
        out.status,
        String::from_utf8(out.stdout).expect("utf-8 output"),
        String::from_utf8(out.stderr).expect("utf-8 errors"),
    )
}

/// `atlas mcp <args>` in this process, over in-memory pipes.
fn in_process(args: &[&str], cwd: &Path, input: &str) -> String {
    let mut words = vec!["mcp".to_owned()];
    words.extend(args.iter().map(|a| (*a).to_owned()));
    let mut written: Vec<u8> = Vec::new();
    let outcome = atlas_cli::mcp_serve(
        &words,
        cwd,
        &Environment::default(),
        Cursor::new(input.as_bytes().to_vec()),
        &mut written,
    );
    assert_eq!(outcome.code, 0, "{:?}", outcome.stderr);
    String::from_utf8(written).expect("utf-8 output")
}

const SESSION: &str = concat!(
    r#"{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-06-18","clientInfo":{"name":"same","version":"1"}}}"#,
    "\n",
    r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#,
    "\n",
    r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"cmd.find","arguments":{"query":"","detail":"names","limit":100}}}"#,
    "\n",
);

fn replies(out: &str) -> Vec<Json> {
    out.lines()
        .map(|l| parse(l).expect("each line is JSON"))
        .collect()
}

#[test]
fn atlas_mcp_binary_lists_the_same_tools_as_atlas_mcp_serve() {
    let dir = Folder::new("same");
    atlas_project::create_project(&dir.0).expect("create the project");
    let args = ["serve", "--project", dir.text()];
    let (status, out, err) = run(&args, SESSION);
    assert!(status.success(), "{err}");
    let binary = replies(&out);
    let library = replies(&in_process(&args, &dir.0, SESSION));
    assert_eq!(binary.len(), 3);
    assert_eq!(binary, library);
    // The project commands of atlas-cli are served by both.
    let names = parse_names(&binary[2]);
    for id in [
        "project.create",
        "project.check",
        "project.build",
        "feedback.write",
    ] {
        assert!(names.iter().any(|n| n == id), "{id} missing from {names:?}");
    }
}

fn parse_names(reply: &Json) -> Vec<String> {
    let Some(Json::Array(content)) = reply.get("result").and_then(|r| r.get("content")) else {
        panic!("no content in {reply:?}");
    };
    let Some(Json::Str(text)) = content.first().and_then(|c| c.get("text")) else {
        panic!("no text in {reply:?}");
    };
    let Some(Json::Array(hits)) = parse(text).expect("JSON text").get("commands").cloned() else {
        panic!("no commands in {text}");
    };
    hits.iter()
        .filter_map(|h| match h.get("id") {
            Some(Json::Str(id)) => Some(id.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn the_binary_serves_documentation_and_survives_hostile_lines() {
    let dir = Folder::new("docs");
    std::fs::create_dir_all(dir.0.join("modules")).expect("mkdir");
    std::fs::write(
        dir.0.join("modules/atlas-x.md"),
        "# `atlas-x`\n\nThe x crate.\n",
    )
    .expect("write");
    let big = format!(r#"{{"x":"{}"}}"#, "a".repeat(1_100_000));
    let input = format!(
        "{}\n{}\n{}\n{}\n{}\n",
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#,
        "{broken",
        big,
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"docs.read","arguments":{"path":"modules/atlas-x.md","end_line":1}}}"#,
        r#"{"jsonrpc":"2.0","id":9,"method":"ping"}"#,
    );
    let (status, out, err) = run(&["serve", "--docs", dir.text()], &input);
    assert!(status.success(), "{err}");
    let replies = replies(&out);
    assert_eq!(replies.len(), 5);
    let code = |r: &Json| r.get("error").and_then(|e| e.get("code")).cloned();
    assert_eq!(code(&replies[1]), Some(Json::Int(-32700)));
    assert_eq!(code(&replies[2]), Some(Json::Int(-32600)));
    assert!(format!("{:?}", replies[3]).contains("atlas-x"));
    assert_eq!(replies[4].get("id"), Some(&Json::Int(9)));
}

#[test]
fn bad_command_lines_and_folders_are_refused_like_atlas_mcp_serve() {
    for args in [
        &[][..],
        &["serve"],
        &["serve", "--docs"],
        &["serve", "--folder", "x"],
        &["other", "--docs", "x"],
        &["serve", "--project", "p", "--allow", "root"],
    ] {
        let (status, out, err) = run(args, "");
        assert_eq!(status.code(), Some(2), "{args:?}");
        assert!(out.is_empty());
        assert!(err.contains("ATL-CLI-0001"), "{args:?}: {err}");
    }
    let empty = Folder::new("empty");
    let (status, out, err) = run(&["serve", "--project", empty.text()], "");
    assert_eq!(status.code(), Some(2));
    assert!(out.is_empty());
    assert!(err.contains("ATL-MCP-0008"), "{err}");
}
