//! Golden images: the encoded picture is compared byte for byte with a committed PNG in
//! `tests/golden`. A golden is never rewritten silently: set `ATLAS_UI_UPDATE_GOLDEN=1` to write
//! the files, and review the change. A mismatch writes the actual picture into a folder of its
//! own and says where, with the count of pixels that differ.

#![expect(
    clippy::panic,
    clippy::unwrap_used,
    reason = "a golden check fails the test that calls it"
)]

use std::path::PathBuf;

use atlas_ui::paint::png::encode_rgba;
use atlas_ui::paint::Surface;

const UPDATE_VAR: &str = "ATLAS_UI_UPDATE_GOLDEN";

fn path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("golden")
        .join(format!("{name}.png"))
}

/// Checks `surface` against `tests/golden/<name>.png`.
#[track_caller]
pub fn check(name: &str, surface: &Surface) {
    let actual = encode_rgba(surface.width, surface.height, &surface.data);
    let path = path(name);
    if std::env::var_os(UPDATE_VAR).is_some() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &actual).unwrap();
        return;
    }
    let expected = std::fs::read(&path).unwrap_or_else(|_| {
        panic!(
            "missing golden {}: set {UPDATE_VAR}=1 to create it",
            path.display()
        )
    });
    if expected == actual {
        return;
    }
    let dir = std::env::temp_dir().join(format!("atlas-ui-runtime-golden-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join(format!("{name}.actual.png"));
    std::fs::write(&out, &actual).unwrap();
    let old = atlas_image::Image::from_png(&expected).unwrap();
    let differing = if (old.width(), old.height()) == (surface.width, surface.height) {
        old.rgba()
            .chunks(4)
            .zip(surface.data.chunks(4))
            .filter(|(a, b)| a != b)
            .count()
    } else {
        usize::MAX
    };
    panic!(
        "golden {name} differs ({differing} pixels); actual picture: {}",
        out.display()
    );
}
