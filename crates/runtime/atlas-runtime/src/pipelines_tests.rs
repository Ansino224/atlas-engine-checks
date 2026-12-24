//! The pipelines of a run made where no frame waits for them (SH-6): a material that loads while
//! a presenter is open is drawn with pipelines its load made, and the list of the project is
//! made ready once there is a device for it. The GPU test is skipped with a message without one.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::time::{Duration, Instant};

use atlas_render::{Pending, PipelineStats, Renderer};
use atlas_rhi::{Gpu, TextureFormat};
use atlas_scene::{LocalTransform, Mesh};
use atlas_scene_render::GpuObjects;

use crate::project::{run_project, ProjectRun};
use crate::scene_load_tests::{write_model, Folder};
use crate::warm_up_tests::{write_materials, ROCK};

/// Waiting for a load that must end: only a guard against a hang.
const HANG: Duration = Duration::from_mins(5);
const FORMAT: TextureFormat = TextureFormat::Rgba8UnormSrgb;

fn gpu() -> Option<Gpu> {
    Gpu::shared_headless_software()
        .inspect_err(|e| eprintln!("skipping the GPU test: {e}")) // api-style: allow(print) a skipped test says so
        .ok()
}

fn project() -> Folder {
    let folder = Folder::new();
    write_model(folder.path(), "thing", 4, 2, false);
    write_materials(folder.path());
    folder
}

/// A run as a window has it.
fn shown(folder: &Folder) -> ProjectRun {
    run_project(folder.path(), |project| {
        project.load_in_background();
    })
    .unwrap()
    .loading_in_background()
    .making_pipelines_behind()
}

/// The renderer of a presenter that opened on `run`.
fn presenter(gpu: &Gpu, run: &ProjectRun) -> Renderer {
    let behind = run.meshes.pipelines.presenter();
    let mut renderer = Renderer::new(gpu, FORMAT).unwrap();
    behind.begin(&mut renderer, gpu, Pending::Skip);
    behind.open(&renderer, gpu);
    renderer
}

#[test]
fn a_material_that_loads_in_a_run_never_costs_a_frame_its_pipelines() {
    let Some(gpu) = gpu() else { return };
    let folder = project();
    let mut run = shown(&folder);
    let changes = run.meshes.follow();
    let mut renderer = presenter(&gpu, &run);
    let mut objects = GpuObjects::default();
    for material in ["materials/bare.atl", "materials/mossy.atl"] {
        let mesh = Mesh {
            path: "assets/thing.gltf".to_owned(),
            material: material.to_owned(),
            ..Mesh::default()
        };
        let place = LocalTransform::default();
        run.host.sim_mut().world.spawn((place, mesh)).unwrap();
    }
    let start = Instant::now();
    run.step().unwrap();
    while run.loading() != (0, 0) {
        assert!(start.elapsed() < HANG, "the loads never ended");
        run.step().unwrap();
        std::thread::yield_now();
    }
    objects.apply(&gpu, &mut renderer, &changes.take()).unwrap();
    // Both variants are there with their first material: none is waited for, and this thread
    // made the standard type's only.
    assert_eq!(renderer.surface_count(), 3);
    assert_eq!(renderer.pipeline_stats(), PipelineStats::default());
    assert_eq!(renderer.surfaces_made(), 1);
}

#[test]
fn the_list_is_made_ready_once_a_presenter_is_open() {
    let Some(gpu) = gpu() else { return };
    let folder = project();
    let text = format!("//! atlas shader_warm_up 1\no_moss=true {ROCK}\n- gone.atl\n");
    std::fs::write(folder.path().join("shaders/warm-up.txt"), text).unwrap();
    let mut run = shown(&folder);
    run.step().unwrap();
    assert_eq!(
        run.meshes.pipelines.listed(),
        2,
        "no device to make them for"
    );
    let _renderer = presenter(&gpu, &run);
    run.step().unwrap();
    assert_eq!(run.meshes.pipelines.listed(), 0);
    // A run that draws in place reads no list.
    let run = run_project(folder.path(), |_| {}).unwrap();
    assert_eq!(run.meshes.pipelines.listed(), 0);
}

#[test]
fn a_damaged_list_is_a_warning_and_the_run_goes_on() {
    let folder = project();
    std::fs::write(folder.path().join("shaders/warm-up.txt"), "mine\n").unwrap();
    let mut run = shown(&folder);
    run.step().unwrap();
    let lines = run.diagnostic_lines().unwrap();
    assert!(
        lines.iter().any(|l| l.contains("ATL-MATERIAL-0001")),
        "{lines:?}"
    );
}
