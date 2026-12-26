//! Tests for the `docs.*` tools.

use crate::docs_fs::DocsRoot;
use crate::docs_tools::{DocsTools, ToolOutput, ToolSet};
use crate::test_support::{sample_docs, TempTree};
use crate::{parse, Json};

fn tools(t: &TempTree) -> DocsTools {
    DocsTools::new(DocsRoot::open(&t.path().join("docs")).unwrap())
}

fn call(tools: &DocsTools, name: &str, args: &str) -> atlas_core::Result<ToolOutput> {
    tools
        .call(name, &parse(args).unwrap())
        .unwrap_or_else(|| panic!("unknown tool {name}"))
}

fn structured(out: atlas_core::Result<ToolOutput>) -> Json {
    out.unwrap().structured.expect("structured content")
}

fn field<'a>(v: &'a Json, key: &str) -> &'a Json {
    v.get(key)
        .unwrap_or_else(|| panic!("missing {key} in {v:?}"))
}

fn items<'a>(v: &'a Json, key: &str) -> &'a [Json] {
    match field(v, key) {
        Json::Array(a) => a,
        other => panic!("{key} is {other:?}"),
    }
}

fn s(v: &Json) -> &str {
    match v {
        Json::Str(x) => x,
        other => panic!("not a string: {other:?}"),
    }
}

#[test]
fn the_tools_are_declared_read_only_with_schemas() {
    let t = sample_docs();
    let specs = tools(&t).specs();
    let names: Vec<&str> = specs.iter().map(|x| x.name).collect();
    assert_eq!(
        names,
        [
            "docs.list",
            "docs.read",
            "docs.search",
            "docs.crates",
            "docs.error",
            "docs.settings"
        ]
    );
    for spec in &specs {
        assert!(!spec.description.is_empty());
        let json = spec.to_json();
        assert_eq!(s(field(&json, "name")), spec.name);
        let schema = field(&json, "inputSchema");
        assert_eq!(s(field(schema, "type")), "object");
        assert_eq!(field(schema, "additionalProperties"), &Json::Bool(false));
        let hint = field(&json, "annotations");
        assert_eq!(field(hint, "readOnlyHint"), &Json::Bool(true));
    }
    let read = specs
        .iter()
        .find(|x| x.name == "docs.read")
        .unwrap()
        .to_json();
    let required = items(field(&read, "inputSchema"), "required");
    assert_eq!(required, [Json::Str("path".into())]);
}

#[test]
fn an_unknown_tool_is_none() {
    let t = sample_docs();
    assert!(tools(&t)
        .call("docs.nothing", &Json::Object(vec![]))
        .is_none());
}

#[test]
fn list_returns_documents_and_filters_by_kind() {
    let t = sample_docs();
    let tl = tools(&t);
    let all = structured(call(&tl, "docs.list", "{}"));
    assert_eq!(field(&all, "total"), &Json::Int(7));
    let docs = items(&all, "documents");
    assert_eq!(docs.len(), 7);
    assert_eq!(s(field(&docs[0], "path")), "adr/0001-first.md");
    assert_eq!(s(field(&docs[0], "kind")), "adr");
    assert_eq!(s(field(&docs[0], "title")), "ADR 0001: first decision");
    assert_eq!(s(field(&docs[0], "id")), "adr/0001-first");
    let modules = structured(call(&tl, "docs.list", r#"{"kind":"module"}"#));
    assert_eq!(items(&modules, "documents").len(), 2);
    assert_eq!(field(&modules, "total"), &Json::Int(2));
}

#[test]
fn list_pages_with_limit_and_offset() {
    let t = sample_docs();
    let tl = tools(&t);
    let page = structured(call(&tl, "docs.list", r#"{"limit":2,"offset":1}"#));
    let docs = items(&page, "documents");
    assert_eq!(docs.len(), 2);
    assert_eq!(s(field(&docs[0], "path")), "design/studio/studio-mcp.md");
    assert_eq!(field(&page, "next_offset"), &Json::Int(3));
    let last = structured(call(&tl, "docs.list", r#"{"limit":10,"offset":5}"#));
    assert_eq!(items(&last, "documents").len(), 2);
    assert_eq!(field(&last, "next_offset"), &Json::Null);
    let beyond = structured(call(&tl, "docs.list", r#"{"offset":99}"#));
    assert!(items(&beyond, "documents").is_empty());
}

fn argument_error(r: atlas_core::Result<ToolOutput>) -> String {
    let e = r.unwrap_err().to_string();
    assert!(e.contains("ATL-MCP-0007"), "{e}");
    e
}

#[test]
fn bad_arguments_are_reported_by_name() {
    let t = sample_docs();
    let tl = tools(&t);
    for (name, args, culprit) in [
        ("docs.list", r#"{"kind":"nonsense"}"#, "kind"),
        ("docs.list", r#"{"kind":5}"#, "kind"),
        ("docs.list", r#"{"limit":0}"#, "limit"),
        ("docs.list", r#"{"limit":-1}"#, "limit"),
        ("docs.list", r#"{"limit":2001}"#, "limit"),
        ("docs.list", r#"{"limit":1.5}"#, "limit"),
        ("docs.list", r#"{"limit":"3"}"#, "limit"),
        ("docs.list", r#"{"offset":-1}"#, "offset"),
        ("docs.list", r#"{"extra":1}"#, "extra"),
        ("docs.read", "{}", "path"),
        ("docs.read", r#"{"path":5}"#, "path"),
        ("docs.read", r#"{"path":"a","max_bytes":0}"#, "max_bytes"),
        (
            "docs.read",
            r#"{"path":"a","max_bytes":262145}"#,
            "max_bytes",
        ),
        ("docs.search", "{}", "query"),
        ("docs.search", r#"{"query":"x","limit":51}"#, "limit"),
        ("docs.error", "{}", "code"),
        ("docs.error", r#"{"code":"nonsense"}"#, "code"),
        ("docs.error", r#"{"code":"ATL-SIM-12"}"#, "code"),
        ("docs.settings", r#"{"key":3}"#, "key"),
        ("docs.crates", r#"{"a":1}"#, "a"),
    ] {
        let message = argument_error(call(&tl, name, args));
        assert!(message.contains(culprit), "{name} {args}: {message}");
    }
}

#[test]
fn limit_bounds_are_inclusive() {
    let t = sample_docs();
    let tl = tools(&t);
    assert!(call(&tl, "docs.list", r#"{"limit":1}"#).is_ok());
    assert!(call(&tl, "docs.list", r#"{"limit":2000}"#).is_ok());
    assert!(call(&tl, "docs.search", r#"{"query":"snow","limit":50}"#).is_ok());
    assert!(call(
        &tl,
        "docs.read",
        r#"{"path":"modules/atlas-beta","max_bytes":1}"#
    )
    .is_ok());
    assert!(call(
        &tl,
        "docs.read",
        r#"{"path":"modules/atlas-beta","max_bytes":262144}"#
    )
    .is_ok());
}

#[test]
fn read_returns_the_text_and_its_metadata() {
    let t = sample_docs();
    let out = call(
        &tools(&t),
        "docs.read",
        r#"{"path":"design/studio/studio-mcp.md"}"#,
    )
    .unwrap();
    assert_eq!(
        out.text,
        "# Studio MCP\n\nThe server reads the snow map.\nSecond line about Snow.\n"
    );
    let meta = out.structured.unwrap();
    assert_eq!(s(field(&meta, "path")), "design/studio/studio-mcp.md");
    assert_eq!(s(field(&meta, "title")), "Studio MCP");
    assert_eq!(s(field(&meta, "kind")), "design");
    assert_eq!(field(&meta, "total_lines"), &Json::Int(4));
    assert_eq!(field(&meta, "first_line"), &Json::Int(1));
    assert_eq!(field(&meta, "last_line"), &Json::Int(4));
    assert_eq!(field(&meta, "truncated"), &Json::Bool(false));
    assert_eq!(field(&meta, "next_line"), &Json::Null);
}

#[test]
fn read_takes_a_line_range_and_a_byte_cap() {
    let t = sample_docs();
    let tl = tools(&t);
    let out = call(
        &tl,
        "docs.read",
        r#"{"path":"design/studio/studio-mcp","start_line":3,"end_line":3}"#,
    )
    .unwrap();
    assert_eq!(out.text, "The server reads the snow map.\n");
    let capped = call(
        &tl,
        "docs.read",
        r#"{"path":"design/studio/studio-mcp","max_bytes":20}"#,
    )
    .unwrap();
    let meta = capped.structured.unwrap();
    assert_eq!(field(&meta, "truncated"), &Json::Bool(true));
    assert_eq!(field(&meta, "next_line"), &Json::Int(3));
    assert_eq!(capped.text, "# Studio MCP\n\n");
}

#[test]
fn read_refuses_paths_outside_the_folder_and_missing_documents() {
    let t = sample_docs();
    let tl = tools(&t);
    let e = call(&tl, "docs.read", r#"{"path":"../Cargo.toml"}"#).unwrap_err();
    assert!(e.to_string().contains("ATL-MCP-0004"));
    let e = call(&tl, "docs.read", r#"{"path":"modules/missing"}"#).unwrap_err();
    assert!(e.to_string().contains("ATL-MCP-0005"));
}

#[test]
fn search_returns_ranked_hits_with_snippets() {
    let t = sample_docs();
    let out = structured(call(&tools(&t), "docs.search", r#"{"query":"snow"}"#));
    assert_eq!(field(&out, "count"), &Json::Int(2));
    let hits = items(&out, "results");
    assert_eq!(s(field(&hits[0], "path")), "design/studio/studio-mcp.md");
    assert_eq!(
        s(field(&hits[0], "snippet")),
        "The server reads the snow map."
    );
    assert_eq!(field(&hits[0], "line"), &Json::Int(3));
    assert!(matches!(field(&hits[0], "score"), Json::Int(n) if *n > 0));
    let only = structured(call(
        &tools(&t),
        "docs.search",
        r#"{"query":"snow","kind":"module","limit":5}"#,
    ));
    assert_eq!(items(&only, "results").len(), 1);
}

#[test]
fn search_defaults_to_ten_results() {
    let t = TempTree::new();
    for i in 0..15 {
        t.file(&format!("docs/modules/m{i:02}.md"), "# M\nword\n");
    }
    let out = structured(call(&tools(&t), "docs.search", r#"{"query":"word"}"#));
    assert_eq!(items(&out, "results").len(), 10);
}

#[test]
fn crates_lists_the_workspace() {
    let t = sample_docs();
    let out = structured(call(&tools(&t), "docs.crates", "{}"));
    assert_eq!(field(&out, "count"), &Json::Int(3));
    let list = items(&out, "crates");
    assert_eq!(s(field(&list[0], "name")), "atlas-alpha");
    assert_eq!(field(&list[0], "tier"), &Json::Int(0));
    assert_eq!(s(field(&list[0], "family")), "core");
    assert_eq!(s(field(&list[0], "status")), "stable");
    assert_eq!(s(field(&list[0], "module")), "modules/atlas-alpha.md");
    assert_eq!(field(&list[2], "module"), &Json::Null);
}

#[test]
fn error_returns_the_page_of_a_code() {
    let t = sample_docs();
    let tl = tools(&t);
    let out = call(&tl, "docs.error", r#"{"code":"ATL-SIM-0008"}"#).unwrap();
    assert!(out.text.contains("The ordering constraints form a cycle."));
    let meta = out.structured.unwrap();
    assert_eq!(s(field(&meta, "code")), "ATL-SIM-0008");
    assert_eq!(s(field(&meta, "path")), "errors/codes/ATL-SIM-0008.md");
    let lower = call(&tl, "docs.error", r#"{"code":" atl-sim-0008 "}"#).unwrap();
    assert_eq!(lower.text, out.text);
    let e = call(&tl, "docs.error", r#"{"code":"ATL-SIM-0999"}"#).unwrap_err();
    assert!(e.to_string().contains("ATL-MCP-0005"));
}

#[test]
fn settings_are_listed_by_group_or_shown_by_key() {
    let t = sample_docs();
    let tl = tools(&t);
    let groups = structured(call(&tl, "docs.settings", "{}"));
    let g = items(&groups, "groups");
    assert_eq!(g.len(), 2);
    assert_eq!(s(field(&g[0], "group")), "boot");
    assert_eq!(field(&g[0], "count"), &Json::Int(2));
    assert_eq!(
        items(&g[0], "keys"),
        [Json::Str("boot.seed".into()), Json::Str("boot.mode".into())]
    );
    let one = structured(call(&tl, "docs.settings", r#"{"key":"boot.mode"}"#));
    let rows = items(&one, "settings");
    assert_eq!(rows.len(), 1);
    assert_eq!(s(field(&rows[0], "key")), "boot.mode");
    assert_eq!(s(field(&rows[0], "default")), "a");
    assert_eq!(s(field(&rows[0], "description")), "Mode: `a` | `b`");
    let group = structured(call(&tl, "docs.settings", r#"{"group":"collision"}"#));
    assert_eq!(items(&group, "settings").len(), 1);
    let e = call(&tl, "docs.settings", r#"{"key":"nope.nope"}"#).unwrap_err();
    assert!(e.to_string().contains("ATL-MCP-0005"));
}

#[test]
fn the_text_of_a_json_tool_is_the_same_data_as_its_structure() {
    let t = sample_docs();
    let out = call(&tools(&t), "docs.crates", "{}").unwrap();
    assert_eq!(parse(&out.text).unwrap(), out.structured.unwrap());
}

#[test]
fn list_defaults_to_twenty_five_rows() {
    let t = TempTree::new();
    for i in 0..30 {
        t.file(&format!("docs/modules/m{i:02}.md"), "# M\nword\n");
    }
    let out = structured(call(&tools(&t), "docs.list", "{}"));
    assert_eq!(items(&out, "documents").len(), 25);
    assert_eq!(field(&out, "total"), &Json::Int(30));
    assert_eq!(field(&out, "next_offset"), &Json::Int(25));
}

#[test]
fn read_defaults_to_sixteen_kibibytes() {
    let t = TempTree::new();
    let body = "# Big\n".to_owned() + &"0123456789abcdef\n".repeat(2000);
    t.file("docs/modules/big.md", &body);
    let out = call(&tools(&t), "docs.read", r#"{"path":"modules/big"}"#).unwrap();
    let meta = out.structured.unwrap();
    assert_eq!(field(&meta, "truncated"), &Json::Bool(true));
    assert!(out.text.len() <= 16 << 10, "{}", out.text.len());
    assert!(out.text.len() > (16 << 10) - 20, "{}", out.text.len());
}
