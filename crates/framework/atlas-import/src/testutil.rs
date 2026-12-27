//! Test utilities.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

static COUNTER: AtomicU32 = AtomicU32::new(0);

/// A temporary project folder that is deleted when dropped.
pub(crate) struct Scratch(PathBuf);

impl Scratch {
    pub(crate) fn new() -> Self {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("atlas-import-test-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }

    /// Writes a file below the folder, creating its folders.
    pub(crate) fn write(&self, relative: &str, bytes: &[u8]) {
        let full = self.0.join(relative);
        fs::create_dir_all(full.parent().unwrap()).unwrap();
        fs::write(full, bytes).unwrap();
    }

    pub(crate) fn read(&self, relative: &str) -> Vec<u8> {
        fs::read(self.0.join(relative)).unwrap()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// RGBA pixels that differ from pixel to pixel.
pub(crate) fn pixels(width: u32, height: u32) -> Vec<u8> {
    (0..width * height * 4)
        .map(|i| u8::try_from(i * 7 % 251).unwrap())
        .collect()
}

/// A valid PNG of the given size with `pixels(width, height)`.
pub(crate) fn png(width: u32, height: u32) -> Vec<u8> {
    atlas_image::encode_png(width, height, &pixels(width, height)).unwrap()
}
