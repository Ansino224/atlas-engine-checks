//! Tests of `run_project`: a project folder loaded with the project's own components and
//! systems, propagation as a system, and the diagnostics of a run named by scene ids.

#![expect(
    clippy::float_cmp,
    reason = "places are compared rounded to millimetres"
)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use atlas_core::AtlasError;
use atlas_reflect::reflect;
use atlas_scene::{LocalTransform, PROPAGATE_SYSTEM};
use atlas_sim::System;

use crate::project::{entity_names, run_project, ProjectRun, SceneId};

/// A temporary project folder, removed on drop.
struct Folder(PathBuf);

impl Folder {
    fn new(scene: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("atlas-runtime-project-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("scenes")).unwrap();
        std::fs::write(
            dir.join("project.atl"),
            "//! atlas project 1\n{ name: \"demo\", engine_api: \"0.1..0.2\", trust: \"full\", \
             entry_scene: \"scenes/main.atl\", settings: \"settings.atl\" }\n",
        )
        .unwrap();
        std::fs::write(dir.join("settings.atl"), "//! atlas settings 1\n{}\n").unwrap();
        std::fs::write(dir.join("scenes/main.atl"), scene).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Moves its entity along x at `speed` units per second.
#[derive(Clone, Debug, Default, PartialEq)]
struct Drift {
    speed: f64,
}
reflect!(Drift { speed: f64 });

const SCENE: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_mover\", transform: { position: [1.0, 0.0, 0.0] }, Drift: { speed: 4.0 }, note: \"data\" },
    { id: \"ent_child\", transform: { position: [0.0, 2.0, 0.0] } },
  ],
  relations: [ { kind: \"parent\", from: \"ent_child\", to: \"ent_mover\" } ],
}
";

fn drift_system() -> System {
    System::new("drift", |ctx| {
        let dt = ctx.dt;
        ctx.world
            .for_each::<(&Drift, &mut LocalTransform)>(|_, (drift, local)| {
                local.0.translation.x += drift.speed * dt;
            })
    })
}

/// The place of `id` rounded to millimetres (sums of 1/60 s steps are not exact).
fn place(run: &mut ProjectRun, id: &str) -> [f64; 3] {
    let at = run
        .places()
        .unwrap()
        .into_iter()
        .find(|(name, _)| name == id)
        .unwrap()
        .1;
    at.map(|v| (v * 1000.0).round() / 1000.0)
}

#[test]
fn run_project_registers_component_and_system_and_steps() {
    let folder = Folder::new(SCENE);
    let mut run = run_project(folder.path(), |p| {
        p.register::<Drift>();
        p.add(drift_system());
    })
    .unwrap();
    assert_eq!(run.systems(), 1, "the project's systems, not the engine's");
    assert!(
        run.started_line().ends_with("2 entities, 1 systems"),
        "{}",
        run.started_line()
    );
    for _ in 0..15 {
        run.step().unwrap();
    }
    assert_eq!(run.ticks(), 15);
    // 15 ticks of 1/60 s at 4 units per second: one unit.
    assert_eq!(place(&mut run, "ent_mover"), [2.0, 0.0, 0.0]);
    let report = run.report().unwrap();
    assert_eq!((report.ticks, report.entities), (15, 2));
}

#[test]
fn a_data_run_strips_unknown_fields_and_has_no_systems() {
    let folder = Folder::new(SCENE);
    let mut run = run_project(folder.path(), |_| {}).unwrap();
    assert_eq!(run.systems(), 0);
    assert!(run.started_line().ends_with(", 0 systems"));
    run.step().unwrap();
    assert_eq!(
        place(&mut run, "ent_mover"),
        [1.0, 0.0, 0.0],
        "nothing moves"
    );
}

#[test]
fn a_component_registered_twice_is_refused_at_load() {
    let folder = Folder::new(SCENE);
    let error = run_project(folder.path(), |p| {
        p.register::<Drift>().register::<Drift>();
    })
    .unwrap_err();
    assert!(error.to_string().contains("ATL-SCENE-0016"), "{error}");
}

#[test]
fn run_project_propagates_child_transforms() {
    let folder = Folder::new(SCENE);
    let mut run = run_project(folder.path(), |p| {
        p.register::<Drift>();
        p.add(drift_system());
    })
    .unwrap();
    let order = run.system_order().unwrap();
    // A scene without a camera has no camera system: propagation is the last system.
    assert_eq!(order.last().map(String::as_str), Some(PROPAGATE_SYSTEM));
    // The scene is placed at load (TG-13: as one loaded cooked, which has its matrices).
    assert_eq!(place(&mut run, "ent_child"), [1.0, 2.0, 0.0]);
    for _ in 0..15 {
        run.step().unwrap();
    }
    assert_eq!(place(&mut run, "ent_child"), [2.0, 2.0, 0.0]);
}

#[test]
fn runtime_error_names_system_and_scene_entity_id() {
    let folder = Folder::new(SCENE);
    let mut run = run_project(folder.path(), |p| {
        p.add(System::new("check", |ctx| {
            let mut found = None;
            ctx.world.for_each::<(&SceneId,)>(|entity, (id,)| {
                if id.0 == "ent_child" {
                    found = Some(entity);
                }
            })?;
            let entity = found.ok_or_else(|| AtlasError::NotFound("ent_child".into()))?;
            Err(AtlasError::InvalidArgument(format!(
                "{entity:?} is not allowed here"
            )))
        }));
    })
    .unwrap();
    run.step().unwrap();
    let lines = run.diagnostic_lines().unwrap();
    let line = lines
        .iter()
        .find(|l| l.contains("ATL-SIM-"))
        .unwrap_or_else(|| panic!("{lines:?}"));
    assert!(
        line.starts_with("atlas run: error: tick 0 ATL-SIM-"),
        "{line}"
    );
    assert!(line.contains("system check"), "{line}");
    assert!(line.contains("entity ent_child"), "{line}");
    assert!(!line.contains("index:"), "no ECS index: {line}");
    assert!(run.diagnostic_lines().unwrap().is_empty(), "each line once");
}

#[test]
fn a_parent_cycle_names_the_scene_entity_not_the_slot() {
    let folder = Folder::new(
        "//! atlas scene 1
{
  entities: [
    { id: \"ent_first\", transform: { position: [0.0, 0.0, 0.0] } },
    { id: \"ent_second\", transform: { position: [0.0, 0.0, 0.0] } },
  ],
  relations: [
    { kind: \"parent\", from: \"ent_first\", to: \"ent_second\" },
    { kind: \"parent\", from: \"ent_second\", to: \"ent_first\" },
  ],
}
",
    );
    let mut run = run_project(folder.path(), |_| {}).unwrap();
    run.step().unwrap();
    let lines = run.diagnostic_lines().unwrap();
    let line = lines
        .iter()
        .find(|l| l.contains(PROPAGATE_SYSTEM))
        .unwrap_or_else(|| panic!("{lines:?}"));
    assert!(
        line.contains("entity ent_first") || line.contains("entity ent_second"),
        "{line}"
    );
    assert!(!line.contains("0v0") && !line.contains("1v0"), "{line}");
}

#[test]
fn entity_names_rewrite_both_spellings_of_an_entity() {
    let names: std::collections::BTreeMap<String, String> =
        [("3v1".to_owned(), "ent_a".to_owned())]
            .into_iter()
            .collect();
    let (text, found) = entity_names("Entity 3v1 and Entity { index: 3, generation: 1 }", &names);
    assert_eq!(text, "Entity ent_a and ent_a");
    assert_eq!(found, vec!["ent_a".to_owned()]);
    let (same, none) = entity_names("version 2v3 of 13v10x and 13v1 ok", &names);
    assert_eq!(
        same, "version 2v3 of 13v10x and 13v1 ok",
        "whole words only"
    );
    assert!(none.is_empty());
}

#[test]
fn an_orphan_is_a_warning_with_its_scene_id() {
    let folder = Folder::new(
        "//! atlas scene 1
{
  entities: [
    { id: \"ent_young\", transform: { position: [0.0, 0.0, 0.0] } },
    { id: \"ent_plain\" },
  ],
  relations: [ { kind: \"parent\", from: \"ent_young\", to: \"ent_plain\" } ],
}
",
    );
    let mut run = run_project(folder.path(), |_| {}).unwrap();
    let lines = run.diagnostic_lines().unwrap();
    assert!(
        lines
            .iter()
            .any(|l| l.contains("ent_young") && l.contains("ent_plain")),
        "{lines:?}"
    );
}

#[test]
fn a_project_folder_without_a_manifest_is_an_error() {
    let dir = std::env::temp_dir().join(format!("atlas-runtime-none-{}", std::process::id()));
    assert!(run_project(&dir, |_| {}).is_err());
}

#[test]
fn the_format_limit_of_the_settings_reaches_the_scene_loader() {
    let folder = Folder::new(SCENE);
    std::fs::write(
        folder.path().join("settings.atl"),
        "//! atlas settings 1\n{ format: { max_values: 4 } }\n",
    )
    .unwrap();
    let error = run_project(folder.path(), |_| {}).unwrap_err();
    assert!(error.to_string().contains("ATL-FORMAT-"), "{error}");
}

#[test]
fn a_newer_entry_scene_is_refused() {
    let newer = SCENE.replacen("//! atlas scene 1", "//! atlas scene 99", 1);
    let folder = Folder::new(&newer);
    let error = run_project(folder.path(), |_| {}).unwrap_err();
    assert!(error.to_string().contains("ATL-FORMAT-0007"), "{error}");
}

#[test]
fn run_main_reads_frames_and_prints_places() {
    let folder = Folder::new(SCENE);
    let mut lines = Vec::new();
    let args = [
        folder.path().to_string_lossy().into_owned(),
        "--frames".to_owned(),
        "15".to_owned(),
        "--places".to_owned(),
    ];
    let code = crate::run_main(
        &args,
        |p| {
            p.register::<Drift>();
            p.add(drift_system());
        },
        &mut || None,
        &mut |_| {},
        &mut |line| lines.push(line),
    );
    assert_eq!(code, 0, "{lines:?}");
    assert!(lines[0].starts_with("atlas run: started demo"), "{lines:?}");
    assert!(
        lines.contains(&"atlas run: place ent_mover 2 0 0".to_owned()),
        "{lines:?}"
    );
    assert!(lines
        .last()
        .unwrap()
        .starts_with("atlas run: 15 ticks, 2 entities, result "));
    let mut bad = Vec::new();
    assert_eq!(
        crate::run_main(
            &["--frames".to_owned()],
            |_| {},
            &mut || None,
            &mut |_| {},
            &mut |l| bad.push(l)
        ),
        2
    );
}

#[test]
fn run_main_with_stats_prints_the_tick_times_and_the_budgets_of_the_settings() {
    let folder = Folder::new(SCENE);
    std::fs::write(
        folder.path().join("settings.atl"),
        "//! atlas settings 1\n{ profile: { budgets: { drift: 0.000001 } } }\n",
    )
    .unwrap();
    let mut lines = Vec::new();
    let args = [
        folder.path().to_string_lossy().into_owned(),
        "--frames".to_owned(),
        "15".to_owned(),
        "--stats".to_owned(),
    ];
    let code = crate::run_main(
        &args,
        |p| {
            p.register::<Drift>();
            p.add(drift_system());
        },
        &mut || None,
        &mut |_| {},
        &mut |line| lines.push(line),
    );
    assert_eq!(code, 0, "{lines:?}");
    assert!(
        lines
            .iter()
            .any(|l| l.starts_with("atlas run: stats 15 ticks")),
        "{lines:?}"
    );
    let over = lines
        .iter()
        .any(|l| l.starts_with("atlas run: over budget drift in "));
    assert_eq!(over, atlas_profile::ENABLED, "{lines:?}");
}

#[test]
fn run_main_records_then_replays_and_reads_the_two_files_apart() {
    let folder = Folder::new(SCENE);
    let dir = folder.path().to_string_lossy().into_owned();
    let file = folder.path().join("run.rec").to_string_lossy().into_owned();
    let parsed = crate::parse_run_args(&[
        dir.clone(),
        "--record".into(),
        "a".into(),
        "--replay".into(),
        "b".into(),
    ])
    .unwrap();
    assert_eq!(parsed.record, Some(PathBuf::from("a")));
    assert_eq!(parsed.replay, Some(PathBuf::from("b")));
    assert!(crate::parse_run_args(&["--replay".into(), "--places".into()]).is_err());
    let run = |extra: &[&str]| {
        let mut args = vec![dir.clone(), "--frames".to_owned(), "9".to_owned()];
        args.extend(extra.iter().map(|s| (*s).to_owned()));
        let mut lines = Vec::new();
        let code = crate::run_main(
            &args,
            |p| {
                p.register::<Drift>();
                p.add(drift_system());
            },
            &mut || None,
            &mut |_| {},
            &mut |line| lines.push(line),
        );
        (code, lines)
    };
    let (code, recorded) = run(&["--record", &file]);
    assert_eq!(code, 0, "{recorded:?}");
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(atlas_replay::Recording::from_atl(&text).is_ok());
    let (code, replayed) = run(&["--replay", &file]);
    assert_eq!(code, 0, "{replayed:?}");
    assert_eq!(recorded.last(), replayed.last());
    let (code, lines) = run(&["--window", "--record", &file]);
    assert_eq!(code, 1, "{lines:?}");
    assert!(lines[0].contains("--record"), "{lines:?}");
}
