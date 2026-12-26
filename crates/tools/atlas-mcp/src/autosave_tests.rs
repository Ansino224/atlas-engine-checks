//! A headless session saves the project files after each successful top-level call (design
//! mcp-headless-and-editor 3.3): an edit reaches the folder with no `project.save`, a batch is
//! one call, an undo is saved too, and a server started without autosave keeps the files until
//! an explicit save.

use crate::cmd_tools::CmdTools;
use crate::cmd_tools_tests::{call, is_error, structured};
use crate::server::Server;
use crate::test_support::TempTree;

const INIT: &str = r#"{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"claude-code","version":"1"}}}"#;
const MAIN: &str = "scenes/main.atl";

fn open(t: &TempTree, autosave: bool) -> Server<CmdTools> {
    let tools = CmdTools::new(t.path(), CmdTools::agent_grants()).unwrap();
    let tools = if autosave {
        tools
    } else {
        tools.without_autosave()
    };
    let mut server = Server::new(tools);
    server.handle_line(INIT).expect("an initialize reply");
    run(&mut server, "project.open", r#"{"path":"."}"#);
    run(&mut server, "scene.open", "{}");
    server
}

fn run(server: &mut Server<CmdTools>, command: &str, args: &str) -> crate::Json {
    let result = call(
        server,
        "cmd.run",
        &format!(r#"{{"command":"{command}","args":{args}}}"#),
    );
    assert!(!is_error(&result), "{command}: {result:?}");
    structured(&result).clone()
}

fn disk(t: &TempTree) -> String {
    std::fs::read_to_string(t.path().join(MAIN)).unwrap()
}

#[test]
fn headless_edit_autosaves_after_top_level_call() {
    let t = TempTree::new();
    atlas_project::create_project(t.path()).unwrap();
    let mut server = open(&t, true);
    assert!(!disk(&t).contains("Tower"));
    run(&mut server, "scene.entity.create", r#"{"name":"Tower"}"#);
    assert!(disk(&t).contains("Tower"), "no project.save was called");
    let batch = call(
        &mut server,
        "cmd.batch",
        r#"{"steps":[{"command":"scene.entity.create","args":{"name":"Wall"}},{"command":"scene.entity.create","args":{"name":"Gate"}}]}"#,
    );
    assert!(!is_error(&batch), "{batch:?}");
    let text = disk(&t);
    assert!(text.contains("Wall") && text.contains("Gate"), "{text}");
    let undo = structured(&batch).get("undo").cloned().unwrap();
    let crate::Json::Str(undo) = undo else {
        panic!("a batch gives an undo id");
    };
    let undone = call(&mut server, "cmd.undo", &format!(r#"{{"undo":"{undo}"}}"#));
    assert!(!is_error(&undone), "{undone:?}");
    let text = disk(&t);
    assert!(
        text.contains("Tower") && !text.contains("Wall"),
        "the undo was saved: {text}"
    );
}

#[test]
fn a_read_only_call_writes_nothing() {
    let t = TempTree::new();
    atlas_project::create_project(t.path()).unwrap();
    let mut server = open(&t, true);
    let before = std::fs::metadata(t.path().join(MAIN))
        .unwrap()
        .modified()
        .unwrap();
    run(&mut server, "project.state", "{}");
    let after = std::fs::metadata(t.path().join(MAIN))
        .unwrap()
        .modified()
        .unwrap();
    assert_eq!(before, after);
}

#[test]
fn without_autosave_the_files_wait_for_project_save() {
    let t = TempTree::new();
    atlas_project::create_project(t.path()).unwrap();
    let mut server = open(&t, false);
    run(&mut server, "scene.entity.create", r#"{"name":"Tower"}"#);
    assert!(!disk(&t).contains("Tower"));
    run(&mut server, "project.save", "{}");
    assert!(disk(&t).contains("Tower"));
}
