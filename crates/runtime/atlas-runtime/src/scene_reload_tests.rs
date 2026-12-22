//! Live reload of a model in a run that loads in the background (L-studio-123): the file that
//! changed is read again on the worker, the entity keeps the version it draws until the new one
//! is there and then gets it in one pass, and the version it replaced leaves the run.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::{self, ThreadId};
use std::time::Duration;

use atlas_scene_render::{Hook, Shape, Step};

use crate::project::run_project;
use crate::scene_load_tests::{make, models, settle, shapes, write_model, Folder};

/// Waiting for something that must happen (a read to start): only a guard against a hang.
const HANG: Duration = Duration::from_mins(5);
const BODY: &str = "assets/body.gltf";

#[test]
fn a_changed_model_is_read_again_on_the_worker_while_the_old_one_is_drawn() {
    let folder = Folder::new();
    write_model(folder.path(), "body", 16, 8, false);
    // Once closed, a read of the model tells its thread and waits for the gate.
    let closed = Arc::new(AtomicBool::new(false));
    let (tell, told) = mpsc::channel::<ThreadId>();
    let (go, gate) = mpsc::channel::<()>();
    let (tell, gate) = (Mutex::new(tell), Mutex::new(gate));
    let shut = Arc::clone(&closed);
    let hook: Hook = Arc::new(move |step| {
        if let Step::Read(path) = step {
            if path == BODY && shut.load(Ordering::SeqCst) {
                let _ = tell.lock().unwrap().send(thread::current().id());
                let _ = gate.lock().unwrap().recv_timeout(HANG);
            }
        }
    });
    let mut run = run_project(folder.path(), move |p| {
        p.load_in_background().set_load_hook(hook.clone());
    })
    .unwrap();
    let entity = make(&mut run, BODY);
    run.step().unwrap();
    settle(&mut run);
    let first = shapes(&run, entity);
    assert_eq!(models(&first), 2, "drawn");
    let Some(Shape::Model { model: old, .. }) = first.first().cloned() else {
        panic!("{first:?}");
    };

    closed.store(true, Ordering::SeqCst);
    write_model(folder.path(), "body", 16, 20, false);
    let world = &mut run.host.sim_mut().world;
    run.meshes.reload(BODY, world).unwrap();
    assert_ne!(run.loading().0, 0, "the model is read again on the worker");
    let reader = told.recv_timeout(HANG).expect("the read started");
    assert_ne!(reader, thread::current().id());
    run.step().unwrap();
    assert_eq!(
        shapes(&run, entity),
        first,
        "the old version while the new one loads"
    );

    go.send(()).unwrap();
    settle(&mut run);
    let now = shapes(&run, entity);
    assert_eq!(models(&now), 2, "{now:?}");
    assert_ne!(now, first, "the new version");
    assert!(
        !run.meshes.model_names().contains(&old),
        "the replaced version left the run: {:?}",
        run.meshes.model_names()
    );
}

#[test]
fn a_changed_model_that_fails_on_the_worker_keeps_the_old_one_with_a_warning() {
    let folder = Folder::new();
    write_model(folder.path(), "body", 16, 8, false);
    let mut run = run_project(folder.path(), |_| {})
        .unwrap()
        .loading_in_background();
    let entity = make(&mut run, BODY);
    run.step().unwrap();
    settle(&mut run);
    let first = shapes(&run, entity);
    assert_eq!(models(&first), 2, "drawn");
    let _ = run.diagnostic_lines().unwrap();

    std::fs::write(folder.path().join(BODY), "not a model").unwrap();
    let world = &mut run.host.sim_mut().world;
    run.meshes.reload(BODY, world).unwrap();
    settle(&mut run);
    assert_eq!(shapes(&run, entity), first, "the old version stays");
    let lines = run.diagnostic_lines().unwrap();
    assert!(
        lines
            .iter()
            .any(|l| l.contains("warning") && l.contains("ATL-")),
        "{lines:?}"
    );
}
