//! What a person sees when a game goes to another scene (APP-1): the objects, the light and the
//! interface of the new one, in a window, in the Studio's view and in a captured picture.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::sync::Arc;
use std::time::{Duration, Instant};

use atlas_platform::InputState;
use atlas_rhi::{Gpu, TextureFormat};

use crate::capture::Capturer;
use crate::frames::GpuFrames;
use crate::live_tests::{hud, Folder};
use crate::project::ProjectRun;
use crate::scene_change_tests::{game, one, start, two, until, LEVEL_FILE, MAIN, NEXT_FILE};
use crate::scene_follow::NewLight;
use crate::window::{project_window, GpuPresenter};
use crate::window_recovery::Reload;
use crate::window_source::WindowSource;
use crate::{Presenter as _, ProjectSource, View, ViewSource as _};

/// No machine takes this long to draw a small scene.
const HANG: Duration = Duration::from_mins(5);
const SIZE: (u32, u32) = (96, 64);

/// Two scenes with a sky and an interface each, and between them one with neither.
fn three(first: &str) -> Folder {
    let scene = |colour: &str, more: &str| {
        format!(
            "//! atlas scene 1\n{{ entities: [
  {{ id: \"ent_camera\", transform: {{ position: [0.0, 0.0, 4.0] }},
    Camera: {{ priority: 1, fov_y: 60.0, near: 0.1, far: 100.0, ortho_height: 0.0 }} }},
  {{ id: \"ent_body1\", transform: {{ position: [0.0, 0.0, 0.0] }}, Look: {{ {colour}, sx: 1.0, sy: 1.0, sz: 1.0 }} }},
{more}] }}\n"
        )
    };
    let screen = |file: &str| {
        format!("  {{ id: \"ent_screen\", UiScreen: {{ document: \"ui/{file}.atl\", visible: true }} }},\n")
    };
    let sky = "  { id: \"ent_skyone\", Environment: { sky_zenith: [0.1, 0.3, 0.9], tone_curve: \"neutral\", sun_azimuth: 120.0, fog_end: 8.0 } },\n";
    let menu = scene("r: 1.0, g: 0.1, b: 0.1", &(screen("menu") + sky));
    let bare = scene("r: 0.1, g: 0.1, b: 1.0", "");
    let end = scene("r: 0.1, g: 1.0, b: 0.1", &screen("end"));
    let (first_ui, last_ui) = (hud("menu {}"), hud("the end {}"));
    let folder = Folder::new(
        &menu,
        &[
            (LEVEL_FILE, bare.as_bytes()),
            (NEXT_FILE, end.as_bytes()),
            ("ui/menu.atl", &first_ui),
            ("ui/end.atl", &last_ui),
        ],
    );
    let manifest = std::fs::read_to_string(folder.path().join("project.atl")).unwrap();
    folder.write("project.atl", manifest.replace(MAIN, first).as_bytes());
    folder
}

fn software() -> Option<Gpu> {
    match Gpu::shared_headless_software() {
        Ok(gpu) => Some(gpu),
        Err(e) => {
            eprintln!("skipping GPU test: {e}"); // api-style: allow(print) a skipped test says so
            None
        }
    }
}

/// A run in a window that draws into a texture.
struct Window(
    WindowSource,
    GpuPresenter,
    #[expect(dead_code, reason = "it holds the files")] Folder,
);

impl Window {
    fn new(first: &str, gpu: Gpu) -> Self {
        let folder = three(first);
        let run = start(&folder, 1);
        let (source, mut presenter) = project_window(run, ProjectSource::new).unwrap();
        presenter
            .offscreen(gpu, TextureFormat::Rgba8UnormSrgb)
            .unwrap();
        Self(source, presenter, folder)
    }

    fn run(&mut self) -> &mut ProjectRun {
        match &mut self.0 {
            WindowSource::Plain(s) => s.run_mut(),
            WindowSource::Ui(s) => s.source_mut().run_mut(),
        }
    }

    /// The picture after one more tick.
    fn frame(&mut self) -> Vec<u8> {
        let input = InputState::default();
        let view = self.0.paused_view(Duration::ZERO, 1, &input);
        assert!(self.1.present(&view.unwrap().unwrap(), SIZE).unwrap());
        self.1.last_frame().unwrap()
    }
}

/// The scenes in the order they are gone to: an interface comes, goes, and is another one.
const WAY: [&str; 5] = [LEVEL_FILE, MAIN, NEXT_FILE, LEVEL_FILE, NEXT_FILE];

#[test]
fn a_window_draws_the_new_scene_as_a_fresh_start_does() {
    let Some(_) = software() else { return };
    let mut window = Window::new(MAIN, software().unwrap());
    let mut last = window.frame();
    for scene in WAY {
        window.run().change_scene(scene).unwrap();
        let picture = window.frame();
        assert!(picture != last, "{scene} looks as the one before");
        let fresh = Window::new(scene, software().unwrap()).frame();
        assert!(picture == fresh, "{scene} is not as a fresh start");
        last = picture;
    }
    assert_eq!(window.1.take_gpu_errors(), Vec::<String>::new());
}

#[test]
fn a_captured_picture_is_of_the_new_scene() {
    let Some(gpu) = software() else { return };
    let gpu = Arc::new(gpu);
    let folder = three(MAIN);
    let mut run = start(&folder, 1);
    let mut capturer = Capturer::new(&run, Arc::clone(&gpu)).unwrap();
    capturer.picture(&run, SIZE).unwrap();
    for scene in WAY {
        run.change_scene(scene).unwrap();
        run.step().unwrap();
        let picture = capturer.picture(&run, SIZE).unwrap();
        let mut fresh = start(&three(scene), 1);
        fresh.step().unwrap();
        let mut other = Capturer::new(&fresh, Arc::clone(&gpu)).unwrap();
        let fresh = other.picture(&fresh, SIZE).unwrap();
        assert!(picture.rgba() == fresh.rgba(), "{scene}");
    }
}

/// A device lost after the change is made again with the light and the objects of the new scene.
#[test]
fn a_device_lost_after_the_change_draws_the_new_scene() {
    let Ok(gpu) = Gpu::headless_software() else {
        return eprintln!("skipping GPU test"); // api-style: allow(print) a skipped test says so
    };
    let folder = three(LEVEL_FILE);
    let run = start(&folder, 1);
    let reload = Reload::default();
    let mut frames = GpuFrames::of(&run, Arc::new(gpu))
        .unwrap()
        .recovering(Gpu::headless_software, reload.clone());
    let mut source = ProjectSource::new(run).unwrap();
    let mut frame = |source: &mut ProjectSource, steps| {
        reload.serve_run(source.run_mut());
        let input = InputState::default();
        let view: View = source
            .paused_view(Duration::ZERO, steps, &input)
            .unwrap()
            .unwrap();
        let pixels = frames.draw(&view.snapshot, SIZE).unwrap();
        if steps == 1 {
            frames.inject_loss().unwrap();
        }
        pixels
    };
    source.run_mut().change_scene(MAIN).unwrap();
    let before = frame(&mut source, 1);
    let begun = Instant::now();
    let after = loop {
        let pixels = frame(&mut source, 0);
        if !pixels.is_empty() {
            break pixels;
        }
        assert!(begun.elapsed() < HANG, "no picture after the loss");
        std::thread::yield_now();
    };
    assert!(before == after, "the picture is another one");
}

/// What a presenter holds after each change is what the scene uses, and nothing of the one before.
#[test]
fn nothing_of_the_old_scene_stays_on_the_card() {
    let gpu = match Gpu::shared_headless() {
        Ok(gpu) => gpu,
        Err(e) => return eprintln!("skipping GPU test: {e}"),
    };
    let folder = game();
    let mut run = start(&folder, 1);
    let format = TextureFormat::Rgba8Unorm;
    let own = atlas_render::Renderer::new(&gpu, format).unwrap();
    let mut renderer = atlas_render::Renderer::new(&gpu, format).unwrap();
    let mut objects = atlas_scene_render::GpuObjects::default();
    let changes = run.meshes.follow();
    objects
        .apply(&gpu, &mut renderer, &run.meshes.all())
        .unwrap();
    for scene in std::iter::repeat_n([LEVEL_FILE, NEXT_FILE, MAIN], 17).flatten() {
        until(&mut run, scene);
        objects.apply(&gpu, &mut renderer, &changes.take()).unwrap();
        let all = run.meshes.all();
        assert_eq!(renderer.mesh_count(), all.meshes.len(), "{scene}");
        assert_eq!(
            renderer.texture_count(),
            own.texture_count() + all.textures.len(),
            "{scene}"
        );
        for part in run.extract().items() {
            assert!(objects.mesh(part.item.mesh).is_some(), "{scene}");
        }
    }
}

/// A picture made before the change is drawn with the objects it was made for.
#[test]
fn the_changes_wait_for_the_first_picture_of_the_new_scene() {
    let folder = game();
    let mut run = start(&folder, 1);
    let changes = run.meshes.follow();
    let before = run.extract();
    until(&mut run, LEVEL_FILE);
    let after = run.extract();
    assert!(changes.take_for(before.scene).is_none());
    let (uploads, shading) = changes.take_for(after.scene).unwrap();
    assert!(!uploads.gone.meshes.is_empty());
    assert_eq!(
        shading,
        Some(NewLight(None)),
        "the level has no environment"
    );
    assert!(changes.take_for(after.scene).unwrap().1.is_none());
}

/// A bridge between two scenes: no picture is between a tick of one and a tick of the other.
#[test]
fn no_picture_blends_two_scenes() {
    let main = one("ent_alike");
    let other = main.replace(
        "transform: {}",
        "transform: { position: [100.0, 0.0, 0.0] }",
    );
    let look = "Look: { r: 1.0, g: 1.0, b: 1.0, sx: 1.0, sy: 1.0, sz: 1.0 }, transform";
    let folder = two(
        &main.replace("transform", look),
        &other.replace("transform", look),
        &[],
    );
    let mut source = ProjectSource::new(start(&folder, 1)).unwrap();
    let input = InputState::default();
    let frame = Duration::from_millis(25);
    source.next_view(frame, &input).unwrap();
    source.run_mut().change_scene("scenes/other.atl").unwrap();
    for _ in 0..4 {
        let view = source.next_view(frame, &input).unwrap().unwrap();
        for item in view.snapshot.draw_items() {
            let x = item.matrix.w_axis.x;
            assert!(x.abs() < 0.001 || (x - 100.0).abs() < 0.001, "at {x}");
        }
    }
    assert_eq!(source.run().scene(), "scenes/other.atl");
}

/// What a change costs the frames of the third-person sample: the load, the longest tick while it
/// goes on, the tick of the change and the first picture after it.
#[test]
#[ignore = "a measurement, run by hand with --ignored --nocapture"]
fn the_pause_of_a_change() {
    let sample = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../samples/third-person");
    let gpu = Arc::new(Gpu::headless().unwrap());
    println!("{}", crate::capture::adapter_key(&gpu)); // api-style: allow(print) a measurement
    let writes = Folder::new(&one("ent_first"), &[]);
    for behind in [false, true] {
        let source = crate::FolderSource::new(sample.as_ref());
        let writes = crate::Writes::User(writes.path().to_owned());
        let mut run = crate::run_source(Arc::new(source), &writes, |_| {}).unwrap();
        if behind {
            run = run.loading_in_background();
        }
        let scene = run.scene().to_owned();
        let mut frames = GpuFrames::of(&run, Arc::clone(&gpu)).unwrap();
        let mut ms = |run: &mut ProjectRun| {
            let begun = Instant::now();
            run.step().unwrap();
            let tick = begun.elapsed();
            frames.draw(&run.extract(), (1280, 720)).unwrap();
            [tick, begun.elapsed().saturating_sub(tick)].map(|t| t.as_secs_f64() * 1e3)
        };
        (0..60).for_each(|_| assert!(ms(&mut run)[0] >= 0.0));
        for _ in 0..5 {
            run.change_scene(&scene).unwrap();
            let (begun, mut longest) = (Instant::now(), 0.0f64);
            let turn = run.meshes.turn();
            let [tick, frame] = loop {
                let [tick, frame] = ms(&mut run);
                if run.meshes.turn() != turn {
                    break [tick, frame];
                }
                longest = longest.max(tick);
            };
            let whole = begun.elapsed().as_secs_f64() * 1e3;
            // api-style: allow(print) a measurement
            println!(
                "behind {behind}: whole {whole:.1} ms, longest tick meanwhile {longest:.1}, \
                 tick of the change {tick:.1}, its picture {frame:.1}"
            );
            (0..30).for_each(|_| assert!(ms(&mut run)[0] >= 0.0));
        }
    }
}
