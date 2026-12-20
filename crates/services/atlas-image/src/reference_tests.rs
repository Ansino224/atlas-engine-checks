//! Tests of `reference`.

use std::path::PathBuf;

use super::{Outcome, ReferenceSet, Tolerance};
use crate::Image;

/// A fresh directory for one test, removed when the test ends.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("atlas-image-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        Self(path)
    }

    fn set(&self) -> ReferenceSet {
        ReferenceSet::new(self.0.join("reference")).with_failure_directory(self.0.join("failures"))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn flat(value: u8) -> Image {
    let mut rgba = Vec::new();
    for _ in 0..16 * 16 {
        rgba.extend_from_slice(&[value, value, value, 255]);
    }
    Image::new(16, 16, rgba).unwrap()
}

fn textured(shift: u8) -> Image {
    let mut rgba = Vec::new();
    for y in 0..16_u32 {
        for x in 0..16_u32 {
            let v = ((x * 16 + y * 3) % 256) as u8;
            let v = v.saturating_add(shift);
            rgba.extend_from_slice(&[v, v / 2, 255 - v, 255]);
        }
    }
    Image::new(16, 16, rgba).unwrap()
}

#[test]
fn a_missing_reference_is_a_failure_with_instructions_unless_update_is_on() {
    let scratch = Scratch::new("missing");
    let error = scratch
        .set()
        .check("shot", &flat(10), Tolerance::EXACT)
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("IMAGE-0004") && error.contains("shot"),
        "{error}"
    );
    let created = scratch
        .set()
        .with_update(true)
        .check("shot", &flat(10), Tolerance::EXACT)
        .unwrap();
    assert_eq!(created, Outcome::Created);
    assert!(matches!(
        scratch
            .set()
            .check("shot", &flat(10), Tolerance::EXACT)
            .unwrap(),
        Outcome::Matched(_)
    ));
}

#[test]
fn a_new_image_inside_the_tolerance_matches_and_outside_it_fails_with_files() {
    let scratch = Scratch::new("tolerance");
    let reference = textured(0);
    scratch
        .set()
        .with_update(true)
        .check("t", &reference, Tolerance::EXACT)
        .unwrap();
    let slightly = textured(1);
    assert!(scratch
        .set()
        .check("t", &slightly, Tolerance::ACROSS_DRIVERS)
        .is_ok());
    let error = scratch
        .set()
        .check("t", &slightly, Tolerance::EXACT)
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("IMAGE-0005")
            && error.contains("t.actual.png")
            && error.contains("t.diff.png"),
        "{error}"
    );
    assert!(scratch.0.join("failures").join("t.actual.png").exists());
    let diff =
        Image::from_png(&std::fs::read(scratch.0.join("failures").join("t.diff.png")).unwrap())
            .unwrap();
    assert_eq!((diff.width(), diff.height()), (16, 16));
    let kept = Image::from_png(&std::fs::read(scratch.0.join("reference").join("t.png")).unwrap())
        .unwrap();
    assert_eq!(
        kept, reference,
        "a failed check never touches the reference"
    );
}

#[test]
fn each_limit_of_a_tolerance_is_enforced_on_its_own() {
    let scratch = Scratch::new("limits");
    scratch
        .set()
        .with_update(true)
        .check("l", &textured(0), Tolerance::EXACT)
        .unwrap();
    let slightly = textured(1);
    let check = |tolerance| scratch.set().check("l", &slightly, tolerance);
    assert!(check(Tolerance {
        min_psnr: 0.0,
        min_ssim: 0.0
    })
    .is_ok());
    assert!(
        check(Tolerance {
            min_psnr: 1000.0,
            min_ssim: 0.0
        })
        .is_err(),
        "the PSNR limit alone must reject it"
    );
    assert!(
        check(Tolerance {
            min_psnr: 0.0,
            min_ssim: 1.0
        })
        .is_err(),
        "the SSIM limit alone must reject it"
    );
}

#[test]
fn update_mode_replaces_a_reference_that_no_longer_matches() {
    let scratch = Scratch::new("update");
    scratch
        .set()
        .with_update(true)
        .check("u", &flat(0), Tolerance::EXACT)
        .unwrap();
    let outcome = scratch
        .set()
        .with_update(true)
        .check("u", &flat(200), Tolerance::EXACT)
        .unwrap();
    assert!(matches!(outcome, Outcome::Updated(_)));
    assert!(matches!(
        scratch
            .set()
            .check("u", &flat(200), Tolerance::EXACT)
            .unwrap(),
        Outcome::Matched(_)
    ));
}

#[test]
fn a_change_of_size_is_an_error_and_follows_in_update_mode() {
    let scratch = Scratch::new("size");
    scratch
        .set()
        .with_update(true)
        .check("s", &flat(1), Tolerance::EXACT)
        .unwrap();
    let bigger = Image::new(32, 32, vec![9; 32 * 32 * 4]).unwrap();
    let error = scratch
        .set()
        .check("s", &bigger, Tolerance::EXACT)
        .unwrap_err()
        .to_string();
    assert!(error.contains("IMAGE-0003"), "{error}");
    assert!(matches!(
        scratch
            .set()
            .with_update(true)
            .check("s", &bigger, Tolerance::EXACT)
            .unwrap(),
        Outcome::Updated(_)
    ));
    assert!(matches!(
        scratch.set().check("s", &bigger, Tolerance::EXACT).unwrap(),
        Outcome::Matched(_)
    ));
}

#[test]
fn the_exact_tolerance_accepts_only_identical_colour() {
    let scratch = Scratch::new("exact");
    scratch
        .set()
        .with_update(true)
        .check("e", &flat(77), Tolerance::EXACT)
        .unwrap();
    assert!(scratch
        .set()
        .check("e", &flat(77), Tolerance::EXACT)
        .is_ok());
    assert!(scratch
        .set()
        .check("e", &flat(78), Tolerance::EXACT)
        .is_err());
}

#[test]
fn an_unreadable_reference_file_is_a_coded_error() {
    let scratch = Scratch::new("broken");
    let set = scratch.set();
    std::fs::create_dir_all(scratch.0.join("reference")).unwrap();
    std::fs::write(scratch.0.join("reference").join("x.png"), b"not a png").unwrap();
    let error = set
        .check("x", &flat(1), Tolerance::EXACT)
        .unwrap_err()
        .to_string();
    assert!(error.contains("IMAGE-0002"), "{error}");
}
