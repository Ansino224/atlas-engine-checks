//! A scene edited over the in-process JSON-RPC session: open, look, edit, save, close, reopen.

use crate::cmd_tools::CmdTools;
use crate::cmd_tools_tests::{array_of, call, code_of, is_error, session, str_of, structured};
use crate::server::Server;
use crate::test_support::TempTree;
use crate::Json;

const INIT: &str = r#"{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"claude-code","version":"1"}}}"#;
const MAIN: &str = "scenes/main.atl";

fn run(server: &mut Server<CmdTools>, command: &str, args: &str) -> Json {
    let result = call(
        server,
        "cmd.run",
        &format!(r#"{{"command":"{command}","args":{args}}}"#),
    );
    assert!(!is_error(&result), "{command}: {result:?}");
    structured(&result).get("value").unwrap().clone()
}

fn id_of(value: &Json) -> String {
    str_of(value, "id").to_owned()
}

/// A server that saves only on `project.save` (these tests are about the explicit save;
/// `autosave_tests` covers the default).
fn started(t: &TempTree) -> Server<CmdTools> {
    let tools = CmdTools::new(t.path(), CmdTools::agent_grants()).unwrap();
    let mut server = Server::new(tools.without_autosave());
    server.handle_line(INIT).expect("an initialize reply");
    server
}

fn manual() -> (TempTree, Server<CmdTools>) {
    let t = TempTree::new();
    atlas_project::create_project(t.path()).unwrap();
    let server = started(&t);
    (t, server)
}

#[test]
fn cmd_find_finds_the_scene_commands() {
    let (_t, mut server) = session();
    let result = call(
        &mut server,
        "cmd.find",
        r#"{"query":"scene entity","detail":"names"}"#,
    );
    let ids: Vec<&str> = array_of(structured(&result), "commands")
        .iter()
        .map(|h| str_of(h, "id"))
        .collect();
    for id in [
        "scene.entity.create",
        "scene.entity.delete",
        "scene.entity.rename",
        "scene.entity.reparent",
        "scene.entity.set",
    ] {
        assert!(ids.contains(&id), "{id} missing from {ids:?}");
    }
    let reads = call(
        &mut server,
        "cmd.find",
        r#"{"query":"scene","tier":"read","detail":"names"}"#,
    );
    let ids: Vec<&str> = array_of(structured(&reads), "commands")
        .iter()
        .map(|h| str_of(h, "id"))
        .collect();
    assert_eq!(
        ids,
        [
            "scene.changes",
            "scene.claims",
            "scene.component.get",
            "scene.entity.copy",
            "scene.entity.references",
            "scene.find",
            "scene.get",
            "scene.open"
        ]
    );
}

#[test]
fn scene_edit_save_reopen_gives_the_same_hash_through_mcp() {
    let (t, mut server) = manual();
    run(&mut server, "project.open", r#"{"path":"."}"#);
    let opened = run(&mut server, "scene.open", "{}");
    assert_eq!(str_of(&opened, "path"), MAIN);
    let clean_hash = str_of(&opened, "hash").to_owned();

    let door = id_of(&run(
        &mut server,
        "scene.entity.create",
        r#"{"name":"Door"}"#,
    ));
    let lamp = id_of(&run(
        &mut server,
        "scene.entity.create",
        r#"{"name":"Lamp"}"#,
    ));
    run(
        &mut server,
        "scene.entity.rename",
        &format!(r#"{{"id":"{lamp}","name":"Lantern"}}"#),
    );
    run(
        &mut server,
        "scene.entity.reparent",
        &format!(r#"{{"id":"{lamp}","parent":"{door}"}}"#),
    );
    run(
        &mut server,
        "scene.entity.set",
        &format!(r#"{{"id":"{door}","path":"hp","value":12}}"#),
    );
    let state = run(&mut server, "project.state", "{}");
    assert_eq!(state.get("dirty"), Some(&Json::Bool(true)));

    // The two made here and the template's five.
    let found = run(&mut server, "scene.find", "{}");
    assert_eq!(found.get("count"), Some(&Json::Int(7)));
    let got = run(&mut server, "scene.get", &format!(r#"{{"id":"{lamp}"}}"#));
    assert_eq!(str_of(&got, "name"), "Lantern");
    assert_eq!(str_of(&got, "parent"), door);
    let saved = run(&mut server, "project.save", "{}");
    assert_eq!(saved.get("saved"), Some(&Json::Bool(true)));
    let hash = str_of(&run(&mut server, "scene.find", "{}"), "hash").to_owned();
    assert_ne!(hash, clean_hash);
    let text = std::fs::read_to_string(t.path().join(MAIN)).unwrap();
    assert!(text.contains("Lantern") && text.contains(&door), "{text}");

    // Close the session (the lock goes with it) and open the folder again.
    drop(server);
    let mut again = started(&t);
    run(&mut again, "project.open", r#"{"path":"."}"#);
    let reopened = run(&mut again, "scene.open", "{}");
    assert_eq!(str_of(&reopened, "hash"), hash, "the same content hash");
    assert_eq!(reopened.get("entities"), Some(&Json::Int(7)));
    assert_eq!(std::fs::read_to_string(t.path().join(MAIN)).unwrap(), text);
}

/// The grouping calls of GR-2, in the order a person makes them in the Studio.
const GROUPING: [(&str, &str); 7] = [
    (
        "scene.entity.create",
        r#"{"name":"A","id":"ent_cubea","fields":{"transform":{"position":[10000.1,1.5,-10000.7],"rotation":[0.0,0.3826834323650898,0.0,0.9238795325112867],"scale":[2.0,0.5,1.25]}}}"#,
    ),
    (
        "scene.entity.create",
        r#"{"name":"B","id":"ent_cubeb","fields":{"transform":{"position":[10003.3,0.5,-9998.9]}}}"#,
    ),
    (
        "scene.group.create",
        r#"{"ids":["ent_cubea","ent_cubeb"],"id":"ent_crate"}"#,
    ),
    (
        "scene.group.pivot",
        r#"{"id":"ent_crate","transform":{"position":[10001.0,0.0,-10000.0]}}"#,
    ),
    (
        "scene.group.create",
        r#"{"ids":["ent_crate"],"kind":"folder","id":"ent_props"}"#,
    ),
    ("scene.group.ungroup", r#"{"id":"ent_crate"}"#),
    (
        "scene.entity.reparent",
        r#"{"id":"ent_cubea","parent":"ent_cubeb"}"#,
    ),
];

#[test]
fn group_commands_over_mcp_match_the_studio() {
    let (t, mut server) = manual();
    run(&mut server, "project.open", r#"{"path":"."}"#);
    run(&mut server, "scene.open", "{}");
    // The Studio calls the same registry in process, as a person.
    let studio_tree = TempTree::new();
    atlas_project::create_project(studio_tree.path()).unwrap();
    let mut registry = atlas_command::Registry::new();
    atlas_project::register(&mut registry).unwrap();
    let mut studio = atlas_command::Dispatcher::new(registry, atlas_command::HostKind::Headless);
    studio.set_default_grants(atlas_command::Grants::all());
    let mut host = atlas_project::ProjectHost::default();
    host.session = Some(atlas_project::Session::open(studio_tree.path()).unwrap());
    let person = atlas_command::Actor::person("studio").unwrap();
    let mut studio_run = |id: &str, args: &str| {
        let args = crate::cmd_json::to_value(&crate::json::parse(args).unwrap());
        studio
            .run(&mut host, &person, &atlas_command::Request::new(id, args))
            .unwrap();
        host.session
            .as_ref()
            .unwrap()
            .scene(MAIN)
            .unwrap()
            .text()
            .to_owned()
    };
    studio_run("scene.open", "{}");
    for (command, args) in GROUPING {
        run(&mut server, command, args);
        run(&mut server, "project.save", "{}");
        let studio_text = studio_run(command, args);
        assert_eq!(
            std::fs::read_to_string(t.path().join(MAIN)).unwrap(),
            studio_text,
            "after {command}"
        );
    }
    assert!(
        std::fs::read_to_string(t.path().join(MAIN))
            .unwrap()
            .contains("ent_props"),
        "the folder is in the saved scene"
    );
}

/// The placement calls of HO-2: a light that makes its section, an entity placed where a section
/// exists, Organise by Kind, and a move among siblings.
const PLACEMENT: [(&str, &str); 5] = [
    (
        "scene.entity.create",
        r#"{"name":"Lamp","id":"ent_lampx","fields":{"Light":{}},"place":"create"}"#,
    ),
    (
        "scene.entity.create",
        r#"{"name":"Second lamp","fields":{"Light":{}}}"#,
    ),
    ("scene.organise", "{}"),
    ("scene.entity.reparent", r#"{"id":"ent_lampx","index":0}"#),
    (
        "scene.entity.create",
        r#"{"name":"Box","fields":{"Look":{}},"place":"existing"}"#,
    ),
];

#[test]
fn placement_over_mcp_matches_the_studio() {
    let (t, mut server) = manual();
    run(&mut server, "project.open", r#"{"path":"."}"#);
    run(&mut server, "scene.open", "{}");
    let studio_tree = TempTree::new();
    atlas_project::create_project(studio_tree.path()).unwrap();
    let mut registry = atlas_command::Registry::new();
    atlas_project::register(&mut registry).unwrap();
    let mut studio = atlas_command::Dispatcher::new(registry, atlas_command::HostKind::Headless);
    studio.set_default_grants(atlas_command::Grants::all());
    let mut host = atlas_project::ProjectHost::default();
    host.session = Some(atlas_project::Session::open(studio_tree.path()).unwrap());
    let person = atlas_command::Actor::person("studio").unwrap();
    let mut studio_run = |id: &str, args: &str| {
        let args = crate::cmd_json::to_value(&crate::json::parse(args).unwrap());
        studio
            .run(&mut host, &person, &atlas_command::Request::new(id, args))
            .unwrap();
        host.session
            .as_ref()
            .unwrap()
            .scene(MAIN)
            .unwrap()
            .text()
            .to_owned()
    };
    studio_run("scene.open", "{}");
    for (command, args) in PLACEMENT {
        run(&mut server, command, args);
        run(&mut server, "project.save", "{}");
        let studio_text = studio_run(command, args);
        assert_eq!(
            std::fs::read_to_string(t.path().join(MAIN)).unwrap(),
            studio_text,
            "after {command}"
        );
    }
    let text = std::fs::read_to_string(t.path().join(MAIN)).unwrap();
    for section in ["\"World\"", "\"Lighting\"", "\"Cameras\""] {
        assert!(text.contains(section), "{section} in {text}");
    }
}

#[test]
fn cmd_batch_edits_scenes_atomically() {
    let (t, mut server) = manual();
    run(&mut server, "project.open", r#"{"path":"."}"#);
    run(&mut server, "scene.open", "{}");
    let before = std::fs::read_to_string(t.path().join(MAIN)).unwrap();
    let hash = str_of(&run(&mut server, "scene.find", "{}"), "hash").to_owned();
    let result = call(
        &mut server,
        "cmd.batch",
        r#"{"steps":[
            {"command":"scene.entity.create","args":{"name":"A","id":"ent_aaaaa"}},
            {"command":"scene.entity.create","args":{"name":"B","id":"ent_bbbbb","parent":"ent_aaaaa"}},
            {"command":"scene.entity.rename","args":{"id":"ent_nothing","name":"x"}}]}"#,
    );
    assert_eq!(code_of(&result), "ATL-CMD-0010");
    let after = run(&mut server, "scene.find", "{}");
    assert_eq!(
        str_of(&after, "hash"),
        hash,
        "the first two steps were rolled back"
    );
    assert_eq!(
        after.get("count"),
        Some(&Json::Int(5)),
        "only the template's entities"
    );
    let ok = call(
        &mut server,
        "cmd.batch",
        r#"{"steps":[
            {"command":"scene.entity.create","args":{"name":"A","id":"ent_aaaaa"}},
            {"command":"scene.entity.create","args":{"name":"B","id":"ent_bbbbb","parent":"ent_aaaaa"}}]}"#,
    );
    assert!(!is_error(&ok), "{ok:?}");
    assert_eq!(
        run(&mut server, "scene.find", "{}").get("count"),
        Some(&Json::Int(7))
    );
    assert_eq!(
        std::fs::read_to_string(t.path().join(MAIN)).unwrap(),
        before,
        "nothing saved yet"
    );
}
