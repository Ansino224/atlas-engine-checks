//! The program as it is run without anybody at the screen: `--frames` steps and draws in a window
//! that is never shown, and `--capture` writes a picture without a window. No window is ever seen:
//! `--frames` alone hides it, and the variable of the test tools hides it again.
#![allow(clippy::expect_used, reason = "a failing step of a test should panic")]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use atlas_platform::HEADLESS_WINDOWS_VAR;
use atlas_rhi::Gpu;

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_example-physics-pile"))
        .args(args)
        .env(HEADLESS_WINDOWS_VAR, "1")
        .output()
        .expect("the example starts")
}

/// Whether this machine can draw; without an adapter there is nothing to look at.
fn draws() -> bool {
    let gpu = Gpu::headless();
    if let Err(error) = &gpu {
        eprintln!("skipping GPU test: {error}");
    }
    gpu.is_ok()
}

fn picture(name: &str) -> PathBuf {
    let name = format!("physics-pile-{}-{name}.png", std::process::id());
    Path::new(env!("CARGO_TARGET_TMPDIR")).join(name)
}

#[test]
fn a_picture_is_written_without_a_window() {
    if !draws() {
        return;
    }
    let path = picture("capture");
    let file = path.display().to_string();
    let output = run(&[
        "--cubes",
        "64",
        "--frames",
        "60",
        "--size",
        "320x180",
        "--capture",
        &file,
    ]);
    assert!(output.status.success(), "{output:?}");
    let png = std::fs::read(&path).expect("the picture was written");
    let _ = std::fs::remove_file(&path);
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    assert_eq!(&png[16..24], &[0, 0, 1, 64, 0, 0, 0, 180], "320 by 180");
}

#[test]
fn a_run_of_some_frames_ends_by_itself_and_says_what_it_did() {
    if !draws() {
        return;
    }
    let output = run(&["--cubes", "27", "--frames", "30"]);
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{output:?}");
    assert!(text.contains("30 frames"), "{text}");
    assert!(text.contains("GPU validation clean"), "{text}");
}

#[test]
fn a_typing_error_ends_with_2_and_the_usage() {
    let output = run(&["--cubez", "5"]);
    assert_eq!(output.status.code(), Some(2));
    let text = String::from_utf8_lossy(&output.stderr);
    assert!(
        text.contains("`--cubez`") && text.contains("usage:"),
        "{text}"
    );
}
