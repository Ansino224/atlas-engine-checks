//! The Studio opens a project's scene with the project's limits (`atlas_project::format_limits`,
//! `Limits::project()` by default): the session reads every scene with them since 2026-11-28
//! (L-project-12).

use std::fmt::Write as _;
use std::path::PathBuf;

use atlas_project::ComponentTypes;

use crate::project::Project;

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("atlas-studio-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    atlas_project::create_project(&dir).unwrap();
    dir
}

/// A flat scene of `n` entities with an id, a name and a full transform (about the measured
/// flat shape: 100 000 of them hold more than the strict default of 1 << 20 values).
fn flat_scene(n: usize) -> String {
    let mut text = String::from("//! atlas scene 1\n{ entities: [\n");
    for i in 0..n {
        let _ = writeln!(
            text,
            "{{ id: \"ent_e{i:06}\", name: \"E{i}\", transform: {{ position: [{i}.0, 0.0, 0.0], rotation: [0.0, 0.0, 0.0, 1.0], scale: [1.0, 1.0, 1.0] }} }},"
        );
    }
    text.push_str("] }\n");
    text
}

#[test]
fn studio_opens_project_scene_with_project_limits() {
    let dir = scratch("limits-open");
    std::fs::write(dir.join("scenes/main.atl"), flat_scene(100)).unwrap();
    std::fs::write(
        dir.join("settings.atl"),
        "//! atlas settings 1\n{ format: { max_values: 200 } }\n",
    )
    .unwrap();
    let refused = Project::open(&dir, ComponentTypes::default())
        .map(|_| ())
        .unwrap_err();
    assert!(
        refused.code().to_string().starts_with("ATL-FORMAT-"),
        "{refused}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn studio_opens_100k_entity_project() {
    let dir = scratch("open-100k");
    std::fs::write(dir.join("scenes/main.atl"), flat_scene(100_000)).unwrap();
    let opened = Project::open(&dir, ComponentTypes::default());
    let count = opened
        .as_ref()
        .map(|p| p.scene().map_or(0, |s| s.entities().len()));
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(count.map_err(ToString::to_string), Ok(100_000));
}
