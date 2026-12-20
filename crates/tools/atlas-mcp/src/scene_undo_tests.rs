//! Undo and redo over MCP (L-mcp-08): `cmd.undo`, `cmd.redo`, the revision in the envelope and the
//! change stream read through `scene.changes`.

use atlas_command::Grants;

use crate::cmd_tools::CmdTools;
use crate::cmd_tools_tests::{
    array_of, call, code_of, is_error, session, session_with, str_of, structured,
};
use crate::server::Server;
use crate::Json;

const BYTES_PER_TOKEN: usize = 4;
/// Tokens allowed for the envelope of one scene edit (golden size, design 7.3: small results).
const ENVELOPE_TOKENS: usize = 90;

fn run(server: &mut Server<CmdTools>, command: &str, args: &str) -> Json {
    let result = call(
        server,
        "cmd.run",
        &format!(r#"{{"command":"{command}","args":{args}}}"#),
    );
    assert!(!is_error(&result), "{command}: {result:?}");
    structured(&result).clone()
}

fn hash_of(server: &mut Server<CmdTools>) -> String {
    str_of(
        run(server, "scene.find", "{}").get("value").unwrap(),
        "hash",
    )
    .to_owned()
}

fn opened() -> (crate::test_support::TempTree, Server<CmdTools>) {
    let (t, mut server) = session();
    run(&mut server, "project.open", r#"{"path":"."}"#);
    run(&mut server, "scene.open", "{}");
    (t, server)
}

#[test]
fn cmd_undo_takes_a_created_entity_back_to_the_exact_text() {
    let (_t, mut server) = opened();
    let start = hash_of(&mut server);
    let made = run(&mut server, "scene.entity.create", r#"{"name":"Door"}"#);
    let undo = str_of(&made, "undo").to_owned();
    assert_ne!(hash_of(&mut server), start);
    let undone = call(&mut server, "cmd.undo", &format!(r#"{{"undo":"{undo}"}}"#));
    assert!(!is_error(&undone), "{undone:?}");
    assert_eq!(hash_of(&mut server), start, "the exact text is back");
    let body = structured(&undone);
    assert_eq!(str_of(body, "undone"), undo);
    assert_eq!(
        body.get("rev"),
        Some(&Json::Int(2)),
        "an undo is a revision"
    );
}

#[test]
fn cmd_redo_replays_the_undone_step_and_is_itself_undoable() {
    let (_t, mut server) = opened();
    let made = run(&mut server, "scene.entity.create", r#"{"name":"Door"}"#);
    let edited = hash_of(&mut server);
    call(
        &mut server,
        "cmd.undo",
        &format!(r#"{{"undo":"{}"}}"#, str_of(&made, "undo")),
    );
    let redone = call(&mut server, "cmd.redo", "{}");
    assert!(!is_error(&redone), "{redone:?}");
    assert_eq!(hash_of(&mut server), edited);
    assert!(structured(&redone).get("undo").is_some());
    assert_eq!(
        code_of(&call(&mut server, "cmd.redo", "{}")),
        "ATL-PROJECT-0020"
    );
}

#[test]
fn cmd_undo_refuses_a_step_that_is_not_the_latest_and_needs_the_edit_grant() {
    let (_t, mut server) = opened();
    let first = run(&mut server, "scene.entity.create", r#"{"name":"A"}"#);
    run(&mut server, "scene.entity.create", r#"{"name":"B"}"#);
    let refused = call(
        &mut server,
        "cmd.undo",
        &format!(r#"{{"undo":"{}"}}"#, str_of(&first, "undo")),
    );
    assert_eq!(code_of(&refused), "ATL-CMD-0011");
    assert_eq!(
        code_of(&call(&mut server, "cmd.undo", "{}")),
        "ATL-MCP-0007",
        "the argument is required"
    );
    let (_t2, mut reader) = session_with(Grants::read_only());
    assert_eq!(
        code_of(&call(&mut reader, "cmd.undo", r#"{"undo":"u1"}"#)),
        "ATL-CMD-0005"
    );
    assert_eq!(
        code_of(&call(&mut reader, "cmd.redo", "{}")),
        "ATL-CMD-0005"
    );
}

#[test]
fn the_envelope_carries_the_revision_and_stays_small() {
    let (_t, mut server) = opened();
    let made = call(
        &mut server,
        "cmd.run",
        r#"{"command":"scene.entity.create","args":{"name":"Door"}}"#,
    );
    let body = structured(&made);
    assert_eq!(body.get("rev"), Some(&Json::Int(1)));
    assert!(str_of(body, "undo").starts_with('u'));
    let bytes = crate::write(body).unwrap().len();
    assert!(bytes / BYTES_PER_TOKEN <= ENVELOPE_TOKENS, "{bytes} bytes");
    let read = run(&mut server, "scene.find", "{}");
    assert!(
        read.get("rev").is_none(),
        "a read does not change the scene"
    );
}

#[test]
fn scene_changes_over_mcp_lists_records_and_the_listing_shows_the_new_tools() {
    let (_t, mut server) = opened();
    run(&mut server, "scene.entity.create", r#"{"name":"A"}"#);
    run(&mut server, "scene.entity.create", r#"{"name":"B"}"#);
    let log = run(&mut server, "scene.changes", r#"{"since":1}"#);
    let records = array_of(log.get("value").unwrap(), "changes");
    assert_eq!(records.len(), 1);
    assert_eq!(str_of(&records[0], "kind"), "created");
    assert_eq!(str_of(&records[0], "actor"), "agent:mcp-claude-code");
    let found = call(
        &mut server,
        "cmd.find",
        r#"{"query":"scene","detail":"names","limit":100}"#,
    );
    let ids: Vec<&str> = array_of(structured(&found), "commands")
        .iter()
        .map(|h| str_of(h, "id"))
        .collect();
    for id in [
        "scene.entity.duplicate",
        "scene.entity.move",
        "scene.component.add",
        "scene.component.get",
        "scene.changes",
        "scene.claim",
        "scene.claims",
        "scene.release",
        "scene.redo",
    ] {
        assert!(ids.contains(&id), "{id} missing from {ids:?}");
    }
}

#[test]
fn a_batch_result_carries_the_last_revision() {
    let (_t, mut server) = opened();
    let result = call(
        &mut server,
        "cmd.batch",
        r#"{"steps":[{"command":"scene.entity.create","args":{"name":"A"}},{"command":"scene.entity.create","args":{"name":"B"}}]}"#,
    );
    assert_eq!(structured(&result).get("rev"), Some(&Json::Int(2)));
}

#[test]
fn the_host_clock_advances_through_the_server_so_claims_can_expire() {
    let (_t, mut server) = opened();
    let first = run(&mut server, "scene.claims", "{}");
    let before = match first.get("value").and_then(|v| v.get("now")) {
        Some(Json::Int(n)) => *n,
        other => panic!("{other:?}"),
    };
    std::thread::sleep(std::time::Duration::from_millis(40));
    let second = run(&mut server, "scene.claims", "{}");
    let after = match second.get("value").and_then(|v| v.get("now")) {
        Some(Json::Int(n)) => *n,
        other => panic!("{other:?}"),
    };
    assert!(
        after >= before + 40,
        "the clock moved from {before} to {after}"
    );
    let made = run(
        &mut server,
        "scene.entity.create",
        r#"{"name":"A","id":"ent_aaaaa"}"#,
    );
    assert!(made.get("rev").is_some());
    run(&mut server, "scene.claim", r#"{"id":"ent_aaaaa","ms":20}"#);
    assert_eq!(
        array_of(
            run(&mut server, "scene.claims", "{}").get("value").unwrap(),
            "claims"
        )
        .len(),
        1
    );
    std::thread::sleep(std::time::Duration::from_millis(60));
    assert!(array_of(
        run(&mut server, "scene.claims", "{}").get("value").unwrap(),
        "claims"
    )
    .is_empty());
}
