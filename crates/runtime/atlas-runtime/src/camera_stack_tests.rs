//! Render layers and the camera stack (SCP-5): which layers an entity is on, the cameras with a
//! `CameraLayer` drawn after the main one by their order, the values refused at load, a scene
//! without either component unchanged, and the picture of two cameras at 1 and 4 threads.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use atlas_math::Vec3;
use atlas_render::CameraClear;

use crate::project::run_project;
use crate::{ProjectRun, Snapshot, SnapshotStack};

/// A world of two blocks under the default sky, seen by a main camera.
const WORLD: &str = "\
    { id: \"ent_world1\", transform: { position: [0.0, 0.0, 0.0] }, Look: { r: 0.8, g: 0.2, b: 0.2, sx: 2.0, sy: 2.0, sz: 2.0 } },
    { id: \"ent_ground\", transform: { position: [0.0, -1.5, 0.0] }, Look: { r: 0.2, g: 0.6, b: 0.3, sx: 12.0, sy: 1.0, sz: 12.0 } },
    { id: \"ent_skyone\", Environment: {} },";
/// The main camera of [`WORLD`].
const MAIN: &str = "
    { id: \"ent_camera\", transform: { position: [0.0, 1.0, 6.0] }, Camera: { priority: 1, ortho_height: 0.0 } },";
/// The result of eight ticks of [`WORLD`] and [`MAIN`], taken on the commit before the render
/// layers existed (da81723b).
const HASH_BEFORE: &str = "11508dabc9c2d5c4a764bee1defb872770a4aac64a821eb5082f29da63755862";

/// A block on the layer `hud` far from the world, and a parallel camera that draws only it.
const HUD: &str = "
    { id: \"ent_gauge1\", transform: { position: [500.0, 3.5, 0.0] }, Look: { r: 0.9, g: 0.8, b: 0.1, sx: 6.0, sy: 1.0, sz: 1.0 }, RenderLayers: { layers: \"hud\" } },
    { id: \"ent_hudcam\", transform: { position: [500.0, 0.0, 10.0] }, Camera: { priority: 9, ortho_height: 10.0 }, CameraLayer: { order: 1, layers: \"hud\" } },";
const HUD_NAMES: &str = "{ render: { layer_names: \"hud, map\" } }";

struct Folder(PathBuf);

impl Folder {
    fn new(settings: &str, entities: &[&str]) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("atlas-runtime-stack-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("scenes")).unwrap();
        let write = |name: &str, text: String| std::fs::write(dir.join(name), text).unwrap();
        write(
            "project.atl",
            "//! atlas project 1\n{ name: \"demo\", engine_api: \"0.1..0.2\", trust: \"full\", \
             entry_scene: \"scenes/main.atl\", settings: \"settings.atl\" }\n"
                .to_owned(),
        );
        write(
            "settings.atl",
            format!("//! atlas settings 1\n{settings}\n"),
        );
        write(
            "scenes/main.atl",
            format!(
                "//! atlas scene 1\n{{\n  entities: [\n{}\n  ],\n}}\n",
                entities.concat()
            ),
        );
        Self(dir)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn run(settings: &str, entities: &[&str]) -> ProjectRun {
    let folder = Folder::new(settings, entities);
    let mut run = run_project(&folder.0, |_| {}).unwrap();
    run.step().unwrap();
    let lines = run.diagnostic_lines().unwrap();
    assert!(lines.is_empty(), "{lines:?}");
    run
}

/// The code and the text of the refusal of a scene.
fn refusal(settings: &str, entities: &[&str]) -> String {
    let folder = Folder::new(settings, entities);
    run_project(&folder.0, |_| {}).unwrap_err().to_string()
}

/// The render layers of the item whose colour has the red `red`.
fn layers_of(s: &Snapshot, red: f32) -> u32 {
    let at = s
        .draw_items()
        .iter()
        .position(|i| (i.color[0] - red).abs() < 1e-6)
        .unwrap();
    s.stack.view().layers_of(at)
}

#[test]
fn entity_without_layers_is_on_default() {
    let both = "
    { id: \"ent_bothof\", transform: { position: [9.0, 0.0, 0.0] }, Look: { r: 0.5 }, RenderLayers: { layers: \"default, 2\" } },
    { id: \"ent_empty1\", transform: { position: [9.0, 0.0, 0.0] }, Look: { r: 0.25 }, RenderLayers: { } },";
    let s = run(HUD_NAMES, &[WORLD, MAIN, HUD, both]).extract();
    assert_eq!(layers_of(&s, 0.8), 0b1, "no component: layer 0");
    assert_eq!(layers_of(&s, 0.25), 0b1, "an empty list: layer 0");
    assert_eq!(layers_of(&s, 0.9), 0b10, "hud");
    assert_eq!(layers_of(&s, 0.5), 0b101, "default and layer 2 by number");
    assert_eq!(s.stack.base_layers, u32::MAX, "the main camera draws all");
    assert_eq!(s.stack.cameras[0].layers, 0b10);
    assert_eq!(s.stack.cameras[0].clear, CameraClear::Depth);
}

/// A layered camera `id` at height `y`.
fn layered(id: &str, y: f64, layer: &str) -> String {
    format!(
        "\n    {{ id: \"{id}\", transform: {{ position: [0.0, {y:?}, 0.0] }}, \
         Camera: {{ priority: 50, ortho_height: 4.0 }}, CameraLayer: {layer} }},"
    )
}

#[test]
fn cameras_draw_by_order() {
    let c = layered("ent_camcc", 3.0, "{ order: 5, clear: \"none\" }");
    let b = layered("ent_cambb", 2.0, "{ order: 5, clear: \"colour\" }");
    let a = layered("ent_camzz", 1.0, "{ order: -2 }");
    let s = run("{}", &[WORLD, MAIN, &c, &b, &a]).extract();
    let heights: Vec<f64> = s
        .stack
        .cameras
        .iter()
        .map(|c| c.camera.position.y)
        .collect();
    assert_eq!(heights, [1.0, 2.0, 3.0], "by order, then by scene id");
    let clears: Vec<CameraClear> = s.stack.cameras.iter().map(|c| c.clear).collect();
    assert_eq!(
        clears,
        [CameraClear::Depth, CameraClear::Colour, CameraClear::None]
    );
    assert_eq!(s.stack.cameras[0].layers, u32::MAX, "no list: every layer");
    assert!(
        (s.camera.position - Vec3::new(0.0, 1.0, 6.0)).length() < 1e-9,
        "a higher priority does not make a layered camera the main one"
    );
    assert!(s.stack.sky);
}

#[test]
fn without_a_main_camera_the_lowest_layered_one_takes_its_place() {
    let low = layered("ent_camaa", 1.0, "{ order: 0, layers: \"default\" }");
    let high = layered("ent_cambb", 2.0, "{ order: 1 }");
    let s = run("{}", &[WORLD, &high, &low]).extract();
    assert!((s.camera.position.y - 1.0).abs() < 1e-9, "{:?}", s.camera);
    assert_eq!(s.stack.base_layers, 0b1, "with its own mask");
    assert!(s.stack.sky, "and the sky behind it");
    assert_eq!(s.stack.cameras.len(), 1, "the rest is the stack");
    // `colour` fills the picture with the flat colour: no sky.
    let flat = layered("ent_camaa", 1.0, "{ clear: \"colour\" }");
    assert!(!run("{}", &[WORLD, &flat]).extract().stack.sky);
}

#[test]
fn play_from_here_places_the_main_camera() {
    let at = crate::camera::CameraAt::new(Vec3::new(1.0, 2.0, 3.0), Vec3::ZERO).unwrap();
    let placed = |entities: &[&str]| {
        let folder = Folder::new("{}", entities);
        let mut run = run_project(&folder.0, |_| {}).unwrap();
        run.place_camera(&at).unwrap()
    };
    let low = layered("ent_camzz", 1.0, "{ order: 1 }");
    let high = layered("ent_camaa", 2.0, "{ order: 2 }");
    let main = placed(&[WORLD, &high, &low, MAIN]);
    assert_eq!(main.as_deref(), Some("ent_camera"), "not the priority 50");
    let lowest = placed(&[WORLD, &high, &low]);
    assert_eq!(lowest.as_deref(), Some("ent_camzz"), "the one drawn first");
}

#[test]
fn layered_cameras_are_blended_between_two_ticks() {
    let cam = layered("ent_cambb", 2.0, "{ order: 1 }");
    let earlier = run("{}", &[WORLD, MAIN, &cam]).extract();
    let mut later = earlier.clone();
    later.stack.cameras[0].camera.position.y = 4.0;
    let between = Snapshot::interpolate(&earlier, &later, 0.25);
    assert!((between.stack.cameras[0].camera.position.y - 2.5).abs() < 1e-9);
    assert_eq!(between.stack.item_layers, later.stack.item_layers);
    // Another camera in its place is not blended with it.
    later.stack.keys[0] += 1;
    let between = Snapshot::interpolate(&earlier, &later, 0.25);
    assert!((between.stack.cameras[0].camera.position.y - 4.0).abs() < 1e-9);
}

#[test]
fn scene_without_camera_layers_hashes_as_before() {
    let folder = Folder::new("{}", &[WORLD, MAIN]);
    for threads in [1, 4] {
        let mut run = run_project(&folder.0, |p| {
            p.threads(threads);
        })
        .unwrap();
        for _ in 0..8 {
            run.step().unwrap();
        }
        assert_eq!(run.report().unwrap().hash.to_string(), HASH_BEFORE);
        assert_eq!(run.extract().stack, SnapshotStack::default());
    }
    // Layers alone, with no layered camera to read them, cost the picture nothing either.
    let alone = "
    { id: \"ent_gauge1\", transform: { position: [5.0, 0.0, 0.0] }, Look: { r: 0.9 }, RenderLayers: { layers: \"hud\" } },";
    let s = run(HUD_NAMES, &[WORLD, MAIN, alone]).extract();
    assert_eq!(s.stack, SnapshotStack::default());
}

#[test]
fn unknown_layer_name_is_a_coded_error() {
    // The setting does not name `hud`.
    let shown = refusal("{}", &[WORLD, MAIN, HUD]);
    assert!(shown.contains("ATL-SCENE-0021"), "{shown}");
    assert!(
        shown.contains("ent_gauge1") && shown.contains("`hud`"),
        "{shown}"
    );
    let cam = layered("ent_cambb", 2.0, "{ layers: \"hud, hidden\" }");
    let shown = refusal(HUD_NAMES, &[WORLD, MAIN, &cam]);
    assert!(shown.contains("ATL-SCENE-0021"), "{shown}");
    assert!(
        shown.contains("ent_cambb") && shown.contains("`hidden`"),
        "{shown}"
    );
    let far = layered("ent_cambb", 2.0, "{ layers: \"32\" }");
    let shown = refusal(HUD_NAMES, &[WORLD, MAIN, &far]);
    assert!(shown.contains("ATL-SCENE-0021"), "{shown}");
}

#[test]
fn bad_camera_layer_values_are_refused_at_load() {
    for (layer, field) in [
        ("{ clear: \"sepia\" }", "clear"),
        ("{ sort: \"sideways\" }", "sort"),
        ("{ target: \"mini map\" }", "target"),
    ] {
        let cam = layered("ent_cambb", 2.0, layer);
        let shown = refusal("{}", &[WORLD, MAIN, &cam]);
        assert!(shown.contains("ATL-SCENE-0022"), "{shown}");
        assert!(shown.contains(&format!("`{field}`")), "{shown}");
    }
    let canvas = layered("ent_cambb", 2.0, "{ sort: \"canvas\", target: \"window\" }");
    run("{}", &[WORLD, MAIN, &canvas]);
}

#[cfg(feature = "capture")]
#[test]
fn two_cameras_golden() {
    use crate::capture::{Capturer, Gpu};
    use atlas_image::{ReferenceSet, Tolerance};

    let gpu = match Gpu::shared_headless_software() {
        Ok(gpu) => std::sync::Arc::new(gpu),
        Err(e) => {
            eprintln!("skipping the GPU half: {e}"); // api-style: allow(print) a skipped test says so
            return;
        }
    };
    let folder = Folder::new(HUD_NAMES, &[WORLD, MAIN, HUD]);
    let picture = |threads: usize| {
        let mut run = run_project(&folder.0, |p| {
            p.threads(threads);
        })
        .unwrap();
        for _ in 0..4 {
            run.step().unwrap();
        }
        let mut capturer = Capturer::new(&run, std::sync::Arc::clone(&gpu)).unwrap();
        capturer.picture(&run, (192, 108)).unwrap()
    };
    let one = picture(1);
    assert!(one == picture(4), "the same picture at 4 threads");
    // The gauge is a yellow bar near the top, over the sky.
    let at = |x: usize, y: usize| &one.rgba()[(y * 192 + x) * 4..][..3];
    let bar = at(96, 16);
    assert!(bar[0] > 150 && bar[2] < 110, "the gauge: {bar:?}");
    let set = ReferenceSet::from_env(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/reference"));
    let tolerance = Tolerance {
        min_psnr: 50.0,
        min_ssim: 0.999,
    };
    set.check("two_cameras", &one, tolerance).unwrap();
}
