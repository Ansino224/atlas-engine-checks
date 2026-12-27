//! The Studio starts no process with a console window: every process it starts is built by
//! `child::command`, which asks Windows for none (the Studio itself is a Windows-subsystem program
//! with no console to share, so a console child would otherwise open a Terminal of its own).

use std::path::{Path, PathBuf};

use atlas_install::{
    InstalledRelease, InstalledState, RelPath, Sentinel, INSTALLED_FILE, SENTINEL_FILE,
};

use crate::child::{self, ProjectStarter, StudioProcess, CREATE_NO_WINDOW};
use crate::cli::WindowOptions;
use crate::open::Show;
use crate::session::{SessionOptions, ThemeChoice};
use crate::strings::Lang;

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn the_no_window_flag_is_the_windows_value() {
    assert_eq!(CREATE_NO_WINDOW, 0x0800_0000);
    assert_eq!(child::command("some-program").get_program(), "some-program");
}

/// The cause fix: a `Command::new` anywhere else would be a process started with a console
/// window, so the test fails instead. Tests may start what they like (they run in a console).
#[test]
fn no_source_file_starts_a_process_outside_the_one_place() {
    let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    sources(&src, &mut files);
    let mut offenders = Vec::new();
    let mut seen_play = false;
    for path in &files {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        seen_play |= name == "process.rs";
        if name.ends_with("_tests.rs") || name == "tests.rs" || name == "child.rs" {
            continue;
        }
        let text = std::fs::read_to_string(path).unwrap();
        for (number, line) in text.lines().enumerate() {
            let code = line.split("//").next().unwrap_or("");
            if code.contains("Command::new(") {
                offenders.push(format!("{}:{}", path.display(), number + 1));
            }
        }
    }
    assert!(seen_play, "the play process code was read");
    assert!(offenders.is_empty(), "use child::command: {offenders:?}");
}

fn options() -> WindowOptions {
    WindowOptions {
        session: SessionOptions {
            size: (1280, 720),
            scale: 1.0,
            lang: Lang::En,
            theme: ThemeChoice::Dark,
        },
        size: None,
        scale: None,
        ui_scale: 1.0,
        script: None,
        stats: false,
        hidden: true,
        paced: false,
        seconds: None,
        frames: None,
        project: None,
        runner: None,
        state: None,
        open: None,
        show: Show::Last,
        refused: None,
    }
}

fn exe(stem: &str) -> String {
    format!("{stem}{}", std::env::consts::EXE_SUFFIX)
}

fn code<T: std::fmt::Debug>(result: atlas_core::Result<T>) -> String {
    match result {
        Ok(value) => format!("ok {value:?}"),
        Err(error) => error.code().to_string(),
    }
}

/// A fake install in a temporary folder of this test (never the person's real install): the
/// sentinel, `installed.atl` with `versions` and `default`, `hub/atlas-hub.exe`, and an
/// `atlas-studio` in `engines/<version>/` of each version in `with_studio`.
fn fake_install(
    test: &str,
    versions: &[&str],
    default: Option<&str>,
    with_studio: &[&str],
) -> PathBuf {
    let root =
        std::env::temp_dir().join(format!("atlas-hub-install-{}-{test}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("hub")).unwrap();
    let sentinel = Sentinel::new("0123456789abcdef0123456789abcdef", &root).unwrap();
    std::fs::write(root.join(SENTINEL_FILE), sentinel.to_text().unwrap()).unwrap();
    let state = InstalledState {
        releases: versions
            .iter()
            .map(|version| InstalledRelease {
                version: (*version).to_owned(),
                folder: RelPath::new(&format!("engines/{version}")).unwrap(),
                date: "2026-12-11".to_owned(),
            })
            .collect(),
        default_release: default.map(str::to_owned),
        hub: "0.1.0-beta.2".to_owned(),
        sources: Vec::new(),
    };
    std::fs::write(root.join(INSTALLED_FILE), state.to_text().unwrap()).unwrap();
    std::fs::write(root.join("hub").join(exe("atlas-hub")), b"hub").unwrap();
    for version in with_studio {
        let folder = root.join("engines").join(version);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(exe("atlas-studio")), b"studio").unwrap();
    }
    root
}

fn studio_of(root: &Path, version: &str) -> PathBuf {
    root.join("engines").join(version).join(exe("atlas-studio"))
}

/// The bug of INS-6: the installed Hub (`<install>/hub/atlas-hub.exe`) started
/// `hub/atlas-studio.exe`, which does not exist. It starts the Studio of an installed release.
#[test]
fn the_installed_hub_opens_the_studio_of_an_installed_release() {
    let versions = ["0.1.0-beta.1", "0.1.0-beta.2"];
    let root = fake_install("opens", &versions, Some("0.1.0-beta.1"), &versions);
    let hub = StudioProcess::for_exe(&root.join("hub").join(exe("atlas-hub")), &options());
    // No pin: the install's default release.
    assert_eq!(hub.program(None).unwrap(), studio_of(&root, "0.1.0-beta.1"));
    // A pin: that release, or the newest of a line.
    assert_eq!(
        hub.program(Some("0.1.0-beta.2")).unwrap(),
        studio_of(&root, "0.1.0-beta.2")
    );
    assert_eq!(
        hub.program(Some("0.1")).unwrap(),
        studio_of(&root, "0.1.0-beta.2")
    );
    // No default recorded: the newest release.
    let _ = std::fs::remove_dir_all(&root);
    let root = fake_install("newest", &versions, None, &versions);
    let hub = StudioProcess::for_exe(&root.join("hub").join(exe("atlas-hub")), &options());
    assert_eq!(hub.program(None).unwrap(), studio_of(&root, "0.1.0-beta.2"));
    let _ = std::fs::remove_dir_all(&root);
}

/// An engine the install does not have is a coded error, never a silent failure: a pin that
/// matches no release, a recorded release whose Studio is gone, an install with no releases or
/// with no `installed.atl`; and the Hub's start reports it.
#[test]
fn a_missing_engine_is_a_coded_error() {
    let root = fake_install("missing", &["0.1.0", "0.2.0"], Some("0.2.0"), &["0.1.0"]);
    let hub = StudioProcess::for_exe(&root.join("hub").join(exe("atlas-hub")), &options());
    assert_eq!(code(hub.program(Some("0.3"))), "ATL-STUDIO-0017");
    assert_eq!(
        code(hub.program(None)),
        "ATL-STUDIO-0017",
        "0.2.0 has no Studio"
    );
    let mut started = hub.clone();
    let error = started.start(&root.join("project"), true).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-STUDIO-0017");
    assert!(hub.program(Some("0.1.0")).is_ok());
    std::fs::remove_file(root.join(INSTALLED_FILE)).unwrap();
    assert_eq!(code(hub.program(None)), "ATL-STUDIO-0017");
    let _ = std::fs::remove_dir_all(&root);
    let root = fake_install("none", &[], None, &[]);
    let hub = StudioProcess::for_exe(&root.join("hub").join(exe("atlas-hub")), &options());
    assert_eq!(code(hub.program(None)), "ATL-STUDIO-0017");
    let _ = std::fs::remove_dir_all(&root);
}

/// A development build is the Studio executable run with the Hub role in `target/`: it starts
/// the Studio beside itself, and so does a `hub` folder that is not an install (no sentinel).
#[test]
fn a_development_build_starts_the_studio_beside_it() {
    let dir = std::env::temp_dir().join(format!("atlas-hub-dev-{}", std::process::id()));
    let debug = dir.join("target").join("debug");
    let dev = StudioProcess::for_exe(&debug.join(exe("atlas-studio")), &options());
    assert_eq!(dev.program(None).unwrap(), debug.join(exe("atlas-studio")));
    assert_eq!(
        dev.program(Some("9.9.9")).unwrap(),
        debug.join(exe("atlas-studio"))
    );
    let hub = dir.join("hub");
    let loose = StudioProcess::for_exe(&hub.join(exe("atlas-hub")), &options());
    assert_eq!(loose.program(None).unwrap(), hub.join(exe("atlas-studio")));
}
