//! `atlas check` imports the textures of the project.

use crate::execute;
use crate::testutil::{doc, Scratch};

fn args(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

fn write_bytes(dir: &Scratch, relative: &str, bytes: &[u8]) {
    let full = dir.path().join(relative);
    std::fs::create_dir_all(full.parent().unwrap()).unwrap();
    std::fs::write(full, bytes).unwrap();
}

fn png() -> Vec<u8> {
    atlas_image::encode_png(2, 2, &[7; 16]).unwrap()
}

#[test]
fn check_reports_bad_png_with_code() {
    let dir = Scratch::new();
    dir.write("a.atl", &doc("x: 1"));
    write_bytes(&dir, "tex/good.png", &png());
    write_bytes(&dir, "tex/bad.png", &png()[..20]);
    write_bytes(&dir, "tex/fake.png", b"GIF89a");
    let outcome = execute(&args(&["check"]), dir.path());
    assert_eq!(outcome.code, 1, "{outcome:?}");
    let all = outcome.stdout.join("\n");
    assert!(all.contains("tex/bad.png"), "{all}");
    assert!(all.contains("ATL-IMPORT-0002"), "{all}");
    assert!(all.contains("tex/fake.png"), "{all}");
    assert!(all.contains("ATL-IMPORT-0001"), "{all}");
    assert!(!all.contains("tex/good.png"), "{all}");
}

#[test]
fn check_passes_with_good_pngs_and_writes_nothing() {
    let dir = Scratch::new();
    dir.write("a.atl", &doc("x: 1"));
    write_bytes(&dir, "tex/good.png", &png());
    let before = dir.snapshot();
    let outcome = execute(&args(&["check"]), dir.path());
    assert_eq!(outcome.code, 0, "{outcome:?}");
    assert_eq!(dir.snapshot(), before);
}

#[test]
fn check_reports_a_bad_gltf_with_its_code_and_fix() {
    let dir = Scratch::new();
    dir.write("a.atl", &doc("x: 1"));
    let good = r#"{"asset":{"version":"2.0"},"buffers":[]}"#;
    let required =
        r#"{"asset":{"version":"2.0"},"extensionsRequired":["EXT_meshopt_compression"]}"#;
    write_bytes(&dir, "models/good.gltf", good.as_bytes());
    write_bytes(&dir, "models/cut.gltf", &good.as_bytes()[..12]);
    write_bytes(&dir, "models/packed.gltf", required.as_bytes());
    write_bytes(&dir, "models/fake.glb", b"glTF");
    let outcome = execute(&args(&["check"]), dir.path());
    assert_eq!(outcome.code, 1, "{outcome:?}");
    let all = outcome.stdout.join("\n");
    assert!(
        all.contains("models/cut.gltf") && all.contains("ATL-IMPORT-0007"),
        "{all}"
    );
    assert!(
        all.contains("models/packed.gltf") && all.contains("ATL-IMPORT-0012"),
        "{all}"
    );
    assert!(
        all.contains("`EXT_meshopt_compression`"),
        "the message names it: {all}"
    );
    let info = atlas_import::errors::REGISTRY
        .iter()
        .find(|info| info.code.to_string() == "ATL-IMPORT-0012")
        .unwrap();
    assert!(
        info.hint.contains("without mesh compression"),
        "the fix is in the registry"
    );
    assert!(all.contains("models/fake.glb"), "{all}");
    assert!(!all.contains("models/good.gltf"), "{all}");
}
