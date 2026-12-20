//! The window's handling of decoded pixels (L-scene-render-06): once a pass uploaded a texture,
//! the view drops its pixels (the GPU keeps the texture); a new renderer (a lost device) gets
//! them back from the files first. GPU tests skip with a message when there is no adapter.

use std::path::Path;

use atlas_project::ComponentTypes;
use atlas_rhi::Gpu;

use super::render::ViewportRenderer;
use super::state::ViewState;
use crate::project::{engine_components, Project};
use crate::studio_support::Folder;

const TRI: &[u8] = include_bytes!("../../tests/gate-a/tri.gltf");
const ROCK: &[u8] = include_bytes!("../../tests/gate-a/rock.png");

const SCENE: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_boulder\", Mesh: { path: \"assets/tri.gltf\", texture: \"assets/rock.png\", color: [] } },
  ],
}
";

fn write(dir: &Path, name: &str, bytes: &[u8]) {
    let path = dir.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

#[test]
fn studio_window_releases_texture_pixels_after_upload() {
    let gpu = match Gpu::shared_headless() {
        Ok(gpu) => gpu,
        Err(e) => {
            eprintln!("skipping GPU test: {e}");
            return;
        }
    };
    let folder = Folder::project("release-pixels", SCENE);
    write(folder.path(), "assets/tri.gltf", TRI);
    write(folder.path(), "assets/rock.png", ROCK);
    let project =
        Project::open(folder.path(), engine_components(ComponentTypes::default())).unwrap();
    let scene = project.scene().unwrap();
    let mut view = ViewState::default();
    view.loader.set_root(folder.path());
    assert!(view.sync(Some(scene), &[]).is_empty());
    let decoded = view.meshes.pixel_bytes();
    assert!(decoded > 0, "the picture is decoded");

    let mut renderer = ViewportRenderer::new(&gpu).unwrap();
    assert!(renderer.draw(&gpu, &view, (64, 64)).unwrap());
    let picture = renderer.read(&gpu).unwrap();
    // The window's step after a pass: what the pass uploaded loses its CPU pixels.
    let uploaded = renderer.take_uploaded();
    assert!(!uploaded.is_empty(), "the pass uploaded the texture");
    view.release_pixels(&uploaded);
    assert_eq!(view.meshes.pixel_bytes(), 0, "no decoded pixels are kept");
    assert!(renderer.take_uploaded().is_empty(), "reported once");
    // The same renderer draws the same picture from the texture on the GPU.
    view.touch();
    assert!(renderer.draw(&gpu, &view, (64, 64)).unwrap());
    assert_eq!(renderer.read(&gpu).unwrap(), picture);
    assert!(renderer.take_problems().is_empty());

    // A new renderer (the device was lost): the pixels come back from the files first.
    let mut fresh = ViewportRenderer::new(&gpu).unwrap();
    assert!(view.restore_pixels(scene).is_empty());
    assert_eq!(view.meshes.pixel_bytes(), decoded);
    assert!(fresh.draw(&gpu, &view, (64, 64)).unwrap());
    assert!(fresh.take_problems().is_empty());
    assert_eq!(fresh.read(&gpu).unwrap(), picture);
}
