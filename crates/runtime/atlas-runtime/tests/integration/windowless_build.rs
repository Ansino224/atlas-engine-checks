//! The default build of the runtime must not pull in the windowing library (ADR 0019).

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::process::Command;

fn tree(extra: &[&str]) -> String {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
    let output = Command::new(cargo)
        .args([
            "tree",
            "-p",
            "atlas-runtime",
            "-e",
            "normal",
            "--prefix",
            "none",
        ])
        .args(extra)
        .arg("--offline")
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn windowless_build_does_not_compile_winit() {
    let default = tree(&[]);
    assert!(!default.contains("winit"), "default tree:\n{default}");
    assert!(
        default.contains("atlas-platform"),
        "the loop needs the headless core"
    );
    let window = tree(&["--features", "window"]);
    assert!(window.contains("winit"), "the window feature brings it");
}

#[test]
fn the_runtime_without_default_features_does_not_pull_ecs_or_scene() {
    let bare = tree(&["--no-default-features"]);
    assert!(!bare.contains("atlas-ecs"), "bare tree:\n{bare}");
    assert!(!bare.contains("atlas-scene"), "bare tree:\n{bare}");
    assert!(
        bare.contains("atlas-platform"),
        "the generic loop needs the headless core"
    );
}

#[test]
fn the_default_features_include_the_extraction() {
    let default = tree(&[]);
    assert!(default.contains("atlas-ecs"), "default tree:\n{default}");
    assert!(default.contains("atlas-scene"), "default tree:\n{default}");
}

/// The features the native template selects, and a project run without sound (T-49): the sound
/// importer, with its Vorbis decoder, comes with the feature `audio` only.
#[test]
fn a_run_without_audio_links_no_sound_importer() {
    let importer = |features: &str| {
        let lines = tree(&[
            "--no-default-features",
            "--features",
            features,
            "-f",
            "{p} {f}",
        ]);
        let found = lines.lines().find(|l| l.starts_with("atlas-import "));
        found.unwrap_or_default().to_owned()
    };
    let silent = importer("project,window");
    assert!(!silent.is_empty(), "a folder run imports its models");
    assert!(!silent.contains("audio"), "{silent}");
    assert!(importer("project,window,audio").contains("audio"));
    let all = tree(&["--no-default-features", "--features", "project,window,anim"]);
    assert!(!all.contains("atlas-audio"), "{all}");
}
