//! Play of a native project (a project with its own crate): the run copy holds the crate, a
//! data project's copy holds none, and the build output before the first line of the run is
//! progress, never an error and never a timeout.

use std::path::{Path, PathBuf};
use std::time::Duration;

use super::tests::fake;
use super::{PlayEvent, PlayOutput, PlayState, COPY_DIR};
use crate::shared::Shared;
use crate::strings::Lang;

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("atlas-studio-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn copy_of(dir: &Path, scene: &str) -> PathBuf {
    let manifest = read(&dir.join(atlas_project::MANIFEST_FILE));
    let documents = [
        (atlas_project::MANIFEST_FILE, manifest.as_str()),
        ("scenes/main.atl", scene),
    ];
    super::tests::copy_of(dir, &documents)
}

#[test]
fn play_copy_of_native_project_includes_crate_or_runs_in_place() {
    let dir = scratch("native-copy");
    atlas_project::create_native_project(&dir, Path::new("C:/engine")).unwrap();
    std::fs::write(dir.join("src/extra.rs"), "// a second module\n").unwrap();
    let copy = copy_of(&dir, "edited scene");
    assert_eq!(copy, dir.join(COPY_DIR));
    assert!(atlas_cli::native::is_native(&copy), "the copy runs native");
    for file in [
        "Cargo.toml",
        "Cargo.lock",
        "src/main.rs",
        "src/extra.rs",
        "settings.atl",
    ] {
        if dir.join(file).exists() {
            assert_eq!(read(&copy.join(file)), read(&dir.join(file)), "{file}");
        }
    }
    assert!(copy.join("Cargo.toml").is_file() && copy.join("src/main.rs").is_file());
    assert_eq!(read(&copy.join("scenes/main.atl")), "edited scene");
    // A second Play with no change to the crate leaves its files alone, so cargo builds nothing.
    let stamp = |p: &Path| std::fs::metadata(p).unwrap().modified().unwrap();
    let before = stamp(&copy.join("src/main.rs"));
    std::thread::sleep(Duration::from_millis(20));
    std::fs::remove_file(dir.join("src/extra.rs")).unwrap();
    copy_of(&dir, "edited again");
    assert_eq!(
        stamp(&copy.join("src/main.rs")),
        before,
        "unchanged file rewritten"
    );
    assert!(
        !copy.join("src/extra.rs").exists(),
        "a file removed from the project is removed from the copy"
    );
    // A change to the crate reaches the copy.
    std::fs::write(dir.join("src/main.rs"), "fn main() {}\n").unwrap();
    copy_of(&dir, "edited again");
    assert_eq!(read(&copy.join("src/main.rs")), "fn main() {}\n");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn play_data_project_unchanged() {
    let dir = scratch("data-copy");
    atlas_project::create_project(&dir).unwrap();
    // A copy left from a time the project had a crate.
    let stale = dir.join(COPY_DIR);
    std::fs::create_dir_all(stale.join("src")).unwrap();
    std::fs::write(stale.join("Cargo.toml"), "[package]\n").unwrap();
    std::fs::write(stale.join("src/main.rs"), "fn main() {}\n").unwrap();
    let copy = copy_of(&dir, "scene text");
    assert!(
        !atlas_cli::native::is_native(&copy),
        "a data project runs as data"
    );
    assert!(!copy.join("src").exists());
    assert_eq!(read(&copy.join("scenes/main.atl")), "scene text");
    assert_eq!(
        read(&copy.join(atlas_project::MANIFEST_FILE)),
        read(&dir.join(atlas_project::MANIFEST_FILE))
    );
    // The run is launched on the copy, and its lines stay lines (a coded error keeps its code).
    let (mut play, f) = fake();
    let mut prepare = || Ok(copy.clone().into());
    assert!(play.request(PlayEvent::Play, &mut prepare).is_empty());
    assert_eq!(f.borrow().launched, vec![copy.clone()]);
    f.borrow_mut()
        .pending
        .push("error: ATL-RUN-0004: the project cannot run".into());
    let out = play.tick(Duration::from_millis(16));
    assert!(matches!(&out[0], PlayOutput::Line(l) if l.contains("ATL-RUN-0004")));
    f.borrow_mut()
        .pending
        .push("atlas run: started p scene scenes/main.atl: 0 entities, 0 systems".into());
    play.tick(Duration::from_millis(16));
    assert_eq!(play.state(), PlayState::Running);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn play_native_project_reaches_started_after_build() {
    let (mut play, f) = fake();
    let mut prepare = || Ok(PathBuf::from("copy").into());
    play.request(PlayEvent::Play, &mut prepare);
    let build = [
        "    Blocking waiting for file lock on build directory",
        "   Compiling atlas-core v0.1.0 (C:/engine/crates/core/atlas-core)",
        "   Compiling atlas-runtime v0.1.0 (C:/engine/crates/runtime/atlas-runtime)",
        "   Compiling game v0.1.0 (C:/game/.atlas/play)",
        "    Finished `release` profile [optimized] target(s) in 3m 12s",
        "     Running `target\\release\\game.exe C:/game/.atlas/play --control`",
    ];
    let mut shared = Shared::new(Lang::En);
    // Ten minutes of input time while cargo builds: still starting, nothing killed.
    for line in build {
        f.borrow_mut().pending.push(line.into());
        let out = play.tick(Duration::from_secs(100));
        assert_eq!(play.state(), PlayState::Starting, "{line}");
        assert!(
            matches!(&out[..], [PlayOutput::Progress(l)] if l == line.trim()),
            "{out:?}"
        );
        shared.report_play(out);
    }
    assert!(!f.borrow().killed);
    // The build is one console line that moves on, with no code.
    assert_eq!(shared.diagnostics.len(), 1);
    assert!(shared.diagnostics[0].code.is_empty());
    assert!(shared.diagnostics[0].message.starts_with("Running `"));
    // A compiler error is not progress, nor a status word without cargo's indentation.
    f.borrow_mut().pending.push("Finished my own work".into());
    assert!(matches!(
        &play.tick(Duration::from_millis(16))[..],
        [PlayOutput::Line(_)]
    ));
    f.borrow_mut()
        .pending
        .push("error[E0425]: cannot find value `x` in this scope".into());
    let out = play.tick(Duration::from_millis(16));
    assert!(matches!(&out[..], [PlayOutput::Line(_)]), "{out:?}");
    shared.report_play(out);
    f.borrow_mut()
        .pending
        .push("atlas run: started game scene scenes/main.atl: 1 entities, 1 systems".into());
    let out = play.tick(Duration::from_millis(16));
    assert_eq!(play.state(), PlayState::Running);
    shared.report_play(out);
    assert_eq!(
        shared.diagnostics.len(),
        3,
        "the run's lines follow the build line"
    );
    // Once running, a line shaped like cargo's is the run's own line.
    f.borrow_mut().pending.push("   Compiling nothing".into());
    assert!(matches!(
        &play.tick(Duration::from_millis(16))[..],
        [PlayOutput::Line(_)]
    ));
}
