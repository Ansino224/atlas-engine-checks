//! Old feedback notes keep loading (docs/design/foundations/format-upgrades.md): every fixture
//! under `tests/fixtures/formats/feedback/v<N>/` is read, written and read again.

#![expect(
    clippy::unwrap_used,
    reason = "a test unwraps what its own fixtures must give"
)]

use std::path::Path;

use atlas_mcp::{feedback_of, feedback_text, FEEDBACK_VERSION};

fn fixture(version: u32, file: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/formats/feedback")
        .join(format!("v{version}"))
        .join(file);
    std::fs::read_to_string(path).unwrap()
}

#[test]
fn old_feedback_fixtures_load() {
    let text = fixture(1, "note.atl");
    let note = feedback_of("note.atl", &text).unwrap();
    assert_eq!(note.id, "f-0123456789abcdef");
    assert_eq!(note.kind, "missing");
    assert_eq!(note.actor, "agent:mcp-claude-code");
    assert!(note.body.contains("\n\n- cost: two calls"));
    assert!(!note.sent);
    assert_eq!(
        note.issue, None,
        "a note written before upload has no issue"
    );
    let written = feedback_text(&note).unwrap();
    assert!(
        !written.contains("issue"),
        "an unsent note is written as before"
    );
    let again = feedback_of("note.atl", &written).unwrap();
    assert_eq!(again, note);

    // A note sent by `atlas feedback push` (the optional `issue` field, same version).
    let sent = feedback_of("sent.atl", &fixture(1, "sent.atl")).unwrap();
    assert!(sent.sent);
    assert_eq!(sent.issue, Some(42));
    assert_eq!(sent.kind, "bug");
    let again = feedback_of("sent.atl", &feedback_text(&sent).unwrap()).unwrap();
    assert_eq!(again, sent);
    let bad = fixture(1, "sent.atl").replace("issue: 42", "issue: \"42\"");
    let error = feedback_of("sent.atl", &bad).err().unwrap();
    assert_eq!(error.code().to_string(), "ATL-MCP-0012");
    assert!(error.to_string().contains("`issue`"), "{error}");

    let newer = text.replace(
        "//! atlas feedback 1",
        &format!("//! atlas feedback {}", FEEDBACK_VERSION + 1),
    );
    let error = feedback_of("note.atl", &newer).err().unwrap();
    assert_eq!(error.code().to_string(), "ATL-FORMAT-0007");
}
