//! A Hub window opens a project as a second process and closes (beta-installer design section
//! 2.3, WID-1): `atlas-studio` without `--project` shows the start screen; Enter on the selected
//! project starts `atlas-studio --project <folder>` from the same folder and the Hub exits with
//! code 0. Both windows are hidden. Windows only: the hand-off is the same elsewhere, but a
//! hosted Linux runner has no display for the window.
#![cfg(windows)]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use atlas_studio::start::recent::{RecentProjects, RECENT_FILE};

const STUDIO: &str = env!("CARGO_BIN_EXE_atlas-studio");

/// How long a step of the other process may take on a loaded machine: a guard against a hang
/// only, never a speed claim (loaded builds stretched short guards, 2026-12-06).
const DEADLINE: Duration = Duration::from_mins(5); // fixed: generous, a condition ends the wait

/// A folder of this test, deleted on drop.
struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Waits until `done` holds, at most [`DEADLINE`].
fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < DEADLINE, "{what} within {DEADLINE:?}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// The process id in the session lock of the project in `dir`, while one holds it.
fn holder(dir: &Path) -> Option<u32> {
    let text = std::fs::read_to_string(dir.join(".atlas").join("session.lock")).ok()?;
    text.trim().parse().ok()
}

#[test]
fn hub_opens_a_project_in_a_new_process_and_closes() {
    let root = std::env::temp_dir().join(format!("atlas-studio-hub-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let folder = Folder(root.clone());
    let state = root.join("state");
    let project = root.join("game");
    std::fs::create_dir_all(&state).unwrap();
    std::fs::create_dir_all(&project).unwrap();
    atlas_project::create_project(&project).unwrap();
    // Pinned: an unpinned project under the system temp folder is a scratch copy the start
    // screen drops (hub.md section 11.3).
    let mut list = RecentProjects::default();
    list.touch(&project.to_string_lossy(), "game", 1_700_000_000);
    list.toggle_pin(&project.to_string_lossy());
    list.save(&state.join(RECENT_FILE)).unwrap();

    let hub = Command::new(STUDIO)
        .arg("--hidden")
        .arg("--state")
        .arg(&state)
        .args(["--script", "wait 300; key Enter", "--frames", "200"])
        .spawn()
        .unwrap();
    let hub_id = hub.id();
    let hub = hub.wait_with_output().unwrap();
    assert_eq!(
        hub.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&hub.stderr)
    );
    // The Hub opened nothing itself: a second process holds the project's session.
    wait_for("a second process opened the project", || {
        holder(&project).is_some_and(|pid| pid != hub_id)
    });
    // It ends after its own frames (forwarded from the Hub) and releases the project.
    wait_for("the project's Studio ended", || holder(&project).is_none());
    drop(folder);
}

/// What a double-click on a scene runs (INS-10): no Hub window, the project's own Studio with that
/// scene, and the process that was asked ends at once.
#[test]
fn open_of_a_scene_is_its_project_in_a_process_of_its_own() {
    let root = std::env::temp_dir().join(format!("atlas-studio-open-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let folder = Folder(root.clone());
    let project = root.join("my game");
    std::fs::create_dir_all(&project).unwrap();
    atlas_project::create_project(&project).unwrap();
    let scene = project.join("scenes").join("second.atl");
    std::fs::copy(project.join("scenes").join("main.atl"), &scene).unwrap();

    let asked = Command::new(STUDIO)
        .arg("--open")
        .arg(&scene)
        .arg("--hidden")
        .arg("--state")
        .arg(root.join("state"))
        .args(["--frames", "200"])
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&asked.stderr);
    assert_eq!(asked.status.code(), Some(0), "{said}");
    let remembered = project.join(".atlas").join("studio-scene.atl");
    wait_for("the project's Studio opened the scene", || {
        std::fs::read_to_string(&remembered).is_ok_and(|text| text.contains("scenes/second.atl"))
    });
    wait_for("the project's Studio ended", || holder(&project).is_none());
    drop(folder);
}
