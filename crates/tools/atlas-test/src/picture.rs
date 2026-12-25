//! The pictures of a scenario (design section 9): the classes of tolerance, a picture compared
//! with its reference and a reference recorded.
//!
//! The references of a project are `tests/images/<name>.<adapter>.png`, one per adapter that drew
//! one (`walk.software-dx12.png`): a picture is compared with the reference of its own adapter
//! only. A reference is written by a bless alone, with its reason inside it; the pictures of a
//! failure go to another folder, under names no reference has.

use std::path::{Path, PathBuf};

use atlas_core::{err, AtlasError, Result};
use atlas_image::{compare, diff_image, Image, Metrics};

use crate::errors::{PICTURE_DIFFERS, PICTURE_MISSING, PICTURE_NO_ADAPTER, TEST_IO};

/// The folder of the references, inside the project.
const IMAGES_DIR: &str = "tests/images"; // fixed: where the references of a project are
/// The largest side of a picture of a scenario.
pub(crate) const MAX_SIDE: u32 = atlas_runtime::capture::MAX_SIDE; // fixed: what a run draws
/// The size of a picture that names none: small, so a software adapter draws it fast.
pub(crate) const DEFAULT_SIZE: [u32; 2] = [320, 180]; // fixed: the default of the format
/// The longest name of a picture.
const MAX_NAME: usize = 64; // fixed: a file name on every system

/// How close a picture must be to its reference: a scenario names a class, and what each class
/// accepts is here.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Class {
    /// Bit identical: the interface by the software painter, flat shading.
    Exact,
    /// The interface on any adapter.
    UiExact,
    /// A raster scene without temporal effects.
    #[default]
    Stable3d,
    /// A scene with temporal effects or an upscaler.
    Temporal,
    /// Noisy effects at a fixed seed.
    Stochastic,
}

impl Class {
    /// Every class, the strictest first.
    pub const ALL: [Self; 5] = [
        Self::Exact,
        Self::UiExact,
        Self::Stable3d,
        Self::Temporal,
        Self::Stochastic,
    ]; // fixed: the classes of the format

    /// The word a scenario gives.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Self::Exact => "exact",
            Self::UiExact => "ui_exact",
            Self::Stable3d => "stable_3d",
            Self::Temporal => "temporal",
            Self::Stochastic => "stochastic",
        }
    }

    /// The class a scenario names.
    #[must_use]
    pub fn parse(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.word() == word)
    }

    /// Whether the class accepts a picture that differs from its reference by `metrics`.
    #[must_use]
    pub fn accepts(self, metrics: &Metrics) -> bool {
        let (max_diff, psnr, ssim) = self.limits();
        metrics.max_diff <= max_diff && metrics.psnr >= psnr && metrics.ssim >= ssim - SSIM_NOISE
    }

    /// The largest difference of a channel of a pixel, the smallest PSNR (decibels) and the
    /// smallest structural similarity the class accepts.
    fn limits(self) -> (u8, f64, f64) {
        match self {
            Self::Exact => (0, f64::INFINITY, 1.0),
            Self::UiExact => (16, 45.0, 0.99),
            Self::Stable3d => (96, 40.0, 0.99),
            Self::Temporal => (255, 32.0, 0.95),
            Self::Stochastic => (255, 24.0, 0.85),
        }
    }

    /// The limits as a report gives them.
    fn allowed(self) -> String {
        let (max_diff, psnr, ssim) = self.limits();
        if self == Self::Exact {
            return "no difference".to_owned();
        }
        format!("{max_diff} a channel, PSNR {psnr:.1} dB, SSIM {ssim:.3}")
    }
}

/// The rounding of a similarity of 1.
const SSIM_NOISE: f64 = 1e-12; // fixed: far above the rounding of a mean of ones

/// A picture of the run at a tick, compared with a reference.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Capture {
    /// The name of the picture: lowercase letters, digits, `_` and `-`.
    pub name: String,
    /// The tick it is taken after, which is the tick its step is reached at.
    pub tick: u64,
    /// Its size in pixels.
    pub size: [u32; 2],
    /// How close it must be.
    pub class: Class,
}

impl Capture {
    /// Whether `name` may name a picture: lowercase letters, digits, `_` and `-`.
    pub(crate) fn valid_name(name: &str) -> bool {
        (1..=MAX_NAME).contains(&name.len())
            && name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-'))
    }

    /// The notice of a picture that no adapter could draw.
    #[must_use]
    pub fn not_drawn(&self, error: &AtlasError) -> AtlasError {
        err!(
            PICTURE_NO_ADAPTER,
            name = self.name,
            tick = self.tick,
            reason = error.to_string()
        )
    }

    /// The reference of the picture on the adapter `key`, relative to the project.
    #[must_use]
    pub fn reference(&self, key: &str) -> String {
        format!("{IMAGES_DIR}/{}.{key}.png", self.name)
    }
}

/// The error of a file of the test.
fn io(action: &str, path: &Path, e: &std::io::Error) -> AtlasError {
    err!(TEST_IO, action = action, path = path.display(), reason = e)
}

/// Writes `png` to `path`, making its folder.
fn write(path: &Path, png: &[u8]) -> Result<()> {
    let folder = path.parent().map_or(Ok(()), std::fs::create_dir_all);
    folder
        .and_then(|()| std::fs::write(path, png))
        .map_err(|e| io("write", path, &e))
}

/// The reference at `path`, when there is one.
fn recorded(path: &Path) -> Result<Option<Image>> {
    match std::fs::read(path) {
        Ok(bytes) => Image::from_png(&bytes).map(Some),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(io("read", path, &e)),
    }
}

/// Compares the picture `image` of `capture`, drawn on the adapter `key`, with its reference in
/// the project `dir`. A picture that is not accepted is written to the folder `images`
/// (`<name>.<key>.actual.png`, and `.diff.png` when the sizes agree); the reference is never
/// written.
///
/// # Errors
/// `ATL-TEST-0009` when the class does not accept the picture (or the sizes differ),
/// `ATL-TEST-0010` (a warning) when there is no reference, `ATL-TEST-0007` and the image errors
/// of a file that cannot be read or written.
pub fn check_picture(
    dir: &Path,
    capture: &Capture,
    key: &str,
    image: &Image,
    images: &Path,
) -> Result<()> {
    let reference = capture.reference(key);
    let file =
        |what: &str| -> PathBuf { images.join(format!("{}.{key}.{what}.png", capture.name)) };
    let actual = file("actual");
    // Inside the project the report names the file as the reference is named.
    let shown = actual.strip_prefix(dir).map_or_else(
        |_| actual.display().to_string(),
        |p| p.to_string_lossy().replace('\\', "/"),
    );
    let Some(recorded) = recorded(&dir.join(&reference))? else {
        write(&actual, &image.to_png()?)?;
        return Err(err!(
            PICTURE_MISSING,
            name = capture.name,
            tick = capture.tick,
            reference = reference,
            actual = shown
        ));
    };
    let size = |i: &Image| format!("{}x{}", i.width(), i.height());
    let measured = if size(&recorded) == size(image) {
        let metrics = compare(&recorded, image)?;
        if capture.class.accepts(&metrics) {
            return Ok(());
        }
        write(&file("diff"), &diff_image(&recorded, image)?.to_png()?)?;
        format!(
            "{} a channel, PSNR {:.1} dB, SSIM {:.3} ({} pixels differ)",
            metrics.max_diff, metrics.psnr, metrics.ssim, metrics.differing_pixels
        )
    } else {
        format!("{} against {}", size(image), size(&recorded))
    };
    write(&actual, &image.to_png()?)?;
    Err(err!(
        PICTURE_DIFFERS,
        name = capture.name,
        tick = capture.tick,
        reference = reference,
        class = capture.class.word(),
        allowed = capture.class.allowed(),
        measured = measured,
        actual = shown
    ))
}

/// Records the picture `image` of `capture` as its reference on the adapter `key`, with `comment`
/// inside it; a reference of the same pixels is left as it is. Returns the line of the log.
pub(crate) fn bless_picture(
    dir: &Path,
    capture: &Capture,
    key: &str,
    image: &Image,
    comment: &str,
) -> Result<String> {
    let reference = capture.reference(key);
    let path = dir.join(&reference);
    // A reference that does not read is replaced: that is what the bless is for.
    if recorded(&path).ok().flatten().as_ref() == Some(image) {
        return Ok(format!("the picture {reference} has not changed"));
    }
    write(&path, &image.to_png_with_comment(comment)?)?;
    Ok(format!("recorded the picture {reference}"))
}
