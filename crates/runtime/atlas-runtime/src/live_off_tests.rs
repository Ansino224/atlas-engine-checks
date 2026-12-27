//! Live reload is off by default (a build without the feature `live-reload`, as an exported
//! game is): no watcher, worker or reload code is compiled, and a file changed under a running
//! game changes nothing.

#![expect(clippy::float_cmp, reason = "the positions are exact sums")]

use crate::project::run_project;

#[test]
fn live_reload_off_costs_nothing() {
    const { assert!(!crate::LIVE_RELOAD, "this build has no live reload") };
    let manifest = include_str!("../Cargo.toml");
    let default = manifest
        .lines()
        .find(|l| l.starts_with("default = "))
        .unwrap();
    assert!(!default.contains("live-reload"), "{default}");
    let dir = std::env::temp_dir().join(format!("atlas-runtime-live-off-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("scenes")).unwrap();
    std::fs::create_dir_all(dir.join("scripts")).unwrap();
    std::fs::write(
        dir.join("project.atl"),
        "//! atlas project 1\n{ name: \"demo\", engine_api: \"0.1..0.2\", trust: \"full\", \
         entry_scene: \"scenes/main.atl\", settings: \"settings.atl\" }\n",
    )
    .unwrap();
    std::fs::write(dir.join("settings.atl"), "//! atlas settings 1\n{}\n").unwrap();
    std::fs::write(
        dir.join("scenes/main.atl"),
        "//! atlas scene 1\n{ entities: [ { id: \"ent_alpha1\", transform: { position: [0.0, 0.0, 0.0] } } ] }\n",
    )
    .unwrap();
    let script = dir.join("scripts/step.as");
    std::fs::write(
        &script,
        "void tick(LocalTransform& t) { t.translation.x += 1.0; }\n",
    )
    .unwrap();
    let mut run = run_project(&dir, |_| {}).unwrap();
    run.step().unwrap();
    std::fs::write(
        &script,
        "void tick(LocalTransform& t) { t.translation.x += 9.0; }\n",
    )
    .unwrap();
    for _ in 0..3 {
        run.step().unwrap();
    }
    assert_eq!(
        run.places().unwrap()[0].1[0],
        4.0,
        "the loaded script runs on"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
