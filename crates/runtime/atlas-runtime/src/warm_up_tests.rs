//! `--record-pipelines` (SH-6): what a run adds to the list of the variants the next runs make
//! ready at their start.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::path::Path;

use crate::project::run_project;
use crate::scene_load_tests::{write_model, Folder};
use crate::RunArgs;

const LIST: &str = "shaders/warm-up.txt";
pub(crate) const ROCK: &str = "materials/rock.material-type.atl";
const HEAD: &str = "//! atlas shader_warm_up 1\n";

/// A type with a flag, two materials of it and their shader.
pub(crate) fn write_materials(dir: &Path) {
    for folder in ["shaders", "materials"] {
        std::fs::create_dir_all(dir.join(folder)).unwrap();
    }
    for (file, text) in [
        ("shaders/rock.wgsl", "fn surface(input: SurfaceInput) -> SurfaceOutput {\n    var out = surface_defaults(input);\n    if (option_moss()) {\n        out.roughness = 1.0;\n    }\n    return out;\n}\n"),
        (ROCK, "//! atlas material_type 1\n{ template: \"project::rock\", options: [ { id: \"o_moss\", name: \"moss\", kind: \"bool\" } ] }\n"),
        ("materials/bare.atl", "//! atlas material 1\n{ type: \"materials/rock.material-type.atl\" }\n"),
        ("materials/mossy.atl", "//! atlas material 1\n{ type: \"materials/rock.material-type.atl\", options: { o_moss: true } }\n"),
    ] {
        std::fs::write(dir.join(file), text).unwrap();
    }
}

/// A project whose scene has the model with both materials and with its own.
fn project() -> Folder {
    let folder = Folder::new();
    write_model(folder.path(), "thing", 4, 2, false);
    write_materials(folder.path());
    let model = |id: &str, more: &str| {
        format!("{{ id: \"ent_{id}\", transform: {{ position: [0.0, 0.0, 0.0] }}, Mesh: {{ path: \"assets/thing.gltf\"{more} }} }},\n")
    };
    let entities = [
        model("plain", ""),
        model("mossy", ", material: \"materials/mossy.atl\""),
        model("bare1", ", material: \"materials/bare.atl\""),
    ]
    .concat();
    let scene = format!("//! atlas scene 1\n{{ entities: [\n{entities}] }}\n");
    std::fs::write(folder.path().join("scenes/main.atl"), scene).unwrap();
    folder
}

/// Runs a tick of the project; its lines, or the error.
fn run(folder: &Folder, record_pipelines: bool) -> Result<Vec<String>, String> {
    let args = RunArgs {
        folder: folder.path().to_path_buf(),
        frames: Some(1),
        record_pipelines,
        ..RunArgs::default()
    };
    let run = run_project(folder.path(), |_| {}).unwrap();
    let mut lines = Vec::new();
    let out = &mut |line| lines.push(line);
    match crate::run_loaded(run, &args, &mut || None, &mut |_| {}, out) {
        Ok(()) => Ok(lines),
        Err(error) => Err(error.to_string()),
    }
}

fn list(folder: &Folder) -> Option<String> {
    std::fs::read_to_string(folder.path().join(LIST)).ok()
}

/// The lines of the variants, sorted.
fn listed(folder: &Folder) -> Vec<String> {
    let text = list(folder).unwrap();
    let mut lines: Vec<String> = text
        .strip_prefix(HEAD)
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect();
    lines.sort();
    lines
}

#[test]
fn a_recorded_run_lists_the_variants_it_used() {
    let folder = project();
    run(&folder, false).unwrap();
    assert_eq!(list(&folder), None, "nothing is written unasked");
    let lines = run(&folder, true).unwrap();
    let said = "atlas run: shaders/warm-up.txt: 2 variants".to_owned();
    assert!(lines.contains(&said), "{lines:?}");
    let both = [
        format!("o_moss=false {ROCK}"),
        format!("o_moss=true {ROCK}"),
    ];
    assert_eq!(listed(&folder), both, "the model's own material is not one");
    let before = list(&folder);
    run(&folder, true).unwrap();
    assert_eq!(list(&folder), before, "a second run changes nothing");
}

#[test]
fn a_recording_keeps_what_was_there_and_drops_the_types_that_are_gone() {
    let folder = project();
    let other = "materials/other.material-type.atl";
    std::fs::write(folder.path().join(other), "").unwrap();
    let text = format!("{HEAD}- {other}\n- materials/gone.material-type.atl\n");
    std::fs::write(folder.path().join(LIST), text).unwrap();
    run(&folder, true).unwrap();
    let all = listed(&folder);
    assert_eq!(all.len(), 3, "{all:?}");
    assert_eq!(all[0], format!("- {other}"));
}

#[test]
fn a_damaged_list_is_refused_and_left_as_it_is() {
    let folder = project();
    std::fs::write(folder.path().join(LIST), "mine\n").unwrap();
    let error = run(&folder, true).unwrap_err();
    assert!(error.contains("ATL-MATERIAL-0001"), "{error}");
    assert_eq!(list(&folder).unwrap(), "mine\n");
}

#[test]
fn a_run_without_materials_of_its_own_writes_no_list() {
    let folder = Folder::new();
    run(&folder, true).unwrap();
    assert!(!folder.path().join("shaders").exists());
}
