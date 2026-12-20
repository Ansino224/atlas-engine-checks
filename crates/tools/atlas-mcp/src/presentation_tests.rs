//! `cmd.find` returns the presentation data of a command only when asked (finding D5), so the
//! default answers keep their size.

use crate::cmd_tools_tests::{array_of, call, is_error, session, str_of, structured};
use crate::Json;

const KEYS: [&str; 5] = ["title_key", "icon", "shortcut", "when", "category"];

fn find(server: &mut crate::server::Server<crate::cmd_tools::CmdTools>, args: &str) -> Vec<Json> {
    let result = call(server, "cmd.find", args);
    assert!(!is_error(&result), "{result:?}");
    array_of(structured(&result), "commands").to_vec()
}

#[test]
fn cmd_find_returns_presentation_only_when_asked() {
    let (_t, mut server) = session();
    let plain = find(
        &mut server,
        r#"{"query":"scene.entity.duplicate","detail":"names"}"#,
    );
    assert_eq!(str_of(&plain[0], "id"), "scene.entity.duplicate");
    for key in KEYS {
        assert!(plain[0].get(key).is_none(), "{key} without the flag");
    }
    let off = find(
        &mut server,
        r#"{"query":"scene.entity.duplicate","detail":"names","presentation":false}"#,
    );
    assert_eq!(off, plain);
    let asked = find(
        &mut server,
        r#"{"query":"scene.entity.duplicate","detail":"names","presentation":true}"#,
    );
    let hit = &asked[0];
    assert_eq!(str_of(hit, "title_key"), "cmd.scene.entity.duplicate");
    assert_eq!(str_of(hit, "category"), "scene");
    assert_eq!(str_of(hit, "shortcut"), "Ctrl+D");
    assert!(
        hit.get("icon").is_none() && hit.get("when").is_none(),
        "only what is declared"
    );
    assert_eq!(str_of(hit, "id"), "scene.entity.duplicate");
}

#[test]
fn every_remote_command_has_a_title_key_in_the_l10n_style_and_a_category() {
    let (_t, mut server) = session();
    let all = find(
        &mut server,
        r#"{"query":"","detail":"names","limit":100,"presentation":true}"#,
    );
    assert!(all.len() >= 20, "{}", all.len());
    for hit in &all {
        let id = str_of(hit, "id");
        assert_eq!(str_of(hit, "title_key"), format!("cmd.{id}"));
        let category = id.split('.').next().unwrap();
        assert_eq!(str_of(hit, "category"), category);
    }
}

#[test]
fn a_hit_with_presentation_stays_small_and_a_bad_flag_is_refused() {
    let (_t, mut server) = session();
    let all = find(
        &mut server,
        r#"{"query":"","detail":"names","limit":100,"presentation":true}"#,
    );
    for hit in &all {
        let bytes = crate::json::write(hit).unwrap().len();
        assert!(bytes / 4 <= 50, "{} is {bytes} bytes", str_of(hit, "id"));
    }
    let bad = call(&mut server, "cmd.find", r#"{"presentation":"yes"}"#);
    assert!(is_error(&bad));
}
