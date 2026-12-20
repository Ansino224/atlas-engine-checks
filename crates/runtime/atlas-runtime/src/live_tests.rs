//! Live reload of a project run (feature `live-reload`): the watcher is polled with a fake clock
//! (`poll_files(now)`), the work runs on a worker, and what is ready is swapped in at the next
//! tick boundary; a file that does not load leaves the old version running with a coded line.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]
#![expect(clippy::float_cmp, reason = "the positions are exact sums")]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use atlas_assets::WatchOptions;

use crate::project::{run_project, ProjectRun};
use crate::Simulation as _;

const NODES: &[u8] = include_bytes!("../tests/data/nodes.gltf");

/// A temporary project folder, removed on drop.
struct Folder(PathBuf);

impl Folder {
    fn new(scene: &str, files: &[(&str, &[u8])]) -> Self {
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

    fn path(&self) -> &Path {
        &self.0
    }

    fn write(&self, relative: &str, bytes: &[u8]) {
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
fn watched(folder: &Folder) -> ProjectRun {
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
fn settle(run: &mut ProjectRun, from: u64) -> usize {
    let mut queued = run.poll_files(ms(from)).unwrap();
    queued += run.poll_files(ms(from + 50)).unwrap();
    run.wait_reloads();
    queued
}

const ONE_BODY: &str = "//! atlas scene 1\n{ entities: [ { id: \"ent_body1\", transform: { position: [0.0, 0.0, 0.0] } } ] }\n";

fn x_of(run: &mut ProjectRun) -> f64 {
    run.places().unwrap()[0].1[0]
}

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
}

const HUD_SCENE: &str = "//! atlas scene 1\n{ entities: [ { id: \"ent_body1\", transform: { position: [0.0, 0.0, 0.0] } }, { id: \"ent_hudscreen\", UiScreen: { document: \"ui/hud.atl\", visible: true } } ] }\n";

fn hud(format: &str) -> Vec<u8> {
    format!(
        "//! atlas ui 1\n{{ name: \"hud\", reference: [320, 180], safe_area: {{ left: 0, top: 0, right: 0, bottom: 0 }}, \
         theme: {{ base: \"dark\", colors: {{}} }}, elements: [ {{ kind: \"label\", key: \"x\", format: \"{format}\", \
         bind: {{ entity: \"ent_body1\", component: \"LocalTransform\", field: \"translation.x\" }} }} ] }}\n"
    )
    .into_bytes()
}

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

const MESH_SCENE: &str = "//! atlas scene 1\n{ entities: [ { id: \"ent_model\", transform: { position: [0.0, 0.0, 0.0] }, Mesh: { path: \"assets/nodes.gltf\", texture: \"assets/paint.png\", color: [] } } ] }\n";

fn png(rgba: [u8; 4]) -> Vec<u8> {
    atlas_image::encode_png(2, 2, &rgba.repeat(4)).unwrap()
}

/// The texture name every drawn item of the run uses, and its first pixel.
fn drawn_texture(run: &ProjectRun) -> (String, [u8; 4]) {
    let snapshot = run.host().extract();
    let item = snapshot.draw_items().into_iter().next().unwrap();
    let id = item.texture.unwrap();
    let name = run.draw_table().texture(id).unwrap().to_owned();
    let (_, textures) = run.uploads();
    (name, textures[id].rgba[..4].try_into().unwrap())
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
