//! A project in a folder over the 260 characters of the old Windows limit, with accents (RR-1):
//! the Studio makes it, opens it, edits it, saves it, keeps the work of a crash, opens it again
//! and gives its run a whole copy.

use std::path::Path;

use atlas_platform::Key as PKey;

use crate::play::tests::{FakeLauncher, Shared as FakeState};
use crate::session::{Session, ThemeChoice};
use crate::shell::Studio;
use crate::strings::Lang;
use crate::studio_support::{components, options, Folder, Rig, CTRL, FRAME, SCENE};

/// The folders of the test under the temporary folder: the first is its own.
fn name() -> String {
    let deep = "/canción de otoño ünïcode".repeat(10); // lang-ignore
    format!("long-{}{deep}/game", std::process::id())
}

/// Removes the first folder of the test.
struct Top(std::path::PathBuf);

impl Drop for Top {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn opened(dir: &Path) -> Session<Studio> {
    let mut s = Session::studio(
        crate::tests::bridge(),
        &options((1280, 720), Lang::En, ThemeChoice::Dark),
    );
    s.app_mut().set_components(components());
    s.app_mut().open(dir).unwrap();
    s.frame(&[], FRAME);
    s
}

#[test]
fn a_project_in_a_long_accented_folder_is_edited_saved_and_played() {
    let _top = Top(std::env::temp_dir().join(format!("atlas-studio-long-{}", std::process::id())));
    let mut r = Rig::with(&name(), SCENE, (1280, 720), Lang::En, ThemeChoice::Dark);
    let dir = r.dir.path().to_path_buf();
    assert!(dir.as_os_str().len() > 260, "{}", dir.display());
    let scene = || std::fs::read_to_string(dir.join("scenes/main.atl")).unwrap();
    r.click_row("ent_gamma", &[]);
    r.key(PKey::Delete, &[]);
    r.settle();
    let edited = r.scene_text();
    assert_ne!(edited, scene());
    r.key(PKey::Char('S'), &[CTRL]);
    r.settle();
    assert_eq!(scene(), edited, "saved");
    // A run plays a copy of the whole project.
    let fake = FakeState::default();
    r.s.app_mut()
        .set_launcher(Box::new(FakeLauncher(fake.clone())));
    r.key(PKey::F(5), &[]);
    let copy = fake.borrow().launched[0].clone();
    for file in ["project.atl", "settings.atl", "scenes/main.atl"] {
        assert!(copy.join(file).is_file(), "{file} in {}", copy.display());
    }
    // More work, not saved, and the Studio is gone: the next open offers it.
    r.click_row("ent_bravo", &[]);
    r.key(PKey::Delete, &[]);
    for _ in 0..200 {
        r.s.frame(&[], FRAME);
    }
    assert_eq!(scene(), edited);
    let Rig { s, dir: folder } = r;
    drop(s);
    let again = opened(folder.path());
    let shared = again.app().shared();
    assert!(shared.recovery.is_some(), "the unsaved work is offered");
    assert_eq!(shared.diagnostics.len(), 0, "{:?}", shared.diagnostics);
}
