//! Reference images: a directory of known-good pictures that new renders are compared with.
//!
//! The rules that keep such tests honest:
//! - A missing reference is a failure with instructions, not a silent pass.
//! - A reference is written or replaced **only on request** (`ATLAS_UPDATE_REFERENCES=1`), so a
//!   regression cannot be "fixed" by simply running the tests again.
//! - A failure leaves the new image and a picture of the difference on disk, because a number
//!   alone does not say whether the change is a bug or an improvement.
//! - The tolerance is part of the test, written next to it ([`Tolerance`]), not a global.

use std::path::{Path, PathBuf};

use atlas_core::{err, Result};

use crate::errors::{REFERENCE_MISMATCH, REFERENCE_MISSING};
use crate::{compare, diff_image, Image, Metrics};

/// How close a new image must be to its reference.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tolerance {
    /// Smallest acceptable PSNR in decibels (infinite means pixel-exact colour).
    pub min_psnr: f64,
    /// Smallest acceptable SSIM.
    pub min_ssim: f64,
}

impl Tolerance {
    /// Identical colour, for output that must not change at all (same machine, same driver).
    pub const EXACT: Self = Self {
        min_psnr: f64::INFINITY,
        min_ssim: 1.0,
    };

    /// For images that may differ slightly between graphics drivers (rounding at edges): 40 dB
    /// is usually invisible and 0.99 keeps the structure intact.
    pub const ACROSS_DRIVERS: Self = Self {
        min_psnr: 40.0,
        min_ssim: 0.99,
    };

    fn accepts(self, metrics: &Metrics) -> bool {
        metrics.psnr >= self.min_psnr && metrics.ssim >= self.min_ssim - 1e-12
    }
}

/// What checking an image against its reference did.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Outcome {
    /// The image matched within the tolerance.
    Matched(Metrics),
    /// The reference did not exist and was created (update mode).
    Created,
    /// The image did not match and the reference was replaced (update mode).
    Updated(Metrics),
}

/// A directory of reference images.
#[derive(Clone, Debug)]
pub struct ReferenceSet {
    directory: PathBuf,
    failures: PathBuf,
    update: bool,
}

impl ReferenceSet {
    /// References in `directory`; failures are written to `<temp dir>/atlas-image-failures`.
    /// Update mode is off.
    #[must_use]
    pub fn new(directory: impl Into<PathBuf>) -> Self {
        Self {
            directory: directory.into(),
            failures: std::env::temp_dir().join("atlas-image-failures"),
            update: false,
        }
    }

    /// Like [`ReferenceSet::new`], with update mode on when the environment variable
    /// `ATLAS_UPDATE_REFERENCES` is set to anything but `0` or the empty string.
    #[must_use]
    pub fn from_env(directory: impl Into<PathBuf>) -> Self {
        let update = std::env::var("ATLAS_UPDATE_REFERENCES")
            .is_ok_and(|value| !value.is_empty() && value != "0");
        Self::new(directory).with_update(update)
    }

    /// Turns update mode on or off.
    #[must_use]
    pub fn with_update(mut self, update: bool) -> Self {
        self.update = update;
        self
    }

    /// Sets where the new image and the difference picture of a failure are written.
    #[must_use]
    pub fn with_failure_directory(mut self, directory: impl Into<PathBuf>) -> Self {
        self.failures = directory.into();
        self
    }

    fn path(&self, name: &str) -> PathBuf {
        self.directory.join(format!("{name}.png"))
    }

    fn write(path: &Path, image: &Image) -> Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, image.to_png()?)?;
        Ok(())
    }

    /// Compares `actual` with the reference called `name`.
    ///
    /// # Errors
    /// `ATL-IMAGE-0004` if there is no reference (and update mode is off), `ATL-IMAGE-0005` if the
    /// image is outside the tolerance (the new image and the difference are written to the
    /// failure directory first), `ATL-IMAGE-0003` if the sizes differ, `ATL-IMAGE-0002` if the
    /// reference file cannot be read, and I/O errors.
    pub fn check(&self, name: &str, actual: &Image, tolerance: Tolerance) -> Result<Outcome> {
        let path = self.path(name);
        if !path.exists() {
            if self.update {
                Self::write(&path, actual)?;
                return Ok(Outcome::Created);
            }
            return Err(err!(
                REFERENCE_MISSING,
                name = name,
                directory = self.directory.display().to_string()
            ));
        }
        let reference = Image::from_png(&std::fs::read(&path)?)?;
        let metrics = match compare(&reference, actual) {
            Ok(metrics) => metrics,
            Err(error) if self.update => {
                // The size changed: in update mode the reference simply follows.
                let _ = error;
                Self::write(&path, actual)?;
                return Ok(Outcome::Updated(Metrics {
                    max_diff: u8::MAX,
                    differing_pixels: actual.width() as usize * actual.height() as usize,
                    mse: f64::INFINITY,
                    psnr: 0.0,
                    ssim: 0.0,
                }));
            }
            Err(error) => return Err(error),
        };
        if tolerance.accepts(&metrics) {
            return Ok(Outcome::Matched(metrics));
        }
        if self.update {
            Self::write(&path, actual)?;
            return Ok(Outcome::Updated(metrics));
        }
        let actual_path = self.failures.join(format!("{name}.actual.png"));
        let diff_path = self.failures.join(format!("{name}.diff.png"));
        Self::write(&actual_path, actual)?;
        Self::write(&diff_path, &diff_image(&reference, actual)?)?;
        Err(err!(
            REFERENCE_MISMATCH,
            name = name,
            psnr = format!("{:.2}", metrics.psnr),
            min_psnr = format!("{:.2}", tolerance.min_psnr),
            ssim = format!("{:.4}", metrics.ssim),
            min_ssim = format!("{:.4}", tolerance.min_ssim),
            actual = actual_path.display().to_string(),
            diff = diff_path.display().to_string()
        ))
    }
}

#[cfg(test)]
#[path = "reference_tests.rs"]
mod tests;
