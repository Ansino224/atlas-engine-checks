//! `feedback.write`: the agent's opinion of the engine, one versioned `.atl` file per note under
//! the project's `.atlas/feedback/`; this crate never sends it (L-mcp-07; `atlas feedback push`
//! in atlas-cli does, L-mcp-12).

use crate::cmd_tools::CmdTools;
use crate::cmd_tools_tests::{call, code_of, is_error, str_of, structured};
use crate::feedback::{feedback_of, redact, utc_text, Feedback, FEEDBACK_FOLDER};
use crate::server::Server;
use crate::test_support::TempTree;
use crate::Json;

const INIT: &str = r#"{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"critic","version":"1"}}}"#;

fn write(server: &mut Server<CmdTools>, args: &str) -> Json {
    call(
        server,
        "cmd.run",
        &format!(r#"{{"command":"feedback.write","args":{args}}}"#),
    )
}

#[test]
fn feedback_write_stores_under_the_project() {
    let t = TempTree::new();
    atlas_project::create_project(t.path()).unwrap();
    let tools = CmdTools::new(t.path(), CmdTools::agent_grants()).unwrap();
    let mut server = Server::new(tools);
    server.handle_line(INIT).unwrap();
    let open = call(
        &mut server,
        "cmd.run",
        r#"{"command":"project.open","args":{"path":"."}}"#,
    );
    assert!(!is_error(&open), "{open:?}");

    // The actor is the connection's, whatever the arguments say.
    let args = r#"{"kind":"bug","title":"scene.open needs a path","body":"It cost me **two** calls. Key sk-abcdefghijklmnopqrstuvwxyz0123 at C:\\Users\\me\\x.atl","actor":"person:owner"}"#;
    let done = write(&mut server, args);
    assert!(!is_error(&done), "{done:?}");
    let value = structured(&done).get("value").unwrap();
    let id = str_of(value, "id").to_owned();
    assert!(id.starts_with("f-") && id.len() == 18, "{id}");
    let path = str_of(value, "path").to_owned();
    assert_eq!(path, format!("{FEEDBACK_FOLDER}/{id}.atl"));
    assert_eq!(value.get("redacted"), Some(&Json::Int(2)));
    assert_eq!(value.get("duplicate"), Some(&Json::Bool(false)));

    let text = std::fs::read_to_string(t.path().join(&path)).unwrap();
    let note: Feedback = feedback_of(&path, &text).unwrap();
    assert_eq!(note.id, id);
    assert_eq!(note.actor, "agent:mcp-critic");
    assert_eq!(note.kind, "bug");
    assert_eq!(note.title, "scene.open needs a path");
    assert!(note.body.starts_with("It cost me **two** calls."));
    assert!(
        !note.body.contains("sk-abc") && !note.body.contains("Users"),
        "{}",
        note.body
    );
    assert!(!note.sent);
    assert!(
        note.time.ends_with('Z') && note.time.len() == 20,
        "{}",
        note.time
    );

    // The same note again is the same file.
    let again = write(&mut server, args);
    let value = structured(&again).get("value").unwrap();
    assert_eq!(str_of(value, "id"), id);
    assert_eq!(value.get("duplicate"), Some(&Json::Bool(true)));

    // Refusals name the field.
    for (args, field) in [
        (r#"{"kind":"rant","title":"t","body":"b"}"#, "kind"),
        (r#"{"kind":"idea","title":"","body":"b"}"#, "title"),
        (
            r#"{"kind":"idea","title":"two\nlines","body":"b"}"#,
            "title",
        ),
    ] {
        let refused = write(&mut server, args);
        assert_eq!(code_of(&refused), "ATL-MCP-0012", "{args}");
        assert!(
            str_of(structured(&refused), "message").contains(field),
            "{refused:?}"
        );
    }
    let big = format!(
        r#"{{"kind":"idea","title":"t","body":"{}"}}"#,
        "a".repeat(6 * 1024 + 1)
    );
    assert_eq!(code_of(&write(&mut server, &big)), "ATL-MCP-0012");
    let entries = std::fs::read_dir(t.path().join(FEEDBACK_FOLDER))
        .unwrap()
        .count();
    assert_eq!(entries, 1, "refused notes write nothing");
}

#[test]
fn redaction_hides_keys_and_absolute_paths_only() {
    let (text, n) = redact(
        "see /home/ana/game and C:/work/x and \\\\server\\share and ghp_0123456789abcdefABCDEF0123",
    );
    assert_eq!(text, "see [path] and [path] and [path] and [key]");
    assert_eq!(n, 4);
    let plain = "scene.entity.create took 3 calls; see docs/modules/atlas-mcp.md and a/b";
    assert_eq!(redact(plain), (plain.to_owned(), 0));
}

#[test]
fn utc_text_is_the_civil_date() {
    assert_eq!(utc_text(0), "1970-01-01T00:00:00Z");
    assert_eq!(utc_text(951_782_400), "2000-02-29T00:00:00Z");
    assert_eq!(utc_text(1_795_000_000), "2026-11-18T11:06:40Z");
}
