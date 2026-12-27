//! Opening a scene and importing a changed model never hold the interface: the files load on
//! threads of their own, an entity shows a placeholder until its files are there, the final
//! picture is that of a load that waits, and nothing of a scene left or an old version stays. The
//! tests assert which thread read what and what was freed, never how fast.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::ThreadId;
use std::time::{Duration, Instant};

use atlas_rhi::Gpu;
use atlas_scene_render::Step;
use atlas_ui_style::StudioIcon;

use crate::commands::{PROJECT_CLOSE, REDO, SCENE_OPEN, UNDO};
use crate::project::{obj, text};
use crate::session::{Session, ThemeChoice};
use crate::strings::Lang;
use crate::studio_support::{components, options, Folder, Rig, FRAME};
use crate::viewport::layer_tests as marks;
use crate::viewport::render::ViewportRenderer;

/// How long a test waits for a load before it calls it hung: a guard, never a speed claim.
const HANG: Duration = Duration::from_mins(5);

const TRI: &[u8] = include_bytes!("../tests/gate-a/tri.gltf");
const ROCK: &[u8] = include_bytes!("../tests/gate-a/rock.png");
const MODEL: &str = "assets/tri.gltf";
const BIG: &str = "assets/big.gltf";
const ROCK_PNG: &str = "assets/rock.png";
const STONE: &str = "materials/stone.atl";

const TYPE: &str = "//! atlas material_type 1\n{ id: \"mt_stone0001\", template: \"project::stone\",\n  params: [ { id: \"p_tint\", name: \"tint\", kind: \"vec3\", default: [1, 0, 0] } ] }\n";
const MATERIAL: &str = "//! atlas material 1\n{ id: \"mat_stone0001\", type: \"materials/stone.material-type.atl\",\n  params: { p_tint: [1, 0, 0] } }\n";
const SURFACE: &str = "fn surface(input: SurfaceInput) -> SurfaceOutput {\n    var out = surface_defaults(input);\n    out.base_color = params_tint();\n    return out;\n}\n";

/// A scene of a box and three models: plain, with a picture and with a material of the project.
const SCENE: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_crate\", transform: { position: [0.0, -1.0, 0.0] }, Look: { r: 0.2, g: 0.4, b: 0.6, sx: 2.0, sy: 1.0, sz: 2.0, shape: \"box\" } },
    { id: \"ent_rock1\", transform: { position: [1.5, 0.0, 0.0] }, Mesh: { path: \"assets/tri.gltf\", color: [] } },
    { id: \"ent_rock2\", transform: { position: [-1.5, 0.0, 0.0] }, Mesh: { path: \"assets/tri.gltf\", texture: \"assets/rock.png\", color: [] } },
    { id: \"ent_rock3\", transform: { position: [0.0, 1.5, 0.0] }, Mesh: { path: \"assets/tri.gltf\", material: \"materials/stone.atl\", color: [] } },
  ],
}
";

/// The files read so far, the thread of each, and those a reader waits at.
#[derive(Default)]
struct Reads {
    log: Vec<(String, ThreadId)>,
    held: BTreeSet<String>,
}

type Watched = Arc<(Mutex<Reads>, Condvar)>;

/// Lets every reader go when a test ends, also a failed one: closing the session joins them.
struct LetGo(Watched);

impl Drop for LetGo {
    fn drop(&mut self) {
        if let Ok(mut reads) = self.0 .0.lock() {
            reads.held.clear();
        }
        self.0 .1.notify_all();
    }
}

struct Bench {
    /// Before the session, so it goes first.
    _let_go: LetGo,
    r: Rig,
    woken: Receiver<()>,
    reads: Watched,
}

fn write(dir: &Path, file: &str, text: &[u8]) {
    let path = dir.join(file);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A project with the files of [`SCENE`].
fn project(test: &str, scene: &str) -> Folder {
    let dir = Folder::project(&format!("open-{test}"), scene);
    write(dir.path(), MODEL, TRI);
    write(dir.path(), ROCK_PNG, ROCK);
    write(
        dir.path(),
        "materials/stone.material-type.atl",
        TYPE.as_bytes(),
    );
    write(dir.path(), STONE, MATERIAL.as_bytes());
    write(dir.path(), "shaders/stone.wgsl", SURFACE.as_bytes());
    dir
}

fn gpu() -> Option<Gpu> {
    let gpu = Gpu::shared_headless_software();
    gpu.map_err(|e| eprintln!("skipping GPU test: {e}")).ok()
}

impl Bench {
    /// The project of `scene` open as the window does, after one frame; the reads of `held` wait.
    fn open(test: &str, scene: &str, held: &[&str], gpu: Option<&Gpu>) -> Self {
        Self::of(project(test, scene), held, gpu)
    }

    fn of(dir: Folder, held: &[&str], gpu: Option<&Gpu>) -> Self {
        let size = options((1600, 1000), Lang::En, ThemeChoice::Dark);
        let mut s = Session::studio(crate::tests::bridge(), &size);
        let (tell, woken) = mpsc::channel();
        let tell = Mutex::new(tell);
        let wake = crate::wake::Wake::new(move || {
            let _ = tell.lock().unwrap().send(());
        });
        let reads = Watched::default();
        reads.0.lock().unwrap().held = held.iter().map(|h| (*h).to_owned()).collect();
        let seen = Arc::clone(&reads);
        let view = &mut s.app_mut().shared_mut().view;
        view.watch_loads(Arc::new(move |step: Step<'_>| {
            if let Step::Read(path) = step {
                let mut reads = seen.0.lock().unwrap();
                reads
                    .log
                    .push((path.to_owned(), std::thread::current().id()));
                while reads.held.contains(path) {
                    reads = seen.1.wait(reads).unwrap();
                }
            }
        }));
        s.app_mut().set_wake(&wake);
        if let Some(gpu) = gpu {
            s.app_mut().set_device(Some(gpu));
        }
        s.app_mut().set_components(components());
        s.app_mut().open(dir.path()).unwrap();
        let mut b = Self {
            _let_go: LetGo(Arc::clone(&reads)),
            r: Rig { s, dir },
            woken,
            reads,
        };
        b.r.s.frame(&[], FRAME);
        b
    }

    fn release(&self, file: &str) {
        self.reads.0.lock().unwrap().held.remove(file);
        self.reads.1.notify_all();
    }

    fn hold(&self, file: &str) {
        self.reads.0.lock().unwrap().held.insert(file.to_owned());
    }

    /// How many times `file` was read.
    fn read(&self, file: &str) -> usize {
        let reads = self.reads.0.lock().unwrap();
        reads.log.iter().filter(|(f, _)| f == file).count()
    }

    /// Frames until `done`, each after something woke the window or a moment passed.
    #[track_caller]
    fn until(&mut self, what: &str, mut done: impl FnMut(&mut Self) -> bool) {
        let start = Instant::now();
        while !done(self) {
            assert!(start.elapsed() < HANG, "never: {what}");
            let _ = self.woken.recv_timeout(FRAME);
            self.r.s.frame(&[], FRAME);
        }
    }

    #[track_caller]
    fn arrive(&mut self) {
        self.until("every file arrived", |b| !b.view().is_loading());
        self.r.settle();
    }

    /// Frames until the listing of the folder has `file`: a later change of it is seen.
    fn listed(&mut self, file: &str) {
        self.until("the folder is listed", |b| {
            let live = b.r.studio().shared().live.as_ref();
            live.is_some_and(|l| l.listing().paths().iter().any(|p| p == file))
        });
    }

    fn view(&self) -> &crate::viewport::state::ViewState {
        &self.r.studio().shared().view
    }

    fn icon(&self, entity: &str) -> Option<StudioIcon> {
        self.view().draw.icon(entity).map(|(icon, _)| icon)
    }

    fn run(&mut self, command: &str, path: Option<&str>) {
        let args = path.map(|p| obj(&[("path", text(p))]));
        let shared = self.r.s.app_mut().shared_mut();
        shared
            .run(command, args.unwrap_or_else(|| obj(&[])))
            .unwrap();
        // The shell carries it out in one frame and the view shows it in the next.
        self.r.s.frame(&[], FRAME);
        self.r.s.frame(&[], FRAME);
    }

    fn errors(&self) -> Vec<String> {
        let lines = &self.r.studio().shared().diagnostics;
        let errors = lines.iter().filter(|d| d.is_issue());
        errors
            .map(|d| format!("{} {}", d.code, d.message))
            .collect()
    }
}

/// The picture of the view as the window draws it.
fn pixels(gpu: &Gpu, renderer: &mut ViewportRenderer, r: &Rig) -> Vec<u8> {
    let view = &r.studio().shared().view;
    renderer.draw(gpu, view, (160, 120)).unwrap();
    assert!(renderer.take_problems().is_empty());
    renderer.read(gpu).unwrap()
}

#[test]
fn a_scene_opens_before_its_files_are_read() {
    let held = [MODEL, ROCK_PNG, STONE];
    let mut b = Bench::open("first", SCENE, &held, None);
    assert_eq!(
        b.view().draw.of("ent_crate").len(),
        1,
        "the box needs no file"
    );
    for rock in ["ent_rock1", "ent_rock2", "ent_rock3"] {
        assert!(b.view().draw.of(rock).is_empty());
        assert_eq!(b.icon(rock), Some(StudioIcon::Spinner), "{rock}");
    }
    assert_eq!(b.r.names().len(), 4, "the hierarchy lists every entity");
    b.r.click_row("ent_rock2", &[]);
    assert_eq!(b.r.selected(), ["ent_rock2"], "the interface answers");
    assert!(b.view().selected_bounds().is_some(), "it can be framed");
    for file in held {
        b.release(file);
    }
    b.arrive();
    for rock in ["ent_rock1", "ent_rock2", "ent_rock3"] {
        assert_eq!(b.view().draw.of(rock).len(), 1, "{rock}");
        assert_eq!(b.icon(rock), None, "{rock}");
    }
    assert!(b.errors().is_empty(), "{:?}", b.errors());
    let here = std::thread::current().id();
    let reads = b.reads.0.lock().unwrap();
    assert_eq!(reads.log.len(), 3, "{:?}", reads.log);
    assert!(reads.log.iter().all(|(_, by)| *by != here));
}

#[test]
fn the_marks_follow_the_camera_while_parts_arrive() {
    let mut b = Bench::open("marks", SCENE, &[MODEL], None);
    b.r.settle();
    let rocks = ["ent_rock1", "ent_rock2", "ent_rock3"];
    let turn = marks::orbit(&mut b.r);
    for i in 2..8_u8 {
        let before = marks::place(&b.r, rocks[0]).unwrap();
        let report = b.r.s.frame(&[turn(i)], FRAME);
        assert_eq!(report.declared, 0, "move {i}: {:?}", report.parts);
        let now = marks::place(&b.r, rocks[0]).unwrap();
        assert!((now.0 - before.0).abs() > 0.1, "move {i}: the view turned");
        for rock in rocks {
            let at = marks::place(&b.r, rock).unwrap();
            let plate = (at.0 - 9.0, at.1);
            assert!(marks::alpha(&b.r, plate) > 0, "move {i}: {rock} at {at:?}");
        }
    }
    marks::let_go(&mut b.r);
    let at = rocks.map(|rock| marks::place(&b.r, rock).unwrap());
    let pose = |b: &Bench| {
        let camera = b.view().shown_camera();
        (camera.eye(), camera.target)
    };
    let before = pose(&b);
    b.release(MODEL);
    b.arrive();
    assert_eq!(pose(&b), before, "the person moved it: it stays");
    for (rock, at) in rocks.iter().zip(at) {
        assert_eq!(marks::place(&b.r, rock), None, "{rock} is drawn");
        assert_eq!(marks::alpha(&b.r, at), 0, "nothing of its mark is left");
    }
}

#[test]
fn the_same_model_in_many_entities_is_read_once() {
    let rock = |n| format!("{{ id: \"ent_rock{n}\", Mesh: {{ path: \"{MODEL}\", color: [] }} }},");
    let rocks: Vec<String> = (0..200).map(rock).collect();
    let rocks = rocks.join("\n");
    let scene = format!("//! atlas scene 1\n{{ entities: [\n{rocks}] }}\n");
    let mut b = Bench::open("once", &scene, &[MODEL], None);
    assert_eq!(b.view().draw.waiting().len(), 200);
    b.release(MODEL);
    b.arrive();
    assert_eq!(b.view().draw.len(), 200);
    assert_eq!(b.read(MODEL), 1);
    assert_eq!(b.view().meshes.model_names().count(), 1);
}

#[test]
fn the_final_picture_is_that_of_a_load_that_waits() {
    let Some(gpu) = gpu() else { return };
    let mut b = Bench::open("same", SCENE, &[MODEL], Some(&gpu));
    let mut renderer = ViewportRenderer::new(&gpu).unwrap();
    let first = pixels(&gpu, &mut renderer, &b.r);
    b.release(MODEL);
    b.until("every file arrived", |b| {
        let _ = pixels(&gpu, &mut renderer, &b.r);
        let uploaded = renderer.take_uploaded();
        b.r.s.app_mut().release_pixels(&uploaded);
        !b.view().is_loading()
    });
    let last = pixels(&gpu, &mut renderer, &b.r);
    assert_ne!(first, last, "the models came");
    // A script has no window to wake: its first frame has everything, read on its own thread.
    let size = options((1600, 1000), Lang::En, ThemeChoice::Dark);
    let mut s = Session::studio(crate::tests::bridge(), &size);
    s.app_mut().set_device(Some(&gpu));
    s.app_mut().set_components(components());
    let dir = project("same-waits", SCENE);
    s.app_mut().open(dir.path()).unwrap();
    s.frame(&[], FRAME);
    let waits = Rig { s, dir };
    let view = &waits.studio().shared().view;
    assert!(!view.is_loading() && view.draw.len() == 4);
    assert_eq!(
        view.camera(),
        b.view().camera(),
        "framed on the same things"
    );
    let mut other = ViewportRenderer::new(&gpu).unwrap();
    assert!(pixels(&gpu, &mut other, &waits) == last, "to the pixel");
}

#[test]
fn a_camera_moved_while_files_load_stays() {
    let mut b = Bench::open("camera", SCENE, &[MODEL], None);
    let shared = b.r.s.app_mut().shared_mut();
    shared.view.camera_op(|c| c.look(40.0, 10.0));
    let mut moved = *b.view().camera();
    b.release(MODEL);
    b.arrive();
    moved.scene_radius = b.view().camera().scene_radius;
    assert_eq!(*b.view().camera(), moved);
    assert!(moved.scene_radius > 0.0);
}

#[test]
fn a_large_model_does_not_hold_the_small_ones() {
    let scene = format!(
        "//! atlas scene 1\n{{ entities: [\n{{ id: \"ent_large\", Mesh: {{ path: \"{BIG}\", color: [] }} }},\n{{ id: \"ent_small\", Mesh: {{ path: \"{MODEL}\", color: [] }} }} ] }}\n"
    );
    let dir = project("large", &scene);
    write(dir.path(), BIG, &[TRI, b"  "].concat());
    let mut b = Bench::of(dir, &[BIG], None);
    b.until("the small one is drawn", |b| {
        !b.view().draw.of("ent_small").is_empty()
    });
    assert_eq!(b.icon("ent_large"), Some(StudioIcon::Spinner));
    b.release(BIG);
    b.arrive();
    assert_eq!(b.view().draw.of("ent_large").len(), 1);
}

#[test]
fn a_scene_left_while_it_loads_leaves_nothing() {
    let dir = project("left", SCENE);
    let other = "//! atlas scene 1\n{ entities: [ { id: \"ent_rock9\", Mesh: { path: \"assets/big.gltf\", color: [] } } ] }\n";
    write(dir.path(), "scenes/other.atl", other.as_bytes());
    write(dir.path(), BIG, &[TRI, b"  "].concat());
    let mut b = Bench::of(dir, &[MODEL, ROCK_PNG], None);
    b.until("both threads read", |b| {
        b.read(MODEL) + b.read(ROCK_PNG) == 2
    });
    b.run(SCENE_OPEN, Some("scenes/other.atl"));
    b.run(SCENE_OPEN, Some("scenes/other.atl"));
    assert_eq!(b.view().draw.waiting().len(), 1, "the other scene is shown");
    b.release(MODEL);
    b.release(ROCK_PNG);
    b.arrive();
    assert_eq!(b.view().draw.of("ent_rock9").len(), 1);
    assert_eq!(b.view().meshes.model_names().count(), 1, "only its model");
    assert_eq!(b.read(STONE), 0, "what had not started is not done");
    assert!(b.errors().is_empty(), "{:?}", b.errors());
}

#[test]
fn a_closed_project_leaves_nothing_in_memory_or_on_the_gpu() {
    let Some(gpu) = gpu() else { return };
    let dirs: Vec<Folder> = (0..2)
        .map(|n| project(&format!("close{n}"), SCENE))
        .collect();
    // The same path in another project is another file.
    write(dirs[1].path(), MODEL, &[TRI, b"  "].concat());
    let mut b = Bench::open("close", SCENE, &[], Some(&gpu));
    let mut renderer = ViewportRenderer::new(&gpu).unwrap();
    let counts = |renderer: &mut ViewportRenderer| {
        let r = renderer.renderer_mut();
        [r.mesh_count(), r.texture_count(), r.material_count()]
    };
    let empty = counts(&mut renderer);
    let mut full = None;
    let mut names = Vec::new();
    for round in 0..6 {
        b.until("the models are read", |b| b.view().draw.len() == 4);
        b.arrive();
        let _ = pixels(&gpu, &mut renderer, &b.r);
        assert_eq!(
            *full.get_or_insert_with(|| counts(&mut renderer)),
            counts(&mut renderer)
        );
        names.push(
            b.view()
                .meshes
                .model_names()
                .map(str::to_owned)
                .collect::<Vec<_>>(),
        );
        b.run(PROJECT_CLOSE, None);
        // The window makes the project's picture of the view as it was, then it goes.
        assert_eq!(b.view().draw.len(), 4, "round {round}");
        assert!(
            b.r.s.app_mut().take_picture(true).is_some(),
            "round {round}"
        );
        b.r.settle();
        let view = b.view();
        assert!(view.draw.is_empty());
        assert_eq!(view.meshes.model_names().count(), 0);
        assert_eq!(view.meshes.texture_names().count(), 0);
        assert!(!view.is_loading());
        renderer.release(&gpu, view);
        assert_eq!(counts(&mut renderer), empty, "round {round}");
        // Closed and opened again while it loads, too.
        if round % 2 == 0 {
            b.hold(MODEL);
        }
        b.r.s.app_mut().open(dirs[round % 2].path()).unwrap();
        b.r.s.frame(&[], FRAME);
        if round % 2 == 0 {
            b.run(PROJECT_CLOSE, None);
            assert!(b.view().draw.is_empty() && !b.view().is_loading());
            b.r.s.app_mut().open(dirs[round % 2].path()).unwrap();
            b.release(MODEL);
        }
    }
    assert_eq!(names[1], names[3]);
    assert_ne!(names[1], names[2], "never the file of the project before");
}

#[test]
fn a_project_opened_over_another_reads_its_own_files() {
    let mut b = Bench::open("over", SCENE, &[], None);
    b.arrive();
    let names = |b: &Bench| -> Vec<String> {
        let names = b.view().meshes.model_names();
        names.map(str::to_owned).collect()
    };
    let before = names(&b);
    // The same scene and the same path, other files.
    let other = project("over-other", SCENE);
    write(other.path(), MODEL, &[TRI, b"  "].concat());
    b.r.s.app_mut().open(other.path()).unwrap();
    b.r.s.frame(&[], FRAME);
    b.arrive();
    let after = names(&b);
    assert_eq!((before.len(), after.len()), (1, 1));
    assert_ne!(before, after, "never the file of the project before");
    assert_eq!(b.view().draw.len(), 4);
    assert_eq!(b.read(MODEL), 2);
}

#[test]
fn a_changed_model_is_imported_off_the_frame() {
    let mut b = Bench::open("changed", SCENE, &[], None);
    b.arrive();
    b.listed(MODEL);
    let name = |b: &Bench| {
        let mut names = b.view().meshes.model_names();
        let name = names.next().unwrap().to_owned();
        assert!(names.next().is_none(), "one version");
        name
    };
    let mut before = name(&b);
    for n in 1..=8_usize {
        b.hold(MODEL);
        let read = b.read(MODEL);
        write(b.r.dir.path(), MODEL, &[TRI, &vec![b' '; n]].concat());
        b.until("the new version is read", |b| b.read(MODEL) > read);
        assert_eq!(
            b.view().draw.of("ent_rock1").len(),
            1,
            "the old one is drawn"
        );
        assert_eq!(b.icon("ent_rock1"), None);
        assert_eq!(name(&b), before);
        b.release(MODEL);
        b.until("the new version is drawn", |b| name(b) != before);
        b.arrive();
        before = name(&b);
    }
    let here = std::thread::current().id();
    let reads = b.reads.0.lock().unwrap();
    assert!(reads.log.iter().all(|(_, by)| *by != here));
}

#[test]
fn a_file_changed_broken_or_deleted_while_it_loads_ends_as_it_is_on_disk() {
    let mut b = Bench::open("midway", SCENE, &[MODEL], None);
    b.listed(MODEL);
    let file = b.r.dir.path().join(MODEL);
    std::fs::remove_file(&file).unwrap();
    b.release(MODEL);
    b.until("the marker is drawn", |b| {
        !b.view().draw.of("ent_rock1").is_empty()
    });
    b.arrive();
    assert!(
        b.errors().iter().any(|e| e.contains(MODEL)),
        "{:?}",
        b.errors()
    );
    assert_eq!(
        b.icon("ent_rock1"),
        None,
        "an error is the marker, not a spinner"
    );
    // A file that comes back broken, then whole, with nothing done in the Studio.
    write(b.r.dir.path(), MODEL, b"{ not a model");
    b.until("its error is told", |b| {
        b.errors().iter().any(|e| e.contains("ATL-ASSET-0010"))
    });
    write(b.r.dir.path(), MODEL, TRI);
    b.until("the model is drawn", |b| {
        b.view().meshes.model_names().count() == 1
    });
    b.arrive();
    for rock in ["ent_rock1", "ent_rock2", "ent_rock3"] {
        let item = &b.view().draw.of(rock)[0];
        assert!(matches!(
            item.shape,
            crate::viewport::bridge::Shape::Model { .. }
        ));
    }
}

#[test]
fn undo_save_and_play_do_not_wait_for_the_files() {
    let mut b = Bench::open("edits", SCENE, &[MODEL], None);
    let fake = crate::play::tests::Shared::default();
    let launcher = crate::play::tests::FakeLauncher(fake.clone());
    b.r.s.app_mut().set_launcher(Box::new(launcher));
    let shared = b.r.s.app_mut().shared_mut();
    let gone = obj(&[("id", text("ent_rock1"))]);
    shared.run("scene.entity.delete", gone).unwrap();
    b.r.s.frame(&[], FRAME);
    assert!(!b.view().draw.waiting().contains("ent_rock1"));
    b.run(UNDO, None);
    assert!(
        b.view().draw.waiting().contains("ent_rock1"),
        "back, and waiting"
    );
    b.run(REDO, None);
    b.r.s.app_mut().save();
    b.r.s.frame(&[], FRAME);
    let saved = std::fs::read_to_string(b.r.dir.path().join("scenes/main.atl")).unwrap();
    assert!(!saved.contains("ent_rock1") && saved.contains("ent_rock2"));
    b.r.key(atlas_platform::Key::F(5), &[]);
    b.until("the run started", |_| fake.borrow().launched.len() == 1);
    assert!(b.view().is_loading(), "nothing waited for the model");
    b.run(UNDO, None);
    b.release(MODEL);
    b.arrive();
    assert_eq!(b.view().draw.len(), 4);
    assert_eq!(b.read(MODEL), 1);
}

#[test]
fn the_project_picture_waits_for_everything() {
    let mut b = Bench::open("picture", SCENE, &[MODEL], None);
    b.r.s.app_mut().save();
    b.r.s.frame(&[], FRAME);
    assert_eq!(
        b.r.s.app_mut().take_picture(true),
        None,
        "parts are missing"
    );
    b.release(MODEL);
    b.arrive();
    let root = b.r.dir.path().to_owned();
    assert_eq!(b.r.s.app_mut().take_picture(true), Some(root));
    // Closed while something loads: the last picture stays.
    b.hold(MODEL);
    b.listed(MODEL);
    let read = b.read(MODEL);
    write(b.r.dir.path(), MODEL, &[TRI, b"  "].concat());
    b.until("the new version is read", |b| b.read(MODEL) > read);
    b.run(PROJECT_CLOSE, None);
    assert_eq!(b.r.s.app_mut().take_picture(true), None);
    b.release(MODEL);
}

#[test]
fn a_model_dropped_into_the_view_stands_when_its_file_is_there() {
    let scene = "//! atlas scene 1\n{ entities: [ { id: \"ent_floor\", Look: { r: 1.0, g: 1.0, b: 1.0, sx: 9.0, sy: 1.0, sz: 9.0, shape: \"box\" } } ] }\n";
    let place = |r: &mut Rig| {
        let shared = r.s.app_mut().shared_mut();
        let made = crate::viewport::place::place(shared, MODEL, [80.0, 60.0], (160.0, 120.0));
        r.s.frame(&[], FRAME);
        made
    };
    let mut b = Bench::open("drop", scene, &[MODEL], None);
    let before = b.r.entity_count();
    assert_eq!(place(&mut b.r), None);
    assert_eq!(b.r.entity_count(), before, "nothing stands yet");
    b.release(MODEL);
    b.until("the model stands", |b| b.r.entity_count() == before + 1);
    b.r.settle();
    // The same drop in a Studio that waits.
    let dir = project("drop-waits", scene);
    let size = options((1600, 1000), Lang::En, ThemeChoice::Dark);
    let mut s = Session::studio(crate::tests::bridge(), &size);
    s.app_mut().set_components(components());
    s.app_mut().open(dir.path()).unwrap();
    s.frame(&[], FRAME);
    let mut waits = Rig { s, dir };
    assert!(place(&mut waits).is_some());
    let matrices = |r: &Rig| {
        let items = r.studio().shared().view.draw.items();
        items.map(|i| i.matrix).collect::<Vec<_>>()
    };
    assert_eq!(matrices(&waits).len(), 2);
    let (mut here, mut there) = (matrices(&b.r), matrices(&waits));
    let key = |m: &atlas_math::Mat4| m.to_cols_array().map(f64::to_bits);
    here.sort_by_key(key);
    there.sort_by_key(key);
    assert_eq!(here, there, "in the same place");
}

#[test]
fn a_broken_file_is_told_for_each_entity_that_names_it() {
    let mut b = Bench::open("broken", SCENE, &[], None);
    b.arrive();
    assert!(b.errors().is_empty());
    let dir = project("broken-scene", SCENE);
    write(dir.path(), MODEL, b"{ not a model");
    let mut b = Bench::of(dir, &[], None);
    b.arrive();
    let told = b.errors();
    let told = told.iter().filter(|e| e.contains("ATL-STUDIO-0006"));
    assert_eq!(told.count(), 3, "{:?}", b.errors());
}
