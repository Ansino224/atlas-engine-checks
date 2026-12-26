//! What the integration tests share: a temporary folder and a small game (one component that
//! walks on the action `move`).

#![allow(dead_code, reason = "each test file uses part of what is shared")]
#![allow(clippy::unwrap_used, reason = "a test helper unwraps its own setup")]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use atlas_runtime::project::{reflect, LocalTransform, Project, System, TickInput};

static COUNTER: AtomicU32 = AtomicU32::new(0);

/// A temporary folder of one test, deleted when dropped.
pub struct Scratch(PathBuf);

impl Scratch {
    pub fn new(tag: &str) -> Self {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("atlas-test-{tag}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    pub fn write(&self, relative: &str, text: &str) {
        let full = self.0.join(relative);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(full, text).unwrap();
    }

    pub fn read(&self, relative: &str) -> String {
        std::fs::read_to_string(self.0.join(relative)).unwrap()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Walks its entity along x at `speed` metres per second times the x of the action `move`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Walker {
    /// Metres per second.
    pub speed: f64,
}
reflect!(Walker { speed: f64 });

/// The game's components and system.
pub fn setup(project: &mut Project) {
    project.register::<Walker>();
    project.add(System::new("walk", |ctx| {
        let dt = ctx.dt;
        let x = ctx
            .resources
            .get::<TickInput>()
            .map_or(0.0, |input| input.vector("move")[0]);
        ctx.world
            .for_each::<(&Walker, &mut LocalTransform)>(|_, (walker, local)| {
                local.0.translation.x += walker.speed * x * dt;
            })
    }));
}

/// The scene: one walker at the origin with `speed`.
pub fn scene(speed: f64) -> String {
    format!(
        "//! atlas scene 1\n{{\n  entities: [\n    {{ id: \"ent_walker1\", transform: {{ position: [0.0, 0.0, 0.0] }}, Walker: {{ speed: {speed:?} }} }},\n  ],\n}}\n"
    )
}
