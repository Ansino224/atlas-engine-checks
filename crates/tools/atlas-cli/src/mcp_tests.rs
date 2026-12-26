//! Tests of `atlas mcp serve`: the options, the coded refusals and the protocol over in-memory
//! pipes.

use std::io::{self, BufRead, Cursor, Read};
use std::path::{Path, PathBuf};

use atlas_command::Tier;
use atlas_core::Environment;
use atlas_mcp::Json;

use crate::mcp::{grants, mcp_serve, McpTarget};
use crate::testutil::Scratch;
use crate::{execute, parse_args, Command, Outcome};

fn args(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

/// Runs `atlas <command>` with the input lines; returns the outcome and the lines written.
fn serve(command: &[&str], cwd: &Path, input: &[&str]) -> (Outcome, Vec<String>) {
    let mut text = input.join("\n");
    text.push('\n');
    let mut written: Vec<u8> = Vec::new();
    let outcome = mcp_serve(
        &args(command),
        cwd,
        &Environment::default(),
        Cursor::new(text.into_bytes()),
        &mut written,
    );
    let lines = String::from_utf8(written)
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect();
    (outcome, lines)
}

const INITIALIZE: &str = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"test","version":"1"}}}"#;
const INITIALIZED: &str = r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#;
const TOOLS_LIST: &str = r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#;

/// The tool names of a `tools/list` reply.
fn tool_names(reply: &str) -> Vec<String> {
    let json = atlas_mcp::parse(reply).unwrap();
    let Some(Json::Array(tools)) = json.get("result").and_then(|r| r.get("tools")) else {
        return Vec::new();
    };
    tools
        .iter()
        .filter_map(|tool| match tool.get("name") {
            Some(Json::Str(name)) => Some(name.clone()),
            _ => None,
        })
        .collect()
}

/// An input that fails at once, as a closed pipe or a broken terminal does.
struct Broken;

impl Read for Broken {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        Err(io::Error::other("the pipe is broken"))
    }
}

impl BufRead for Broken {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        Err(io::Error::other("the pipe is broken"))
    }

    fn consume(&mut self, _: usize) {}
}

#[test]
fn mcp_serve_exits_one_when_the_pipe_fails() {
    let dir = Scratch::new();
    dir.write("docs/modules/a.md", "# A\n\nText.\n");
    let mut written: Vec<u8> = Vec::new();
    let outcome = mcp_serve(
        &args(&["mcp", "serve", "--docs", "docs"]),
        dir.path(),
        &Environment::default(),
        Broken,
        &mut written,
    );
    assert_eq!(
        outcome.code, 1,
        "a transport failure is exit 1, not a usage error"
    );
    assert!(written.is_empty());
    assert!(
        outcome.stderr[0].contains("the pipe is broken"),
        "{:?}",
        outcome.stderr
    );
}

#[test]
fn mcp_serve_requires_a_project_or_docs_folder_option() {
    let dir = Scratch::new();
    for bad in [
        &["mcp"][..],
        &["mcp", "serve"],
        &["mcp", "serve", "--allow", "run"],
        &["mcp", "serve", "--project", "a", "--docs", "b"],
        &["mcp", "serve", "--project"],
        &["mcp", "stop", "--project", "a"],
    ] {
        let (outcome, lines) = serve(bad, dir.path(), &[]);
        assert_eq!(outcome.code, 2, "{bad:?}");
        assert!(lines.is_empty(), "{bad:?} must not write a protocol line");
        assert!(
            outcome.stderr[0].starts_with("error: ATL-CLI-0001"),
            "{bad:?}: {:?}",
            outcome.stderr
        );
    }
}

#[test]
fn mcp_serve_rejects_a_folder_without_a_manifest_with_the_coded_error() {
    let dir = Scratch::new();
    std::fs::create_dir(dir.path().join("empty")).unwrap();
    for folder in ["empty", "nowhere"] {
        let (outcome, lines) = serve(
            &["mcp", "serve", "--project", folder],
            dir.path(),
            &[INITIALIZE],
        );
        assert_eq!(outcome.code, 2, "{folder}");
        assert!(lines.is_empty(), "{folder}");
        assert_eq!(outcome.stderr.len(), 1, "{folder}");
        assert!(
            outcome.stderr[0].starts_with("error: ATL-MCP-0008"),
            "{folder}: {:?}",
            outcome.stderr
        );
    }
}

#[test]
fn mcp_serve_over_pipes_lists_the_cmd_tools() {
    let dir = Scratch::new();
    assert_eq!(execute(&args(&["new", "game"]), dir.path()).code, 0);
    let (outcome, lines) = serve(
        &["mcp", "serve", "--project", "game"],
        dir.path(),
        &[INITIALIZE, INITIALIZED, TOOLS_LIST],
    );
    assert_eq!(outcome.code, 0, "{:?}", outcome.stderr);
    assert!(
        outcome.stdout.is_empty(),
        "protocol only on standard output"
    );
    assert_eq!(
        lines.len(),
        2,
        "one reply to initialize, one to tools/list: {lines:?}"
    );
    let names = tool_names(&lines[1]);
    // `client.hello` joined the tools with one actor per connection (M4, 2026-11-28).
    assert_eq!(names.len(), 6, "{names:?}");
    for name in [
        "cmd.find",
        "cmd.run",
        "cmd.batch",
        "cmd.undo",
        "cmd.redo",
        "client.hello",
    ] {
        assert!(names.iter().any(|n| n == name), "{name} in {names:?}");
    }
}

#[test]
fn mcp_serve_docs_over_pipes_lists_the_docs_tools() {
    let dir = Scratch::new();
    dir.write("docs/modules/a.md", "# A\n\nText.\n");
    let (outcome, lines) = serve(
        &["mcp", "serve", "--docs", "docs"],
        dir.path(),
        &[INITIALIZE, INITIALIZED, TOOLS_LIST],
    );
    assert_eq!(outcome.code, 0, "{:?}", outcome.stderr);
    assert!(tool_names(&lines[1]).iter().any(|n| n == "docs.list"));
}

#[test]
fn mcp_serve_allow_option_parses_run_and_dangerous_and_rejects_others() {
    let project = |extra: &[&str]| {
        let mut v = vec!["mcp", "serve", "--project", "p"];
        v.extend_from_slice(extra);
        args(&v)
    };
    let parsed = |extra: &[&str]| parse_args(&project(extra)).unwrap();
    let serve_of = |run: bool, dangerous: bool| Command::McpServe {
        target: McpTarget::Project(PathBuf::from("p")),
        run,
        dangerous,
        approve: Vec::new(),
    };
    assert_eq!(parsed(&[]), serve_of(false, false));
    let approved = parsed(&[
        "--allow",
        "dangerous",
        "--approve",
        "demo.wipe,asset.purge_2",
    ]);
    let Command::McpServe { approve, .. } = approved else {
        panic!("not a serve command");
    };
    assert_eq!(approve, ["demo.wipe", "asset.purge_2"]);
    assert_eq!(parsed(&["--allow", "run"]), serve_of(true, false));
    assert_eq!(parsed(&["--allow", "dangerous"]), serve_of(false, true));
    assert_eq!(parsed(&["--allow", "run,dangerous"]), serve_of(true, true));

    let none = grants(false, false);
    assert!(none.allows(Tier::Edit) && !none.allows(Tier::Run) && !none.allows(Tier::Dangerous));
    let run = grants(true, false);
    assert!(run.allows(Tier::Run) && !run.allows(Tier::Dangerous));
    let both = grants(true, true);
    assert!(both.allows(Tier::Run) && both.allows(Tier::Dangerous));

    for bad in [
        &["--allow", "root"][..],
        &["--allow"],
        &["--allow", "run,,dangerous"],
        &["--allow", "run,"],
        &["--allow", "run", "--allow", "run"],
        &["--allow", "--project"],
        &["--allow", "Run"],
        &["--approve", "demo.wipe"],
        &["--allow", "dangerous", "--approve"],
        &["--allow", "dangerous", "--approve", "demo.wipe,"],
        &["--allow", "dangerous", "--approve", "Demo.Wipe"],
        &["--allow", "dangerous", "--approve", "a", "--approve", "b"],
    ] {
        let result = parse_args(&project(bad));
        assert_eq!(
            result.unwrap_err().code().to_string(),
            "ATL-CLI-0001",
            "{bad:?}"
        );
    }
    let docs_with_allow = args(&["mcp", "serve", "--docs", "d", "--allow", "run"]);
    assert_eq!(
        parse_args(&docs_with_allow).unwrap_err().code().to_string(),
        "ATL-CLI-0001"
    );
}

/// A `tools/call` of `cmd.run` with this command and these arguments (JSON text).
fn cmd_run(id: u32, command: &str, arguments: &str) -> String {
    format!(
        r#"{{"jsonrpc":"2.0","id":{id},"method":"tools/call","params":{{"name":"cmd.run","arguments":{{"command":"{command}","args":{arguments}}}}}}}"#
    )
}

/// The `structuredContent` of the reply with this id.
fn content(lines: &[String], id: i64) -> Json {
    lines
        .iter()
        .map(|l| atlas_mcp::parse(l).unwrap())
        .find(|j| j.get("id") == Some(&Json::Int(id)))
        .and_then(|j| j.get("result")?.get("structuredContent").cloned())
        .unwrap_or(Json::Null)
}

#[test]
fn mcp_serves_the_project_commands() {
    let dir = Scratch::new();
    assert_eq!(execute(&args(&["new", "game"]), dir.path()).code, 0);
    dir.write("game/scenes/broken.atl", "//! atlas scene 1\n{ a: }\n");
    let input = [
        INITIALIZE.to_owned(),
        INITIALIZED.to_owned(),
        cmd_run(3, "project.open", r#"{"path":"."}"#),
        cmd_run(4, "project.check", "{}"),
        cmd_run(5, "project.build", "{}"),
        cmd_run(
            6,
            "project.create",
            r#"{"path":"levels/demo","template":"data"}"#,
        ),
        cmd_run(
            7,
            "project.create",
            r#"{"path":"../outside","template":"data"}"#,
        ),
    ];
    let input: Vec<&str> = input.iter().map(String::as_str).collect();
    let (outcome, lines) = serve(
        &["mcp", "serve", "--project", "game", "--allow", "run"],
        dir.path(),
        &input,
    );
    assert_eq!(outcome.code, 0, "{:?}", outcome.stderr);
    let checked = content(&lines, 4);
    let value = checked.get("value").unwrap();
    assert_eq!(value.get("ok"), Some(&Json::Bool(false)), "{checked:?}");
    let Some(Json::Array(found)) = value.get("diagnostics") else {
        panic!("no diagnostics in {checked:?}");
    };
    // The same list `atlas check` prints.
    let cli = execute(&args(&["check", "game"]), dir.path());
    let first = cli
        .stdout
        .iter()
        .find(|l| l.starts_with("error: "))
        .unwrap();
    let path = found[0].get("path").unwrap();
    let message = found[0].get("message").unwrap();
    assert_eq!(
        *first,
        format!(
            "error: {}: {}",
            match path {
                Json::Str(s) => s.as_str(),
                _ => "",
            },
            match message {
                Json::Str(s) => s.as_str(),
                _ => "",
            }
        )
    );
    let built = content(&lines, 5);
    assert_eq!(
        built.get("value").and_then(|v| v.get("ok")),
        Some(&Json::Bool(false)),
        "{built:?}"
    );
    // A project is created inside the served folder only.
    let made = content(&lines, 6);
    assert!(made.get("value").is_some(), "{made:?}");
    assert!(dir.path().join("game/levels/demo/project.atl").is_file());
    let outside = content(&lines, 7);
    assert_eq!(
        outside.get("code"),
        Some(&Json::Str("ATL-MCP-0007".to_owned())),
        "{outside:?}"
    );
    assert!(!dir.path().join("outside").exists());
}

/// MF-3 (MCP audit 2026-12-04): the usage line of `atlas mcp` is said once, not
/// "Usage: usage: ...".
#[test]
fn the_mcp_usage_line_is_not_doubled() {
    for bad in [&["mcp"][..], &["mcp", "serve"]] {
        let error = parse_args(&args(bad)).unwrap_err();
        let text = error.to_string();
        assert_eq!(error.code().to_string(), "ATL-CLI-0001", "{bad:?}");
        assert!(
            !text.to_lowercase().contains("usage: usage"),
            "{bad:?}: {text}"
        );
        assert!(text.contains("atlas mcp serve --project <dir>"), "{text}");
    }
    // The other commands' usage lines had the same doubled word.
    for bad in [
        &["new"][..],
        &["export", "--nope"],
        &["clean", "a", "b"],
        &["feedback"],
    ] {
        let text = parse_args(&args(bad)).unwrap_err().to_string();
        assert!(text.contains(": Usage: atlas "), "{bad:?}: {text}");
        assert!(
            !text.to_lowercase().contains("usage: usage"),
            "{bad:?}: {text}"
        );
    }
}

/// Every command `atlas capabilities` names is in `atlas help` with each of its options, and
/// the help lists the options of `mcp serve` (SK-2 reads the help).
#[test]
fn help_lists_every_capability() {
    let dir = Scratch::new();
    let help = execute(&args(&["help"]), dir.path()).stdout;
    let caps = execute(&args(&["capabilities"]), dir.path()).stdout;
    assert!(caps.len() > 5, "{caps:?}");
    for cap in caps.iter().skip(1) {
        let mut words = cap.split_whitespace();
        let command = words.next().unwrap();
        assert!(
            help.iter().any(|l| l
                .strip_prefix("  ")
                .is_some_and(|l| l.split_whitespace().next() == Some(command))),
            "`{command}` has no help line"
        );
        for word in words {
            assert!(
                help.iter().any(|l| l
                    .split_whitespace()
                    .any(|w| w.trim_matches(|c| "[]();,".contains(c)) == word)),
                "`{cap}`: `{word}` is not in the help"
            );
        }
    }
    for flag in ["--project", "--docs", "--allow", "--approve"] {
        assert!(
            help.iter()
                .any(|l| l.trim_start().starts_with("mcp serve") && l.contains(flag)),
            "{flag}"
        );
    }
}

/// MF-3: `atlas help` lists `mcp serve`, and `atlas mcp serve --help` prints the help.
#[test]
fn the_help_lists_mcp_serve_and_mcp_serve_help_prints_it() {
    let dir = Scratch::new();
    let help = execute(&args(&["help"]), dir.path());
    assert_eq!(help.code, 0);
    assert!(
        help.stdout
            .iter()
            .any(|l| l.trim_start().starts_with("mcp serve")),
        "{:?}",
        help.stdout
    );
    for asked in [
        &["mcp", "--help"][..],
        &["mcp", "serve", "--help"],
        &["mcp", "serve", "-h"],
    ] {
        assert_eq!(
            parse_args(&args(asked)).unwrap(),
            Command::Help,
            "{asked:?}"
        );
    }
}
