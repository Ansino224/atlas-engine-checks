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

/// L-scene-render-09: a model and a picture written again 100 times leave no old version in the
/// view or on the GPU, and the picture is the one of a viewport opened on the last files.
#[test]
fn a_model_reloaded_100_times_keeps_the_viewport_counts() {
    // The software device: the test is about counts, and it reads the picture twice.
    let gpu = match Gpu::shared_headless_software() {
        Ok(gpu) => gpu,
        Err(e) => {
            eprintln!("skipping GPU test: {e}");
            return;
        }
    };
    let folder = Folder::project("reload-counts", SCENE);
    write(folder.path(), "assets/tri.gltf", TRI);
    write(folder.path(), "assets/rock.png", ROCK);
    let project =
        Project::open(folder.path(), engine_components(ComponentTypes::default())).unwrap();
    let scene = project.scene().unwrap();
    let opened = || {
        let mut view = ViewState::default();
        view.loader.set_root(folder.path());
        assert!(view.sync(Some(scene), &[]).is_empty());
        (view, ViewportRenderer::new(&gpu).unwrap())
    };
    let counts = |view: &ViewState, r: &mut ViewportRenderer| {
        let r = r.renderer_mut();
        [
            view.meshes.model_names().count(),
            view.meshes.texture_names().count(),
            view.meshes.material_names().count(),
            r.mesh_count(),
            r.texture_count(),
            r.material_count(),
        ]
    };
    let draw = |view: &mut ViewState, r: &mut ViewportRenderer| {
        view.touch();
        assert!(r.draw(&gpu, view, (64, 64)).unwrap());
        view.release_pixels(&r.take_uploaded());
        assert!(r.take_problems().is_empty());
        r.read(&gpu).unwrap()
    };
    let (mut view, mut renderer) = opened();
    draw(&mut view, &mut renderer);
    let start = counts(&view, &mut renderer);
    let mut last = Vec::new();
    for n in 1..=100_u8 {
        let rock = atlas_image::encode_png(1, 1, &[n, 80, 80, 255]).unwrap();
        write(folder.path(), "assets/rock.png", &rock);
        // The same triangle as other bytes: a version of its own.
        let spaces = vec![b' '; usize::from(n)];
        write(folder.path(), "assets/tri.gltf", &[TRI, &spaces].concat());
        for path in ["assets/rock.png", "assets/tri.gltf"] {
            assert!(view.reload_file(scene, path).is_none());
        }
        last = draw(&mut view, &mut renderer);
        assert_eq!(counts(&view, &mut renderer), start, "reload {n}");
    }
    let (mut fresh, mut other) = opened();
    assert_eq!(draw(&mut fresh, &mut other), last);
}

/// What the counts above do not see: the memory and the handles of a picture written again and
/// again, from the file to the pixels read back.
#[test]
fn a_picture_written_again_and_again_leaves_nothing() {
    let Ok(gpu) = Gpu::shared_headless_software() else {
        eprintln!("skipping GPU test: no software device");
        return;
    };
    let folder = Folder::project("reload-flat", SCENE);
    write(folder.path(), "assets/tri.gltf", TRI);
    write(folder.path(), "assets/rock.png", ROCK);
    let project =
        Project::open(folder.path(), engine_components(ComponentTypes::default())).unwrap();
    let scene = project.scene().unwrap();
    let opened = || {
        let mut view = ViewState::default();
        view.loader.set_root(folder.path());
        assert!(view.sync(Some(scene), &[]).is_empty());
        (view, ViewportRenderer::new(&gpu).unwrap(), 0_u8)
    };
    let measured = atlas_memtrack_alloc::flat(30, opened, |(view, renderer, n)| {
        *n = n.wrapping_add(1);
        let rock = atlas_image::encode_png(1, 1, &[*n, 80, 80, 255]).unwrap();
        write(folder.path(), "assets/rock.png", &rock);
        assert!(view.reload_file(scene, "assets/rock.png").is_none());
        view.touch();
        assert!(renderer.draw(&gpu, view, (64, 64)).unwrap());
        view.release_pixels(&renderer.take_uploaded());
        // The copy waits for the device, which frees what went only then.
        renderer.read(&gpu).unwrap();
    })
    .unwrap();
    println!("viewport picture: {measured}");
}
