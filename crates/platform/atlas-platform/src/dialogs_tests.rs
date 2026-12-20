//! The system dialogs over the fake: a dialog answers from its own thread, one at a time, and the
//! file manager gets the path whole. No test opens a real dialog or file manager.

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use crate::{
    DialogBackend, DialogKind, DialogRequest, Dialogs, FakeDialogs, FileFilter, Pick, ShowCommand,
};

/// How long a test waits for a dialog's thread before it calls it hung: a guard against a hang
/// only, never a speed claim (three agents' builds stretched short guards past, 2026-12-06).
const HANG: Duration = Duration::from_mins(5);

fn folder() -> DialogRequest {
    DialogRequest {
        kind: DialogKind::Folder,
        title: "Project folder".to_owned(),
        start: Some(PathBuf::from("C:/work")),
        filters: Vec::new(),
    }
}

/// Asks until the dialog answered.
#[track_caller]
fn answer(dialogs: &mut Dialogs) -> atlas_core::Result<Vec<PathBuf>> {
    let end = Instant::now() + HANG;
    while Instant::now() < end {
        if let Some(answer) = dialogs.poll() {
            return answer;
        }
        std::thread::yield_now();
    }
    panic!("the dialog never answered");
}

#[test]
fn a_picked_folder_comes_back_off_the_frame() {
    let fake = FakeDialogs::new();
    let mut dialogs = Dialogs::new(fake.clone());
    let (woke, wakes) = mpsc::channel();
    let here = std::thread::current().id();
    dialogs
        .open(&folder(), move || {
            let _ = woke.send(std::thread::current().id());
        })
        .unwrap();
    assert!(dialogs.is_open());
    assert!(dialogs.poll().is_none(), "the person has not chosen");
    fake.answer(Some(vec![PathBuf::from("C:/work/game")]));
    // The dialog's own thread wakes the frame, once the answer is there.
    let by = wakes.recv_timeout(HANG).unwrap();
    assert_ne!(by, here);
    assert_eq!(
        dialogs.poll().expect("there at the wake").unwrap(),
        [PathBuf::from("C:/work/game")]
    );
    assert!(!dialogs.is_open());
    assert!(dialogs.poll().is_none(), "one answer");
    assert_eq!(fake.requests(), [folder()]);
}

#[test]
fn cancel_is_no_error() {
    let fake = FakeDialogs::new();
    let mut dialogs = Dialogs::new(fake.clone());
    dialogs.open(&folder(), || {}).unwrap();
    fake.answer(None);
    assert!(answer(&mut dialogs).unwrap().is_empty());
    assert!(!dialogs.is_open());
}

#[test]
fn one_dialog_at_a_time() {
    let fake = FakeDialogs::new();
    let mut dialogs = Dialogs::new(fake.clone());
    dialogs.open(&folder(), || {}).unwrap();
    let e = dialogs.open(&folder(), || {}).unwrap_err().to_string();
    assert!(e.starts_with("ATL-PLATFORM-0005"), "{e}");
    assert_eq!(fake.requests().len(), 1, "the second was never shown");
    fake.answer(Some(vec![PathBuf::from("C:/a")]));
    assert_eq!(answer(&mut dialogs).unwrap(), [PathBuf::from("C:/a")]);
    dialogs.open(&folder(), || {}).unwrap();
    fake.answer(None);
    assert!(answer(&mut dialogs).unwrap().is_empty());
}

#[test]
fn files_and_save_reach_the_backend_with_their_filters() {
    let fake = FakeDialogs::new();
    let mut dialogs = Dialogs::new(fake.clone());
    let filters = vec![FileFilter::new("Pictures", &["png", "jpg"])];
    for kind in [
        DialogKind::File,
        DialogKind::Files,
        DialogKind::Save {
            name: "shot.png".to_owned(),
        },
    ] {
        let request = DialogRequest {
            kind,
            filters: filters.clone(),
            ..folder()
        };
        dialogs.open(&request, || {}).unwrap();
        let picked = vec![PathBuf::from("C:/a.png"), PathBuf::from("C:/b.png")];
        fake.answer(Some(picked.clone()));
        assert_eq!(answer(&mut dialogs).unwrap(), picked);
        assert_eq!(fake.requests().last(), Some(&request));
    }
}

/// A backend whose dialog dies.
struct Dies;

impl DialogBackend for Dies {
    fn dialog(&mut self, _: &DialogRequest) -> atlas_core::Result<Pick> {
        Ok(Box::new(|| panic!("the dialog of the test dies")))
    }

    fn launch(&mut self, _: &ShowCommand) -> atlas_core::Result<()> {
        Ok(())
    }
}

#[test]
fn a_dialog_that_dies_is_an_error_and_leaves_room_for_the_next() {
    let mut dialogs = Dialogs::new(Dies);
    for _ in 0..2 {
        let (woke, wakes) = mpsc::channel();
        dialogs
            .open(&folder(), move || {
                let _ = woke.send(());
            })
            .unwrap();
        wakes.recv_timeout(HANG).unwrap();
        let e = dialogs.poll().expect("over").unwrap_err().to_string();
        assert!(e.starts_with("ATL-PLATFORM-0006"), "{e}");
    }
}

#[test]
fn show_in_folder_passes_the_path_as_one_argument() {
    for (path, argument) in [
        (r"C:\work\game", r#"/select,"C:\work\game""#),
        (r"C:\my work\a, b,c", r#"/select,"C:\my work\a, b,c""#),
        ("C:/work/game/", r#"/select,"C:\work\game""#),
        (
            r"C:\a & b ^ %c% 'd' | (e)",
            r#"/select,"C:\a & b ^ %c% 'd' | (e)""#,
        ),
        (
            "C:\\jue\u{e9}gos\\\u{65e5}\u{672c}",
            "/select,\"C:\\jue\u{e9}gos\\\u{65e5}\u{672c}\"",
        ), // lang-ignore
        (r"\\?\C:\long\x", r#"/select,"C:\long\x""#),
        (r"\\?\UNC\nas\share\x", r#"/select,"\\nas\share\x""#),
        (r"C:\", r"C:\"),
        (r"C:\-x -root,y", r#"/select,"C:\-x -root,y""#),
    ] {
        let command = ShowCommand::explorer(path).unwrap();
        assert_eq!(command.argument, argument, "{path}");
        assert!(command.program.ends_with("explorer.exe"));
        assert!(command.program.parent().is_some_and(Path::is_absolute) || cfg!(not(windows)));
    }
    // What would end the quotes is never passed.
    for path in ["C:\\a\" /root,C:\\x", "C:\\a\nb", "C:\\a\0b", ""] {
        let e = ShowCommand::explorer(path).unwrap_err().to_string();
        assert!(e.starts_with("ATL-PLATFORM-0007"), "{e}");
    }
    // A path of a project, with its own slashes, reaches the file manager whole.
    let dir = std::env::temp_dir().join(format!("atlas show, {}", std::process::id()));
    std::fs::create_dir_all(dir.join("scenes")).unwrap();
    std::fs::write(dir.join("scenes/main.atl"), "x").unwrap();
    let fake = FakeDialogs::new();
    let mut dialogs = Dialogs::new(fake.clone());
    dialogs
        .show_in_folder(&dir.join("scenes/main.atl"))
        .unwrap();
    let missing = dialogs.show_in_folder(&dir.join("none.atl"));
    std::fs::remove_dir_all(&dir).unwrap();
    let e = missing.unwrap_err().to_string();
    assert!(e.starts_with("ATL-PLATFORM-0007"), "{e}");
    let launched = fake.launched();
    assert_eq!(launched.len(), 1, "a missing path starts nothing");
    if cfg!(windows) {
        assert_eq!(
            launched[0].argument,
            format!("/select,\"{}\\scenes\\main.atl\"", dir.display())
        );
    }
}

#[test]
fn a_build_without_dialogs_says_so() {
    let mut dialogs = Dialogs::default();
    for e in [
        dialogs.open(&folder(), || {}).unwrap_err(),
        dialogs.show_in_folder(&std::env::temp_dir()).unwrap_err(),
    ] {
        let e = e.to_string();
        assert!(e.starts_with("ATL-PLATFORM-0006"), "{e}");
    }
    assert!(
        !dialogs.is_open(),
        "the next one is not refused as a second"
    );
}

#[test]
fn a_message_is_shown_and_its_answer_is_that_it_was_closed() {
    let request = DialogRequest {
        kind: DialogKind::Message {
            text: "The game cannot start.".to_owned(),
        },
        title: "Game".to_owned(),
        start: None,
        filters: Vec::new(),
    };
    let fake = FakeDialogs::new();
    let mut dialogs = Dialogs::new(fake.clone());
    dialogs.open(&request, || {}).unwrap();
    assert!(dialogs.poll().is_none(), "the person is reading");
    fake.answer(Some(Vec::new()));
    assert!(answer(&mut dialogs).unwrap().is_empty());
    assert_eq!(fake.requests(), [request]);
}

#[cfg(feature = "message")]
#[test]
fn the_message_box_shows_nothing_but_messages() {
    let mut dialogs = crate::message_dialogs();
    assert!(dialogs.open(&folder(), || {}).is_err());
    assert!(dialogs.show_in_folder(&std::env::temp_dir()).is_err());
}
