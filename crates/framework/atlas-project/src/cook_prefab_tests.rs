//! Tests of what the prefabs of a project bring into its pack (SPN-1): a prefab is packed when a
//! packed scene or prefab instances it, when a text of a packed script is its name, or when
//! `pack.include` names it, and the files it and the overrides of its instances name follow.
//! Written before the code.

use std::path::Path;

use atlas_assets::{reach, CookRules, Named, Project, ProjectPath, Reached};
use atlas_format::{parse, Limits};

use crate::testutil::Scratch;
use crate::{Manifest, ProjectRules, MANIFEST_FILE};

fn write(dir: &Path, relative: &str, text: &str) {
    let full = dir.join(relative);
    std::fs::create_dir_all(full.parent().unwrap()).unwrap();
    std::fs::write(full, text).unwrap();
}

const SCENE: &str = r#"//! atlas scene 1
{ entities: [ { id: "ent_floor" } ],
  instances: [
    { id: "ins_lamp1", prefab: "lamp", overrides: [
      { target: "ent_stand", op: "set", path: "Mesh", value: { path: "models/red.gltf" } },
      { target: "ent_stand", op: "set", path: "AudioSource.sound", value: "sounds/hum.wav" },
    ] },
  ] }
"#;

const LAMP: &str = r#"//! atlas prefab 1
{ entities: [ { id: "ent_stand", Mesh: { path: "models/lamp.gltf", texture: "", color: [] } } ],
  instances: [ { id: "ins_shade", prefab: "shade" } ] }
"#;

const SHADE: &str = r#"//! atlas prefab 1
{ entities: [ { id: "ent_cloth", Mesh: { path: "models/shade.gltf", texture: "", color: [] } } ] }
"#;

const PLAIN: &str = "//! atlas prefab 1\n{ entities: [ { id: \"ent_thing\" } ] }\n";

/// A scene with an instance of `lamp` (which instances `shade` in a subfolder), a script whose
/// text is the name `crate`, a `pack.include` of `extra`, and a prefab nothing names.
fn sample(dir: &Path) {
    let manifest = Manifest::new("demo").unwrap();
    write(dir, MANIFEST_FILE, &manifest.to_text().unwrap());
    write(
        dir,
        "settings.atl",
        "//! atlas settings 1\n{ scripts: { files: [\"scripts/maker.as\"] }, pack: { include: [\"prefabs/extra.atl\"] } }\n",
    );
    write(dir, "scenes/main.atl", SCENE);
    write(dir, "prefabs/lamp.atl", LAMP);
    write(dir, "prefabs/parts/shade.atl", SHADE);
    write(dir, "prefabs/crate.atl", PLAIN);
    write(dir, "prefabs/extra.atl", PLAIN);
    write(dir, "prefabs/unused.atl", PLAIN);
    write(dir, "scripts/maker.as", "void tick() { make(\"crate\"); }");
    for file in [
        "models/lamp.gltf",
        "models/red.gltf",
        "models/shade.gltf",
        "sounds/hum.wav",
    ] {
        write(dir, file, "bytes");
    }
}

fn named(project: &Project, file: &str, text: &str) -> Vec<(String, String)> {
    let document = parse(file, text, &Limits::default()).unwrap();
    ProjectRules
        .document_files(project, &ProjectPath::new(file).unwrap(), &document)
        .unwrap()
        .into_iter()
        .map(|Named { place, target }| (place, target))
        .collect()
}

fn reach_project(dir: &Path) -> Reached {
    let project = Project::open(dir).unwrap();
    reach(
        &project,
        &[MANIFEST_FILE],
        &[&ProjectRules],
        &Limits::default(),
    )
    .unwrap()
}

fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter()
        .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
        .collect()
}

#[test]
fn a_scene_names_the_prefab_of_each_instance_and_the_files_of_its_overrides() {
    let dir = Scratch::new();
    sample(dir.path());
    let project = Project::open(dir.path()).unwrap();
    assert_eq!(
        named(&project, "scenes/main.atl", SCENE),
        pairs(&[
            ("instances[0].prefab", "prefabs/lamp.atl"),
            ("instances[0].overrides[0].Mesh.path", "models/red.gltf"),
            (
                "instances[0].overrides[1].AudioSource.sound",
                "sounds/hum.wav"
            ),
        ])
    );
    // A prefab names its files and its own instances, in a subfolder too.
    assert_eq!(
        named(&project, "prefabs/lamp.atl", LAMP),
        pairs(&[
            ("entities[0].Mesh.path", "models/lamp.gltf"),
            ("instances[0].prefab", "prefabs/parts/shade.atl"),
        ])
    );
}

#[test]
fn a_prefab_is_packed_by_instance_script_text_or_include() {
    let dir = Scratch::new();
    sample(dir.path());
    let reached = reach_project(dir.path());
    assert!(reached.problems.is_empty(), "{:?}", reached.problems);
    let files: Vec<&str> = reached.files.keys().map(ProjectPath::as_str).collect();
    for wanted in [
        "prefabs/lamp.atl",
        "prefabs/parts/shade.atl",
        "prefabs/crate.atl",
        "prefabs/extra.atl",
        "models/lamp.gltf",
        "models/red.gltf",
        "models/shade.gltf",
        "sounds/hum.wav",
    ] {
        assert!(files.contains(&wanted), "{wanted} in {files:?}");
    }
    let unused: Vec<&str> = reached.unused.iter().map(ProjectPath::as_str).collect();
    assert_eq!(unused, ["prefabs/unused.atl"]);
}

#[test]
fn an_instance_of_a_prefab_no_file_holds_stops_the_export_naming_it() {
    let dir = Scratch::new();
    sample(dir.path());
    std::fs::remove_file(dir.path().join("prefabs/lamp.atl")).unwrap();
    let reached = reach_project(dir.path());
    let found: Vec<String> = reached.problems.iter().map(ToString::to_string).collect();
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0].contains("instances[0].prefab") && found[0].contains("prefabs/lamp.atl"),
        "{found:?}"
    );
}

#[test]
fn a_script_names_a_prefab_once_by_its_name() {
    let dir = Scratch::new();
    sample(dir.path());
    write(
        dir.path(),
        "scripts/maker.as",
        "void tick() {\n  make(\"crate\");\n  make(\"crate\");\n  make(\"lamp\");\n}",
    );
    let project = Project::open(dir.path()).unwrap();
    let found: Vec<(String, String)> = ProjectRules
        .source_files(&project, &ProjectPath::new("scripts/maker.as").unwrap())
        .unwrap()
        .into_iter()
        .map(|Named { place, target }| (place, target))
        .collect();
    assert_eq!(
        found,
        pairs(&[
            ("line 2", "prefabs/crate.atl"),
            ("line 4", "prefabs/lamp.atl"),
        ])
    );
}
