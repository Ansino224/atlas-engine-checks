//! `preload` from `.as` and Lua scripts (L-runtime-72): `preload("prefab")` asks for the models
//! and pictures of a prefab before its first spawn, as the `Preloads` resource does for native
//! code; a prefab the run does not have, or a file of it that is missing, is a coded warning and
//! the run goes on. Written before the code.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use crate::project::run_project;
use crate::scene_load_tests::{write_model, Folder};

/// Preloads the prefab `crate` and one that does not exist in its first tick.
const PRELOAD_AS: &str = "int ticks = 0;
void tick() {
    ticks++;
    if (ticks == 1) {
        preload(\"crate\");
        preload(\"none\");
    }
}
";

/// The same in Lua.
const PRELOAD_LUA: &str = "access = {}
ticks = 0
function tick()
    ticks = ticks + 1
    if ticks == 1 then
        preload(\"crate\")
        preload(\"none\")
    end
end
";

const SCRIPTS: [(&str, &str); 2] = [
    ("scripts/preloader.as", PRELOAD_AS),
    ("scripts/preloader.lua", PRELOAD_LUA),
];

/// A project with the prefab `crate` (one entity whose `Mesh` is `assets/body.gltf`, written
/// when `model`) and the script `file`.
fn project(file: &str, text: &str, model: bool) -> Folder {
    let folder = Folder::new();
    if model {
        write_model(folder.path(), "body", 16, 8, false);
    }
    std::fs::create_dir_all(folder.path().join("prefabs")).unwrap();
    std::fs::write(
        folder.path().join("prefabs/crate.atl"),
        "//! atlas prefab 1\n{ entities: [ { id: \"ent_bodyone\", transform: { position: [0.0, 0.0, 0.0] }, \
         Mesh: { path: \"assets/body.gltf\", texture: \"\", color: [] } } ] }\n",
    )
    .unwrap();
    let script = folder.path().join(file);
    std::fs::create_dir_all(script.parent().unwrap()).unwrap();
    std::fs::write(script, text).unwrap();
    folder
}

#[test]
fn a_script_preloads_a_prefab_and_an_unknown_one_is_a_warning() {
    for (file, text) in SCRIPTS {
        let folder = project(file, text, true);
        let mut run = run_project(folder.path(), |_| {}).unwrap();
        assert!(run.meshes.model_names().is_empty(), "{file}: nothing yet");
        run.step().unwrap();
        assert_eq!(
            run.meshes.model_names().len(),
            1,
            "{file}: the model of the prefab, before any spawn"
        );
        let lines = run.diagnostic_lines().unwrap();
        let unknown: Vec<_> = lines
            .iter()
            .filter(|l| l.contains("`none`") && l.contains("ATL-SCENE-0003"))
            .collect();
        assert_eq!(unknown.len(), 1, "{file}: {lines:?}");
        assert!(unknown[0].contains("warning"), "{unknown:?}");
    }
}

#[test]
fn a_missing_file_a_script_preloads_is_a_warning_and_the_run_goes_on() {
    for (file, text) in SCRIPTS {
        let folder = project(file, text, false);
        let mut run = run_project(folder.path(), |_| {}).unwrap();
        for _ in 0..4 {
            run.step().unwrap();
        }
        let lines = run.diagnostic_lines().unwrap();
        let told: Vec<_> = lines
            .iter()
            .filter(|l| l.contains("assets/body.gltf"))
            .collect();
        assert_eq!(told.len(), 1, "{file}: once: {lines:?}");
        assert!(
            told[0].contains("warning") && told[0].contains("ATL-"),
            "{told:?}"
        );
        assert_eq!(run.report().unwrap().ticks, 4, "{file}: every tick ran");
    }
}
