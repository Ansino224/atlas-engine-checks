//! Shaders in the Studio (SH-7): a saved surface reaches the viewport and the preview from a
//! thread of its own, the last save wins, a broken one keeps the last good picture and its error
//! opens the code editor at its line, and nothing of an old version stays on the GPU. The tests
//! assert what was built and where, never how fast; `the_time_of_an_edit` prints the figure.

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use atlas_rhi::Gpu;
use atlas_ui::{LocalKey, UiNode};

use crate::commands::{FILE_SHOW, PROJECT_CLOSE};
use crate::editor::Place;
use crate::panels::{asset, console, files, inspector};
use crate::project::obj;
use crate::session::{Session, ThemeChoice};
use crate::shaders::{self, Asset, State, Step};
use crate::start::thumbnail::Picture;
use crate::strings::Lang;
use crate::studio_support::{components, options, Folder, Rig, FRAME};
use crate::viewport::render::ViewportRenderer;

/// How long a test waits for a build before it calls it hung: a guard, never a speed claim.
const HANG: Duration = Duration::from_mins(5);

const TRI: &[u8] = include_bytes!("../tests/gate-a/tri.gltf");
const TYPE: &str = "//! atlas material_type 1\n{ id: \"mt_stone0001\", template: \"project::stone::face\",\n  params: [ { id: \"p_tint\", name: \"tint\", kind: \"vec3\", default: [1, 1, 1] } ] }\n";
const MATERIAL: &str = "//! atlas material 1\n{ id: \"mat_stone0001\", type: \"materials/stone.material-type.atl\",\n  params: { p_tint: [1, 1, 1] } }\n";
const SURFACE: &str = "import project::noise;\n\nfn surface(input: SurfaceInput) -> SurfaceOutput {\n    var out = surface_defaults(input);\n    out.base_color = params_tint() * grain(input.position);\n    return out;\n}\n";
const SCENE: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_rock1\", name: \"Rock\", Mesh: { path: \"assets/tri.gltf\", material: \"materials/stone.atl\", color: [] } },
  ],
}
";

const NOISE: &str = "shaders/noise.wgsl";
const FACE: &str = "shaders/stone/face.wgsl";
const STONE: &str = "materials/stone.atl";
const STONE_TYPE: &str = "materials/stone.material-type.atl";

/// The text of the imported module that paints everything `rgb`.
fn paint(rgb: &str) -> String {
    format!("fn grain(p: vec3<f32>) -> vec3<f32> {{\n    return vec3<f32>({rgb});\n}}\n")
}

/// A module whose second line does not validate.
const BROKEN: &str = "fn grain(p: vec3<f32>) -> vec3<f32> {\n    return nothing(p);\n}\n";

struct Bench {
    r: Rig,
    woken: Receiver<()>,
    gpu: Option<Gpu>,
}

fn write(dir: &Path, file: &str, text: &[u8]) {
    let path = dir.join(file);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn gpu() -> Option<Gpu> {
    let gpu = Gpu::shared_headless_software();
    gpu.map_err(|e| eprintln!("skipping GPU test: {e}")).ok()
}

impl Bench {
    /// The project open as the window does: the folder watched and the builds made on threads.
    fn open(test: &str, gpu: Option<Gpu>) -> Self {
        Self::of(test, SCENE, gpu)
    }

    fn of(test: &str, scene: &str, gpu: Option<Gpu>) -> Self {
        let dir = Folder::project(&format!("shaders-{test}"), scene);
        write(dir.path(), "assets/tri.gltf", TRI);
        write(dir.path(), STONE_TYPE, TYPE.as_bytes());
        write(dir.path(), STONE, MATERIAL.as_bytes());
        write(dir.path(), FACE, SURFACE.as_bytes());
        write(dir.path(), NOISE, paint("1.0, 0.0, 0.0").as_bytes());
        let size = options((1600, 1400), Lang::En, ThemeChoice::Dark);
        let mut s = Session::studio(crate::tests::bridge(), &size);
        let (tell, woken) = mpsc::channel();
        let tell = Mutex::new(tell);
        let wake = crate::wake::Wake::new(move || {
            let _ = tell.lock().unwrap().send(());
        });
        s.app_mut().set_wake(&wake);
        if let Some(gpu) = &gpu {
            s.app_mut().set_device(Some(gpu));
        }
        s.app_mut().set_components(components());
        s.app_mut().open(dir.path()).unwrap();
        let mut b = Self {
            r: Rig { s, dir },
            woken,
            gpu,
        };
        b.r.settle();
        b.listed(NOISE);
        b
    }

    /// Frames until the listing of the folder has `file`.
    fn listed(&mut self, file: &str) {
        self.until("the folder is listed", |b| {
            let live = b.r.studio().shared().live.as_ref();
            live.is_some_and(|l| l.listing().paths().iter().any(|p| p == file))
        });
    }

    /// Frames until `done`, each after something woke the window or a moment passed.
    #[track_caller]
    fn until(&mut self, what: &str, mut done: impl FnMut(&Self) -> bool) {
        let start = Instant::now();
        while !done(self) {
            assert!(start.elapsed() < HANG, "never: {what}");
            let _ = self.woken.recv_timeout(FRAME);
            self.r.s.sync_images();
            self.r.s.frame(&[], FRAME);
        }
        self.r.settle();
        self.r.s.sync_images();
        self.r.settle();
    }

    fn save(&self, file: &str, text: &str) {
        write(self.r.dir.path(), file, text.as_bytes());
    }

    fn inspect(&mut self, file: &str) {
        shaders::inspect(self.r.s.app_mut().shared_mut(), Some(file));
        self.until("the preview is ready", |b| {
            b.asset().is_some_and(|a| a.state() != State::Building)
        });
        // The rest of its pipelines too: what a test holds or counts next is its own.
        self.until("no build runs", |b| !b.r.studio().shared().shaders.busy());
    }

    fn asset(&self) -> Option<&Asset> {
        self.r.studio().shared().shaders.asset()
    }

    fn steps(&self, what: &str) -> Vec<Step> {
        let steps = self.r.studio().shared().shaders.steps();
        steps.iter().filter(|s| s.what == what).cloned().collect()
    }

    /// The builds wait behind this from now on, until it is dropped.
    fn hold<'a>(&mut self, gate: &'a Arc<Mutex<()>>) -> MutexGuard<'a, ()> {
        let shared = self.r.s.app_mut().shared_mut();
        shared.shaders.hold(Arc::clone(gate));
        gate.lock().unwrap()
    }

    /// As [`Bench::hold`], and the previews go on.
    fn hold_builds<'a>(&mut self, gate: &'a Arc<Mutex<()>>) -> MutexGuard<'a, ()> {
        let shared = self.r.s.app_mut().shared_mut();
        shared.shaders.hold_builds(Arc::clone(gate));
        gate.lock().unwrap()
    }

    fn errors(&self) -> Vec<String> {
        let lines = &self.r.studio().shared().diagnostics;
        let errors = lines.iter().filter(|d| d.is_issue());
        errors.map(|d| d.message.clone()).collect()
    }

    /// The viewport's picture, as the window draws it: the sum of each channel.
    fn view(&self, renderer: &mut ViewportRenderer) -> [u64; 3] {
        let gpu = self.gpu.as_ref().unwrap();
        let view = &self.r.studio().shared().view;
        renderer.draw(gpu, view, (96, 64)).unwrap();
        assert!(renderer.take_problems().is_empty());
        sums(&renderer.read(gpu).unwrap())
    }
}

fn sums(rgba: &[u8]) -> [u64; 3] {
    let mut out = [0; 3];
    for pixel in rgba.chunks_exact(4) {
        for (sum, c) in out.iter_mut().zip(pixel) {
            *sum += u64::from(*c);
        }
    }
    out
}

/// Whether `channel` is what a picture shows most of.
fn shows(picture: [u64; 3], channel: usize) -> bool {
    (0..3).all(|c| c == channel || picture[channel] > picture[c])
}

fn picture(b: &Bench) -> Arc<Picture> {
    b.asset().unwrap().picture().expect("a picture")
}

#[test]
fn surface_edit_reaches_the_preview_under_budget() {
    let Some(gpu) = gpu() else { return };
    let mut b = Bench::open("edit", Some(gpu));
    let mut viewport = ViewportRenderer::new(b.gpu.as_ref().unwrap()).unwrap();
    let red = b.view(&mut viewport);
    b.inspect(FACE);
    assert_eq!(b.asset().unwrap().state(), State::Built);
    assert_eq!(
        b.asset().unwrap().facts().map(|f| f.variants),
        Some(1),
        "the types drawn with it"
    );
    assert!(shows(sums(&picture(&b).rgba), 0));
    let made = viewport.renderer_mut().surfaces_made();
    let before = b.r.studio().shared().shaders.steps().len();

    // The module that the shader imports: what uses it is found through the import.
    b.save(NOISE, &paint("0.0, 1.0, 0.0"));
    b.until("the new picture", |b| shows(sums(&picture(b).rgba), 1));
    b.until("no build runs", |b| !b.r.studio().shared().shaders.busy());

    // Only the material that reads it, once, and the picture, once: both off the frame's thread.
    let steps = &b.r.studio().shared().shaders.steps()[before..];
    let of = |what| steps.iter().filter(move |s: &&Step| s.what == what);
    assert_eq!(of("made").map(|s| &*s.path).collect::<Vec<_>>(), [STONE]);
    assert_eq!(of("drawn").map(|s| &*s.path).collect::<Vec<_>>(), [FACE]);
    let here = std::thread::current().id();
    assert!(steps.iter().all(|s| (s.what == "shown") == (s.by == here)));
    // The viewport shows it too, with the pipelines made there.
    let green = b.view(&mut viewport);
    assert!(green[0] < red[0] && green[1] > red[1], "{red:?} {green:?}");
    assert_eq!(viewport.renderer_mut().surfaces_made(), made);
    assert_eq!(b.errors(), [""; 0]);
}

/// The preview draws with the one pipeline it needs while the scene keeps the version it has; the
/// scene takes the new one with every pipeline made, and no frame makes one.
#[test]
fn a_saved_shader_uses_the_background_pipelines() {
    let Some(gpu) = gpu() else { return };
    let mut b = Bench::open("background", Some(gpu));
    let mut viewport = ViewportRenderer::new(b.gpu.as_ref().unwrap()).unwrap();
    b.view(&mut viewport);
    b.inspect(FACE);
    let red = b.view(&mut viewport);
    let made = viewport.renderer_mut().surfaces_made();
    let bench = b.r.studio().shared().shaders.bench_counts();
    let gate = Arc::new(Mutex::new(()));
    let held = b.hold_builds(&gate);
    b.save(NOISE, &paint("0.0, 1.0, 0.0"));
    b.until("the new picture", |b| shows(sums(&picture(b).rgba), 1));
    assert_eq!(b.view(&mut viewport), red, "the scene keeps the old one");
    drop(held);
    b.until("no build runs", |b| !b.r.studio().shared().shaders.busy());
    let green = b.view(&mut viewport);
    assert!(green[0] < red[0] && green[1] > red[1], "{red:?} {green:?}");
    assert_eq!(viewport.renderer_mut().surfaces_made(), made);
    assert_eq!(b.r.studio().shared().shaders.bench_counts(), bench);
    assert_eq!(b.errors(), [""; 0]);
}

/// The preview is there before the rest of the set: one of the rest that the device refuses is
/// told once, and the last version stays in the scene and in the preview.
#[test]
fn a_pipeline_refused_after_the_preview_is_told() {
    let Some(gpu) = gpu() else { return };
    for scene in [SCENE, "//! atlas scene 1\n{ entities: [] }\n"] {
        let mut b = Bench::of("refused", scene, Some(gpu.for_worker()));
        let mut viewport = ViewportRenderer::new(b.gpu.as_ref().unwrap()).unwrap();
        b.inspect(FACE);
        let (good, seen) = (picture(&b), b.view(&mut viewport));
        b.r.s.app_mut().shared_mut().shaders.refuse_next();
        b.save(NOISE, &paint("0.0, 1.0, 0.0"));
        b.until("the error", |b| {
            b.asset().unwrap().state() == State::Failed && !b.r.studio().shared().shaders.busy()
        });
        let errors = b.errors();
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert!(
            errors[0].contains("a test refused the pipeline"),
            "{errors:?}"
        );
        assert_eq!(picture(&b), good);
        assert_eq!(b.view(&mut viewport), seen);
        b.save(NOISE, &paint("0.0, 0.0, 1.0"));
        b.until("the next version", |b| {
            b.asset().unwrap().state() == State::Built && !b.r.studio().shared().shaders.busy()
        });
        assert!(shows(sums(&picture(&b).rgba), 2));
        assert_eq!(b.errors().len(), 1);
    }
}

/// A save while the rest of the last one's pipelines are made: its preview does not wait for
/// them, and the scene never shows the version replaced.
#[test]
fn a_save_while_the_rest_is_made_wins() {
    let Some(gpu) = gpu() else { return };
    let mut b = Bench::open("rest", Some(gpu));
    let mut viewport = ViewportRenderer::new(b.gpu.as_ref().unwrap()).unwrap();
    b.inspect(FACE);
    let shown = b.steps("shown").len();
    let gate = Arc::new(Mutex::new(()));
    let held = b.hold_builds(&gate);
    b.save(NOISE, &paint("0.0, 1.0, 0.0"));
    b.until("the rest is made", |b| b.r.studio().shared().shaders.held());
    b.save(NOISE, &paint("0.0, 0.0, 1.0"));
    b.until("the last save", |b| shows(sums(&picture(b).rgba), 2));
    drop(held);
    b.until("no build runs", |b| !b.r.studio().shared().shaders.busy());
    assert!(shows(b.view(&mut viewport), 2));
    assert!(shows(sums(&picture(&b).rgba), 2));
    assert_eq!(b.steps("shown").len(), shown + 1, "the last one only");
    assert_eq!(b.errors(), [""; 0]);
}

#[test]
fn broken_surface_keeps_the_last_good_variant() {
    let Some(gpu) = gpu() else { return };
    let mut b = Bench::open("broken", Some(gpu));
    let mut viewport = ViewportRenderer::new(b.gpu.as_ref().unwrap()).unwrap();
    b.inspect(STONE);
    let (good, seen) = (picture(&b), b.view(&mut viewport));
    // The half of a file, as an editor that writes in two steps leaves it.
    for text in [
        BROKEN,
        "fn grain(p: vec3<f32>) -> vec3<f32> {\n    return vec",
    ] {
        b.save(NOISE, text);
        b.until("the error", |b| {
            b.asset().unwrap().state() == State::Failed && !b.r.studio().shared().shaders.busy()
        });
        assert_eq!(b.asset().unwrap().picture(), Some(Arc::clone(&good)));
        assert_eq!(b.view(&mut viewport), seen);
        let error = b.asset().unwrap().error().unwrap().to_string();
        assert!(error.contains("shaders/noise.wgsl:2"), "{error}");
        let errors = b.errors();
        let line = errors.last().unwrap();
        assert!(line.contains("shaders/noise.wgsl:2"), "{line}");
        b.save(NOISE, &paint("0.0, 0.0, 1.0"));
        b.until("the corrected shader", |b| {
            b.asset().unwrap().state() == State::Built && !b.r.studio().shared().shaders.busy()
        });
        assert!(shows(b.view(&mut viewport), 2));
        assert!(shows(sums(&picture(&b).rgba), 2));
        b.save(NOISE, &paint("1.0, 0.0, 0.0"));
        b.until("the first one again", |b| *picture(b) == *good);
        b.until("no build runs", |b| !b.r.studio().shared().shaders.busy());
        assert!(b.asset().unwrap().error().is_none());
        assert_eq!(b.view(&mut viewport), seen);
    }
}

/// The node `name` under `from`, in the tree as drawn.
fn find(r: &Rig, from: UiNode, name: &str) -> Option<UiNode> {
    let tree = r.tree();
    let mut stack = vec![from];
    while let Some(n) = stack.pop() {
        if tree.local_key(n) == Some(LocalKey::named(name)) && tree.is_visible(n) == Some(true) {
            return Some(n);
        }
        stack.extend(tree.children(n));
    }
    None
}

#[test]
fn shader_error_opens_the_editor_at_the_mapped_line() {
    let mut b = Bench::open("line", None);
    let opened: Rc<RefCell<Vec<Place>>> = Rc::default();
    let to = Rc::clone(&opened);
    b.r.s.app_mut().shared_mut().editor = Some(Box::new(move |place: &Place| {
        to.borrow_mut().push(place.clone());
        Ok(true)
    }));
    b.save(NOISE, BROKEN);
    b.until("the error", |b| !b.errors().is_empty());
    let id = b.r.studio().shared().diagnostics.last().unwrap().id;
    b.r.s.app_mut().shared_mut().focus_line(id);
    b.r.settle();
    let at = b.r.panel(console::ID).expect("the console");
    let link = find(&b.r, at, console::OPEN).expect("a link to the place");
    b.r.click_node(link, &[]);
    b.r.settle();
    let opened = opened.borrow();
    assert_eq!(opened.len(), 1);
    assert_eq!(opened[0].path, b.r.dir.path().join(NOISE));
    // `nothing` starts in the 12th column of the second line of the file the author wrote.
    assert_eq!((opened[0].line, opened[0].column), (2, Some(12)));
}

#[test]
fn an_editor_that_does_not_start_is_a_line_and_none_shows_the_file() {
    let mut b = Bench::open("no-editor", None);
    let place = obj(&[
        ("path", crate::project::text(NOISE)),
        ("line", crate::project::text("2")),
    ]);
    let edit = |b: &mut Bench| {
        let shared = b.r.s.app_mut().shared_mut();
        shared
            .run(crate::commands::FILE_EDIT, place.clone())
            .unwrap();
        b.r.settle();
    };
    edit(&mut b);
    let shown = b.r.studio().shared().reveal_file.clone();
    assert_eq!(shown.as_ref().map(|f| &*f.1), Some(NOISE), "{FILE_SHOW}");
    b.r.s.app_mut().shared_mut().editor = Some(Box::new(|_: &Place| {
        Err(std::io::Error::other("no such program").into())
    }));
    edit(&mut b);
    assert!(b.errors().last().unwrap().contains("no such program"));
}

#[test]
fn a_save_during_a_build_replaces_it_and_the_last_save_wins() {
    // With the material on an entity the scene's build is the one replaced, else the preview.
    for scene in [SCENE, "//! atlas scene 1\n{ entities: [] }\n"] {
        let mut b = Bench::of("saves", scene, gpu());
        b.inspect(FACE);
        let gate = Arc::new(Mutex::new(()));
        let held = b.hold(&gate);
        b.save(NOISE, BROKEN);
        b.until("a build runs", |b| b.r.studio().shared().shaders.running());
        // Two saves one after the other while it runs.
        b.save(NOISE, &paint("0.0, 1.0, 0.0"));
        b.save(NOISE, &paint("0.0, 0.0, 1.0"));
        b.until("the save is seen", |b| {
            b.r.studio().shared().shaders.saved_again()
        });
        drop(held);
        b.until("no build runs", |b| !b.r.studio().shared().shaders.busy());
        assert!(!b.steps("dropped").is_empty());
        assert_eq!(b.asset().unwrap().state(), State::Built);
        assert_eq!(b.errors(), [""; 0], "the version replaced is not spoken of");
        if let Some(gpu) = &b.gpu {
            assert!(shows(sums(&picture(&b).rgba), 2));
            if scene == SCENE {
                let mut viewport = ViewportRenderer::new(gpu).unwrap();
                assert!(shows(b.view(&mut viewport), 2));
            }
        }
    }
}

/// A file that only the version being built imports: nothing known reads it yet.
#[test]
fn a_new_import_saved_again_during_the_build_is_seen() {
    const EXTRA: &str = "shaders/extra.wgsl";
    let extra = |rgb: &str| paint(rgb).replace("grain", "extra");
    for scene in [SCENE, "//! atlas scene 1\n{ entities: [] }\n"] {
        let mut b = Bench::of("import", scene, gpu());
        b.save(EXTRA, &extra("0.0, 1.0, 0.0"));
        b.listed(EXTRA);
        b.inspect(FACE);
        let gate = Arc::new(Mutex::new(()));
        let held = b.hold(&gate);
        let before = b.steps("dropped").len();
        b.save(
            NOISE,
            "import project::extra;\nfn grain(p: vec3<f32>) -> vec3<f32> {\n    return extra(p);\n}\n",
        );
        b.until("a build has read it", |b| {
            b.r.studio().shared().shaders.held()
        });
        b.save(EXTRA, &extra("0.0, 0.0, 1.0"));
        b.until("the save is seen", |b| {
            b.r.studio().shared().shaders.saw(EXTRA)
        });
        drop(held);
        b.until("no build runs", |b| !b.r.studio().shared().shaders.busy());
        assert!(b.steps("dropped").len() > before);
        if b.gpu.is_some() {
            assert!(shows(sums(&picture(&b).rgba), 2));
        }
        assert_eq!(b.errors(), [""; 0]);
    }
}

/// No entity uses it, so only the preview knows: its error is in the Console too.
#[test]
fn the_error_of_an_inspected_shader_no_entity_uses_is_told_once() {
    let mut b = Bench::of("shown", "//! atlas scene 1\n{ entities: [] }\n", None);
    b.inspect(FACE);
    b.save(NOISE, BROKEN);
    b.until("the error", |b| {
        b.asset().unwrap().state() == State::Failed && !b.r.studio().shared().shaders.busy()
    });
    let errors = b.errors();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].contains("shaders/noise.wgsl:2"), "{errors:?}");
}

#[test]
fn a_shader_deleted_or_renamed_keeps_the_picture_until_it_is_back() {
    let mut b = Bench::open("gone", None);
    b.inspect(STONE);
    let from = b.r.dir.path().join(FACE);
    let to = b.r.dir.path().join("shaders/stone/other.wgsl");
    for renamed in [false, true] {
        if renamed {
            std::fs::rename(&from, &to).unwrap();
        } else {
            std::fs::remove_file(&from).unwrap();
        }
        b.until("the error", |b| {
            b.asset().unwrap().state() == State::Failed && !b.r.studio().shared().shaders.busy()
        });
        let line = b.errors().pop().unwrap();
        assert!(line.contains("project::stone::face"), "{line}");
        let view = &b.r.studio().shared().view;
        assert!(view.loader.known(&view.meshes, STONE).is_some(), "kept");
        b.save(FACE, SURFACE);
        b.until("it is back", |b| {
            b.asset().unwrap().state() == State::Built && !b.r.studio().shared().shaders.busy()
        });
    }
    // The shown file itself gone: the inspector shows the selection again.
    b.inspect(NOISE);
    std::fs::remove_file(b.r.dir.path().join(NOISE)).unwrap();
    b.until("nothing is inspected", |b| b.asset().is_none());
}

#[test]
fn a_project_closed_during_a_build_takes_nothing_of_it() {
    let mut b = Bench::open("closed", None);
    b.inspect(FACE);
    let gate = Arc::new(Mutex::new(()));
    let held = b.hold(&gate);
    b.save(NOISE, BROKEN);
    b.until("a build runs", |b| b.r.studio().shared().shaders.running());
    let shared = b.r.s.app_mut().shared_mut();
    shared.run(PROJECT_CLOSE, obj(&[])).unwrap();
    // The frames go on with the build still held: closing did not wait for it.
    b.until("the project is closed", |b| {
        b.r.studio().shared().project.is_none()
    });
    let shaders = &b.r.studio().shared().shaders;
    assert!(!shaders.busy() && shaders.asset().is_none());
    assert!(shaders.leaving() > 0);
    drop(held);
    b.until("its thread ended", |b| {
        b.r.studio().shared().shaders.leaving() == 0
    });
    assert_eq!(b.errors(), [""; 0]);
    let dir = b.r.dir.path().to_path_buf();
    b.save(NOISE, &paint("0.0, 1.0, 0.0"));
    b.r.s.app_mut().open(&dir).unwrap();
    b.listed(NOISE);
    b.inspect(FACE);
    assert_eq!(b.asset().unwrap().state(), State::Built);
}

#[test]
fn repeated_edits_leave_nothing_on_the_gpu() {
    let Some(gpu) = gpu() else { return };
    let mut b = Bench::open("counts", Some(gpu));
    let mut viewport = ViewportRenderer::new(b.gpu.as_ref().unwrap()).unwrap();
    let counts = |b: &Bench, viewport: &mut ViewportRenderer| {
        let _ = b.view(viewport);
        let r = viewport.renderer_mut();
        let drawn = [
            r.mesh_count(),
            r.material_count(),
            r.surface_count(),
            r.texture_count(),
            r.surfaces_made(),
        ];
        (drawn, b.r.studio().shared().shaders.bench_counts())
    };
    b.inspect(FACE);
    let start = counts(&b, &mut viewport);
    // The last of each count is the pipelines a renderer made itself: an edit adds none, because
    // both draw with those of the build's thread.
    assert!(start.1.is_some());
    for n in 1..=12 {
        let rgb = if n % 2 == 0 { "1.0, 0.0" } else { "0.0, 1.0" };
        b.save(NOISE, &paint(&format!("{rgb}, 0.0{n}")));
        let last = picture(&b);
        b.until("the next picture", |b| *picture(b) != *last);
        b.until("no build runs", |b| !b.r.studio().shared().shaders.busy());
        assert_eq!(counts(&b, &mut viewport), start, "edit {n}");
    }
}

#[test]
fn a_shader_no_scene_uses_tells_its_error_too() {
    let mut b = Bench::open("unused", None);
    b.save("shaders/lone.wgsl", SURFACE);
    b.save(
        "materials/lone.material-type.atl",
        &TYPE
            .replace("stone0001", "lone00001")
            .replace("stone::face", "lone"),
    );
    b.listed("shaders/lone.wgsl");
    b.save("shaders/lone.wgsl", &SURFACE.replace("grain(", "gravel("));
    b.until("the error", |b| !b.errors().is_empty());
    assert!(
        b.errors()[0].contains("shaders/lone.wgsl:5"),
        "{:?}",
        b.errors()
    );
}

#[test]
fn a_click_in_files_shows_the_asset_and_a_click_on_an_entity_the_entity() {
    let mut b = Bench::open("panel", gpu());
    let panel = b.r.panel(files::ID).expect("the Files panel");
    let row = b.r.under(panel, &[files::LIST, NOISE]);
    let node = row.expect("the shader's row");
    b.r.click_node(node, &[]);
    assert_eq!(b.asset().map(Asset::path), Some(NOISE));
    b.until("the preview is ready", |b| {
        b.asset().unwrap().state() == State::Built
    });
    let at = |b: &Bench, name: &str| {
        let panel = b.r.panel(inspector::ID).unwrap();
        find(&b.r, panel, name)
    };
    let name = at(&b, asset::NAME).expect("the name");
    assert_eq!(b.r.tree().text(name), Some("noise.wgsl"));
    if b.gpu.is_some() {
        let node = at(&b, asset::PREVIEW).expect("the preview");
        let shown = b.r.studio().asset_picture(node).expect("its picture");
        assert_eq!(shown, picture(&b));
    }
    assert!(at(&b, asset::ERROR).is_none());
    b.save(NOISE, BROKEN);
    b.until("the error", |b| b.asset().unwrap().state() == State::Failed);
    assert!(at(&b, asset::ERROR).is_some());
    // The message takes one line, so nothing of it is over the picture.
    let line = at(&b, "message").and_then(|n| b.r.tree().layout_rect(n));
    assert!(line.unwrap().h < 24.0, "{line:?}");
    let show = at(&b, asset::SHOW).expect("Show in console");
    b.r.click_node(show, &[]);
    b.r.settle();
    let console = b.r.panel(console::ID).unwrap();
    assert!(find(&b.r, console, console::OPEN).is_some(), "its line");
    // The entity already selected before takes the inspector back too.
    b.r.click_row("ent_rock1", &[]);
    assert!(b.asset().is_none());
    assert!(at(&b, inspector::HEAD).is_some());
}

/// The figure of the 300 ms goal, printed: from the save to the new picture, with the frame's
/// longest share of it.
#[test]
#[ignore = "a measurement: cargo test -p atlas-studio the_time_of_an_edit -- --ignored --nocapture"]
fn the_time_of_an_edit() {
    let Some(gpu) = gpu() else { return };
    let mut b = Bench::open("time", Some(gpu));
    b.inspect(FACE);
    let mut times = Vec::new();
    let mut longest = Duration::ZERO;
    for n in 0..20 {
        let last = picture(&b);
        let start = Instant::now();
        b.save(NOISE, &paint(&format!("0.{n:02}, 1.0, 0.0")));
        while *picture(&b) == *last {
            let _ = b.woken.recv_timeout(FRAME);
            let frame = Instant::now();
            b.r.s.frame(&[], FRAME);
            longest = longest.max(frame.elapsed());
            assert!(start.elapsed() < HANG);
        }
        times.push(start.elapsed());
        b.until("no build runs", |b| !b.r.studio().shared().shaders.busy());
    }
    times.sort();
    println!(
        "save to preview: median {:?}, worst {:?}; longest frame {longest:?}",
        times[times.len() / 2],
        times[times.len() - 1]
    );
}
