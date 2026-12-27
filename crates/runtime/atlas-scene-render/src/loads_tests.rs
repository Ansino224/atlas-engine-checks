//! What changes while files load, and what is let go of: a file that changed under a load is read
//! again and the old read never shown, a changed file keeps its last version until the new one is
//! there, loads of a scene left are not done, and a library holds what is drawn and a bounded rest.

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::ThreadId;
use std::time::Duration;

use atlas_math::Mat4;
use atlas_reflect::{Reflect as _, Value};

use crate::background::{Arrived, Kind, Loads, Status};
use crate::items::ModelSource as _;
use crate::loader::ModelLoader;
use crate::loader_tests::{gltf, png, Dir};
use crate::meshes::MeshLibrary;
use crate::staging::{Budget, FrameModels, Given};
use crate::work::Step;

const THING: &str = "models/thing.gltf";
const PAINT: &str = "models/paint.png";
/// How long a test waits for a thread before it calls it hung: a guard, never a speed claim.
const HANG: Duration = Duration::from_mins(5);

struct Bench {
    dir: Dir,
    loader: ModelLoader,
    library: MeshLibrary,
    loads: Loads,
    /// The files read and by which thread, one for each read.
    reads: Receiver<(String, ThreadId)>,
    /// One for each load that ended.
    done: Receiver<()>,
    /// A read waits for one of these while `gated`.
    go: Sender<()>,
}

impl Bench {
    fn new(test: &str, gated: bool) -> Self {
        let dir = Dir::new(test);
        dir.write(THING, &gltf());
        dir.write(PAINT, &png([255, 0, 0, 255]));
        let mut loader = ModelLoader::default();
        loader.set_root(dir.path());
        let (read, reads) = mpsc::channel();
        let (end, done) = mpsc::channel();
        let (go, wait) = mpsc::channel();
        let ends = Mutex::new((read, end, wait));
        let mut loads = Loads::default();
        loads.set_background(true);
        loads.set_hook(Some(Arc::new(move |step: Step<'_>| {
            let (read, end, wait) = &*ends.lock().unwrap();
            match step {
                Step::Read(path) => {
                    let _ = read.send((path.to_owned(), std::thread::current().id()));
                    if gated {
                        let _ = wait.recv();
                    }
                }
                Step::Done => {
                    let _ = end.send(());
                }
                Step::Surface(..) => {}
            }
        })));
        Self {
            dir,
            loader,
            library: MeshLibrary::default(),
            loads,
            reads,
            done,
            go,
        }
    }

    /// Waits for the next load to end.
    #[track_caller]
    fn ended(&self) {
        self.done.recv_timeout(HANG).expect("no load ended");
    }

    /// Waits for the next read.
    #[track_caller]
    fn read(&self) -> (String, ThreadId) {
        self.reads.recv_timeout(HANG).expect("nothing was read")
    }

    fn request(&mut self, path: &str, kind: Kind) -> bool {
        self.loads
            .request(&mut self.loader, &mut self.library, path, kind)
    }

    fn join(&mut self) -> Vec<Arrived> {
        self.loads
            .join(&mut self.loader, &mut self.library, &mut || true)
    }

    fn changed(&mut self, path: &str, used: bool) {
        self.loads
            .changed(&mut self.loader, &mut self.library, path, &|_| used);
    }

    fn name(&self, path: &str) -> Option<String> {
        self.loads.name(path).map(str::to_owned)
    }

    /// The name a loader that reads in place gives the model as it is on disk.
    fn in_place(&self) -> String {
        let mut loader = ModelLoader::default();
        loader.set_root(self.dir.path());
        loader.load(&mut MeshLibrary::default(), THING).unwrap()
    }
}

#[test]
fn a_load_that_ended_can_be_joined_when_the_host_is_told() {
    let mut b = Bench::new("loads-told", false);
    assert!(!b.request(THING, Kind::Model));
    b.ended();
    let arrived = b.join();
    assert_eq!(arrived.len(), 1, "never a wake with nothing to take");
    assert_eq!(
        (arrived[0].path.as_str(), &arrived[0].cause),
        (THING, &None)
    );
    assert_ne!(b.read().1, std::thread::current().id());
    assert!(!b.loads.busy());
    assert!(b.join().is_empty());
}

#[test]
fn a_file_changed_under_its_load_is_read_again() {
    for changed in [THING, PAINT] {
        let mut b = Bench::new("loads-under", false);
        b.request(THING, Kind::Model);
        b.ended();
        b.dir.write(THING, &[&gltf()[..], b"  "].concat());
        b.changed(changed, true);
        assert!(b.join().is_empty(), "what was read before is dropped");
        assert!(b.loads.is_waiting(THING) && b.library.model_names().count() == 0);
        b.ended();
        assert_eq!(b.join().len(), 1);
        assert_eq!(b.name(THING), Some(b.in_place()));
        assert_eq!(b.reads.try_iter().count(), 2);
    }
    // Another file: the read stands.
    let mut b = Bench::new("loads-beside", false);
    b.request(THING, Kind::Model);
    b.ended();
    b.changed("models/other.png", true);
    assert_eq!(b.join().len(), 1);
    assert_eq!(b.reads.try_iter().count(), 1);
}

#[test]
fn a_changed_file_keeps_its_last_version_until_the_next_is_there() {
    let mut b = Bench::new("loads-again", false);
    b.request(THING, Kind::Model);
    b.ended();
    b.join();
    let first = b.name(THING).unwrap();
    b.dir.write(PAINT, &png([0, 255, 0, 255]));
    b.changed(PAINT, true);
    assert_eq!(b.name(THING).as_deref(), Some(first.as_str()));
    assert!(
        b.request(THING, Kind::Model),
        "settled: the last one is drawn"
    );
    b.ended();
    let arrived = b.join();
    assert_eq!(arrived[0].cause.as_deref(), Some(PAINT));
    assert!(arrived[0].error.is_none());
    let second = b.name(THING).unwrap();
    assert_ne!(first, second, "a picture it reads names a new version");
    let mut reloads = ModelLoader::default();
    reloads.set_root(b.dir.path());
    let library = &mut MeshLibrary::default();
    reloads.load(library, THING).unwrap();
    assert_eq!(reloads.reload(library, THING).unwrap(), second, "one rule");
    // One that cannot be read keeps the last one and says why.
    b.dir.write(THING, b"{ not a model");
    b.changed(THING, true);
    b.ended();
    let arrived = b.join();
    assert!(arrived[0].error.is_some() && arrived[0].cause.is_some());
    assert_eq!(b.name(THING), Some(second));
}

#[test]
fn a_model_that_failed_loads_again_when_its_folder_changes() {
    let mut b = Bench::new("loads-mend", false);
    std::fs::remove_file(b.dir.path().join(PAINT)).unwrap();
    b.request(THING, Kind::Model);
    b.ended();
    b.join();
    assert!(matches!(b.loads.status(THING), Status::Failed(Some(_))));
    b.changed("other/paint.png", true);
    assert!(!b.loads.busy());
    b.dir.write(PAINT, &png([0, 0, 255, 255]));
    b.changed(PAINT, true);
    b.ended();
    b.join();
    assert!(matches!(b.loads.status(THING), Status::Ready(_)));
}

#[test]
fn a_changed_file_nothing_uses_is_forgotten_not_read() {
    let mut b = Bench::new("loads-unused", false);
    b.request(THING, Kind::Model);
    b.ended();
    b.join();
    b.changed(THING, false);
    assert!(!b.loads.busy() && b.name(THING).is_none());
    b.loader.forget_replaced(&mut b.library, &|_| false);
    assert_eq!(b.library.model_names().count(), 0);
}

#[test]
fn a_scene_left_does_not_do_what_had_not_started() {
    let mut b = Bench::new("loads-left", true);
    b.dir.write("models/two.gltf", &gltf());
    b.request(THING, Kind::Model);
    b.request("models/two.gltf", Kind::Model);
    b.request(PAINT, Kind::Picture);
    assert_eq!(b.read().0, THING);
    b.loads.cancel(&mut b.loader);
    assert!(!b.loads.busy() && b.loads.is_empty());
    b.go.send(()).unwrap();
    b.go.send(()).unwrap();
    b.request(PAINT, Kind::Picture);
    b.loads.finish(&mut b.loader, &mut b.library);
    let read: Vec<String> = b.reads.try_iter().map(|(path, _)| path).collect();
    assert_eq!(
        read,
        [PAINT],
        "neither the second model nor the picture twice"
    );
    assert_eq!(
        b.library.model_names().count(),
        0,
        "nor what was on its way"
    );
    assert_eq!(b.library.texture_names().count(), 1);
}

#[test]
fn what_nothing_draws_goes_oldest_first_past_the_bytes_that_stay() {
    let mut b = Bench::new("loads-unused-bytes", false);
    let paths: Vec<String> = (0..4_u8).map(|n| format!("models/{n}.png")).collect();
    for (n, path) in (0..4_u8).zip(&paths) {
        b.dir.write(path, &png([n, 0, 0, 255]));
        b.request(path, Kind::Picture);
    }
    b.loads.finish(&mut b.loader, &mut b.library);
    let names: Vec<String> = paths.iter().map(|p| b.name(p).unwrap()).collect();
    let one = b.library.bytes_of(&names[0]);
    assert!(one >= 2 * 2 * 4, "{one}");
    b.loads.set_unused_bytes(one);
    b.loads.keep(&paths[3]);
    let forget = |b: &mut Bench, drawn: &[usize]| {
        let drawn = |name: &str| drawn.iter().any(|d| names[*d] == name);
        b.loads.forget_unused(&mut b.loader, &mut b.library, &drawn)
    };
    assert!(!forget(&mut b, &[0, 1, 2]));
    assert!(!forget(&mut b, &[0, 2]), "one stays loaded");
    assert!(forget(&mut b, &[2]));
    let held = |b: &Bench| names.iter().map(|n| b.library.holds(n)).collect::<Vec<_>>();
    assert_eq!(
        held(&b),
        [true, false, true, true],
        "the one left first went"
    );
    forget(&mut b, &[]);
    assert_eq!(
        held(&b),
        [false, false, true, true],
        "a kept one counts for nothing"
    );
    assert!(
        !b.request(&paths[1], Kind::Picture),
        "read again when asked for"
    );
}

/// A `Mesh` of the model with the picture over it.
fn painted() -> Value {
    let mesh = atlas_scene::Mesh {
        path: THING.to_owned(),
        texture: PAINT.to_owned(),
        ..atlas_scene::Mesh::default()
    };
    mesh.to_value()
}

#[test]
fn an_entity_waits_for_the_last_of_its_files() {
    let mut b = Bench::new("loads-last", false);
    b.request(THING, Kind::Model);
    b.loads.finish(&mut b.loader, &mut b.library);
    let mesh = painted();
    let mut given = Given::default();
    for there in [false, true] {
        let mut models = FrameModels::new(
            &mut b.loads,
            &mut b.loader,
            &mut b.library,
            &mut given,
            Budget::unlimited(),
        );
        assert_eq!(
            models.ready(&mesh),
            there,
            "never drawn without its picture"
        );
        b.loads.finish(&mut b.loader, &mut b.library);
    }
}

#[test]
fn uploads_are_given_within_the_budget_and_the_meshes_last() {
    let mut b = Bench::new("loads-budget", false);
    b.request(THING, Kind::Model);
    b.request(PAINT, Kind::Picture);
    b.loads.finish(&mut b.loader, &mut b.library);
    let mesh = painted();
    let mut given = Given::default();
    let mut frames = Vec::new();
    for _ in 0..9 {
        let budget = Budget::new(1);
        let mut models = FrameModels::new(
            &mut b.loads,
            &mut b.loader,
            &mut b.library,
            &mut given,
            budget,
        );
        let ready = models.ready(&mesh);
        assert_eq!(ready, !models.is_full());
        if ready {
            assert_eq!(models.items("e", &mesh, Mat4::IDENTITY).unwrap().len(), 1);
        }
        frames.push((ready, given.ahead().len()));
        if ready {
            break;
        }
    }
    // One object a frame: the model's picture, its meshes, then the picture over it.
    assert_eq!(frames, [(false, 1), (false, 1), (true, 2)]);
    given.settle();
    assert!(given.ahead().is_empty());
}

#[test]
fn a_cleared_project_gives_none_of_its_files_to_the_next() {
    let mut b = Bench::new("loads-clear", false);
    b.request(THING, Kind::Model);
    b.loads.finish(&mut b.loader, &mut b.library);
    let first = b.name(THING);
    b.loads.clear();
    b.loader.clear();
    b.library.clear();
    assert!(b.loads.is_empty() && b.library.model_names().count() == 0);
    b.dir.write(THING, &[&gltf()[..], b" "].concat());
    assert!(!b.request(THING, Kind::Model), "read, not known");
    b.loads.finish(&mut b.loader, &mut b.library);
    assert_ne!(b.name(THING), first);
}

#[test]
fn the_loads_go_without_waiting_for_the_file_being_read() {
    let mut b = Bench::new("loads-drop", true);
    b.request(THING, Kind::Model);
    assert_eq!(b.read().0, THING, "the worker is in the read");
    let Bench { loads, go, .. } = b;
    let (dropped, gone) = mpsc::channel();
    std::thread::spawn(move || {
        drop(loads);
        let _ = dropped.send(());
    });
    gone.recv_timeout(HANG)
        .expect("the loads went while their file was read");
    let _ = go.send(());
}
