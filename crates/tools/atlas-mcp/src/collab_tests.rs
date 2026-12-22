//! Several connections on one project session (design mcp-headless-and-editor rule L6 and
//! co-editing-with-agents sections 3 and 7): one actor per connection named through
//! `client.hello`, an agent edit seen by the other connection, a stale write refused with
//! `ATL-COLLAB-0002`, and the headless and the editor host saving the same bytes.

use std::path::Path;

use atlas_command::{Actor, Dispatcher, Grants, HostKind, Registry, Request, Tier};
use atlas_project::{register, ProjectHost};
use atlas_reflect::Value;

use crate::cmd_tools::CmdTools;
use crate::cmd_tools_tests::{call, code_of, is_error, str_of, structured};
use crate::server::Server;
use crate::test_support::TempTree;
use crate::Json;

const SCENE: &str = "scenes/main.atl";

fn init(client: &str) -> String {
    format!(
        r#"{{"jsonrpc":"2.0","id":0,"method":"initialize","params":{{"protocolVersion":"2025-06-18","capabilities":{{}},"clientInfo":{{"name":"{client}","version":"1"}}}}}}"#
    )
}

fn connect(tools: CmdTools, client: &str) -> Server<CmdTools> {
    let mut server = Server::new(tools);
    server
        .handle_line(&init(client))
        .expect("an initialize reply");
    server
}

/// The first connection on a new project (saves only on `project.save`).
fn first(t: &TempTree, client: &str) -> Server<CmdTools> {
    let tools = CmdTools::new(t.path(), CmdTools::agent_grants()).unwrap();
    connect(tools.without_autosave(), client)
}

/// Another connection on the same session.
fn another(server: &Server<CmdTools>, client: &str) -> Server<CmdTools> {
    connect(server.tools().connect().unwrap(), client)
}

/// The structured result of a `cmd.run` (errors included).
fn try_run(server: &mut Server<CmdTools>, command: &str, args: &str) -> Json {
    call(
        server,
        "cmd.run",
        &format!(r#"{{"command":"{command}","args":{args}}}"#),
    )
}

fn run(server: &mut Server<CmdTools>, command: &str, args: &str) -> Json {
    let result = try_run(server, command, args);
    assert!(!is_error(&result), "{command} {args}: {result:?}");
    structured(&result).clone()
}

fn int_of(value: &Json, key: &str) -> i64 {
    match value.get(key) {
        Some(Json::Int(n)) => *n,
        other => panic!("{key} is not an integer in {value:?}: {other:?}"),
    }
}

fn hello(server: &mut Server<CmdTools>, label: &str) -> Json {
    let result = call(
        server,
        "client.hello",
        &format!(r#"{{"label":"{label}","task":"level"}}"#),
    );
    assert!(!is_error(&result), "{result:?}");
    structured(&result).clone()
}

#[test]
fn one_actor_per_connection_via_hello() {
    let t = TempTree::new();
    atlas_project::create_project(t.path()).unwrap();
    let mut a = first(&t, "claude-code");
    let mut b = another(&a, "claude-code");
    let a_hello = hello(&mut a, "builder");
    let b_hello = hello(&mut b, "builder");
    assert_eq!(str_of(&a_hello, "actor"), "agent:mcp-builder");
    assert_eq!(
        str_of(&b_hello, "actor"),
        "agent:mcp-builder-2",
        "never shared"
    );
    assert_eq!(str_of(&b_hello, "label"), "builder");
    assert_eq!(str_of(&b_hello, "task"), "level");
    run(&mut a, "project.open", r#"{"path":"."}"#);
    run(&mut a, "scene.open", "{}");
    let made = run(&mut a, "scene.entity.create", r#"{"name":"Door"}"#);
    assert_eq!(str_of(&made, "actor"), "agent:mcp-builder");
    let theirs = run(&mut b, "scene.entity.create", r#"{"name":"Gate"}"#);
    assert_eq!(str_of(&theirs, "actor"), "agent:mcp-builder-2");
    // Undo is per actor, so per connection: A's second step is not B's to take back.
    let door = str_of(made.get("value").unwrap(), "id").to_owned();
    let renamed = run(
        &mut a,
        "scene.entity.rename",
        &format!(r#"{{"id":"{door}","name":"Big door"}}"#),
    );
    let undo = str_of(&renamed, "undo").to_owned();
    assert_eq!(undo, "u2");
    let refused = call(&mut b, "cmd.undo", &format!(r#"{{"undo":"{undo}"}}"#));
    assert_eq!(code_of(&refused), "ATL-CMD-0011");
    // After its first command a connection keeps its actor: a new label renames nothing.
    let again = hello(&mut a, "other");
    assert_eq!(str_of(&again, "actor"), "agent:mcp-builder");
    assert_eq!(str_of(&again, "label"), "other");
    // Without a hello, two clients of the same name still get two actors.
    let mut third = another(&a, "claude-code");
    let state = run(&mut third, "project.state", "{}");
    let id = str_of(&state, "actor");
    assert!(id.starts_with("agent:mcp-claude-code"), "{id}");
    assert!(
        id != "agent:mcp-builder" && id != "agent:mcp-builder-2",
        "{id}"
    );
    let mut fourth = another(&a, "claude-code");
    assert_ne!(
        str_of(&run(&mut fourth, "project.state", "{}"), "actor"),
        id
    );
    // A client with no usable name keeps the actor given at connect, still its own.
    let mut nameless = another(&a, " ");
    let mut other = another(&a, " ");
    let first_id = str_of(&run(&mut nameless, "project.state", "{}"), "actor").to_owned();
    let second_id = str_of(&run(&mut other, "project.state", "{}"), "actor").to_owned();
    // `agent:mcp` is one of them: the first connection left it when it said its name.
    assert!(first_id.starts_with("agent:mcp"), "{first_id}");
    assert!(
        first_id != id && !first_id.contains("builder"),
        "{first_id}"
    );
    assert_ne!(first_id, second_id);
}

#[test]
fn two_hosts_see_agent_edit_and_refuse_stale_write() {
    let t = TempTree::new();
    atlas_project::create_project(t.path()).unwrap();
    let mut a = first(&t, "agent-a");
    let mut b = another(&a, "agent-b");
    run(&mut a, "project.open", r#"{"path":"."}"#);
    run(&mut a, "scene.open", "{}");
    let made = run(&mut a, "scene.entity.create", r#"{"name":"Door"}"#);
    let door = str_of(made.get("value").unwrap(), "id").to_owned();
    // B reads the door at the revision it was made in.
    let read = run(&mut b, "scene.get", &format!(r#"{{"id":"{door}"}}"#));
    let seen = int_of(read.get("value").unwrap(), "revision");
    // A renames it; B sees who changed what through the change stream.
    run(
        &mut a,
        "scene.entity.rename",
        &format!(r#"{{"id":"{door}","name":"Gate"}}"#),
    );
    // A write from B's old read is refused, explicit or by the agent default.
    for args in [
        format!(r#"{{"id":"{door}","name":"Mine","expect_rev":{seen}}}"#),
        format!(r#"{{"id":"{door}","name":"Mine"}}"#),
    ] {
        let refused = try_run(&mut b, "scene.entity.rename", &args);
        assert_eq!(code_of(&refused), "ATL-COLLAB-0002", "{args}");
        let message = str_of(structured(&refused), "message");
        assert!(
            message.contains(&door) && message.contains(&format!("revision {}", seen + 1)),
            "{message}"
        );
    }
    let changes = run(&mut b, "scene.changes", &format!(r#"{{"since":{seen}}}"#));
    let Some(Json::Array(records)) = changes.get("value").and_then(|v| v.get("changes")) else {
        panic!("{changes:?}");
    };
    assert_eq!(records.len(), 1);
    assert_eq!(str_of(&records[0], "actor"), "agent:mcp-agent-a");
    let now = run(&mut b, "scene.get", &format!(r#"{{"id":"{door}"}}"#));
    assert_eq!(str_of(now.get("value").unwrap(), "name"), "Gate");
    // Having read the change, B writes; now A's old read is the stale one.
    let current = int_of(now.get("value").unwrap(), "revision");
    run(
        &mut b,
        "scene.entity.rename",
        &format!(r#"{{"id":"{door}","name":"Mine","expect_rev":{current}}}"#),
    );
    let late = try_run(
        &mut a,
        "scene.entity.rename",
        &format!(r#"{{"id":"{door}","name":"Again"}}"#),
    );
    assert_eq!(code_of(&late), "ATL-COLLAB-0002");
    let text = std::fs::read_to_string(t.path().join(SCENE)).unwrap();
    assert!(!text.contains("Mine"), "nothing saved yet: {text}");
    run(&mut a, "project.save", "{}");
    let text = std::fs::read_to_string(t.path().join(SCENE)).unwrap();
    assert!(text.contains("Mine") && !text.contains("Again"), "{text}");
}

/// Copies the project files (not the session state folder).
fn copy_project(from: &Path, to: &Path) {
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name();
        if name == ".atlas" {
            continue;
        }
        let target = to.join(&name);
        if entry.file_type().unwrap().is_dir() {
            std::fs::create_dir_all(&target).unwrap();
            copy_project(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// The script both hosts run: (command, arguments as JSON) with `{id}` for the first entity.
const SCRIPT: [(&str, &str); 6] = [
    (
        "scene.entity.create",
        r#"{"name":"Ground","id":"ent_ground"}"#,
    ),
    (
        "scene.entity.create",
        r#"{"name":"Crate","parent":"ent_ground","fields":{"transform":{"position":[0.0,1.0,0.0]}}}"#,
    ),
    (
        "scene.entity.rename",
        r#"{"id":"ent_ground","name":"Floor","expect_rev":1}"#,
    ),
    ("scene.entity.duplicate", r#"{"id":"ent_ground"}"#),
    ("scene.entity.move", r#"{"id":"ent_ground","index":0}"#),
    ("project.save", "{}"),
];

/// The editor host of the Studio (`HostKind::Editor`, the person actor) running the script.
fn editor_host(dir: &Path) -> (String, String) {
    let mut registry = Registry::new();
    register(&mut registry).unwrap();
    let mut dispatcher = Dispatcher::new(registry, HostKind::Editor);
    let person = Actor::person("studio").unwrap();
    dispatcher.set_grants(&person, Grants::read_only().with(Tier::Edit));
    let mut host = ProjectHost::default();
    atlas_scene::engine_components(&mut crate::cmd_tools::EngineTypes(&mut host.components));
    let mut go = |id: &str, args: Value| {
        dispatcher
            .run(&mut host, &person, &Request::new(id, args))
            .unwrap_or_else(|e| panic!("{id}: {e}"))
            .value
    };
    let path = Value::Str(dir.display().to_string());
    go("project.open", Value::Struct(vec![("path".into(), path)]));
    go("scene.open", Value::Struct(Vec::new()));
    for (command, args) in SCRIPT {
        go(
            command,
            crate::cmd_json::to_value(&crate::parse(args).unwrap()),
        );
    }
    let state = go("project.state", Value::Struct(Vec::new()));
    let Some(Value::Str(hash)) = state.field("hash") else {
        panic!("{state:?}");
    };
    (
        hash.clone(),
        std::fs::read_to_string(dir.join(SCENE)).unwrap(),
    )
}

#[test]
fn two_hosts_same_hash_after_both_save() {
    let headless = TempTree::new();
    atlas_project::create_project(headless.path()).unwrap();
    let editor = TempTree::new();
    copy_project(headless.path(), editor.path());
    let mut a = first(&headless, "agent-a");
    let mut b = another(&a, "agent-b");
    run(&mut a, "project.open", r#"{"path":"."}"#);
    run(&mut a, "scene.open", "{}");
    for (command, args) in SCRIPT {
        run(&mut a, command, args);
    }
    // The second connection sees the saved state of the first one's work.
    let state = run(&mut b, "project.state", "{}");
    let hash = str_of(state.get("value").unwrap(), "hash").to_owned();
    let text = std::fs::read_to_string(headless.path().join(SCENE)).unwrap();
    assert!(text.contains("Floor (2)"), "{text}");
    let (editor_hash, editor_text) = editor_host(editor.path());
    assert_eq!(editor_text, text, "the same bytes on disk");
    assert_eq!(editor_hash, hash, "the same project content hash");
}

#[test]
fn a_connection_that_ends_leaves_nothing_but_the_id_it_used() {
    let t = TempTree::new();
    atlas_project::create_project(t.path()).unwrap();
    let first = first(&t, "one");
    let before = first.tools().actors();
    for _ in 0..50 {
        let server = another(&first, "guest");
        assert_eq!(first.tools().actors(), before + 1, "one id each");
        drop(server);
    }
    assert_eq!(first.tools().actors(), before);
    let mut busy = another(&first, "guest");
    run(&mut busy, "project.open", r#"{"path":"."}"#);
    drop(busy);
    let again = another(&first, "guest");
    assert_eq!(
        first.tools().actors(),
        before + 2,
        "a used id is not given again"
    );
    drop(again);
}
