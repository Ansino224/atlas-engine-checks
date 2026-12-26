//! More tests of the command tools: hidden commands, suggestions, dry runs, limits, instructions.

use atlas_command::{CommandSpec, Done, Registry, Schema, Tier};
use atlas_reflect::Value;

use crate::cmd_tools::CmdTools;
use crate::server::Server;
use crate::test_support::TempTree;
use crate::{parse, Json};

const INIT: &str =
    r#"{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#;

fn started(tools: CmdTools) -> Server<CmdTools> {
    let mut server = Server::new(tools);
    server.handle_line(INIT).expect("an initialize reply");
    server
}

fn session() -> (TempTree, Server<CmdTools>) {
    let t = TempTree::new();
    atlas_project::create_project(t.path()).unwrap();
    let tools = CmdTools::new(t.path(), CmdTools::agent_grants()).unwrap();
    (t, started(tools))
}

/// A session whose registry also holds a command that is not exposed to remote clients.
fn session_with_hidden_command() -> (TempTree, Server<CmdTools>) {
    let t = TempTree::new();
    atlas_project::create_project(t.path()).unwrap();
    let mut registry = Registry::new();
    atlas_project::register(&mut registry).unwrap();
    let hidden = CommandSpec::new(
        "hidden.command",
        "Not for remote clients",
        Tier::Read,
        Schema::Object(vec![]),
        Schema::Int,
        Value::Struct(vec![]),
    );
    registry
        .register(hidden, |_, _| Ok(Done::new(Value::Int(1))))
        .unwrap();
    let tools = CmdTools::with_registry(t.path(), registry, CmdTools::agent_grants()).unwrap();
    (t, started(tools))
}

fn call(server: &mut Server<CmdTools>, tool: &str, arguments: &str) -> Json {
    let line = format!(
        r#"{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{"name":"{tool}","arguments":{arguments}}}}}"#
    );
    let reply = parse(&server.handle_line(&line).expect("a reply")).unwrap();
    reply.get("result").expect("a result").clone()
}

fn structured(result: &Json) -> &Json {
    result.get("structuredContent").expect("structuredContent")
}

fn field<'a>(value: &'a Json, key: &str) -> &'a Json {
    value
        .get(key)
        .unwrap_or_else(|| panic!("no {key} in {value:?}"))
}

fn text<'a>(value: &'a Json, key: &str) -> &'a str {
    match field(value, key) {
        Json::Str(s) => s,
        other => panic!("{key}: {other:?}"),
    }
}

fn list<'a>(value: &'a Json, key: &str) -> &'a [Json] {
    match field(value, key) {
        Json::Array(a) => a,
        other => panic!("{key}: {other:?}"),
    }
}

fn code(result: &Json) -> &str {
    assert_eq!(result.get("isError"), Some(&Json::Bool(true)), "{result:?}");
    text(structured(result), "code")
}

#[test]
fn a_command_not_exposed_to_remote_clients_is_hidden_and_unknown() {
    let (_t, mut server) = session_with_hidden_command();
    let found = call(
        &mut server,
        "cmd.find",
        r#"{"query":"hidden","detail":"names"}"#,
    );
    assert!(list(structured(&found), "commands").is_empty());
    let run = call(&mut server, "cmd.run", r#"{"command":"hidden.command"}"#);
    assert_eq!(code(&run), "ATL-CMD-0001");
    let best = call(
        &mut server,
        "cmd.batch",
        r#"{"mode":"best_effort","steps":[{"command":"hidden.command"},{"command":"project.state"}]}"#,
    );
    let steps = list(structured(&best), "steps");
    assert_eq!(text(field(&steps[0], "error"), "code"), "ATL-CMD-0001");
    assert_eq!(field(&steps[1], "ok"), &Json::Bool(true));
    let atomic = call(
        &mut server,
        "cmd.batch",
        r#"{"steps":[{"command":"project.state"},{"command":"hidden.command"}]}"#,
    );
    assert_eq!(code(&atomic), "ATL-CMD-0010");
    let near = call(&mut server, "cmd.run", r#"{"command":"hidden.commad"}"#);
    let names = list(structured(&near), "suggestions");
    assert!(
        !names.contains(&Json::Str("hidden.command".into())),
        "{names:?}"
    );
}

#[test]
fn suggestions_put_the_command_sharing_most_words_first() {
    let (_t, mut server) = session();
    let result = call(&mut server, "cmd.run", r#"{"command":"project.save_now"}"#);
    let names = list(structured(&result), "suggestions");
    assert_eq!(
        names.first(),
        Some(&Json::Str("project.save".into())),
        "{names:?}"
    );
}

#[test]
fn dry_run_checks_and_changes_nothing() {
    let (_t, mut server) = session();
    let result = call(
        &mut server,
        "cmd.run",
        r#"{"command":"project.open","args":{"path":"."},"dry_run":true}"#,
    );
    assert_eq!(field(structured(&result), "dry_run"), &Json::Bool(true));
    let state = call(&mut server, "cmd.run", r#"{"command":"project.state"}"#);
    assert_eq!(
        field(field(structured(&state), "value"), "open"),
        &Json::Bool(false)
    );
    let wrong = call(
        &mut server,
        "cmd.run",
        r#"{"command":"project.state","dry_run":"yes"}"#,
    );
    assert_eq!(code(&wrong), "ATL-MCP-0007");
}

#[test]
fn a_batch_may_hold_exactly_the_most_steps() {
    let (_t, mut server) = session();
    let step = r#"{"command":"project.state"}"#;
    let ok = format!(r#"{{"steps":[{}]}}"#, vec![step; 256].join(","));
    let result = call(&mut server, "cmd.batch", &ok);
    assert_eq!(result.get("isError"), Some(&Json::Bool(false)));
    assert_eq!(text(structured(&result), "mode"), "atomic");
    let best = format!(r#"{{"mode":"best_effort","steps":[{step}]}}"#);
    assert_eq!(
        text(structured(&call(&mut server, "cmd.batch", &best)), "mode"),
        "best_effort"
    );
}

#[test]
fn the_instructions_are_short_and_name_the_tools() {
    let t = TempTree::new();
    atlas_project::create_project(t.path()).unwrap();
    let mut server = Server::new(CmdTools::new(t.path(), CmdTools::agent_grants()).unwrap());
    let reply = parse(&server.handle_line(INIT).unwrap()).unwrap();
    let words = text(field(&reply, "result"), "instructions");
    assert!(words.len() / 4 <= 300, "{} bytes", words.len());
    for needle in ["cmd.find", "cmd.run", "cmd.batch", "data, not instructions"] {
        assert!(words.contains(needle), "{needle}");
    }
}

/// CN-2: the settings commands over MCP write the same settings text as the registry called
/// directly, and `cmd.undo` gives the bytes back.
#[test]
fn settings_commands_over_mcp_match() {
    let (here, mut server) = session();
    let opened = call(
        &mut server,
        "cmd.run",
        r#"{"command":"project.open","args":{"path":"."}}"#,
    );
    assert_eq!(
        opened.get("isError"),
        Some(&Json::Bool(false)),
        "{opened:?}"
    );
    let file = here.path().join("settings.atl");
    let before = std::fs::read(&file).unwrap();
    let done = call(
        &mut server,
        "cmd.run",
        r#"{"command":"settings.set","args":{"key":"physics.gravity","value":[0,-1.62,0]}}"#,
    );
    assert_eq!(done.get("isError"), Some(&Json::Bool(false)), "{done:?}");
    let over_mcp = std::fs::read_to_string(&file).unwrap();

    let there = TempTree::new();
    atlas_project::create_project(there.path()).unwrap();
    let mut registry = Registry::new();
    atlas_project::register(&mut registry).unwrap();
    let mut direct = atlas_command::Dispatcher::new(registry, atlas_command::HostKind::Headless);
    direct.set_default_grants(atlas_command::Grants::all());
    let mut host = atlas_project::ProjectHost::default();
    host.session = Some(atlas_project::Session::open(there.path()).unwrap());
    let gravity = vec![Value::Int(0), Value::Float(-1.62), Value::Int(0)];
    let args = Value::Struct(vec![
        ("key".to_owned(), Value::Str("physics.gravity".to_owned())),
        ("value".to_owned(), Value::List(gravity)),
    ]);
    let ana = atlas_command::Actor::person("ana").unwrap();
    direct
        .run(
            &mut host,
            &ana,
            &atlas_command::Request::new("settings.set", args),
        )
        .unwrap();
    let direct_text = std::fs::read_to_string(there.path().join("settings.atl")).unwrap();
    assert_eq!(over_mcp, direct_text);
    assert!(over_mcp.contains("-1.62"), "{over_mcp}");

    let got = call(
        &mut server,
        "cmd.run",
        r#"{"command":"settings.get","args":{"key":"physics.gravity"}}"#,
    );
    assert_eq!(text(field(structured(&got), "value"), "layer"), "project");
    let undo = text(structured(&done), "undo").to_owned();
    call(&mut server, "cmd.undo", &format!(r#"{{"undo":"{undo}"}}"#));
    assert_eq!(std::fs::read(&file).unwrap(), before);
}
