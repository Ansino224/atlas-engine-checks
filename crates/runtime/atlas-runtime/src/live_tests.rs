//! Live reload of a project run (feature `live-reload`): the watcher is polled with a fake clock
//! (`poll_files(now)`), the work runs on a worker, and what is ready is swapped in at the next
//! tick boundary; a file that does not load leaves the old version running with a coded line.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]
#![cfg_attr(
    any(feature = "ats", feature = "lua"),
    expect(clippy::float_cmp, reason = "the positions are exact sums")
)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use atlas_assets::WatchOptions;

use crate::project::{run_project, ProjectRun};
use crate::Simulation as _;

pub(crate) const NODES: &[u8] = include_bytes!("../tests/data/nodes.gltf");

/// A temporary project folder, removed on drop.
pub(crate) struct Folder(PathBuf);

impl Folder {
    pub(crate) fn new(scene: &str, files: &[(&str, &[u8])]) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("atlas-runtime-live-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let me = Self(dir);
        me.write(
            "project.atl",
            b"//! atlas project 1\n{ name: \"live\", engine_api: \"0.1..0.2\", trust: \"full\", \
              entry_scene: \"scenes/main.atl\", settings: \"settings.atl\" }\n",
        );
        me.write("settings.atl", b"//! atlas settings 1\n{}\n");
        me.write("scenes/main.atl", scene.as_bytes());
        for (path, bytes) in files {
            me.write(path, bytes);
        }
        me
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }

    pub(crate) fn write(&self, relative: &str, bytes: &[u8]) {
        let full = self.0.join(relative);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(full, bytes).unwrap();
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// A run watching its folder with a 100 ms listing and a 50 ms quiet window.
pub(crate) fn watched(folder: &Folder) -> ProjectRun {
    let mut run = run_project(folder.path(), |_| {}).unwrap();
    run.watch_with(WatchOptions {
        interval: ms(100),
        debounce: ms(50),
    })
    .unwrap();
    run
}

/// Polls until the change written before is queued (a listing, then the quiet window), waits for
/// the worker, and returns how many reloads were queued.
pub(crate) fn settle(run: &mut ProjectRun, from: u64) -> usize {
    let mut queued = run.poll_files(ms(from)).unwrap();
    queued += run.poll_files(ms(from + 50)).unwrap();
    run.wait_reloads();
    queued
}

pub(crate) const ONE_BODY: &str = "//! atlas scene 1\n{ entities: [ { id: \"ent_body1\", transform: { position: [0.0, 0.0, 0.0] } } ] }\n";

#[cfg(any(feature = "ats", feature = "lua"))]
fn x_of(run: &mut ProjectRun) -> f64 {
    run.places().unwrap()[0].1[0]
}

#[cfg(feature = "scripts")]
#[test]
fn script_reload_swaps_at_a_tick_boundary_and_keeps_module_variables() {
    let p = Folder::new(
        ONE_BODY,
        &[(
            "scripts/step.as",
            b"int n = 0;\nvoid tick(LocalTransform& t) { n++; t.translation.x = n; }\n",
        )],
    );
    let mut run = watched(&p);
    for _ in 0..3 {
        run.step().unwrap();
    }
    assert_eq!(x_of(&mut run), 3.0);
    p.write(
        "scripts/step.as",
        b"int n = 0;\nvoid tick(LocalTransform& t) { n += 10; t.translation.x = n; }\n",
    );
    assert_eq!(settle(&mut run, 100), 1);
    assert_eq!(x_of(&mut run), 3.0, "nothing changes between ticks");
    run.step().unwrap();
    assert_eq!(x_of(&mut run), 13.0, "the new code on the kept `n`");
    let lines = run.diagnostic_lines().unwrap();
    assert!(
        lines.iter().any(|l| l.contains("reloaded scripts/step.as")),
        "{lines:?}"
    );
}

#[cfg(feature = "scripts")]
#[test]
fn script_compile_error_keeps_the_old_program_and_names_the_line() {
    let p = Folder::new(
        ONE_BODY,
        &[(
            "scripts/step.as",
            b"void tick(LocalTransform& t) { t.translation.x += 1.0; }\n",
        )],
    );
    let mut run = watched(&p);
    run.record();
    run.step().unwrap();
    p.write(
        "scripts/step.as",
        b"void tick(LocalTransform& t) {\n  t.translation.x += missing;\n}\n",
    );
    settle(&mut run, 100);
    run.step().unwrap();
    assert_eq!(x_of(&mut run), 2.0, "the old program ran");
    let lines = run.diagnostic_lines().unwrap();
    assert!(
        lines.iter().any(|l| l.contains("ATL-ASSET-0010")
            && l.contains("scripts/step.as:2")
            && l.contains("ATL-LANG-")),
        "{lines:?}"
    );
    let recording = run.take_recording().unwrap();
    assert!(
        recording
            .inputs
            .iter()
            .all(|e| e.value.field("reload").is_none()),
        "a refused reload changed nothing, so the recording has none"
    );
}

#[cfg(feature = "ats")]
#[test]
fn an_ats_file_reloads_keeps_its_shared_values_and_names_a_wrong_line() {
    let step = |by: &str| {
        format!(
            "#! atlas script 1\nshared var n = 0\nsystem step(var t: LocalTransform):\n    n += {by}\n    t.translation.x = n\n"
        )
    };
    let p = Folder::new(ONE_BODY, &[("scripts/step.ats", step("1").as_bytes())]);
    let mut run = watched(&p);
    for _ in 0..3 {
        run.step().unwrap();
    }
    assert_eq!(x_of(&mut run), 3.0);
    p.write("scripts/step.ats", step("missing").as_bytes());
    settle(&mut run, 100);
    run.step().unwrap();
    assert_eq!(x_of(&mut run), 4.0, "the old program ran");
    let lines = run.diagnostic_lines().unwrap();
    let named = |l: &String| {
        ["ATL-ASSET-0010", "scripts/step.ats:4", "ATL-ATS-0034"]
            .iter()
            .all(|part| l.contains(part))
    };
    assert!(lines.iter().any(named), "{lines:?}");
    p.write("scripts/step.ats", step("10").as_bytes());
    assert_eq!(settle(&mut run, 300), 1);
    assert_eq!(x_of(&mut run), 4.0, "nothing changes between ticks");
    run.step().unwrap();
    assert_eq!(x_of(&mut run), 14.0, "the new code on the kept `n`");
}

#[cfg(feature = "lua")]
#[test]
fn lua_reload_keeps_the_old_chunk_on_error() {
    let p = Folder::new(
        ONE_BODY,
        &[(
            "scripts/step.lua",
            b"access = { writes = { \"LocalTransform\" } }\n\
              function tick(e) e.LocalTransform.translation.x = e.LocalTransform.translation.x + 1 end\n",
        )],
    );
    let mut run = watched(&p);
    run.step().unwrap();
    p.write(
        "scripts/step.lua",
        b"access = { writes = { \"LocalTransform\" } }\nfunction tick(e)\n  = broken\nend\n",
    );
    settle(&mut run, 100);
    run.step().unwrap();
    assert_eq!(x_of(&mut run), 2.0, "the old chunk ran");
    let lines = run.diagnostic_lines().unwrap();
    assert!(
        lines
            .iter()
            .any(|l| l.contains("ATL-ASSET-0010") && l.contains("scripts/step.lua:3")),
        "{lines:?}"
    );
    p.write(
        "scripts/step.lua",
        b"access = { writes = { \"LocalTransform\" } }\n\
          function tick(e) e.LocalTransform.translation.x = e.LocalTransform.translation.x + 5 end\n",
    );
    settle(&mut run, 300);
    run.step().unwrap();
    assert_eq!(x_of(&mut run), 7.0, "the new chunk");
    let lines = run.diagnostic_lines().unwrap();
    let said = "atlas run: reloaded scripts/step.lua; its Lua variables start again";
    assert!(lines.iter().any(|l| l == said), "{lines:?}");
}

#[cfg(feature = "game-ui")]
pub(crate) const HUD_SCENE: &str = "//! atlas scene 1\n{ entities: [ { id: \"ent_body1\", transform: { position: [0.0, 0.0, 0.0] } }, { id: \"ent_hudscreen\", UiScreen: { document: \"ui/hud.atl\", visible: true } } ] }\n";

#[cfg(feature = "game-ui")]
pub(crate) fn hud(format: &str) -> Vec<u8> {
    format!(
        "//! atlas ui 1\n{{ name: \"hud\", reference: [320, 180], safe_area: {{ left: 0, top: 0, right: 0, bottom: 0 }}, \
         theme: {{ base: \"dark\", colors: {{}} }}, elements: [ {{ kind: \"label\", key: \"x\", format: \"{format}\", \
         bind: {{ entity: \"ent_body1\", component: \"LocalTransform\", field: \"translation.x\" }} }} ] }}\n"
    )
    .into_bytes()
}

#[cfg(feature = "game-ui")]
#[test]
fn ui_screen_reloads() {
    let p = Folder::new(HUD_SCENE, &[("ui/hud.atl", &hud("x {}"))]);
    let mut run = watched(&p);
    run.step().unwrap();
    let text = |run: &ProjectRun| match run.ui_state().unwrap().value("hud", &["x"]) {
        Some(atlas_ui_runtime::BoundValue::Text(t)) => t.clone(),
        other => format!("{other:?}"),
    };
    assert_eq!(text(&run), "x 0");
    p.write("ui/hud.atl", &hud("at {} m"));
    settle(&mut run, 100);
    assert_eq!(text(&run), "x 0", "swapped at the tick boundary only");
    run.step().unwrap();
    assert_eq!(text(&run), "at 0 m");
    // A document that does not read keeps the screen as it is.
    p.write(
        "ui/hud.atl",
        b"//! atlas ui 1\n{ name: \"hud\", elements: [ { kind: ",
    );
    settle(&mut run, 300);
    run.step().unwrap();
    assert_eq!(text(&run), "at 0 m");
    let lines = run.diagnostic_lines().unwrap();
    assert!(
        lines
            .iter()
            .any(|l| l.contains("ATL-ASSET-0010") && l.contains("ui/hud.atl")),
        "{lines:?}"
    );
}

pub(crate) const MESH_SCENE: &str = "//! atlas scene 1\n{ entities: [ { id: \"ent_model\", transform: { position: [0.0, 0.0, 0.0] }, Mesh: { path: \"assets/nodes.gltf\", texture: \"assets/paint.png\", color: [] } } ] }\n";

pub(crate) fn png(rgba: [u8; 4]) -> Vec<u8> {
    atlas_image::encode_png(2, 2, &rgba.repeat(4)).unwrap()
}

/// The texture name every drawn item of the run uses, and its first pixel.
fn drawn_texture(run: &ProjectRun) -> (String, [u8; 4]) {
    let snapshot = run.host().extract();
    let item = snapshot.draw_items().into_iter().next().unwrap();
    let id = item.texture.unwrap();
    let name = run.draw_table().texture(id).unwrap().to_owned();
    let textures = run.meshes.all().textures;
    let (_, texture) = textures.iter().find(|(t, _)| *t == id).unwrap();
    (name, texture.rgba[..4].try_into().unwrap())
}

#[test]
fn texture_reload_swaps_at_a_frame_boundary() {
    let red = png([255, 0, 0, 255]);
    let p = Folder::new(
        MESH_SCENE,
        &[("assets/nodes.gltf", NODES), ("assets/paint.png", &red)],
    );
    let mut run = watched(&p);
    run.step().unwrap();
    let (before, pixel) = drawn_texture(&run);
    assert_eq!(pixel, [255, 0, 0, 255]);
    p.write("assets/paint.png", &png([0, 0, 255, 255]));
    assert_eq!(settle(&mut run, 100), 1);
    assert_eq!(
        drawn_texture(&run).0,
        before,
        "the old picture until the boundary"
    );
    run.step().unwrap();
    let (after, pixel) = drawn_texture(&run);
    assert_ne!(after, before);
    assert_eq!(pixel, [0, 0, 255, 255]);
    // A picture that no longer decodes keeps the last good one.
    p.write("assets/paint.png", b"not a picture");
    settle(&mut run, 300);
    run.step().unwrap();
    assert_eq!(drawn_texture(&run).0, after);
    let lines = run.diagnostic_lines().unwrap();
    assert!(
        lines
            .iter()
            .any(|l| l.contains("ATL-ASSET-0010") && l.contains("assets/paint.png")),
        "{lines:?}"
    );
}

/// L-scene-render-16: the settings document of a model is one of its files, also when it goes.
#[test]
fn a_model_reloads_when_its_settings_are_made_and_removed() {
    let red = png([255, 0, 0, 255]);
    let p = Folder::new(
        MESH_SCENE,
        &[("assets/nodes.gltf", NODES), ("assets/paint.png", &red)],
    );
    let mut run = watched(&p);
    run.step().unwrap();
    let first = run.meshes.model_names();
    assert_eq!(first.len(), 1);
    let settings = "assets/nodes.gltf.atl";
    p.write(settings, b"//! atlas import 1\n{ unit_scale: 2.0 }\n");
    assert_eq!(settle(&mut run, 100), 1);
    run.step().unwrap();
    let scaled = run.meshes.model_names();
    assert_eq!(scaled.len(), 1);
    assert_ne!(scaled, first);
    std::fs::remove_file(p.path().join(settings)).unwrap();
    assert_eq!(settle(&mut run, 300), 1);
    run.step().unwrap();
    assert_eq!(run.meshes.model_names(), first, "as without settings");
    let lines = run.diagnostic_lines().unwrap();
    assert!(
        !lines.iter().any(|l| l.contains("ATL-ASSET-0010")),
        "{lines:?}"
    );
}

/// The name of the material the drawn item of the run has.
fn drawn_material(run: &ProjectRun) -> String {
    let snapshot = run.host().extract();
    let item = snapshot.draw_items().into_iter().next().unwrap();
    let name = run.draw_table().material(item.material.unwrap());
    name.unwrap().to_owned()
}

/// The code of a material's surface is reloaded as its model and its pictures are (SH-4).
#[test]
fn surface_code_reloads_and_a_fault_keeps_the_old_surface() {
    let shader = |value: &str| {
        format!("fn surface(input: SurfaceInput) -> SurfaceOutput {{\n    var out = surface_defaults(input);\n    out.roughness = {value};\n    return out;\n}}\n")
    };
    let scene = MESH_SCENE.replace(
        "texture: \"assets/paint.png\"",
        "material: \"assets/stone.material.atl\"",
    );
    let p = Folder::new(
        &scene,
        &[
            ("assets/nodes.gltf", NODES),
            (
                "assets/stone.material.atl",
                b"//! atlas material 1\n{ type: \"assets/stone.material-type.atl\" }\n",
            ),
            (
                "assets/stone.material-type.atl",
                b"//! atlas material_type 1\n{ template: \"project::stone\" }\n",
            ),
            ("shaders/stone.wgsl", shader("0.5").as_bytes()),
        ],
    );
    let mut run = watched(&p);
    run.step().unwrap();
    let first = drawn_material(&run);
    assert!(first.starts_with("material/"), "{first}");
    p.write("shaders/stone.wgsl", shader("0.25").as_bytes());
    assert_eq!(settle(&mut run, 100), 1);
    run.step().unwrap();
    let second = drawn_material(&run);
    assert_ne!(first, second);
    assert_eq!(run.meshes.all().materials.len(), 1, "the old one went");
    p.write("shaders/stone.wgsl", shader("missing").as_bytes());
    settle(&mut run, 300);
    run.step().unwrap();
    assert_eq!(drawn_material(&run), second);
    let lines = run.diagnostic_lines().unwrap();
    let told = |l: &String| l.contains("ATL-ASSET-0010") && l.contains("shaders/stone.wgsl:3");
    assert!(lines.iter().any(told), "{lines:?}");
}

#[cfg(feature = "scripts")]
#[test]
fn reload_is_recorded_in_a_replay() {
    let v1: &[u8] = b"int n = 0;\nvoid tick(LocalTransform& t) { n++; t.translation.x = n; }\n";
    let v2: &[u8] = b"int n = 0;\nvoid tick(LocalTransform& t) { n += 7; t.translation.x = n; }\n";
    let p = Folder::new(ONE_BODY, &[("scripts/step.as", v1)]);
    let mut run = watched(&p);
    run.record();
    for _ in 0..4 {
        run.step().unwrap();
    }
    p.write("scripts/step.as", v2);
    settle(&mut run, 100);
    for _ in 0..4 {
        run.step().unwrap();
    }
    let recorded = run.report().unwrap();
    let recording = run.take_recording().unwrap();
    let reloads: Vec<_> = recording
        .inputs
        .iter()
        .filter(|e| e.value.field("reload").is_some())
        .collect();
    assert_eq!(reloads.len(), 1, "{:?}", recording.inputs);
    assert_eq!(reloads[0].tick, 4, "the tick the new version first ran");
    // Replayed with the files as they were, the reload happens at the same tick.
    p.write("scripts/step.as", v1);
    let mut replay = run_project(p.path(), |_| {}).unwrap();
    replay.replay(&recording).unwrap();
    for _ in 0..4 {
        replay.step().unwrap();
    }
    p.write("scripts/step.as", v2);
    for _ in 0..4 {
        replay.step().unwrap();
    }
    assert_eq!(replay.report().unwrap().hash, recorded.hash);
    // With other bytes in the file, the replay says the code differs.
    p.write("scripts/step.as", v1);
    let mut other = run_project(p.path(), |_| {}).unwrap();
    other.replay(&recording).unwrap();
    for _ in 0..8 {
        other.step().unwrap();
    }
    let lines = other.diagnostic_lines().unwrap();
    assert!(
        lines
            .iter()
            .any(|l| l.contains("ATL-ASSET-0011") && l.contains("scripts/step.as")),
        "{lines:?}"
    );
}

#[cfg(feature = "scripts")]
#[test]
fn a_run_that_never_watches_starts_nothing() {
    let p = Folder::new(
        ONE_BODY,
        &[(
            "scripts/step.as",
            b"void tick(LocalTransform& t) { t.translation.x += 1.0; }\n",
        )],
    );
    let mut run = run_project(p.path(), |_| {}).unwrap();
    assert_eq!(
        run.poll_files(ms(10_000)).unwrap(),
        0,
        "no watcher: nothing read"
    );
    assert!(!run.reload_worker_started());
    p.write(
        "scripts/step.as",
        b"void tick(LocalTransform& t) { t.translation.x += 5.0; }\n",
    );
    run.step().unwrap();
    assert_eq!(x_of(&mut run), 1.0);
}

/// A scene seen by a window and by the Studio's Game view while its files change (L-runtime-28).
#[cfg(all(feature = "window", feature = "game-ui"))]
mod drawn {
    use std::sync::Arc;

    use atlas_platform::InputState;
    use atlas_rhi::{Gpu, TextureFormat};

    use super::{ms, png, settle, Folder, NODES};
    use crate::frames::GpuFrames;
    use crate::project::{run_project, ProjectRun};
    use crate::window::{project_window, GpuPresenter, WindowSource};
    use crate::{FrameRenderer as _, Presenter as _, ProjectSource, View, ViewSource as _};

    const SIZE: (u32, u32) = (64, 64);
    const RED: [u8; 4] = [255, 0, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 255, 255];
    /// The model in front of the camera, textured with a picture of its own.
    const SCENE: &str = "//! atlas scene 1\n{ entities: [ \
        { id: \"ent_model\", transform: { position: [0.0, 0.0, 0.0] }, Mesh: { path: \"assets/nodes.gltf\", texture: \"assets/paint.png\", color: [] } }, \
        { id: \"ent_camera\", transform: { position: [1.0, 1.5, 3.0] }, Camera: { priority: 1, fov_y: 60.0, near: 0.1, far: 100.0, ortho_height: 0.0 } } ] }\n";

    fn gpu() -> Option<Gpu> {
        match Gpu::shared_headless_software() {
            Ok(gpu) => Some(gpu),
            Err(e) => {
                eprintln!("skipping GPU test: {e}"); // api-style: allow(print) a skipped test says so
                None
            }
        }
    }

    fn folder() -> Folder {
        let files: [(&str, &[u8]); 2] = [
            ("assets/nodes.gltf", NODES),
            ("assets/paint.png", &png(RED)),
        ];
        Folder::new(SCENE, &files)
    }

    /// The model again with its triangles `wide` metres wide.
    fn model(wide: f64) -> Vec<u8> {
        let text = std::str::from_utf8(NODES).unwrap();
        let out = text.replacen("2.0,", &format!("{wide:?},"), 1);
        out.into_bytes()
    }

    fn watch(run: &mut ProjectRun) {
        run.watch_with(atlas_assets::WatchOptions {
            interval: ms(100),
            debounce: ms(50),
        })
        .unwrap();
    }

    /// The run in a window that draws into a texture.
    struct Window(WindowSource, GpuPresenter);

    impl Window {
        fn new(folder: &Folder, gpu: Gpu) -> Self {
            let run = run_project(folder.path(), |_| {}).unwrap();
            let (source, mut presenter) = project_window(run, ProjectSource::new).unwrap();
            presenter
                .offscreen(gpu, TextureFormat::Rgba8UnormSrgb)
                .unwrap();
            let mut me = Self(source, presenter);
            watch(me.run());
            me
        }

        fn run(&mut self) -> &mut ProjectRun {
            match &mut self.0 {
                WindowSource::Plain(s) => s.run_mut(),
                WindowSource::Ui(s) => s.source_mut().run_mut(),
            }
        }

        fn view(&mut self, steps: u32) -> View {
            let input = InputState::default();
            self.0.paused_view(ms(0), steps, &input).unwrap().unwrap()
        }

        /// One tick and its frame.
        fn frame(&mut self) -> Vec<u8> {
            let view = self.view(1);
            assert!(self.1.present(&view, SIZE).unwrap());
            self.1.last_frame().unwrap()
        }
    }

    /// The pixels that are mostly red, and mostly blue.
    fn colours(pixels: &[u8]) -> (usize, usize) {
        let count = |a: usize, b: usize| {
            let strong = |p: &&[u8]| p[a] > 60 && u16::from(p[a]) > 2 * u16::from(p[b]);
            pixels.chunks_exact(4).filter(strong).count()
        };
        (count(0, 2), count(2, 0))
    }

    #[test]
    fn a_reloaded_model_is_drawn_by_the_window() {
        let Some(gpu) = gpu() else { return };
        let p = folder();
        let mut window = Window::new(&p, gpu);
        let (red, blue) = colours(&window.frame());
        assert!(red > 50 && blue == 0, "{red} red, {blue} blue");
        // Its picture changes.
        p.write("assets/paint.png", &png(BLUE));
        settle(window.run(), 100);
        let (red, wide) = colours(&window.frame());
        assert!(red == 0 && wide > 50, "{red} red, {wide} blue");
        // Its file changes: the triangle is half as wide.
        p.write("assets/nodes.gltf", &model(1.0));
        settle(window.run(), 400);
        let (_, narrow) = colours(&window.frame());
        assert!(narrow > 20 && narrow < wide, "{wide} then {narrow}");
        assert!(window.1.take_gpu_errors().is_empty());
    }

    #[test]
    fn a_reloaded_model_is_drawn_by_the_game_view() {
        let Some(gpu) = gpu() else { return };
        let p = folder();
        let mut run = run_project(p.path(), |_| {}).unwrap();
        watch(&mut run);
        let mut frames = GpuFrames::of(&run, Arc::new(gpu)).unwrap();
        let mut frame = |run: &mut ProjectRun| {
            run.step().unwrap();
            let view = View {
                ticks: 1,
                alpha: 1.0,
                snapshot: run.extract(),
            };
            frames.render(&view, SIZE).unwrap()
        };
        assert!(colours(&frame(&mut run)).0 > 50);
        p.write("assets/paint.png", &png(BLUE));
        settle(&mut run, 100);
        let (red, blue) = colours(&frame(&mut run));
        assert!(red == 0 && blue > 50, "{red} red, {blue} blue");
    }

    /// What the run holds and what its renderer holds: meshes, textures and materials.
    fn counts(run: &ProjectRun, frames: &GpuFrames) -> [[usize; 3]; 3] {
        let ids = run.draw_table().ids();
        let r = frames.renderer();
        [
            run.meshes.held(),
            [ids.meshes.len(), ids.textures.len(), ids.materials.len()],
            [r.mesh_count(), r.texture_count(), r.material_count()],
        ]
    }

    fn draw(run: &mut ProjectRun, frames: &mut GpuFrames) -> Vec<u8> {
        run.step().unwrap();
        frames.draw(&run.extract(), SIZE).unwrap()
    }

    /// L-scene-render-09: the versions a reload replaced go from the run and from its renderer.
    #[test]
    fn a_model_reloaded_100_times_keeps_the_counts_of_the_run() {
        let (Some(gpu), Some(gpu_again)) = (gpu(), gpu()) else {
            return;
        };
        let p = folder();
        let mut run = run_project(p.path(), |_| {}).unwrap();
        watch(&mut run);
        let mut frames = GpuFrames::of(&run, Arc::new(gpu)).unwrap();
        draw(&mut run, &mut frames);
        let start = counts(&run, &frames);
        assert_eq!(start[1], start[2], "the renderer has what the table has");
        let mut last = Vec::new();
        for n in 1..=100_u8 {
            p.write("assets/paint.png", &png([0, n, 255, 255]));
            p.write("assets/nodes.gltf", &model(1.0 + f64::from(n) / 100.0));
            settle(&mut run, u64::from(n) * 300);
            // Not drawn every time: what came and went between two frames is not uploaded.
            if n % 3 != 0 {
                last = draw(&mut run, &mut frames);
                assert_eq!(counts(&run, &frames), start, "reload {n}");
            }
        }
        // The picture is the one of a run that starts with these files.
        let mut fresh = run_project(p.path(), |_| {}).unwrap();
        let mut again = GpuFrames::of(&fresh, Arc::new(gpu_again)).unwrap();
        assert_eq!(draw(&mut fresh, &mut again), last);
        assert!(crate::FrameRenderer::take_errors(&frames).is_empty());
    }

    /// A device lost after reloads gets what is alive, under the ids the pictures have.
    #[test]
    fn a_lost_device_uploads_only_what_is_alive() {
        let Ok(gpu) = Gpu::headless_software() else {
            return;
        };
        let p = folder();
        let mut run = run_project(p.path(), |_| {}).unwrap();
        watch(&mut run);
        let reload = crate::window_recovery::Reload::default();
        let mut frames = GpuFrames::of(&run, Arc::new(gpu))
            .unwrap()
            .recovering(Gpu::headless_software, reload.clone());
        draw(&mut run, &mut frames);
        let start = counts(&run, &frames);
        for n in 1..=3_u8 {
            p.write("assets/nodes.gltf", &model(1.0 + f64::from(n)));
            settle(&mut run, 300 * u64::from(n));
            draw(&mut run, &mut frames);
        }
        let before = draw(&mut run, &mut frames);
        frames.inject_loss().unwrap();
        assert!(draw(&mut run, &mut frames).is_empty(), "the lost frame");
        reload.serve_run(&mut run);
        // A reload between the loss and the new device is in both the uploads and the change.
        p.write("assets/paint.png", &png(BLUE));
        settle(&mut run, 2000);
        reload.serve_run(&mut run);
        let after = draw(&mut run, &mut frames);
        assert_eq!(frames.recoveries(), 1);
        assert_eq!(counts(&run, &frames), start);
        assert!(colours(&before).0 > 50 && colours(&after).1 > 50);
    }
}

#[test]
fn a_changed_prefab_says_to_restart_the_run() {
    const BOX: &str = "//! atlas prefab 1\n{ entities: [ { id: \"ent_boxes\" } ] }\n";
    let p = Folder::new(ONE_BODY, &[("prefabs/box.atl", BOX.as_bytes())]);
    let mut run = watched(&p);
    run.step().unwrap();
    p.write(
        "prefabs/box.atl",
        b"//! atlas prefab 1\n{ entities: [ { id: \"ent_boxes\" }, { id: \"ent_other\" } ] }\n",
    );
    assert_eq!(settle(&mut run, 100), 1, "the prefab is watched");
    run.step().unwrap();
    let lines = run.diagnostic_lines().unwrap();
    assert!(
        lines
            .iter()
            .any(|l| l.contains("prefabs/box.atl changed on disk; restart the run")),
        "{lines:?}"
    );
}
