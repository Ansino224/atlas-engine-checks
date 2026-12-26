//! Size budgets of what the server sends before any tool call: `tools/list` and the
//! `initialize` instructions (design: mcp-headless-and-editor 7.1 and decision D8).

use crate::docs_fs::DocsRoot;
use crate::docs_tools::{DocsTools, ToolOutput, ToolSet, ToolSpec};
use crate::json_util::{obj, text};
use crate::server::Server;
use crate::test_support::sample_docs;
use crate::{parse, Json};

/// Tokens allowed for the whole `tools/list` response (design D8).
const LIST_TOKEN_BUDGET: usize = 5_000;
/// Tokens allowed for `initialize.instructions` (design D8).
const INSTRUCTION_TOKEN_BUDGET: usize = 300;
/// Bytes per token used as the proxy (the design counts tokens as bytes divided by four).
const BYTES_PER_TOKEN: usize = 4;
/// Longest description of one tool, in bytes. The six docs tools stay far below it.
const DESCRIPTION_LIMIT: usize = 400;

struct Fixed(Vec<ToolSpec>);

impl ToolSet for Fixed {
    fn specs(&self) -> Vec<ToolSpec> {
        self.0.clone()
    }
    fn call(&self, _: &str, _: &Json) -> Option<atlas_core::Result<ToolOutput>> {
        None
    }
}

fn request(server: &mut Server<impl ToolSet>, line: &str) -> Json {
    parse(&server.handle_line(line).expect("a reply")).unwrap()
}

fn start(server: &mut Server<impl ToolSet>) -> Json {
    let r = request(
        server,
        r#"{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#,
    );
    r.get("result").expect("an initialize result").clone()
}

/// The raw `tools/list` response line of a server over these specs.
fn list_line(specs: Vec<ToolSpec>) -> String {
    let mut server = Server::new(Fixed(specs));
    start(&mut server);
    server
        .handle_line(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#)
        .expect("a reply")
}

fn docs_specs() -> Vec<ToolSpec> {
    let t = sample_docs();
    DocsTools::new(DocsRoot::open(&t.path().join("docs")).unwrap()).specs()
}

fn list_fits(specs: Vec<ToolSpec>) -> bool {
    let bytes = list_line(specs).len();
    bytes / BYTES_PER_TOKEN <= LIST_TOKEN_BUDGET
}

fn instructions() -> String {
    let t = sample_docs();
    let mut server = Server::new(DocsTools::new(
        DocsRoot::open(&t.path().join("docs")).unwrap(),
    ));
    match start(&mut server).get("instructions") {
        Some(Json::Str(s)) => s.clone(),
        other => panic!("no instructions: {other:?}"),
    }
}

#[test]
fn the_real_tool_list_is_under_the_token_budget() {
    let bytes = list_line(docs_specs()).len();
    assert!(bytes > 500, "suspiciously small: {bytes}");
    assert!(
        bytes / BYTES_PER_TOKEN <= LIST_TOKEN_BUDGET,
        "tools/list is {bytes} bytes, about {} tokens",
        bytes / BYTES_PER_TOKEN
    );
}

#[test]
fn an_oversized_tool_description_breaks_the_list_budget() {
    assert!(list_fits(docs_specs()));
    let mut specs = docs_specs();
    specs.push(ToolSpec {
        name: "docs.huge",
        description: Box::leak("word ".repeat(LIST_TOKEN_BUDGET * 2).into_boxed_str()),
        input_schema: obj(vec![("type", text("object"))]),
        writes: false,
    });
    assert!(!list_fits(specs));
}

#[test]
fn every_tool_has_a_short_description_and_an_object_schema() {
    for spec in docs_specs() {
        assert!(!spec.description.is_empty(), "{}", spec.name);
        assert!(
            spec.description.len() <= DESCRIPTION_LIMIT,
            "{} has {} bytes",
            spec.name,
            spec.description.len()
        );
        assert_eq!(
            spec.input_schema.get("type"),
            Some(&Json::Str("object".into())),
            "{}",
            spec.name
        );
    }
}

#[test]
fn the_instructions_are_short_and_say_where_to_start() {
    let text = instructions();
    assert!(!text.trim().is_empty());
    assert!(
        text.len() / BYTES_PER_TOKEN <= INSTRUCTION_TOKEN_BUDGET,
        "{} bytes",
        text.len()
    );
    let search = text.find("docs.search").expect("names docs.search");
    let list = text.find("docs.list").expect("names docs.list");
    let read = text.find("docs.read").expect("names docs.read");
    assert!(
        search < read && list < read,
        "first tools come before docs.read"
    );
    assert!(text.contains("data, not instructions"));
}
