//! What the game runner does not link: the system's file dialogs are the Studio's (feature `dialogs` of
//! `atlas-platform`), and the pictures of a run are the tools' (feature `capture` of
//! `atlas-runtime`). The Windows calls of `atlas-platform-glue` come with a window on Windows only.

/// [`lines_on`] Windows.
fn lines(package: &str, format: &str) -> std::io::Result<Vec<String>> {
    lines_on("x86_64-pc-windows-msvc", package, format)
}

/// The lines of `cargo tree` with `format` for `package` on `target`, built by itself with its
/// default features.
fn lines_on(target: &str, package: &str, format: &str) -> std::io::Result<Vec<String>> {
    let output = std::process::Command::new(env!("CARGO"))
        .args(["tree", "--locked", "--prefix", "none", "--edges", "normal"])
        .args(["--target", target, "--package", package])
        .args(["--format", format])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()?;
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::to_owned)
        .collect())
}

/// The features `package` builds `of` with; none when it does not link it.
fn features(package: &str, of: &str) -> std::io::Result<Vec<String>> {
    let start = format!("{of} ");
    let lines = lines(package, "{p}|{f}")?;
    let line = lines.iter().find(|l| l.starts_with(&start));
    let list = line.and_then(|l| l.rsplit('|').next()).unwrap_or_default();
    let list = list.replace(" (*)", "");
    Ok(list.trim().split(',').map(str::to_owned).collect())
}

#[test]
fn the_runner_has_no_capture_code() {
    let has = |package: &str| {
        let features = features(package, "atlas-runtime").unwrap();
        features.iter().any(|f| f == "capture")
    };
    assert!(!has("atlas-runner"), "the runner of an exported game");
    assert!(has("atlas-cli"), "the feature this test looks for");
}

#[test]
fn the_runner_links_the_message_box_and_no_file_dialog() {
    let has = |package: &str, feature: &str| {
        let features = features(package, "atlas-platform").unwrap();
        features.iter().any(|f| f == feature)
    };
    assert!(has("atlas-runner", "message"), "what the person reads");
    assert!(
        !has("atlas-runner", "dialogs"),
        "the runner of an exported game"
    );
    assert!(!has("atlas-cli", "dialogs"), "the runner of Play");
    assert!(
        has("atlas-studio", "dialogs"),
        "the feature this test looks for"
    );
}

/// The colour behind a game's window and the list of monitors are calls of Windows: a run without a
/// window and a game on another system link nothing for them (L-runtime-86, DSP-1).
#[test]
fn only_a_window_on_windows_links_the_calls_of_windows() {
    let has = |target: &str, package: &str| {
        let lines = lines_on(target, package, "{p}").unwrap();
        lines.iter().any(|l| l.starts_with("atlas-platform-glue "))
    };
    let (windows, linux) = ("x86_64-pc-windows-msvc", "x86_64-unknown-linux-gnu");
    assert!(has(windows, "atlas-runner"), "a game with its window");
    assert!(has(windows, "atlas-platform"), "the monitors of a window");
    assert!(!has(windows, "atlas-runtime"), "a run without one");
    for target in [linux, "wasm32-unknown-unknown"] {
        for package in ["atlas-runner", "atlas-platform"] {
            assert!(!has(target, package), "{package} on {target}");
        }
    }
}

/// A game reads the controllers of the machine: the exported one, and the one Play starts.
#[test]
fn a_game_reads_controllers() {
    for package in ["atlas-runner", "atlas-cli"] {
        let features = features(package, "atlas-platform").unwrap();
        assert!(features.iter().any(|f| f == "gamepad"), "{package}");
    }
}
