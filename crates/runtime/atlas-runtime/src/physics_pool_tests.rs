//! The physics world of a run steps in a pool of its own, sized by the run's threads
//! (`boot.threads`), never in rayon's global pool, so several runs stepped at once never hang (PH-9b,
//! L-physics-33) and give the hash of one run stepped alone.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use crate::project::{run_project, ProjectRun};

/// Guards against a hang only (the work takes seconds), long enough for a loaded machine.
const HANG: Duration = Duration::from_mins(5); // fixed: hang guard of the worker brief, at least 5 minutes

/// Ticks each run steps.
const TICKS: u64 = 30; // fixed: enough steps for the boxes to fall onto each other

/// A temporary project folder, removed on drop.
struct Folder(PathBuf);

impl Folder {
    fn new(scene: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "atlas-runtime-physics-pool-{}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("scenes")).unwrap();
        std::fs::write(
            dir.join("project.atl"),
            "//! atlas project 1\n{ name: \"level\", engine_api: \"0.1..0.2\", trust: \"full\", \
             entry_scene: \"scenes/main.atl\", settings: \"settings.atl\" }\n",
        )
        .unwrap();
        std::fs::write(dir.join("settings.atl"), "//! atlas settings 1\n{}\n").unwrap();
        std::fs::write(dir.join("scenes/main.atl"), scene).unwrap();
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

/// A box body entity at `(x, y, z)` with half extents `half`.
fn body(id: &str, kind: &str, at: [f64; 3], half: [f64; 3]) -> String {
    format!(
        "    {{ id: \"{id}\", transform: {{ position: [{:?}, {:?}, {:?}], rotation: [0.0, 0.0, 0.0, \
         1.0] }}, RigidBody: {{ kind: \"{kind}\", ccd: false }}, Collider: {{ shape: \"box\", \
         half_extents: {{ x: {:?}, y: {:?}, z: {:?} }}, radius: 0.0, half_height: 0.0, boxes: [], \
         friction: 0.5, restitution: 0.0, density: 1000.0 }} }},\n",
        at[0], at[1], at[2], half[0], half[1], half[2]
    )
}

/// A floor and 100 boxes in two shifted layers (enough pairs for Rapier's parallel paths).
fn scene() -> String {
    let mut out = body("ent_floor", "static", [0.0, -0.5, 0.0], [30.0, 0.5, 30.0]);
    for i in 0..100_u32 {
        let (x, z, layer) = (
            f64::from(i % 10),
            f64::from((i / 10) % 5),
            f64::from(i / 50),
        );
        let at = [x * 1.01 + layer * 0.3, 0.505 + layer * 1.01, z * 1.01];
        out.push_str(&body(&format!("ent_block{i:03}"), "dynamic", at, [0.5; 3]));
    }
    format!("//! atlas scene 1\n{{\n  entities: [\n{out}  ],\n}}\n")
}

fn run(dir: &Path, threads: usize) -> ProjectRun {
    run_project(dir, |p| {
        p.threads(threads);
    })
    .unwrap()
}

/// Runs a project of `threads` on each of eight threads at once (a run is not `Send`, so each
/// is made and stepped on its own thread; before PH-9b they all stepped in rayon's global pool),
/// and returns each run's pool size and physics hash, or fails after [`HANG`].
fn eight_runs_at_once(dir: &Path, threads: usize) -> Vec<(Option<usize>, Option<u64>)> {
    let (tx, rx) = mpsc::channel();
    for _ in 0..8 {
        let (tx, dir) = (tx.clone(), dir.to_path_buf());
        std::thread::spawn(move || {
            let mut one = run(&dir, threads);
            for _ in 0..TICKS {
                one.step().unwrap();
            }
            let _ = tx.send((one.physics_threads(), one.physics_hash()));
        });
    }
    (0..8)
        .map(|_| {
            rx.recv_timeout(HANG)
                .expect("the runs did not end: a hang (L-physics-33)")
        })
        .collect()
}

#[test]
fn the_runtime_steps_physics_in_its_own_pool() {
    let folder = Folder::new(&scene());
    let mut alone = run(folder.path(), 1);
    for _ in 0..TICKS {
        alone.step().unwrap();
    }
    let reference = alone.physics_hash().unwrap();
    for threads in [1, 2, 4, 8] {
        let own = if atlas_physics::rapier::PARALLEL {
            threads
        } else {
            1
        };
        let results = eight_runs_at_once(folder.path(), threads);
        assert!(
            results.iter().all(|r| *r == (Some(own), Some(reference))),
            "{threads} threads: {results:?}"
        );
    }
}
