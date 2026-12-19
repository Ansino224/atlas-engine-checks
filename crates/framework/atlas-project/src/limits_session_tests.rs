//! The session reads every scene with the project's document limits (L-project-12): the open,
//! a commit and the reading of a scene all use `format.max_values` of the settings, and a project
//! without the setting gets `Limits::project()`.

use atlas_format::{parse, Limits};
use atlas_reflect::Value;

use crate::scene_rig::{obj, text, Rig, SCENE, SCENE_PATH};
use crate::testutil::Scratch;
use crate::Session;

/// The fewest values `max_items` may allow for `SCENE` to read.
fn values_of_scene() -> usize {
    (1..10_000)
        .find(|&n| {
            let limits = Limits {
                max_items: n,
                ..Limits::default()
            };
            parse(SCENE_PATH, SCENE, &limits).is_ok()
        })
        .expect("the test scene reads with some limit")
}

/// A project holding `SCENE` with `format.max_values` set to `max`, when given.
fn project(max: Option<usize>) -> Scratch {
    let dir = Scratch::project("limits");
    std::fs::create_dir_all(dir.path().join("scenes")).unwrap();
    std::fs::write(dir.path().join(SCENE_PATH), SCENE).unwrap();
    if let Some(max) = max {
        let settings = format!("//! atlas settings 1\n{{ format: {{ max_values: {max} }} }}\n");
        std::fs::write(dir.path().join("settings.atl"), settings).unwrap();
    }
    dir
}

#[test]
fn a_project_without_the_setting_reads_with_the_project_limits() {
    let dir = project(None);
    let session = Session::open(dir.path()).unwrap();
    assert_eq!(
        session.format_limits().max_items,
        Limits::project().max_items
    );
    assert!(Limits::project().max_items > Limits::default().max_items);
}

#[test]
fn the_open_uses_the_setting() {
    let need = values_of_scene();
    let dir = project(Some(need - 1));
    let mut session = Session::open(dir.path()).unwrap();
    assert_eq!(session.format_limits().max_items, need - 1);
    let error = session.open_scene(SCENE_PATH).unwrap_err();
    assert!(
        error.code().to_string().starts_with("ATL-FORMAT-"),
        "{error}"
    );

    let dir = project(Some(need));
    let mut session = Session::open(dir.path()).unwrap();
    assert!(session.open_scene(SCENE_PATH).is_ok());
}

#[test]
fn a_commit_over_the_setting_is_refused() {
    let need = values_of_scene();
    let dir = project(Some(need));
    let session = Session::open(dir.path()).unwrap();
    let mut rig = Rig::from_session(dir, session);
    let many = obj(&[("tags", Value::List((0..64).map(Value::UInt).collect()))]);
    let error = rig
        .run(
            "scene.entity.create",
            &[("name", text("Crowd")), ("fields", many)],
        )
        .unwrap_err();
    assert!(
        error.code().to_string().starts_with("ATL-FORMAT-"),
        "{error}"
    );
}
