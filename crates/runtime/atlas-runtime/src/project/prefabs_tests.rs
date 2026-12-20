//! Tests of the prefabs of a project in its run (SPN-1): the entry scene is flattened with the
//! `prefabs/` folder, so its instances spawn, move, draw and light, overrides included; a
//! missing, cyclic or doubly named prefab is a coded error naming its file. Written before the
//! code.

#![expect(
    clippy::float_cmp,
    reason = "places are compared rounded to millimetres"
)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use atlas_format::StableId;
use atlas_reflect::reflect;
use atlas_scene::LocalTransform;
use atlas_sim::System;

use crate::project::{run_project, ProjectRun};

/// A temporary project folder with `files` (path, text), removed on drop.
struct Folder(PathBuf);

impl Folder {
    fn new(scene: &str, files: &[(&str, &str)]) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("atlas-runtime-prefabs-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let write = |relative: &str, text: &str| {
            let full = dir.join(relative);
            std::fs::create_dir_all(full.parent().unwrap()).unwrap();
            std::fs::write(full, text).unwrap();
        };
        write(
            "project.atl",
            "//! atlas project 1\n{ name: \"demo\", engine_api: \"0.1..0.2\", trust: \"full\", \
             entry_scene: \"scenes/main.atl\", settings: \"settings.atl\" }\n",
        );
        write("settings.atl", "//! atlas settings 1\n{}\n");
        write("scenes/main.atl", scene);
        for (path, text) in files {
            write(path, text);
        }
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

fn drift_system() -> System {
    System::new("drift", |ctx| {
        let dt = ctx.dt;
        ctx.world
            .for_each::<(&Drift, &mut LocalTransform)>(|_, (drift, local)| {
                local.0.translation.x += drift.speed * dt;
            })
    })
}

/// A lamp: a base that drifts and draws, and a bulb under it that lights.
const LAMP: &str = "//! atlas prefab 1
{
  entities: [
    { id: \"ent_stand\", transform: { position: [0.0, 0.0, 0.0] }, Drift: { speed: 2.0 },
      Look: { r: 0.5, g: 0.5, b: 0.5, sx: 1.0, sy: 1.0, sz: 1.0 } },
    { id: \"ent_globe\", transform: { position: [0.0, 1.0, 0.0] },
      Light: { kind: \"point\", intensity: 100.0, range: 5.0 } },
  ],
  relations: [ { kind: \"parent\", from: \"ent_globe\", to: \"ent_stand\" } ],
}
";

/// One entity of its own and two lamps, the second moved, brighter and red.
const SCENE: &str = "//! atlas scene 1
{
  entities: [ { id: \"ent_floor\", transform: { position: [0.0, -1.0, 0.0] } } ],
  instances: [
    { id: \"ins_lamp1\", prefab: \"lamp\" },
    { id: \"ins_lamp2\", prefab: \"lamp\", overrides: [
      { target: \"ent_stand\", op: \"set\", path: \"transform\", value: { position: [5.0, 0.0, 0.0] } },
      { target: \"ent_stand\", op: \"set\", path: \"Look\", value: { r: 1.0, g: 0.0, b: 0.0 } },
      { target: \"ent_globe\", op: \"set\", path: \"Light\", value: { intensity: 300.0 } },
    ] },
  ],
}
";

/// The scene id of `entity` inside the instance `instance` (as flattening derives it).
fn inside(instance: &str, entity: &str) -> String {
    StableId::derive("ent", format!("{instance}/{entity}").as_bytes())
        .unwrap()
        .as_str()
        .to_owned()
}

/// The place of `id` rounded to millimetres.
fn place(run: &mut ProjectRun, id: &str) -> [f64; 3] {
    let places = run.places().unwrap();
    let at = places
        .iter()
        .find(|(name, _)| name == id)
        .unwrap_or_else(|| panic!("no entity `{id}` in {places:?}"))
        .1;
    at.map(|v| (v * 1000.0).round() / 1000.0)
}

fn drifting(folder: &Folder) -> ProjectRun {
    run_project(folder.path(), |p| {
        p.register::<Drift>();
        p.add(drift_system());
    })
    .unwrap()
}

#[test]
fn a_scene_with_an_instance_runs() {
    let folder = Folder::new(SCENE, &[("prefabs/lamp.atl", LAMP)]);
    let mut run = drifting(&folder);
    assert!(
        run.started_line().contains("5 entities"),
        "{}",
        run.started_line()
    );
    for _ in 0..30 {
        run.step().unwrap();
    }
    // Half a second at 2 units per second: one unit, from where each lamp stands.
    assert_eq!(
        place(&mut run, &inside("ins_lamp1", "ent_stand")),
        [1.0, 0.0, 0.0]
    );
    assert_eq!(
        place(&mut run, &inside("ins_lamp2", "ent_stand")),
        [6.0, 0.0, 0.0]
    );
    assert_eq!(
        place(&mut run, &inside("ins_lamp2", "ent_globe")),
        [6.0, 1.0, 0.0]
    );
    assert_eq!(place(&mut run, "ent_floor"), [0.0, -1.0, 0.0]);
    // Each bulb lights, the overridden one brighter.
    let mut intensities: Vec<f32> = run.lights().iter().map(|l| l.intensity).collect();
    intensities.sort_by(f32::total_cmp);
    assert_eq!(intensities, [100.0, 300.0]);
}

#[test]
fn an_override_of_a_look_is_drawn() {
    let folder = Folder::new(SCENE, &[("prefabs/lamp.atl", LAMP)]);
    let mut run = drifting(&folder);
    run.step().unwrap();
    let mut colours: Vec<[f32; 4]> = run.extract().draw_items().iter().map(|i| i.color).collect();
    colours.sort_by(|a, b| a[0].total_cmp(&b[0]));
    assert_eq!(colours, [[0.5, 0.5, 0.5, 1.0], [1.0, 0.0, 0.0, 1.0]]);
}

#[test]
fn a_missing_or_cyclic_prefab_is_a_coded_error_naming_the_file() {
    // An instance of a prefab no file holds names the scene that holds it.
    let folder = Folder::new(SCENE, &[]);
    let error = run_project(folder.path(), |_| {}).unwrap_err().to_string();
    assert!(error.contains("ATL-SCENE-0003"), "{error}");
    assert!(
        error.contains("scenes/main.atl") && error.contains("lamp"),
        "{error}"
    );

    // One inside a prefab names the prefab's file.
    let inner = "//! atlas prefab 1\n{ instances: [ { id: \"ins_ghost\", prefab: \"ghost\" } ] }\n";
    let folder = Folder::new(SCENE, &[("prefabs/lamp.atl", inner)]);
    let error = run_project(folder.path(), |_| {}).unwrap_err().to_string();
    assert!(error.contains("ATL-SCENE-0003"), "{error}");
    assert!(
        error.contains("prefabs/lamp.atl") && error.contains("ghost"),
        "{error}"
    );

    // A cycle names the file of every prefab on it.
    let holds = |other: &str| {
        format!("//! atlas prefab 1\n{{ instances: [ {{ id: \"ins_other\", prefab: \"{other}\" }} ] }}\n")
    };
    let (lamp, shade) = (holds("shade"), holds("lamp"));
    let folder = Folder::new(
        SCENE,
        &[
            ("prefabs/lamp.atl", &lamp),
            ("prefabs/parts/shade.atl", &shade),
        ],
    );
    let error = run_project(folder.path(), |_| {}).unwrap_err().to_string();
    assert!(error.contains("ATL-SCENE-0004"), "{error}");
    assert!(
        error.contains("prefabs/lamp.atl") && error.contains("prefabs/parts/shade.atl"),
        "{error}"
    );
}

#[test]
fn two_prefabs_of_one_name_are_refused_with_both_paths() {
    let folder = Folder::new(
        SCENE,
        &[("prefabs/lamp.atl", LAMP), ("prefabs/old/lamp.atl", LAMP)],
    );
    let error = run_project(folder.path(), |_| {}).unwrap_err().to_string();
    assert!(error.starts_with("ATL-"), "a coded error: {error}");
    assert!(
        error.contains("prefabs/lamp.atl") && error.contains("prefabs/old/lamp.atl"),
        "{error}"
    );
}

#[test]
fn a_prefab_with_an_environment_or_of_another_type_is_refused() {
    let lit = LAMP.replacen(
        "{ id: \"ent_stand\",",
        "{ id: \"ent_sky01\", Environment: {} },\n    { id: \"ent_stand\",",
        1,
    );
    let folder = Folder::new(SCENE, &[("prefabs/lamp.atl", &lit)]);
    let error = run_project(folder.path(), |_| {}).unwrap_err().to_string();
    assert!(
        error.contains("prefabs/lamp.atl") && error.contains("Environment"),
        "{error}"
    );

    let scene_typed = LAMP.replace("//! atlas prefab 1", "//! atlas scene 1");
    let folder = Folder::new(SCENE, &[("prefabs/lamp.atl", &scene_typed)]);
    let error = run_project(folder.path(), |_| {}).unwrap_err().to_string();
    assert!(error.contains("prefabs/lamp.atl"), "{error}");
}

#[test]
fn a_scene_without_instances_ignores_files_beside_its_prefabs() {
    // A file of the folder that is no document is not a prefab; nothing is instanced.
    let plain = "//! atlas scene 1\n{ entities: [ { id: \"ent_alone\" } ] }\n";
    let folder = Folder::new(plain, &[("prefabs/readme.txt", "notes")]);
    let run = run_project(folder.path(), |_| {}).unwrap();
    assert!(
        run.started_line().contains("1 entities"),
        "{}",
        run.started_line()
    );
}
