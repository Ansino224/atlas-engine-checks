//! Scene and settings paths with spaces and letters of any language (PJ-1, L-project-19): the
//! session opens and saves them, and the export packs them under the same name.

use atlas_mcp::Json;

use crate::export::export_project_with;
use crate::export_tests::{mcp_run, mcp_server, Rig};

const SCENE: &str = "escenas/Nivel 1 de café.atl"; // lang-ignore
const SETTINGS: &str = "ajustes del niño.atl"; // lang-ignore

/// The rig's project with its entry scene and settings under names with spaces and accents.
fn rig() -> Rig {
    let rig = Rig::new();
    rig.scratch.write(
        "game/project.atl",
        &format!("//! atlas project 1\n{{ name: \"fall\", id: \"fall-1\", engine_api: \"0.1..0.2\", trust: \"full\", entry_scene: \"{SCENE}\", settings: \"{SETTINGS}\" }}\n"),
    );
    rig.scratch
        .write(&format!("game/{SETTINGS}"), "//! atlas settings 1\n{}\n");
    rig.scratch.write(
        &format!("game/{SCENE}"),
        "//! atlas scene 1\n{ entities: [ { id: \"ent_alone\", name: \"Alone\", transform: { position: [1.0, 0.0, 0.0] } } ] }\n",
    );
    rig
}

fn code(result: &Json) -> Option<&str> {
    match result.get("code") {
        Some(Json::Str(code)) => Some(code.as_str()),
        _ => None,
    }
}

#[test]
fn a_scene_named_with_spaces_and_accents_opens_saves_and_exports() {
    let rig = rig();
    let mut server = mcp_server(&rig);
    let path = atlas_mcp::write(&Json::Str(SCENE.to_owned())).unwrap();
    let opened = mcp_run(&mut server, "scene.open", &format!(r#"{{"path":{path}}}"#));
    assert!(opened.get("value").is_some(), "{opened:?}");
    let renamed = mcp_run(
        &mut server,
        "scene.entity.rename",
        r#"{"id":"ent_alone","name":"Renamed"}"#,
    );
    assert!(renamed.get("value").is_some(), "{renamed:?}");
    let saved = mcp_run(&mut server, "project.save", "{}");
    assert!(saved.get("value").is_some(), "{saved:?}");
    let on_disk = rig.scratch.read(&format!("game/{SCENE}"));
    assert!(on_disk.contains("Renamed"), "{on_disk}");
    // The same letters written another way (a combining accent) are refused, not a second file.
    let decomposed = SCENE.replace('\u{e9}', "e\u{301}"); // lang-ignore
    let path = atlas_mcp::write(&Json::Str(decomposed)).unwrap();
    let refused = mcp_run(&mut server, "scene.open", &format!(r#"{{"path":{path}}}"#));
    assert_eq!(code(&refused), Some("ATL-PROJECT-0011"), "{refused:?}");
    drop(server);

    let report = export_project_with(&rig.project(), &rig.preset("dist"), &rig.engine()).unwrap();
    let packed: Vec<&str> = report.entries.iter().map(|(p, _, _)| p.as_str()).collect();
    let cooked = format!("{SCENE}.cooked");
    assert_eq!(packed, vec![SETTINGS, SCENE, &cooked, "project.atl"]);
}
