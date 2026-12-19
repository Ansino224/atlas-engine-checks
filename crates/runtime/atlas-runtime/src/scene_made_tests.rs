//! Entities made in a run (SPN-2): one that carries a `Look`, a `Mesh` or a `Light` gets its
//! parts and its light after the tick that made it, by the path a scene's entity takes at load;
//! one that is removed stops being drawn and its objects leave the run and the renderer; a save
//! and its load, in the same run or in a new one, keep its look.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]
#![expect(clippy::float_cmp, reason = "the colours are copied, not computed")]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use atlas_ecs::Entity;
use atlas_math::Vec3;
use atlas_scene::{Light, LocalTransform, Look, Mesh};
use atlas_scene_render::Shape;

use crate::project::{run_project, ProjectRun};
use crate::Drawable;

const NODES: &[u8] = include_bytes!("../tests/data/nodes.gltf");

/// A temporary project folder with `scene` and a model, removed on drop.
struct Folder(PathBuf);

impl Folder {
    fn new(scene: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("atlas-runtime-made-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("scenes")).unwrap();
        std::fs::create_dir_all(dir.join("assets")).unwrap();
        std::fs::write(
            dir.join("project.atl"),
            "//! atlas project 1\n{ name: \"made\", engine_api: \"0.1..0.2\", trust: \"full\", \
             entry_scene: \"scenes/main.atl\", settings: \"settings.atl\" }\n",
        )
        .unwrap();
        std::fs::write(dir.join("settings.atl"), "//! atlas settings 1\n{}\n").unwrap();
        std::fs::write(dir.join("scenes/main.atl"), scene).unwrap();
        std::fs::write(dir.join("assets/nodes.gltf"), NODES).unwrap();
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

/// A camera that sees the origin and nothing else: whatever is drawn was made in the run.
const EMPTY: &str = "//! atlas scene 1\n{ entities: [ \
    { id: \"ent_camera\", transform: { position: [0.0, 1.0, 4.0] }, Camera: { priority: 1, fov_y: 60.0, near: 0.1, far: 100.0, ortho_height: 0.0 } } ] }\n";

fn at(x: f64, y: f64, z: f64) -> LocalTransform {
    let mut place = LocalTransform::default();
    place.0.translation = Vec3::new(x, y, z);
    place
}

fn red_box() -> Look {
    Look {
        r: 1.0,
        g: 0.0,
        b: 0.0,
        sx: 1.0,
        sy: 1.0,
        sz: 1.0,
        shape: "cuboid".to_owned(),
    }
}

/// The model of the tests, painted blue.
fn blue_model() -> Mesh {
    Mesh {
        path: "assets/nodes.gltf".to_owned(),
        texture: String::new(),
        color: vec![0.0, 0.0, 1.0],
    }
}

fn make<B: atlas_ecs::Bundle>(run: &mut ProjectRun, bundle: B) -> Entity {
    run.host.sim_mut().world.spawn(bundle).unwrap()
}

fn remove(run: &mut ProjectRun, entity: Entity) {
    assert!(run.host.sim_mut().world.despawn(entity));
}

/// The shapes the snapshot draws, with their colours.
fn drawn(run: &ProjectRun) -> Vec<(Shape, [f32; 4])> {
    let table = run.draw_table();
    run.extract()
        .draw_items()
        .into_iter()
        .filter_map(|i| Some((table.shape(i.mesh)?.clone(), i.color)))
        .collect()
}

#[test]
fn an_entity_made_in_a_run_gets_its_parts_after_the_tick() {
    let p = Folder::new(EMPTY);
    let mut run = run_project(p.path(), |_| {}).unwrap();
    run.step().unwrap();
    assert!(drawn(&run).is_empty());
    let boxed = make(&mut run, (at(0.0, 0.0, 0.0), red_box()));
    let model = make(&mut run, (at(1.0, 0.0, 0.0), blue_model()));
    run.step().unwrap();
    let world = &run.host().sim().world;
    assert_eq!(world.get::<Drawable>(boxed).unwrap().0.len(), 1);
    assert_eq!(
        world.get::<Drawable>(model).unwrap().0.len(),
        2,
        "two nodes"
    );
    let shapes = drawn(&run);
    assert!(
        shapes.contains(&(Shape::Cuboid, [1.0, 0.0, 0.0, 1.0])),
        "{shapes:?}"
    );
    let models = shapes
        .iter()
        .filter(|(s, _)| matches!(s, Shape::Model { .. }));
    assert_eq!(models.count(), 2, "{shapes:?}");
    assert!(run.diagnostic_lines().unwrap().is_empty());
}

#[test]
fn a_changed_look_is_resolved_again() {
    let p = Folder::new(EMPTY);
    let mut run = run_project(p.path(), |_| {}).unwrap();
    let boxed = make(&mut run, (at(0.0, 0.0, 0.0), red_box()));
    run.step().unwrap();
    let world = &mut run.host.sim_mut().world;
    let look = world.get_mut::<Look>(boxed).unwrap();
    (look.r, look.g, look.shape) = (0.0, 1.0, "sphere".to_owned());
    run.step().unwrap();
    assert_eq!(drawn(&run), [(Shape::Sphere, [0.0, 1.0, 0.0, 1.0])]);
    // The cuboid nothing draws any more left the table.
    let shapes: Vec<_> = run.draw_table().ids().meshes.into_iter().collect();
    assert_eq!(shapes.len(), 1, "{shapes:?}");
}

/// A `Look` or a `Light` switched off (CE-1) is not drawn or lit; switched on, it is again.
#[test]
fn a_switched_off_look_or_light_is_not_drawn() {
    let p = Folder::new(EMPTY);
    let mut run = run_project(p.path(), |_| {}).unwrap();
    let boxed = make(&mut run, (at(0.0, 0.0, 0.0), red_box(), Light::default()));
    run.step().unwrap();
    assert_eq!((drawn(&run).len(), run.lights().len()), (1, 1));
    let world = &mut run.host.sim_mut().world;
    assert!(world.set_enabled::<Look>(boxed, false) && world.set_enabled::<Light>(boxed, false));
    run.step().unwrap();
    assert_eq!((drawn(&run).len(), run.lights().len()), (0, 0));
    let world = &mut run.host.sim_mut().world;
    assert!(world.set_enabled::<Look>(boxed, true) && world.set_enabled::<Light>(boxed, true));
    run.step().unwrap();
    assert_eq!((drawn(&run).len(), run.lights().len()), (1, 1));
}

#[test]
fn a_removed_entity_leaves_the_table() {
    let p = Folder::new(EMPTY);
    let mut run = run_project(p.path(), |_| {}).unwrap();
    let start = run.draw_table().ids();
    let model = make(&mut run, (at(0.0, 0.0, 0.0), blue_model()));
    run.step().unwrap();
    assert_eq!(run.draw_table().ids().meshes.len(), start.meshes.len() + 2);
    remove(&mut run, model);
    run.step().unwrap();
    assert!(drawn(&run).is_empty());
    assert_eq!(run.draw_table().ids(), start, "its ids are freed");
    // An entity that loses its `Look` is not drawn either.
    let boxed = make(&mut run, (at(0.0, 0.0, 0.0), red_box()));
    run.step().unwrap();
    assert_eq!(drawn(&run).len(), 1);
    assert!(run.host.sim_mut().world.remove::<Look>(boxed));
    run.step().unwrap();
    assert!(drawn(&run).is_empty());
    assert_eq!(run.draw_table().ids(), start);
}

#[test]
fn a_light_made_in_a_run_lights() {
    let p = Folder::new(EMPTY);
    let mut run = run_project(p.path(), |project| {
        project.add(atlas_sim::System::new("lamp", |ctx| {
            if ctx.tick == 0 {
                ctx.world.spawn((at(0.0, 2.0, 0.0), Light::default()))?;
            }
            Ok(())
        }));
    })
    .unwrap();
    assert!(run.lights().is_empty());
    run.step().unwrap();
    let lights = run.lights().to_vec();
    assert_eq!(lights.len(), 1, "{lights:?}");
    assert!((lights[0].position - Vec3::new(0.0, 2.0, 0.0)).length() < 1e-5);
    assert_eq!(lights[0].intensity, 1000.0);
    assert_eq!(run.extract().lights, lights, "the snapshot carries it");
    // It changes, then it goes.
    let mut lamp = None;
    run.host
        .sim_mut()
        .world
        .for_each::<(&Light,)>(|e, _| lamp = Some(e))
        .unwrap();
    let lamp = lamp.unwrap();
    run.host
        .sim_mut()
        .world
        .get_mut::<Light>(lamp)
        .unwrap()
        .intensity = 50.0;
    run.step().unwrap();
    assert_eq!(run.lights()[0].intensity, 50.0);
    remove(&mut run, lamp);
    run.step().unwrap();
    assert!(run.lights().is_empty());
}

/// The look of a made entity is state: a save keeps its `Look`, and a load gives it its parts
/// again, in the run that saved and in a new run of the project.
#[cfg(feature = "saves")]
#[test]
fn a_made_entity_keeps_its_look_after_a_save_and_a_load() {
    let p = Folder::new(EMPTY);
    let mut run = run_project(p.path(), |_| {}).unwrap();
    let boxed = make(&mut run, (at(0.0, 0.0, 0.0), red_box()));
    let lamp = make(&mut run, (at(0.0, 2.0, 0.0), Light::default()));
    run.step().unwrap();
    let hash = run.world_hash().unwrap();
    let shapes = drawn(&run);
    assert_eq!(shapes.len(), 1);
    run.save_slot("one").unwrap();
    remove(&mut run, boxed);
    remove(&mut run, lamp);
    run.step().unwrap();
    assert!(drawn(&run).is_empty() && run.lights().is_empty());
    // In the running game: drawn at once, before the next tick.
    run.load_slot("one").unwrap();
    assert_eq!(drawn(&run), shapes, "drawn right after the load");
    assert_eq!(run.lights().len(), 1, "lit right after the load");
    assert_eq!(run.world_hash().unwrap(), hash);
    run.step().unwrap();
    assert_eq!(drawn(&run), shapes);
    // In a new run of the project, as a new process would start it.
    let mut fresh = run_project(p.path(), |_| {}).unwrap();
    fresh.load_slot("one").unwrap();
    assert_eq!(drawn(&fresh), shapes);
    assert_eq!(fresh.lights().len(), 1);
    assert_eq!(fresh.world_hash().unwrap(), hash);
}

/// The pictures of the window and of a capture (the software adapter). The offscreen presenter of
/// tests exists only with `game-ui` (`GpuPresenter::offscreen`).
#[cfg(all(feature = "window", feature = "game-ui"))]
mod pictures {
    use std::sync::Arc;

    use atlas_platform::InputState;
    use atlas_rhi::{Gpu, TextureFormat};

    use super::{at, blue_model, make, red_box, remove, Folder, EMPTY};
    use crate::frames::GpuFrames;
    use crate::project::{run_project, ProjectRun};
    use crate::window::{project_window, GpuPresenter, WindowSource};
    use crate::{Presenter as _, ProjectSource, ViewSource as _};

    const SIZE: (u32, u32) = (64, 64);

    fn gpu() -> Option<Gpu> {
        match Gpu::shared_headless_software() {
            Ok(gpu) => Some(gpu),
            Err(e) => {
                eprintln!("skipping GPU test: {e}"); // api-style: allow(print) a skipped test says so
                None
            }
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

    /// The run in a window that draws into a texture.
    struct Window(WindowSource, GpuPresenter);

    impl Window {
        fn new(folder: &Folder, gpu: Gpu) -> Self {
            let run = run_project(folder.path(), |_| {}).unwrap();
            let (source, mut presenter) = project_window(run, ProjectSource::new).unwrap();
            presenter
                .offscreen(gpu, TextureFormat::Rgba8UnormSrgb)
                .unwrap();
            Self(source, presenter)
        }

        fn run(&mut self) -> &mut ProjectRun {
            match &mut self.0 {
                WindowSource::Plain(s) => s.run_mut(),
                #[cfg(feature = "game-ui")]
                WindowSource::Ui(s) => s.source_mut().run_mut(),
            }
        }

        /// One tick and its frame.
        fn frame(&mut self) -> Vec<u8> {
            let input = InputState::default();
            let view = self
                .0
                .paused_view(std::time::Duration::ZERO, 1, &input)
                .unwrap()
                .unwrap();
            assert!(self.1.present(&view, SIZE).unwrap());
            self.1.last_frame().unwrap()
        }
    }

    #[test]
    fn an_entity_made_in_a_run_is_drawn() {
        let Some(gpu) = gpu() else { return };
        let p = Folder::new(EMPTY);
        let mut window = Window::new(&p, gpu);
        assert_eq!(colours(&window.frame()), (0, 0), "nothing yet");
        let boxed = make(window.run(), (at(0.0, 0.0, 0.0), red_box()));
        let (red, blue) = colours(&window.frame());
        assert!(red > 50 && blue == 0, "{red} red, {blue} blue");
        // A model nobody had loaded, in place of the box.
        remove(window.run(), boxed);
        make(window.run(), (at(0.0, 0.0, 0.0), blue_model()));
        let (red, blue) = colours(&window.frame());
        assert!(red == 0 && blue > 20, "{red} red, {blue} blue");
        assert!(window.1.take_gpu_errors().is_empty());
    }

    /// What the run's table holds and what its renderer holds: meshes, textures and materials.
    fn counts(run: &ProjectRun, frames: &GpuFrames) -> [[usize; 3]; 2] {
        let ids = run.draw_table().ids();
        let r = frames.renderer();
        [
            [ids.meshes.len(), ids.textures.len(), ids.materials.len()],
            [r.mesh_count(), r.texture_count(), r.material_count()],
        ]
    }

    fn draw(run: &mut ProjectRun, frames: &mut GpuFrames) -> Vec<u8> {
        run.step().unwrap();
        frames.draw(&run.extract(), SIZE).unwrap()
    }

    #[test]
    fn an_entity_removed_in_a_run_stops_being_drawn_and_its_gpu_objects_are_freed() {
        let Some(gpu) = gpu() else { return };
        let p = Folder::new(EMPTY);
        let mut run = run_project(p.path(), |_| {}).unwrap();
        let mut frames = GpuFrames::of(&run, Arc::new(gpu)).unwrap();
        draw(&mut run, &mut frames);
        let start = counts(&run, &frames);
        let model = make(&mut run, (at(0.0, 0.0, 0.0), blue_model()));
        let shown = draw(&mut run, &mut frames);
        assert!(colours(&shown).1 > 20, "the model is drawn");
        let with = counts(&run, &frames);
        assert_eq!(with[0], with[1], "the renderer has what the table has");
        assert!(with[1][0] > start[1][0], "{start:?} then {with:?}");
        remove(&mut run, model);
        let gone = draw(&mut run, &mut frames);
        assert_eq!(colours(&gone), (0, 0), "no longer drawn");
        assert_eq!(counts(&run, &frames), start, "its objects are freed");
        // Made and removed 50 times: the counts of the run stay.
        for _ in 0..50 {
            let model = make(&mut run, (at(0.0, 0.0, 0.0), blue_model()));
            draw(&mut run, &mut frames);
            remove(&mut run, model);
            draw(&mut run, &mut frames);
        }
        assert_eq!(counts(&run, &frames), start);
        assert!(crate::FrameRenderer::take_errors(&frames).is_empty());
    }

    /// A light made in a run lights what the window draws.
    #[test]
    fn a_light_made_in_a_run_lights_the_scene() {
        let Some(gpu) = gpu() else { return };
        let p = Folder::new(EMPTY);
        let mut run = run_project(p.path(), |_| {}).unwrap();
        let mut frames = GpuFrames::of(&run, Arc::new(gpu)).unwrap();
        let grey = atlas_scene::Look {
            sx: 4.0,
            sy: 0.1,
            sz: 4.0,
            ..red_box()
        };
        make(&mut run, (at(0.0, -0.5, 0.0), grey));
        let bright = |pixels: &[u8]| pixels.iter().map(|&c| u64::from(c)).sum::<u64>();
        let dark = bright(&draw(&mut run, &mut frames));
        let lamp = atlas_scene::Light {
            intensity: 5000.0,
            ..atlas_scene::Light::default()
        };
        make(&mut run, (at(0.0, 0.5, 0.0), lamp));
        let lit = bright(&draw(&mut run, &mut frames));
        assert!(lit > dark, "{dark} then {lit}");
        assert_eq!(frames.renderer().lights().len(), 1);
    }
}
