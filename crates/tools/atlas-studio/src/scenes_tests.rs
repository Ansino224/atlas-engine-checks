//! The scenes of a project (package SA-18, the rest of SA-12, L-studio-64): a double click in
//! Files opens a scene, which every command of the person is then about; undo, autosave and the
//! recovery are of the open scene; unsaved work asks; the last scene is opened again; Play runs
//! it. The folder is walked off the frame, and the Edit menu has the entity clipboard.

use std::time::{Duration, Instant};

use atlas_platform::Key as PKey;

use crate::files_tests::{choose, click, codes, items, listed, open, rig, row};
use crate::play::tests::{FakeLauncher, Shared as FakeState};
use crate::project::{obj, text};
use crate::studio_support::{Rig, CTRL, SHIFT};

const MAIN: &str = "scenes/main.atl";
const OTHER: &str = "scenes/other.atl";

fn double_click(r: &mut Rig, path: &str) {
    click(r, path);
    click(r, path);
}

fn scene_path(r: &Rig) -> String {
    let p = r.studio().shared().project.as_ref().unwrap();
    p.scene().unwrap().path().to_owned()
}

fn on_disk(r: &Rig, path: &str) -> String {
    std::fs::read_to_string(r.dir.path().join(path)).unwrap()
}

fn asked(r: &Rig) -> bool {
    r.s.node(&["studio", crate::shell::leaving::DIALOG])
        .is_some_and(|n| r.tree().is_visible(n) == Some(true))
}

fn duplicate(r: &mut Rig) {
    r.click_row("ent_other", &[]);
    r.key(PKey::Char('D'), &[CTRL]);
    r.settle();
}

/// The session ends as a crash does; the project is opened again.
fn reopen(r: Rig) -> Rig {
    let Rig { s, dir } = r;
    drop(s);
    open(dir)
}

#[test]
fn a_double_click_opens_a_scene() {
    let mut r = rig("scenes-open");
    r.click_row("ent_floor", &[]);
    click(&mut r, OTHER);
    assert_eq!(scene_path(&r), MAIN, "one click opens nothing");
    r.s.frame(&[], Duration::from_secs(2));
    click(&mut r, OTHER);
    assert_eq!(scene_path(&r), MAIN, "two slow clicks either");
    r.s.frame(&[], Duration::from_secs(2));
    double_click(&mut r, OTHER);
    assert_eq!(scene_path(&r), OTHER, "{:?}", codes(&r));
    assert_eq!(r.names(), ["Other"]);
    assert_eq!(r.selected(), Vec::<String>::new());
    // Edits go to the scene that is open, one or several at once, and are saved in its file.
    duplicate(&mut r);
    assert_eq!(r.entity_count(), 2, "{:?}", codes(&r));
    r.key(PKey::Char('A'), &[CTRL]);
    r.key(PKey::Char('D'), &[CTRL]);
    r.settle();
    assert_eq!(r.entity_count(), 4, "{:?}", codes(&r));
    let main = on_disk(&r, MAIN);
    r.key(PKey::Char('S'), &[CTRL]);
    r.settle();
    let saved = on_disk(&r, OTHER);
    assert_eq!(saved.matches("Other").count(), 4, "{saved}");
    assert_eq!(on_disk(&r, MAIN), main);
    // The row's menu opens it too; a folder, a picture, a model or a text opens nothing.
    assert_eq!(items(&mut r, MAIN)[0], "open");
    assert_ne!(items(&mut r, "models/box.gltf")[0], "open");
    choose(&mut r, MAIN, "open");
    assert_eq!(scene_path(&r), MAIN, "{:?}", codes(&r));
    assert_eq!(r.entity_count(), 2);
    for path in ["art/a.png", "models/box.gltf", "notes/todo.txt"] {
        double_click(&mut r, path);
        assert_eq!(scene_path(&r), MAIN, "{path}");
    }
    // And the palette, for the scene pressed.
    click(&mut r, OTHER);
    r.key(PKey::Char('K'), &[CTRL]);
    r.type_text("Open Scene");
    r.settle();
    r.key(PKey::Enter, &[]);
    r.settle();
    assert_eq!(scene_path(&r), OTHER, "{:?}", codes(&r));
    // A save checks the fixture's files, two of which are only names.
    let said = r.studio().shared().diagnostics.iter();
    let said: Vec<_> = said.filter(|d| d.origin != "check").collect();
    assert!(said.is_empty(), "{said:#?}");
}

#[test]
fn undo_and_autosave_are_of_the_open_scene() {
    let mut r = rig("scenes-undo");
    r.click_row("ent_noise", &[]);
    r.key(PKey::Char('D'), &[CTRL]);
    r.settle();
    r.key(PKey::Char('Z'), &[CTRL]);
    r.settle();
    assert_eq!(r.entity_count(), 2);
    r.click_row("ent_noise", &[]);
    r.key(PKey::Char('D'), &[CTRL]);
    r.settle();
    r.key(PKey::Char('S'), &[CTRL]);
    r.settle();
    let main = on_disk(&r, MAIN);
    double_click(&mut r, OTHER);
    let other = r.scene_text();
    // The steps of the scene that closed are not undone, nor what it undid done again.
    r.key(PKey::Char('Z'), &[CTRL]);
    r.settle();
    assert!(!codes(&r).iter().any(|c| c.starts_with("ATL-PROJECT")));
    r.key(PKey::Char('Z'), &[CTRL, SHIFT]);
    r.settle();
    assert_eq!(r.scene_text(), other);
    assert_eq!(on_disk(&r, MAIN), main);
    double_click(&mut r, MAIN);
    r.key(PKey::Char('Z'), &[CTRL]);
    r.settle();
    assert_eq!(r.scene_text(), main, "nor once it is open again");
    double_click(&mut r, OTHER);
    // Its own are, down to where it was opened.
    duplicate(&mut r);
    let edited = r.scene_text();
    r.key(PKey::Char('Z'), &[CTRL]);
    r.settle();
    assert_eq!(r.scene_text(), other);
    r.key(PKey::Char('Z'), &[CTRL]);
    r.settle();
    assert_eq!(r.scene_text(), other);
    r.key(PKey::Char('Z'), &[CTRL, SHIFT]);
    r.settle();
    assert_eq!(r.scene_text(), edited);
    // The journal holds the scene that is open, and gives it back after a crash.
    let history = r.s.app_mut().shared_mut().history.as_mut();
    history.unwrap().flush().unwrap();
    let r = reopen(r);
    let found = r.studio().shared().recovery.as_ref().expect("work found");
    assert_eq!(found.stopped, None);
    assert_eq!(found.documents.len(), 1, "{:?}", found.documents.keys());
    assert_eq!(found.documents.get(OTHER), Some(&edited));
}

/// What was undone in a scene is not done again in another: not even offered as a refusal.
#[test]
fn what_a_closed_scene_undid_is_forgotten() {
    let mut r = rig("scenes-redo");
    r.click_row("ent_noise", &[]);
    r.key(PKey::Char('D'), &[CTRL]);
    r.key(PKey::Char('Z'), &[CTRL]);
    r.settle();
    double_click(&mut r, OTHER);
    let before = r.scene_text();
    let project = r.s.app_mut().shared_mut().project.as_mut().unwrap();
    let none = project.redo().unwrap_err();
    assert_eq!(none.code().to_string(), "ATL-PROJECT-0020");
    assert_eq!(r.scene_text(), before);
}

#[test]
fn opening_a_scene_over_unsaved_work_asks() {
    let mut r = rig("scenes-asks");
    r.click_row("ent_noise", &[]);
    r.key(PKey::Char('D'), &[CTRL]);
    r.settle();
    let edited = r.scene_text();
    double_click(&mut r, OTHER);
    assert!(asked(&r));
    assert_eq!(scene_path(&r), MAIN);
    r.key(PKey::Escape, &[]);
    r.settle();
    assert!(!asked(&r));
    assert_eq!(r.scene_text(), edited, "Cancel keeps the work");
    double_click(&mut r, OTHER);
    r.key(PKey::Enter, &[]);
    r.settle();
    assert_eq!(scene_path(&r), OTHER, "Save, then open");
    assert_eq!(on_disk(&r, MAIN), edited);
    // The scene that is open asks nothing.
    duplicate(&mut r);
    double_click(&mut r, OTHER);
    assert!(!asked(&r));
}

#[test]
fn the_last_scene_of_a_project_is_opened_again() {
    let mut r = rig("scenes-last");
    double_click(&mut r, OTHER);
    let mut r = reopen(r);
    assert_eq!(scene_path(&r), OTHER);
    assert_eq!(r.names(), ["Other"]);
    double_click(&mut r, MAIN);
    let mut r = reopen(r);
    assert_eq!(scene_path(&r), MAIN);
    // One that is gone, or damaged, gives the entry scene; a damaged one says so.
    double_click(&mut r, OTHER);
    std::fs::write(r.dir.path().join(OTHER), "//! atlas scene 1\n{ entities: 3").unwrap();
    let r = reopen(r);
    assert_eq!(scene_path(&r), MAIN);
    assert_eq!(codes(&r).len(), 1, "{:?}", codes(&r));
    std::fs::remove_file(r.dir.path().join(OTHER)).unwrap();
    let r = reopen(r);
    assert_eq!(scene_path(&r), MAIN);
    assert_eq!(codes(&r), Vec::<String>::new());
}

#[test]
fn play_runs_the_open_scene() {
    let mut r = rig("scenes-play");
    let fake = FakeState::default();
    r.s.app_mut()
        .set_launcher(Box::new(FakeLauncher(fake.clone())));
    double_click(&mut r, OTHER);
    duplicate(&mut r);
    r.key(PKey::F(5), &[]);
    r.settle();
    let copy = fake.borrow().launched.last().cloned().expect("a run");
    let read = |path: &str| std::fs::read_to_string(copy.join(path)).unwrap();
    let entry = atlas_project::Manifest::parse("project.atl", &read("project.atl"))
        .unwrap()
        .entry_scene;
    assert_eq!(entry, OTHER, "the copy starts in the open scene");
    assert_eq!(read(OTHER), r.scene_text(), "with its unsaved work");
    assert!(on_disk(&r, "project.atl").contains(MAIN), "the project not");
}

#[test]
fn the_files_panel_never_walks_on_the_frame_thread() {
    let woken = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let flag = std::sync::Arc::clone(&woken);
    let mut r = rig("scenes-walk");
    // As the window does, before its first frame with the project.
    r.s.app_mut().set_wake(&crate::wake::Wake::new(move || {
        flag.store(true, std::sync::atomic::Ordering::SeqCst);
    }));
    r.s.app_mut().shared_mut().live = None;
    let deadline = Instant::now() + Duration::from_mins(1);
    let walked = loop {
        r.s.frame(&[], Duration::from_millis(16));
        let live = r.studio().shared().live.as_ref().unwrap();
        if let Some(by) = live.walked_by() {
            break by;
        }
        assert!(Instant::now() < deadline, "never listed");
        std::thread::sleep(Duration::from_millis(2));
    };
    assert_ne!(walked, std::thread::current().id());
    assert!(
        woken.load(std::sync::atomic::Ordering::SeqCst),
        "the window"
    );
    assert!(row(&r, OTHER).is_some());
    // What changes later comes the same way.
    std::fs::write(r.dir.path().join("notes/new.txt"), "x").unwrap();
    while row(&r, "notes/new.txt").is_none() {
        r.s.frame(&[], Duration::from_millis(16));
        assert!(Instant::now() < deadline, "never seen");
        std::thread::sleep(Duration::from_millis(2));
    }
    let live = r.studio().shared().live.as_ref().unwrap();
    assert_ne!(live.walked_by(), Some(std::thread::current().id()));
}

#[test]
fn the_edit_menu_has_the_entity_clipboard() {
    let mut r = rig("scenes-edit-menu");
    listed(&mut r, MAIN);
    let press = |r: &mut Rig, item: &str| {
        let title = r.s.node(&["studio", "header", "menubar", "edit"]);
        r.click_node(title.expect("the Edit menu"), &[]);
        r.settle();
        let popup = r.s.node(&["studio", "header", "menubar", "edit_menu"]);
        let node = r
            .under(popup.expect("open"), &[item])
            .unwrap_or_else(|| panic!("no {item} in the Edit menu"));
        r.click_node(node, &[]);
        r.settle();
    };
    r.click_row("ent_noise", &[]);
    press(&mut r, "scene_entity_copy");
    press(&mut r, "scene_entity_paste");
    assert_eq!(r.entity_count(), 3, "{:?}", codes(&r));
    press(&mut r, "hierarchy_select_all");
    assert_eq!(r.selected().len(), 3);
    press(&mut r, "hierarchy_cut");
    assert_eq!(r.entity_count(), 0);
    r.key(PKey::Char('Z'), &[CTRL]);
    r.settle();
    assert_eq!(r.entity_count(), 3, "a cut is one undo step");
    let project = r.s.app_mut().shared_mut().project.as_mut().unwrap();
    let args = obj(&[("id", text("ent_floor"))]);
    project.run("scene.entity.delete", args).unwrap();
}
