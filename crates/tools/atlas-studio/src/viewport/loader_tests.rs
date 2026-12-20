//! Models named by the `Mesh` component: the path rules, the cache by content hash, the draw
//! items of a model from a scene, and a bad file shown as a marker with a coded error.

#![expect(
    clippy::float_cmp,
    reason = "the expected values are exact by construction"
)]

use std::path::Path;

use atlas_project::ComponentTypes;
use atlas_scene_render::Models;

use super::bridge::{SceneDraw, Shape, MARKER_COLOR};
use super::loader::ModelLoader;
use super::meshes::MeshLibrary;
use crate::project::Project;
use crate::studio_support::{Folder, Rig};

const TRI: &[u8] = include_bytes!("../../tests/gate-a/tri.gltf");
const ROCK: &[u8] = include_bytes!("../../tests/gate-a/rock.png");

fn scene(mesh: &str) -> String {
    format!(
        "//! atlas scene 1
{{
  entities: [
    {{ id: \"ent_tower\", name: \"Tower\", transform: {{ position: [1.0, 2.0, 3.0] }}, Mesh: {{ {mesh} }} }},
  ],
}}
"
    )
}

fn write(dir: &Path, name: &str, bytes: &[u8]) {
    let path = dir.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

#[test]
fn mesh_rejects_path_outside_project() {
    let folder = Folder::project("mesh-outside", &scene("path: \"assets/a.gltf\""));
    write(folder.path(), "assets/a.gltf", TRI);
    let mut loader = ModelLoader::default();
    loader.set_root(folder.path());
    let mut library = MeshLibrary::default();
    for path in [
        "../secret.gltf",
        "assets/../../secret.gltf",
        "/etc/secret.gltf",
        "C:/secret.gltf",
        "assets\\a.gltf",
        "",
    ] {
        let error = loader.load(&mut library, path).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-ASSET-0003", "{path}");
    }
    assert_eq!(loader.imports(), 0, "nothing was read");
    assert!(loader.load(&mut library, "assets/a.gltf").is_ok());
}

#[test]
fn model_cache_reuses_load_by_content_hash() {
    let folder = Folder::project("mesh-cache", &scene("path: \"assets/a.gltf\""));
    write(folder.path(), "assets/a.gltf", TRI);
    write(folder.path(), "assets/copy.gltf", TRI);
    let other = String::from_utf8(TRI.to_vec())
        .unwrap()
        .replace("atlas gate-a fixture", "another fixture");
    write(folder.path(), "assets/other.gltf", other.as_bytes());
    let mut loader = ModelLoader::default();
    loader.set_root(folder.path());
    let mut library = MeshLibrary::default();
    let a = loader.load(&mut library, "assets/a.gltf").unwrap();
    let again = loader.load(&mut library, "assets/a.gltf").unwrap();
    let copy = loader.load(&mut library, "assets/copy.gltf").unwrap();
    assert_eq!((a.as_str(), again.as_str()), (copy.as_str(), copy.as_str()));
    assert_eq!(loader.imports(), 1, "the same bytes are imported once");
    assert_eq!(library.model_names().count(), 1);
    let different = loader.load(&mut library, "assets/other.gltf").unwrap();
    assert_ne!(different, a);
    assert_eq!(loader.imports(), 2);
    assert_eq!(library.model_names().count(), 2);
}

#[test]
fn viewport_bridge_draws_imported_model_from_mesh() {
    let text =
        scene("path: \"assets/tri.gltf\", texture: \"assets/rock.png\", color: [1.0, 0.0, 0.0]");
    let folder = Folder::project("mesh-draw", &text);
    write(folder.path(), "assets/tri.gltf", TRI);
    write(folder.path(), "assets/rock.png", ROCK);
    let project = Project::open(folder.path(), ComponentTypes::default()).unwrap();
    let mut loader = ModelLoader::default();
    loader.set_root(folder.path());
    let mut library = MeshLibrary::default();
    let mut draw = SceneDraw::default();
    let report = draw.sync_with(
        project.scene().unwrap(),
        &mut Models::new(&mut loader, &mut library),
    );
    assert!(report.problems.is_empty(), "{:?}", report.problems);
    let items = draw.of("ent_tower");
    assert_eq!(items.len(), 1, "one part in the model");
    let item = &items[0];
    let Shape::Model { model, part } = &item.shape else {
        panic!("a model part, got {:?}", item.shape);
    };
    assert_eq!(*part, 0);
    assert!(library.mesh(&item.shape).is_some());
    assert_eq!(library.model(model).count(), 1);
    assert_eq!(item.matrix.w_axis.y.to_bits(), 2.0_f64.to_bits());
    assert_eq!(item.color, [1.0, 0.0, 0.0, 1.0], "the colour override");
    let texture = item.texture.as_deref().expect("the texture override");
    assert!(library.texture(texture).is_some());
}

#[test]
fn studio_model_load_hint_names_failing_dependency() {
    let text = scene("path: \"assets/tri.gltf\"");
    let folder = Folder::project("mesh-dependency", &text);
    let tri = String::from_utf8(TRI.to_vec()).unwrap();
    let start = tri.find("data:application").unwrap();
    let end = start + tri[start..].find('"').unwrap();
    let missing = format!("{}parts/body.bin{}", &tri[..start], &tri[end..]);
    write(folder.path(), "assets/tri.gltf", missing.as_bytes());
    let project = Project::open(folder.path(), ComponentTypes::default()).unwrap();
    let mut loader = ModelLoader::default();
    loader.set_root(folder.path());
    let mut library = MeshLibrary::default();
    let mut draw = SceneDraw::default();
    let report = draw.sync_with(
        project.scene().unwrap(),
        &mut Models::new(&mut loader, &mut library),
    );
    assert_eq!(report.problems.len(), 1);
    let d = report.problems[0].1.to_diagnostic();
    assert_eq!(d.code.to_string(), "ATL-STUDIO-0006");
    assert!(d.message.contains("ATL-IMPORT-0014"), "{}", d.message);
    let fix = d.hints.first().unwrap();
    assert!(
        fix.contains("parts/body.bin"),
        "the fix names the dependency: {fix}"
    );
    assert!(!fix.contains("Fix the `path`"), "the path is right: {fix}");
    // A path that is wrong keeps the hint about the path.
    let text = scene("path: \"assets/none.gltf\"");
    let project_folder = Folder::project("mesh-no-file", &text);
    let project = Project::open(project_folder.path(), ComponentTypes::default()).unwrap();
    let mut loader = ModelLoader::default();
    loader.set_root(project_folder.path());
    let mut draw = SceneDraw::default();
    let report = draw.sync_with(
        project.scene().unwrap(),
        &mut Models::new(&mut loader, &mut library),
    );
    let fix = report.problems[0].1.to_diagnostic().hints[0].clone();
    assert!(fix.contains("Fix the `path`"), "{fix}");
}

#[test]
fn mesh_with_missing_file_gives_coded_error_and_marker() {
    let mut rig = Rig::with(
        "mesh-missing",
        &scene("path: \"assets/missing.gltf\""),
        (1280, 720),
        crate::strings::Lang::En,
        crate::session::ThemeChoice::Dark,
    );
    rig.settle();
    let shared = rig.studio().shared();
    let items = shared.view.draw.of("ent_tower");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].shape, Shape::Cuboid, "a marker cuboid");
    assert_eq!(items[0].color, MARKER_COLOR);
    let reports: Vec<_> = shared
        .diagnostics
        .iter()
        .filter(|d| d.code == "ATL-STUDIO-0006")
        .collect();
    assert_eq!(reports.len(), 1, "reported once: {:?}", shared.diagnostics);
    assert!(reports[0].message.contains("assets/missing.gltf"));
    assert!(reports[0].message.contains("ATL-ASSET-0005"));
    assert_eq!(reports[0].entity.as_deref(), Some("ent_tower"));
    assert!(reports[0].fix.is_some());
}
