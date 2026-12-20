//! One upload table for the Studio viewport and the run (RO-2): the viewport resolves its items
//! through `atlas-scene-render`'s `DrawTable`, as a run does, so a scene holds the same GPU
//! objects in both, and what the scene no longer draws is freed once. GPU tests use the software
//! device (they are about counts) and skip with a message when there is none.

use std::path::Path;

use atlas_project::{ComponentTypes, SceneDoc};
use atlas_render::Renderer;
use atlas_rhi::Gpu;
use atlas_scene_render::{GpuObjects, Uploads};

use super::meshes::{MaterialData, ModelPart, TextureData};
use super::model::items;
use super::render::{ViewportRenderer, FORMAT};
use super::state::ViewState;
use crate::project::{engine_components, Project};
use crate::studio_support::Folder;

const TRI: &[u8] = include_bytes!("../../tests/gate-a/tri.gltf");
const ROCK: &[u8] = include_bytes!("../../tests/gate-a/rock.png");

/// A textured model and two boxes of the same shape.
const FULL: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_boulder\", Mesh: { path: \"assets/tri.gltf\", texture: \"assets/rock.png\", color: [] } },
    { id: \"ent_crate\", transform: { position: [2.0, 0.0, 0.0] },
      Look: { r: 0.6, g: 0.4, b: 0.2, sx: 1.0, sy: 1.0, sz: 1.0 } },
    { id: \"ent_crate2\", transform: { position: [-2.0, 0.0, 0.0] },
      Look: { r: 0.2, g: 0.4, b: 0.6, sx: 1.0, sy: 1.0, sz: 1.0 } },
  ],
}
";

/// The same scene with the model removed.
const BOXES: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_crate\", transform: { position: [2.0, 0.0, 0.0] },
      Look: { r: 0.6, g: 0.4, b: 0.2, sx: 1.0, sy: 1.0, sz: 1.0 } },
    { id: \"ent_crate2\", transform: { position: [-2.0, 0.0, 0.0] },
      Look: { r: 0.2, g: 0.4, b: 0.6, sx: 1.0, sy: 1.0, sz: 1.0 } },
  ],
}
";

fn gpu() -> Option<Gpu> {
    match Gpu::shared_headless_software() {
        Ok(gpu) => Some(gpu),
        Err(e) => {
            eprintln!("skipping GPU test: {e}");
            None
        }
    }
}

fn write(dir: &Path, name: &str, bytes: &[u8]) {
    let path = dir.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

/// A project folder with `scene` and the model files.
fn project(test: &str, scene: &str) -> Folder {
    let folder = Folder::project(test, scene);
    write(folder.path(), "assets/tri.gltf", TRI);
    write(folder.path(), "assets/rock.png", ROCK);
    folder
}

/// Writes the project's scene as `scene`, opens the project and syncs `view` to it; the project
/// is closed again (a folder is open in one session at a time).
fn sync(view: &mut ViewState, folder: &Folder, scene: &str) {
    write(folder.path(), "scenes/main.atl", scene.as_bytes());
    let project =
        Project::open(folder.path(), engine_components(ComponentTypes::default())).unwrap();
    let doc: &SceneDoc = project.scene().unwrap();
    // The scene opened again from its file, as after "Changed on disk": the view reads it whole
    // (a document opened anew starts at the same revision, so an update alone sees no change).
    view.sync(None, &[]);
    assert!(view.sync(Some(doc), &[]).is_empty());
}

/// Meshes, textures and materials on a renderer.
fn counts(r: &mut Renderer) -> [usize; 3] {
    [r.mesh_count(), r.texture_count(), r.material_count()]
}

/// Draws the view again, with no problem, and gives the renderer's counts.
fn draw(gpu: &Gpu, view: &mut ViewState, r: &mut ViewportRenderer) -> [usize; 3] {
    view.touch();
    assert!(r.draw(gpu, view, (64, 64)).unwrap());
    let problems = r.take_problems();
    assert!(problems.is_empty(), "{problems:?}");
    counts(r.renderer_mut())
}

/// The objects a run of the project's scene uploads to a renderer of the viewport's kind.
fn run_counts(gpu: &Gpu, folder: &Folder) -> [usize; 3] {
    let run = atlas_runtime::run_project(folder.path(), |_| {}).unwrap();
    let (meshes, textures) = run.uploads();
    let uploads = Uploads::in_order(meshes, textures, run.materials());
    let mut renderer = Renderer::with_samples(gpu, FORMAT, 4).unwrap();
    GpuObjects::default()
        .apply(gpu, &mut renderer, &uploads)
        .unwrap();
    counts(&mut renderer)
}

/// A view of the project's folder.
fn view_of(folder: &Folder) -> ViewState {
    let mut view = ViewState::default();
    view.loader.set_root(folder.path());
    view
}

/// RO-2: the viewport and a run of the same scene hold the same objects, also after the scene
/// changed under the viewport (a removed model is freed, as a run of the new scene never has it).
#[test]
fn viewport_and_run_upload_the_same_objects() {
    let Some(gpu) = gpu() else { return };
    let folder = project("same-uploads", FULL);
    let mut view = view_of(&folder);
    sync(&mut view, &folder, FULL);
    let mut viewport = ViewportRenderer::new(&gpu).unwrap();
    let drawn = draw(&gpu, &mut view, &mut viewport);
    assert_eq!(drawn, run_counts(&gpu, &folder), "the full scene");
    assert_eq!(
        drawn[0], 2,
        "the model's mesh and one box shared by both boxes"
    );

    sync(&mut view, &folder, BOXES);
    let drawn = draw(&gpu, &mut view, &mut viewport);
    assert_eq!(
        drawn,
        run_counts(&gpu, &folder),
        "the scene without the model"
    );
    assert_eq!(drawn, [1, 0, 0], "only the box");
}

/// RO-2 with RO-1: an entity removed from the scene frees its mesh, texture and material once:
/// the next passes free nothing again (a second free would be a coded problem), and the entity
/// put back is uploaded again and drawn as before. A texture whose decoded pixels the window
/// released stays on the GPU (it is the only copy) and is used again when the entity returns.
#[test]
fn a_removed_entity_frees_its_upload_once() {
    let Some(gpu) = gpu() else { return };
    let folder = project("frees-once", FULL);
    for release in [false, true] {
        let mut view = view_of(&folder);
        sync(&mut view, &folder, FULL);
        let mut r = ViewportRenderer::new(&gpu).unwrap();
        let start = draw(&gpu, &mut view, &mut r);
        let picture = r.read(&gpu).unwrap();
        if release {
            view.release_pixels(&r.take_uploaded());
            assert_eq!(view.meshes.pixel_bytes(), 0);
        }
        sync(&mut view, &folder, BOXES);
        let without = draw(&gpu, &mut view, &mut r);
        let kept = usize::from(release);
        assert_eq!(without, [start[0] - 1, kept, 0], "released {release}");
        assert_eq!(draw(&gpu, &mut view, &mut r), without, "freed once");
        sync(&mut view, &folder, FULL);
        assert_eq!(draw(&gpu, &mut view, &mut r), start, "uploaded again");
        assert_eq!(r.read(&gpu).unwrap(), picture, "released {release}");
    }
}

/// A material whose texture the device refuses is not drawn without it: the item is a marker,
/// with the texture's coded error once, as before RO-2.
#[test]
fn a_material_with_a_refused_texture_is_a_marker() {
    let Some(gpu) = gpu() else { return };
    let mut view = ViewState::default();
    let broken = TextureData {
        width: 2,
        height: 2,
        rgba: vec![200; 15],
        srgb: false,
        sampler: atlas_render::SamplerDesc::default(),
    };
    view.meshes.add_texture("rough/normal", broken);
    view.meshes.add_material(
        "rough/stone",
        MaterialData {
            material: atlas_render::Material::default(),
            metallic_roughness_texture: None,
            normal_texture: Some("rough/normal".to_owned()),
            occlusion_texture: None,
            emissive_texture: None,
        },
    );
    let part = ModelPart {
        mesh: atlas_render::MeshData::cuboid([0.5; 3]),
        matrix: atlas_math::Mat4::IDENTITY,
        color: [1.0; 4],
        texture: None,
        material: Some("rough/stone".to_owned()),
    };
    view.meshes.add_model("rough", vec![part]);
    let placed = items(
        &view.meshes,
        "ent_user",
        "rough",
        atlas_math::Mat4::IDENTITY,
    );
    view.draw.set_entity("ent_user", placed);
    let mut r = ViewportRenderer::new(&gpu).unwrap().solid_only();
    assert!(r.draw(&gpu, &view, (32, 32)).unwrap());
    let problems = r.take_problems();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert_eq!(problems[0].0, "ent_user");
    assert!(problems[0].1.to_string().contains("ATL-RENDER-0012"));
    assert_eq!(
        r.renderer_mut().last_stats().instances,
        1,
        "the marker alone"
    );
    view.touch();
    assert!(r.draw(&gpu, &view, (32, 32)).unwrap());
    assert!(r.take_problems().is_empty(), "reported once");
}
