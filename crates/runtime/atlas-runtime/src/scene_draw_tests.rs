//! The scene drawn by the runtime: `Mesh` components resolved at load into renderer mesh and
//! texture ids (through `atlas-scene-render`, the path the Studio viewport uses), drawn at the
//! entity's world matrix; a bad path is a marker and a coded warning, never a failed load.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]
#![expect(clippy::float_cmp, reason = "the colours are copied, not computed")]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use atlas_math::{Mat4, Vec3};
use atlas_scene_render::{Shape, MARKER_COLOR};

use crate::project::run_project;
use crate::{Drawable, SceneId, Simulation as _};

const NODES: &[u8] = include_bytes!("../tests/data/nodes.gltf");
const JPEG: &[u8] = include_bytes!("../tests/data/red_8x8.jpg");

/// A temporary project folder with `scene` and the model files, removed on drop.
struct Folder(PathBuf);

impl Folder {
    fn new(scene: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("atlas-runtime-draw-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("scenes")).unwrap();
        std::fs::create_dir_all(dir.join("assets")).unwrap();
        std::fs::write(
            dir.join("project.atl"),
            "//! atlas project 1\n{ name: \"demo\", engine_api: \"0.1..0.2\", trust: \"full\", \
             entry_scene: \"scenes/main.atl\", settings: \"settings.atl\" }\n",
        )
        .unwrap();
        std::fs::write(dir.join("settings.atl"), "//! atlas settings 1\n{}\n").unwrap();
        std::fs::write(dir.join("scenes/main.atl"), scene).unwrap();
        std::fs::write(dir.join("assets/nodes.gltf"), NODES).unwrap();
        std::fs::write(dir.join("assets/red.jpg"), JPEG).unwrap();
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

const SCENE: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_model\", transform: { position: [1.0, 2.0, 3.0] },
      Mesh: { path: \"assets/nodes.gltf\", texture: \"assets/red.jpg\", color: [] } },
    { id: \"ent_crate\", transform: { position: [0.0, 0.0, -2.0] },
      Look: { r: 1.0, g: 0.0, b: 0.0, sx: 2.0, sy: 1.0, sz: 1.0 } },
  ],
}
";

#[test]
fn runtime_draws_mesh_component_with_texture() {
    let p = Folder::new(SCENE);
    let mut run = run_project(p.path(), |_| {}).unwrap();
    assert!(run.diagnostic_lines().unwrap().is_empty());
    run.step().unwrap();
    let snapshot = run.host().extract();
    let table = run.draw_table();
    let models: Vec<_> = snapshot
        .draw_items()
        .into_iter()
        .filter(|i| matches!(table.shape(i.mesh), Some(Shape::Model { .. })))
        .collect();
    assert_eq!(models.len(), 2, "the base node and its child arm");
    let placed = Mat4::from_translation(Vec3::new(1.0, 2.0, 3.0));
    for item in &models {
        assert_eq!(item.matrix, placed, "the node matrices are in the meshes");
        let texture = item.texture.expect("the Mesh texture is drawn");
        assert!(table.texture(texture).unwrap().starts_with("texture/"));
    }
    let (meshes, textures) = run.uploads();
    assert_eq!(
        meshes.len(),
        3,
        "two model parts and the cuboid of the look"
    );
    assert_eq!(textures.len(), 1);
    assert_eq!((textures[0].width, textures[0].height), (8, 8));
    // The look is drawn as before, with its size in the matrix.
    let cube = snapshot
        .draw_items()
        .into_iter()
        .find(|i| table.shape(i.mesh) == Some(&Shape::Cuboid))
        .unwrap();
    assert_eq!(cube.color, [1.0, 0.0, 0.0, 1.0]);
    assert_eq!(
        cube.matrix,
        Mat4::from_translation(Vec3::new(0.0, 0.0, -2.0))
            * Mat4::from_scale(Vec3::new(2.0, 1.0, 1.0))
    );
}

#[test]
fn runtime_resolves_mesh_at_load_and_reports_bad_path_with_code() {
    let p = Folder::new(
        "//! atlas scene 1
{
  entities: [
    { id: \"ent_broken\", transform: { position: [0.0, 1.0, 0.0] },
      Mesh: { path: \"assets/missing.gltf\", texture: \"\", color: [] } },
    { id: \"ent_model\", Mesh: { path: \"assets/nodes.gltf\", texture: \"\", color: [] } },
  ],
}
",
    );
    let mut run = run_project(p.path(), |_| {}).unwrap();
    // Resolved at load: every entity that draws has its parts before the first tick.
    let world = &run.host().sim().world;
    let mut parts: Vec<(String, usize)> = world
        .iter_entities()
        .filter_map(|e| {
            Some((
                world.get::<SceneId>(e)?.0.clone(),
                world.get::<Drawable>(e)?.0.len(),
            ))
        })
        .collect();
    parts.sort();
    assert_eq!(
        parts,
        [("ent_broken".to_owned(), 1), ("ent_model".to_owned(), 2)]
    );
    let lines = run.diagnostic_lines().unwrap();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
        lines[0].starts_with("atlas run: warning: ATL-DRAW-0001")
            && lines[0].contains("ent_broken")
            && lines[0].contains("assets/missing.gltf"),
        "{}",
        lines[0]
    );
    assert!(run.diagnostic_lines().unwrap().is_empty(), "reported once");
    run.step().unwrap();
    let snapshot = run.host().extract();
    let table = run.draw_table();
    let marker = snapshot
        .draw_items()
        .into_iter()
        .find(|i| table.shape(i.mesh) == Some(&Shape::Cuboid))
        .unwrap();
    assert_eq!(marker.color, MARKER_COLOR);
    assert_eq!(marker.matrix.w_axis.truncate(), Vec3::new(0.0, 1.0, 0.0));
}

#[test]
fn runtime_picture_shows_the_textured_model() {
    let Ok(gpu) = atlas_rhi::Gpu::shared_headless() else {
        eprintln!("skipping GPU test: no adapter");
        return;
    };
    let p = Folder::new(
        "//! atlas scene 1
{
  entities: [
    { id: \"ent_model\", transform: { position: [-1.0, 1.0, 0.0], scale: [3.0, 3.0, 3.0] },
      Mesh: { path: \"assets/nodes.gltf\", texture: \"assets/red.jpg\", color: [] } },
  ],
}
",
    );
    let mut run = run_project(p.path(), |_| {}).unwrap();
    run.step().unwrap();
    // The window path: the uploads in id order to a fresh renderer, then the extracted picture.
    let format = atlas_rhi::TextureFormat::Rgba8Unorm;
    let mut renderer = atlas_render::Renderer::new(&gpu, format).unwrap();
    let (meshes, textures) = run.uploads();
    for (id, mesh) in meshes.iter().enumerate() {
        assert_eq!(renderer.add_mesh(&gpu, mesh).unwrap(), id);
    }
    for (id, t) in textures.iter().enumerate() {
        let added = renderer.add_texture(&gpu, t.width, t.height, &t.rgba, t.srgb);
        assert_eq!(added.unwrap(), id);
    }
    let size = 96;
    let usage = atlas_rhi::TextureUsage::RENDER_TARGET | atlas_rhi::TextureUsage::COPY_SRC;
    let target = gpu
        .create_texture("target", size, size, format, usage)
        .unwrap();
    let s = run.host().extract();
    renderer
        .render(&gpu, &target, &s.camera, &s.light, &s.draw_items(), s.clear)
        .unwrap();
    let rgba = gpu.read_texture(&target).unwrap();
    let red = rgba
        .chunks_exact(4)
        .filter(|p| p[0] > 60 && u16::from(p[1]) * 3 < u16::from(p[0]))
        .count();
    assert!(red > 100, "the red JPEG on the model shows: {red} pixels");
    assert!(gpu.take_errors().is_empty());
}

const LIT: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_crate\", transform: { position: [0.0, 0.0, -2.0] }, Look: { r: 1.0, g: 0.0, b: 0.0 } },
    { id: \"ent_skyone\", Environment: { sky_zenith: [0.1, 0.3, 0.9], tone_curve: \"neutral\", sun_azimuth: 120.0, fog_end: 80.0 } },
  ],
}
";

#[test]
fn runtime_applies_the_scene_environment_to_the_renderer() {
    let p = Folder::new(LIT);
    let mut run = run_project(p.path(), |_| {}).unwrap();
    assert!(run.diagnostic_lines().unwrap().is_empty());
    let doc = atlas_format::parse("main.atl", LIT, &atlas_format::Limits::default()).unwrap();
    let expected = atlas_scene_render::scene_shading(&doc.value)
        .unwrap()
        .unwrap();
    assert_eq!(
        run.shading(),
        Some(&expected),
        "the run keeps the scene look"
    );
    assert_eq!(expected.grade.tone_map, atlas_render::ToneMap::Neutral);
    run.step().unwrap();
    assert_eq!(
        run.host().extract().light,
        expected.light,
        "the sun lights the extract"
    );

    // The window path: a fresh renderer gets the run's shading once.
    if let Ok(gpu) = atlas_rhi::Gpu::shared_headless() {
        let format = atlas_rhi::TextureFormat::Rgba8Unorm;
        let mut renderer = atlas_render::Renderer::new(&gpu, format).unwrap();
        atlas_scene_render::apply(&mut renderer, run.shading());
        assert_eq!(renderer.lighting(), Some(expected.lighting));
        assert_eq!(renderer.grade(), expected.grade);
    } else {
        eprintln!("skipping the GPU half: no adapter");
    }

    let bad = Folder::new(&LIT.replace("\"neutral\"", "\"sepia\""));
    let error = run_project(bad.path(), |_| {}).unwrap_err().to_string();
    assert!(
        error.contains("ATL-DRAW-0003") && error.contains("ent_skyone"),
        "{error}"
    );
}

/// Settings that set every key of the sun's cascades (LG-3a), each to a value no default has.
const CASCADES: &str = "//! atlas settings 1
{ render: { shadow: { directional: { cascades: 2, distance: 80.0, first_far: 6.0, overlap: 0.25, lambda: 0.5, resolution: 1024 } } } }
";

#[test]
fn project_shadow_cascade_keys_reach_the_runtime_renderer() {
    let p = Folder::new(LIT);
    std::fs::write(p.path().join("settings.atl"), CASCADES).unwrap();
    let run = run_project(p.path(), |_| {}).unwrap();
    let expected = atlas_render::SunShadow {
        cascades: 2,
        distance: 80.0,
        first_far: 6.0,
        overlap: 0.25,
        lambda: 0.5,
        resolution: 1024,
        ..atlas_render::SunShadow::default()
    };
    let shading = run.shading().copied().unwrap();
    assert_eq!(
        shading.shadow,
        Some(expected),
        "the run's sun follows the keys"
    );
    // The rest of the look is the scene's.
    let doc = atlas_format::parse("main.atl", LIT, &atlas_format::Limits::default()).unwrap();
    let scene = atlas_scene_render::scene_shading(&doc.value)
        .unwrap()
        .unwrap();
    assert_eq!(
        (shading.lighting, shading.grade),
        (scene.lighting, scene.grade)
    );

    // The window path hands the renderer the run's shading.
    if let Ok(gpu) = atlas_rhi::Gpu::shared_headless() {
        let format = atlas_rhi::TextureFormat::Rgba8Unorm;
        let mut renderer = atlas_render::Renderer::new(&gpu, format).unwrap();
        atlas_scene_render::apply(&mut renderer, run.shading());
        assert_eq!(renderer.sun_shadow(), Some(expected));
        assert!(renderer.take_shadow_warnings().is_empty());
    } else {
        eprintln!("skipping the GPU half: no adapter");
    }
}

/// Settings that set every key of the sun's contact shadows (LG-3b), each to a value no default
/// has.
const CONTACT: &str = "//! atlas settings 1
{ render: { shadow: { contact: { on: true, length: 0.5, steps: 24, thickness: 0.05 } } } }
";

#[test]
fn project_contact_keys_reach_the_runtime_renderer() {
    let expected = atlas_render::ContactShadow {
        length: 0.5,
        steps: 24,
        thickness: 0.05,
    };
    let p = Folder::new(LIT);
    std::fs::write(p.path().join("settings.atl"), CONTACT).unwrap();
    let run = run_project(p.path(), |_| {}).unwrap();
    assert_eq!(
        run.contact_shadow(),
        Some(expected),
        "the run follows the keys"
    );

    // A project that sets no key draws them, with the defaults (design section 10).
    let bare = Folder::new(LIT);
    let plain = run_project(bare.path(), |_| {}).unwrap();
    assert_eq!(
        plain.contact_shadow(),
        Some(atlas_render::ContactShadow::default())
    );
    // `render.shadow.contact: false` turns them off.
    let off = Folder::new(LIT);
    std::fs::write(
        off.path().join("settings.atl"),
        "//! atlas settings 1\n{ render: { shadow: { contact: false } } }\n",
    )
    .unwrap();
    assert_eq!(
        run_project(off.path(), |_| {}).unwrap().contact_shadow(),
        None
    );

    // The window path hands the renderer the run's contact shadows beside its sun.
    #[cfg(feature = "window")]
    {
        match atlas_rhi::Gpu::shared_headless() {
            Ok(gpu) => {
                let frames = crate::frames::GpuFrames::of(&run, std::sync::Arc::new(gpu)).unwrap();
                assert_eq!(frames.renderer().contact_shadow(), Some(expected));
                assert!(frames.renderer().sun_shadow().is_some(), "the sun casts");
                assert_eq!(frames.renderer().aa().samples, 4, "edges are multisampled");
            }
            Err(e) => eprintln!("skipping the GPU half: {e}"),
        }
    }
}

#[test]
fn project_occlusion_key_reaches_the_runtime_renderer() {
    use atlas_render::AoMode;
    let bare = Folder::new(LIT);
    let run = run_project(bare.path(), |_| {}).unwrap();
    assert_eq!(run.render_settings().ao, AoMode::Off, "off by default");
    let p = Folder::new(LIT);
    std::fs::write(
        p.path().join("settings.atl"),
        "//! atlas settings 1\n{ render: { post: { ao: \"cheap\" } } }\n",
    )
    .unwrap();
    let run = run_project(p.path(), |_| {}).unwrap();
    // `Renderer::with_settings` draws with it: `ao_tests.rs` of atlas-render.
    assert_eq!(run.render_settings().ao, AoMode::Cheap);
}

#[test]
fn runtime_without_environment_draws_the_engine_default() {
    let p = Folder::new(SCENE);
    let mut run = run_project(p.path(), |_| {}).unwrap();
    assert_eq!(run.shading(), None);
    run.step().unwrap();
    let light = run.host().extract().light;
    assert_eq!(light.direction, Vec3::new(-0.4, -1.0, -0.6));
    assert_eq!(light.ambient, 0.3);
}
