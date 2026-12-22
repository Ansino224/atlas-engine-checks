//! Tests for `cmd.find`, `cmd.run` and `cmd.batch` over a real in-process JSON-RPC session.

use atlas_command::{ActorKind, AuditOutcome, Grants};
use atlas_core::fuzz::mutations;
use proptest::prelude::*;

use crate::cmd_tools::CmdTools;
use crate::server::Server;
use crate::test_support::TempTree;
use crate::{parse, write, Json};

const INIT: &str = r#"{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"claude-code","version":"1"}}}"#;
/// Tokens allowed for `tools/list` (design D8).
const LIST_TOKEN_BUDGET: usize = 5_000;
/// Bytes per token used as the proxy.
const BYTES_PER_TOKEN: usize = 4;

/// An `atlas new` project and a started session over it.
pub(crate) fn session_with(grants: Grants) -> (TempTree, Server<CmdTools>) {
    let t = TempTree::new();
    atlas_project::create_project(t.path()).unwrap();
    let tools = CmdTools::new(t.path(), grants).unwrap();
    let mut server = Server::new(tools);
    let reply = server.handle_line(INIT).expect("an initialize reply");
    assert!(parse(&reply).unwrap().get("result").is_some(), "{reply}");
    (t, server)
}

pub(crate) fn session() -> (TempTree, Server<CmdTools>) {
    session_with(CmdTools::agent_grants())
}

pub(crate) fn rpc(server: &mut Server<CmdTools>, method: &str, params: &str) -> Json {
    let line = format!(r#"{{"jsonrpc":"2.0","id":1,"method":"{method}","params":{params}}}"#);
    parse(&server.handle_line(&line).expect("a reply")).unwrap()
}

/// The `result` of a `tools/call`.
pub(crate) fn call(server: &mut Server<CmdTools>, tool: &str, arguments: &str) -> Json {
    let reply = rpc(
        server,
        "tools/call",
        &format!(r#"{{"name":"{tool}","arguments":{arguments}}}"#),
    );
    reply
        .get("result")
        .unwrap_or_else(|| panic!("no result in {reply:?}"))
        .clone()
}

pub(crate) fn is_error(result: &Json) -> bool {
    result.get("isError") == Some(&Json::Bool(true))
}

pub(crate) fn structured(result: &Json) -> &Json {
    result
        .get("structuredContent")
        .unwrap_or_else(|| panic!("no structuredContent in {result:?}"))
}

pub(crate) fn str_of<'a>(value: &'a Json, key: &str) -> &'a str {
    match value.get(key) {
        Some(Json::Str(s)) => s,
        other => panic!("{key} is not a string in {value:?}: {other:?}"),
    }
}

pub(crate) fn array_of<'a>(value: &'a Json, key: &str) -> &'a [Json] {
    match value.get(key) {
        Some(Json::Array(a)) => a,
        other => panic!("{key} is not an array in {value:?}: {other:?}"),
    }
}

/// The error code of a failed tool result.
pub(crate) fn code_of(result: &Json) -> &str {
    assert!(is_error(result), "expected an error: {result:?}");
    str_of(structured(result), "code")
}

#[test]
fn tools_list_shows_the_cmd_tools_and_hello_within_the_token_budget() {
    let (_t, mut server) = session();
    let line = server
        .handle_line(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#)
        .unwrap();
    assert!(
        line.len() / BYTES_PER_TOKEN <= LIST_TOKEN_BUDGET,
        "{} bytes",
        line.len()
    );
    let list = parse(&line).unwrap();
    let tools = array_of(list.get("result").unwrap(), "tools");
    let names: Vec<&str> = tools.iter().map(|t| str_of(t, "name")).collect();
    assert_eq!(
        names,
        [
            "cmd.find",
            "cmd.run",
            "cmd.batch",
            "cmd.undo",
            "cmd.redo",
            "client.hello"
        ]
    );
    for tool in tools {
        assert_eq!(
            tool.get("inputSchema").and_then(|s| s.get("type")),
            Some(&Json::Str("object".into()))
        );
    }
    let hint = |tool: &Json| {
        tool.get("annotations")
            .and_then(|a| a.get("readOnlyHint"))
            .cloned()
    };
    assert_eq!(hint(&tools[0]), Some(Json::Bool(true)));
    assert_eq!(hint(&tools[1]), Some(Json::Bool(false)));
    assert_eq!(hint(&tools[2]), Some(Json::Bool(false)));
}

#[test]
fn cmd_find_returns_matching_commands_with_tier_and_schema() {
    let (_t, mut server) = session();
    let result = call(
        &mut server,
        "cmd.find",
        r#"{"query":"save","detail":"schema"}"#,
    );
    assert!(!is_error(&result), "{result:?}");
    let hits = array_of(structured(&result), "commands");
    let hit = &hits[0];
    assert_eq!(str_of(hit, "id"), "project.save");
    assert_eq!(str_of(hit, "tier"), "edit");
    assert!(!str_of(hit, "summary").is_empty());
    assert!(hit.get("args").is_some() && hit.get("result").is_some());
    // The tier filter keeps only that tier.
    let reads = call(
        &mut server,
        "cmd.find",
        r#"{"tier":"read","detail":"names"}"#,
    );
    let ids: Vec<&str> = array_of(structured(&reads), "commands")
        .iter()
        .map(|h| str_of(h, "id"))
        .collect();
    assert_eq!(
        ids.iter().filter(|id| id.starts_with("project.")).count(),
        2,
        "{ids:?}"
    );
    assert!(ids.contains(&"project.open") && ids.contains(&"project.state"));
}

#[test]
fn cmd_find_with_no_match_is_an_empty_list_not_an_error() {
    let (_t, mut server) = session();
    let result = call(&mut server, "cmd.find", r#"{"query":"zzz-nothing"}"#);
    assert!(!is_error(&result), "{result:?}");
    assert!(array_of(structured(&result), "commands").is_empty());
}

#[test]
fn cmd_run_opens_state_saves_a_project_over_json_rpc() {
    let (t, mut server) = session();
    let opened = call(
        &mut server,
        "cmd.run",
        r#"{"command":"project.open","args":{"path":"."}}"#,
    );
    assert!(!is_error(&opened), "{opened:?}");
    let name = str_of(structured(&opened).get("value").unwrap(), "name").to_owned();
    assert!(!name.is_empty());

    let state = call(&mut server, "cmd.run", r#"{"command":"project.state"}"#);
    let value = structured(&state).get("value").unwrap();
    assert_eq!(value.get("open"), Some(&Json::Bool(true)));
    assert_eq!(str_of(value, "name"), name);
    assert_eq!(value.get("dirty"), Some(&Json::Bool(false)));

    let saved = call(&mut server, "cmd.run", r#"{"command":"project.save"}"#);
    assert!(!is_error(&saved), "{saved:?}");
    assert_eq!(
        structured(&saved).get("value").and_then(|v| v.get("saved")),
        Some(&Json::Bool(false)),
        "nothing changed, so nothing was written"
    );
    assert!(t.path().join(atlas_project::MANIFEST_FILE).exists());
}

#[test]
fn cmd_run_actor_is_an_agent_never_a_person() {
    let (_t, mut server) = session();
    let result = call(&mut server, "cmd.run", r#"{"command":"project.state"}"#);
    assert!(str_of(structured(&result), "actor").starts_with("agent:"));
    // An argument cannot choose the actor.
    let spoof = call(
        &mut server,
        "cmd.run",
        r#"{"command":"project.state","actor":"person:ana"}"#,
    );
    assert!(is_error(&spoof), "{spoof:?}");
    let audit = server_audit(&server);
    assert!(!audit.is_empty());
    assert!(audit.iter().all(|l| l.actor.kind() == ActorKind::Agent));
}

#[test]
fn cmd_run_refuses_a_tier_above_the_agent_grants_with_a_coded_error() {
    let (_t, mut server) = session_with(Grants::read_only());
    let result = call(&mut server, "cmd.run", r#"{"command":"project.save"}"#);
    assert_eq!(code_of(&result), "ATL-CMD-0005");
    let error = structured(&result);
    assert!(!array_of(error, "hints").is_empty());
    assert!(str_of(error, "message").contains("project.save"));
    match result.get("content") {
        Some(Json::Array(c)) => assert!(format!("{c:?}").contains("ATL-CMD-0005")),
        other => panic!("{other:?}"),
    }
}

#[test]
fn cmd_run_unknown_command_is_a_coded_error_with_a_suggestion() {
    let (_t, mut server) = session();
    let result = call(&mut server, "cmd.run", r#"{"command":"project.sav"}"#);
    assert_eq!(code_of(&result), "ATL-CMD-0001");
    let suggestions = array_of(structured(&result), "suggestions");
    assert!(
        suggestions.contains(&Json::Str("project.save".into())),
        "{suggestions:?}"
    );
}

#[test]
fn cmd_run_bad_arguments_name_the_field() {
    let (_t, mut server) = session();
    let result = call(
        &mut server,
        "cmd.run",
        r#"{"command":"project.open","args":{"path":5}}"#,
    );
    assert_eq!(code_of(&result), "ATL-CMD-0004");
    assert!(str_of(structured(&result), "message").contains("path"));
    let extra = call(
        &mut server,
        "cmd.run",
        r#"{"command":"project.state","args":{"surprise":1}}"#,
    );
    assert_eq!(code_of(&extra), "ATL-CMD-0004");
    assert!(str_of(structured(&extra), "message").contains("surprise"));
}

#[test]
fn cmd_run_cannot_open_a_project_other_than_the_served_one() {
    let (_t, mut server) = session();
    let other = TempTree::new();
    atlas_project::create_project(other.path()).unwrap();
    let args = format!(
        r#"{{"command":"project.open","args":{{"path":{}}}}}"#,
        write(&Json::Str(other.path().display().to_string())).unwrap()
    );
    let result = call(&mut server, "cmd.run", &args);
    assert_eq!(code_of(&result), "ATL-MCP-0009");
}

#[test]
fn cmd_run_dangerous_commands_cannot_be_self_approved() {
    let (_t, mut server) = session();
    let result = call(
        &mut server,
        "cmd.run",
        r#"{"command":"project.state","approved":true}"#,
    );
    assert!(
        is_error(&result),
        "an agent has no `approved` argument: {result:?}"
    );
}

#[test]
fn cmd_batch_atomic_fails_as_a_whole_and_changes_nothing() {
    let (_t, mut server) = session();
    let result = call(
        &mut server,
        "cmd.batch",
        r#"{"steps":[{"command":"project.open","args":{"path":"."}},{"command":"project.state","args":{"extra":1}}]}"#,
    );
    assert_eq!(code_of(&result), "ATL-CMD-0010");
    assert!(str_of(structured(&result), "message").contains("Step 1"));
    let state = call(&mut server, "cmd.run", r#"{"command":"project.state"}"#);
    assert_eq!(
        structured(&state).get("value").and_then(|v| v.get("open")),
        Some(&Json::Bool(false)),
        "the first step must not have run"
    );
}

#[test]
fn cmd_batch_atomic_runs_every_step_when_all_are_fine() {
    let (_t, mut server) = session();
    let result = call(
        &mut server,
        "cmd.batch",
        r#"{"steps":[{"command":"project.open","args":{"path":"."}},{"command":"project.state"}]}"#,
    );
    assert!(!is_error(&result), "{result:?}");
    let steps = array_of(structured(&result), "steps");
    assert_eq!(steps.len(), 2);
    assert!(steps.iter().all(|s| s.get("ok") == Some(&Json::Bool(true))));
    assert_eq!(str_of(structured(&result), "mode"), "atomic");
}

#[test]
fn cmd_batch_best_effort_reports_each_step() {
    let (_t, mut server) = session();
    let result = call(
        &mut server,
        "cmd.batch",
        r#"{"mode":"best_effort","steps":[{"command":"project.state"},{"command":"nope.nothing"},{"command":"project.state"}]}"#,
    );
    assert!(!is_error(&result), "{result:?}");
    let steps = array_of(structured(&result), "steps");
    let ok: Vec<bool> = steps
        .iter()
        .map(|s| s.get("ok") == Some(&Json::Bool(true)))
        .collect();
    assert_eq!(ok, [true, false, true]);
    assert_eq!(
        str_of(steps[1].get("error").unwrap(), "code"),
        "ATL-CMD-0001"
    );
    assert!(steps[0].get("value").is_some());
}

#[test]
fn cmd_batch_rejects_a_missing_or_oversized_step_list() {
    let (_t, mut server) = session();
    assert_eq!(
        code_of(&call(&mut server, "cmd.batch", "{}")),
        "ATL-MCP-0007"
    );
    let many = format!(
        r#"{{"steps":[{}]}}"#,
        vec![r#"{"command":"project.state"}"#; 300].join(",")
    );
    assert_eq!(
        code_of(&call(&mut server, "cmd.batch", &many)),
        "ATL-MCP-0007"
    );
}

#[test]
fn mcp_serve_project_rejects_a_folder_without_a_manifest() {
    let t = TempTree::new();
    let error = CmdTools::new(t.path(), CmdTools::agent_grants())
        .err()
        .expect("an error");
    assert!(error.to_string().contains("ATL-MCP-0008"), "{error}");
    let missing = t.path().join("absent");
    let error = CmdTools::new(&missing, CmdTools::agent_grants())
        .err()
        .expect("an error");
    assert!(error.to_string().contains("ATL-MCP-0008"), "{error}");
}

fn server_audit(server: &Server<CmdTools>) -> Vec<atlas_command::AuditLine> {
    server.tools().audit()
}

#[test]
fn the_audit_log_names_the_mcp_actor() {
    let (_t, mut server) = session();
    call(&mut server, "cmd.run", r#"{"command":"project.state"}"#);
    call(&mut server, "cmd.run", r#"{"command":"nope.nothing"}"#);
    let audit = server_audit(&server);
    assert_eq!(audit.len(), 2);
    assert!(audit
        .iter()
        .all(|l| l.actor.to_string() == "agent:mcp-claude-code"));
    assert_eq!(audit[0].outcome, AuditOutcome::Done);
    assert!(matches!(audit[1].outcome, AuditOutcome::Failed(_)));
}

#[test]
fn a_client_name_that_is_not_a_valid_actor_id_falls_back_to_mcp() {
    let t = TempTree::new();
    atlas_project::create_project(t.path()).unwrap();
    let mut server = Server::new(CmdTools::new(t.path(), CmdTools::agent_grants()).unwrap());
    let long = "é ".repeat(100); // lang-ignore
    let init = format!(
        r#"{{"jsonrpc":"2.0","id":0,"method":"initialize","params":{{"protocolVersion":"2025-06-18","clientInfo":{{"name":"{long}"}}}}}}"#
    );
    server.handle_line(&init).unwrap();
    call(&mut server, "cmd.run", r#"{"command":"project.state"}"#);
    let audit = server_audit(&server);
    let actor = audit[0].actor.to_string();
    assert!(actor.starts_with("agent:mcp"), "{actor}");
    assert!(actor.len() <= "agent:".len() + 64);
}

fn json_value() -> impl Strategy<Value = Json> {
    let leaf = prop_oneof![
        Just(Json::Null),
        any::<bool>().prop_map(Json::Bool),
        any::<i64>().prop_map(Json::Int),
        (-1.0e9_f64..1.0e9).prop_map(Json::Float),
        ".{0,12}".prop_map(Json::Str),
    ];
    leaf.prop_recursive(4, 24, 4, |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..4).prop_map(Json::Array),
            prop::collection::vec(("[a-z]{1,6}", inner), 0..4).prop_map(Json::Object),
        ]
    })
}

proptest! {
    #[test]
    fn random_argument_objects_never_panic_cmd_run(
        command in prop_oneof![
            Just("project.open".to_owned()),
            Just("project.state".to_owned()),
            Just("project.save".to_owned()),
            "[a-z.]{0,12}",
        ],
        args in json_value(),
        extra in json_value(),
    ) {
        let (_t, mut server) = session();
        let arguments = Json::Object(vec![
            ("command".into(), Json::Str(command)),
            ("args".into(), args),
            ("dry_run".into(), extra),
        ]);
        let line = format!(
            r#"{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{"name":"cmd.run","arguments":{}}}}}"#,
            write(&arguments).unwrap()
        );
        let reply = parse(&server.handle_line(&line).expect("a reply")).unwrap();
        match reply.get("result") {
            Some(result) if is_error(result) => {
                prop_assert!(str_of(structured(result), "code").starts_with("ATL-"));
            }
            Some(result) => prop_assert!(structured(result).get("value").is_some()),
            None => prop_assert!(reply.get("error").is_some()),
        }
    }
}

#[test]
fn damaged_requests_never_panic_the_cmd_server() {
    const SEEDS: [&str; 3] = [
        r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"cmd.run","arguments":{"command":"project.open","args":{"path":"."}}}}"#,
        r#"{"jsonrpc":"2.0","id":8,"method":"tools/call","params":{"name":"cmd.batch","arguments":{"mode":"atomic","steps":[{"command":"project.state"}]}}}"#,
        r#"{"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"cmd.find","arguments":{"query":"save","tier":"edit","limit":3}}}"#,
    ];
    let (_t, mut server) = session();
    let mut answered = 0_u32;
    for seed in SEEDS {
        for bytes in mutations(seed.as_bytes(), 3_000) {
            let text = String::from_utf8_lossy(&bytes);
            if let Some(reply) = server.handle_line(&text) {
                answered += 1;
                let value = parse(&reply).expect("a reply is valid JSON");
                assert_ne!(value.get("result").is_some(), value.get("error").is_some());
            }
        }
    }
    assert!(answered > 1000, "only {answered} answers");
}
