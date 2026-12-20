//! Test helpers.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

static COUNTER: AtomicU32 = AtomicU32::new(0);

/// A temporary folder that is deleted when dropped.
pub(crate) struct Scratch(PathBuf);

impl Scratch {
    pub(crate) fn new() -> Self {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("atlas-project-test-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }

    /// A folder holding a default manifest named `name`.
    pub(crate) fn project(name: &str) -> Self {
        let scratch = Self::new();
        let text = crate::Manifest::new(name).unwrap().to_text().unwrap();
        std::fs::write(scratch.0.join(crate::MANIFEST_FILE), text).unwrap();
        scratch
    }

    pub(crate) fn manifest_bytes(&self) -> Vec<u8> {
        std::fs::read(self.0.join(crate::MANIFEST_FILE)).unwrap()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
