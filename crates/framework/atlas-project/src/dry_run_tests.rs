//! A dry run checks what the real call would refuse (MF-2, MCP audit 2026-12-04): an edit of a
//! scene that is not open, or of an entity the scene does not have, is refused with the code of
//! the real call; a dry run that passes changes nothing.

use atlas_command::Request;
use atlas_core::Result;
use atlas_reflect::Value;

use crate::scene_rig::{code, obj, text, Rig, SCENE_PATH};

/// `id` with `args` as a dry run by the rig's first actor.
fn dry(rig: &mut Rig, id: &str, args: &[(&str, Value)]) -> Result<atlas_command::RunResult> {
    let mut request = Request::new(id, obj(args));
    request.dry_run = true;
    let ana = rig.ana.clone();
    rig.d.run(&mut rig.host, &ana, &request)
}

#[test]
fn dry_run_of_an_edit_without_an_open_scene_is_refused() {
    let mut rig = Rig::new();
    rig.run("scene.close", &[]).unwrap();
    let rename = [("id", text("ent_floor1")), ("name", text("Renamed"))];
    let real = code(&rig.run("scene.entity.rename", &rename));
    assert_eq!(real, "ATL-PROJECT-0010");
    assert_eq!(
        code(&dry(&mut rig, "scene.entity.rename", &rename)),
        real,
        "the dry run refuses as the real call does"
    );
    assert_eq!(
        code(&dry(&mut rig, "scene.get", &[("id", text("ent_floor1"))])),
        "ATL-PROJECT-0010"
    );
    assert_eq!(code(&dry(&mut rig, "scene.close", &[])), "ATL-PROJECT-0010");
    // Opening a scene needs no open scene.
    assert_eq!(code(&dry(&mut rig, "scene.open", &[])), "ok");
}

#[test]
fn dry_run_of_an_edit_of_a_missing_entity_is_refused() {
    let mut rig = Rig::new();
    let rename = [("id", text("ent_nothing")), ("name", text("Renamed"))];
    let real = code(&rig.run("scene.entity.rename", &rename));
    assert_eq!(real, "ATL-PROJECT-0012");
    assert_eq!(code(&dry(&mut rig, "scene.entity.rename", &rename)), real);
    let copy = [(
        "ids",
        Value::List(vec![text("ent_floor1"), text("ent_gone")]),
    )];
    assert_eq!(
        code(&dry(&mut rig, "scene.entity.copy", &copy)),
        "ATL-PROJECT-0012"
    );
    // An entity named by its name is found as the real call finds it.
    let by_name = [("id", text("Light")), ("name", text("Lamp"))];
    assert_eq!(code(&dry(&mut rig, "scene.entity.rename", &by_name)), "ok");
    // A new entity's id is not looked up.
    let create = [("id", text("ent_fresh")), ("name", text("Fresh"))];
    assert_eq!(code(&dry(&mut rig, "scene.entity.create", &create)), "ok");
}

#[test]
fn dry_run_without_an_open_project_is_refused() {
    let mut rig = Rig::new();
    rig.host.session = None;
    let rename = [("id", text("ent_floor1")), ("name", text("Renamed"))];
    assert_eq!(
        code(&dry(&mut rig, "scene.entity.rename", &rename)),
        "ATL-PROJECT-0006"
    );
}

#[test]
fn a_dry_run_that_passes_changes_nothing() {
    let mut rig = Rig::new();
    let before = rig.scene_text();
    let revision = rig.revision();
    let done = dry(
        &mut rig,
        "scene.entity.rename",
        &[("id", text("ent_floor1")), ("name", text("Renamed"))],
    )
    .unwrap();
    assert!(done.dry_run);
    assert_eq!(done.value, Value::Null);
    assert_eq!(done.undo, None);
    assert_eq!(rig.scene_text(), before);
    assert_eq!(rig.revision(), revision);
    assert!(rig.session().scene(SCENE_PATH).is_some());
}
