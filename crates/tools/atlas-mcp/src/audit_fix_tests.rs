//! What the MCP audit of 2026-12-04 found in the tools' descriptions and errors (MF-3, MF-4): the
//! argument hint names `tools/list` (the project server has no `docs.*` tools), `feedback.write`
//! does not announce the `actor` the server sets, the closed choices of `cmd.find` and
//! `cmd.batch` are JSON Schema enums, and a `docs.*` error carries `structuredContent`.

use crate::cmd_tools_tests::{array_of, call, code_of, session, str_of, structured};
use crate::docs_fs::DocsRoot;
use crate::docs_tools::DocsTools;
use crate::errors::TOOL_ARGUMENT;
use crate::server::Server;
use crate::test_support::sample_docs;
use crate::{parse, write, Json};

/// The `inputSchema.properties` of the tool `name` in a `tools/list` result.
fn properties<'a>(tools: &'a [Json], name: &str) -> &'a Json {
    let tool = tools
        .iter()
        .find(|t| str_of(t, "name") == name)
        .unwrap_or_else(|| panic!("no tool {name}"));
    tool.get("inputSchema")
        .and_then(|s| s.get("properties"))
        .unwrap_or_else(|| panic!("no properties in {tool:?}"))
}

fn strings(items: &[&str]) -> Json {
    Json::Array(items.iter().map(|s| Json::Str((*s).to_owned())).collect())
}

#[test]
fn the_argument_hint_names_tools_list_not_docs_tools() {
    let hint = TOOL_ARGUMENT.hint;
    assert!(!hint.contains("docs."), "{hint}");
    assert!(hint.contains("tools/list"), "{hint}");
    let (_t, mut server) = session();
    let result = call(&mut server, "cmd.run", "{}");
    assert_eq!(code_of(&result), "ATL-MCP-0007");
    let hints = array_of(structured(&result), "hints");
    assert!(
        !write(&Json::Array(hints.to_vec()))
            .unwrap()
            .contains("docs."),
        "{hints:?}"
    );
}

#[test]
fn feedback_write_does_not_announce_the_actor() {
    let (_t, mut server) = session();
    let result = call(
        &mut server,
        "cmd.find",
        r#"{"query":"feedback.write","detail":"schema","limit":1}"#,
    );
    let hits = array_of(structured(&result), "commands");
    assert_eq!(str_of(&hits[0], "id"), "feedback.write");
    let args = write(hits[0].get("args").unwrap()).unwrap();
    assert!(args.contains("title"), "{args}");
    assert!(!args.contains("actor"), "{args}");
}

#[test]
fn the_closed_choices_of_the_cmd_tools_are_enums() {
    let (_t, mut server) = session();
    let line = server
        .handle_line(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#)
        .unwrap();
    let list = parse(&line).unwrap();
    let tools = array_of(list.get("result").unwrap(), "tools");
    let find = properties(tools, "cmd.find");
    assert_eq!(
        find.get("tier").and_then(|p| p.get("enum")),
        Some(&strings(&["read", "edit", "run", "dangerous"]))
    );
    assert_eq!(
        find.get("detail").and_then(|p| p.get("enum")),
        Some(&strings(&["names", "summary", "schema"]))
    );
    let batch = properties(tools, "cmd.batch");
    assert_eq!(
        batch.get("mode").and_then(|p| p.get("enum")),
        Some(&strings(&["atomic", "best_effort"]))
    );
}

#[test]
fn a_docs_error_carries_structured_content() {
    let t = sample_docs();
    let mut server = Server::new(DocsTools::new(
        DocsRoot::open(&t.path().join("docs")).unwrap(),
    ));
    server
        .handle_line(
            r#"{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#,
        )
        .unwrap();
    for (arguments, code) in [
        (
            r#"{"name":"docs.read","arguments":{"path":"nope.md"}}"#,
            "ATL-MCP-0005",
        ),
        (r#"{"name":"docs.search","arguments":{}}"#, "ATL-MCP-0007"),
    ] {
        let line =
            format!(r#"{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{arguments}}}"#);
        let reply = parse(&server.handle_line(&line).unwrap()).unwrap();
        let result = reply.get("result").unwrap();
        assert_eq!(code_of(result), code, "{arguments}");
        let data = structured(result);
        assert!(!str_of(data, "message").is_empty(), "{data:?}");
        assert!(!array_of(data, "hints").is_empty(), "{data:?}");
    }
}
