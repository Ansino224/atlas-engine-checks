//! The scenes of a project (package SA-18, the rest of SA-12, L-studio-64): a double click in
//! Files opens a scene, which every command of the person is then about; undo, autosave and the
//! recovery are of the open scene; unsaved work asks; the last scene is opened again; Play runs
//! it. The folder is walked off the frame, and the Edit menu has the entity clipboard. New Scene
//! and Save Scene As (SE-8).

use std::path::Path;
use std::time::{Duration, Instant};

use atlas_platform::{DialogKind, Dialogs, FakeDialogs, Key as PKey};

use crate::files_tests::{choose, click, codes, items, listed, open, rig, row};
use crate::play::tests::{FakeLauncher, Shared as FakeState};
use crate::project::{obj, text};
use crate::studio_support::{Rig, CTRL, SHIFT};

/// How long a test waits for the worker before it calls it hung: a guard against a hang only,
/// never a speed claim (three agents' builds stretched short guards past, 2026-12-06).
const HANG: Duration = Duration::from_mins(5);

const MAIN: &str = "scenes/main.atl";
const OTHER: &str = "scenes/other.atl";
/// The first new scene, beside the open one.
const NEW: &str = "scenes/new_scene.atl";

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
    *r.s.app_mut().shared_mut().live = None;
    let deadline = Instant::now() + HANG;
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

/// Presses `name` in the File menu.
#[track_caller]
fn file_item(r: &mut Rig, name: &str) {
    let file = r.s.node(&["studio", "header", "menubar", "file"]);
    r.click_node(file.expect("the File menu"), &[]);
    let item =
        r.s.node(&["studio", "header", "menubar", "file_menu", name]);
    r.click_node(item.unwrap_or_else(|| panic!("no {name}")), &[]);
    r.settle();
}

/// A fake of the system dialogs given to the Studio of `r`.
fn fake_dialogs(r: &mut Rig) -> FakeDialogs {
    let fake = FakeDialogs::new();
    r.s.app_mut().set_dialogs(Dialogs::new(fake.clone()));
    r.settle();
    fake
}

/// The person picks `picked` in the open dialog; frames run until the Studio has the answer.
#[track_caller]
fn pick(r: &mut Rig, fake: &FakeDialogs, picked: &Path) {
    fake.answer(Some(vec![picked.to_path_buf()]));
    let end = Instant::now() + HANG;
    while r.studio().dialog_open() {
        assert!(Instant::now() < end, "the answer never came");
        r.s.frame(&[], Duration::from_millis(16));
    }
    r.settle();
}

/// Save Scene As through the File menu, answered with `picked` (under the project folder; an
/// absolute path stays as it is).
#[track_caller]
fn save_as(r: &mut Rig, fake: &FakeDialogs, picked: impl AsRef<Path>) {
    let before = fake.requests().len();
    file_item(r, "studio_scene_save_as");
    let requests = fake.requests();
    assert_eq!(requests.len(), before + 1, "the save dialog");
    let asked = &requests[before];
    assert!(matches!(asked.kind, DialogKind::Save { .. }), "{asked:?}");
    let picked = r.dir.path().join(picked);
    pick(r, fake, &picked);
}

/// Duplicates an entity of the main scene: unsaved work.
fn edit_main(r: &mut Rig) {
    r.click_row("ent_noise", &[]);
    r.key(PKey::Char('D'), &[CTRL]);
    r.settle();
}

/// The project's refusals said (the save's check also reads the fixture's files, two of which
/// are only names).
fn refusals(r: &Rig) -> Vec<String> {
    let codes = codes(r).into_iter();
    codes.filter(|c| c.starts_with("ATL-PROJECT")).collect()
}

#[test]
fn new_scene_asks_then_opens_an_empty_scene() {
    let mut r = rig("scenes-new");
    r.click_row("ent_noise", &[]);
    r.key(PKey::Char('D'), &[CTRL]);
    r.settle();
    let edited = r.scene_text();
    r.key(PKey::Char('N'), &[CTRL]);
    r.settle();
    assert!(asked(&r), "unsaved work asks first");
    r.key(PKey::Escape, &[]);
    r.settle();
    assert_eq!(scene_path(&r), MAIN, "Cancel keeps the scene");
    assert_eq!(r.scene_text(), edited);
    assert!(!r.dir.path().join(NEW).exists(), "and makes no file");
    r.key(PKey::Char('N'), &[CTRL]);
    r.settle();
    r.key(PKey::Enter, &[]);
    r.settle();
    assert_eq!(on_disk(&r, MAIN), edited, "Save, then the new scene");
    assert_eq!(scene_path(&r), NEW, "{:?}", codes(&r));
    assert_eq!(r.entity_count(), 0);
    assert!(r.dir.path().join(NEW).is_file());
    // With nothing unsaved it opens at once, under a name not taken; the File menu has it too.
    r.key(PKey::Char('N'), &[CTRL]);
    r.settle();
    assert!(!asked(&r));
    assert_eq!(scene_path(&r), "scenes/new_scene_2.atl");
    file_item(&mut r, "studio_scene_new");
    assert_eq!(scene_path(&r), "scenes/new_scene_3.atl");
    assert_eq!(refusals(&r), Vec::<String>::new());
    // It is the scene the project opens with next time.
    let r = reopen(r);
    assert_eq!(scene_path(&r), "scenes/new_scene_3.atl");
}

#[test]
fn save_scene_as_writes_and_opens_the_copy() {
    let mut r = rig("scenes-save-as");
    let fake = fake_dialogs(&mut r);
    edit_main(&mut r);
    let edited = r.scene_text();
    let main = on_disk(&r, MAIN);
    save_as(&mut r, &fake, "scenes/b.atl");
    let asked = fake.requests().last().cloned().unwrap();
    assert_eq!(
        asked.kind,
        DialogKind::Save {
            name: "main.atl".to_owned()
        }
    );
    assert_eq!(asked.start, Some(r.dir.path().join("scenes")));
    assert_eq!(scene_path(&r), "scenes/b.atl", "{:?}", codes(&r));
    assert_eq!(on_disk(&r, "scenes/b.atl"), edited);
    assert_eq!(r.scene_text(), edited);
    assert_eq!(on_disk(&r, MAIN), main, "the original keeps its last save");
    assert!(!r.studio().shared().project.as_ref().unwrap().is_dirty());
    // A name without its extension is given `.atl`.
    save_as(&mut r, &fake, "scenes/c");
    assert_eq!(scene_path(&r), "scenes/c.atl", "{:?}", codes(&r));
    // A new scene saved as `scenes/d.atl` reopens with its entities.
    r.key(PKey::Char('N'), &[CTRL]);
    r.settle();
    let project = r.s.app_mut().shared_mut().project.as_mut().unwrap();
    project
        .run("scene.entity.create", obj(&[("name", text("Door"))]))
        .unwrap();
    r.settle();
    save_as(&mut r, &fake, "scenes/d.atl");
    let mut r = reopen(r);
    assert_eq!(scene_path(&r), "scenes/d.atl");
    assert_eq!(r.names(), ["Door"]);
    // Its own file is Save.
    let fake = fake_dialogs(&mut r);
    let project = r.s.app_mut().shared_mut().project.as_mut().unwrap();
    project
        .run("scene.entity.create", obj(&[("name", text("Gate"))]))
        .unwrap();
    r.settle();
    save_as(&mut r, &fake, "scenes/d.atl");
    assert_eq!(on_disk(&r, "scenes/d.atl"), r.scene_text());
    assert_eq!(refusals(&r), Vec::<String>::new());
    // A file that is there already is refused, and nothing changes.
    let other = on_disk(&r, OTHER);
    save_as(&mut r, &fake, OTHER);
    assert_eq!(refusals(&r), ["ATL-PROJECT-0011"]);
    assert_eq!(on_disk(&r, OTHER), other);
    assert_eq!(scene_path(&r), "scenes/d.atl");
}

#[test]
fn save_scene_as_refuses_outside_the_project() {
    let mut r = rig("scenes-save-as-out");
    let fake = fake_dialogs(&mut r);
    edit_main(&mut r);
    let edited = r.scene_text();
    let outside = std::env::temp_dir().join(format!("atlas-se8-out-{}.atl", std::process::id()));
    save_as(&mut r, &fake, &outside);
    assert!(!outside.exists());
    assert_eq!(refusals(&r), ["ATL-PROJECT-0011"]);
    // Inside the project but not a scene's name either.
    save_as(&mut r, &fake, "notes/b.txt");
    assert!(!r.dir.path().join("notes/b.txt").exists());
    assert_eq!(refusals(&r).len(), 2);
    assert_eq!(scene_path(&r), MAIN);
    assert_eq!(r.scene_text(), edited, "the work stays, unsaved");
}

#[test]
fn new_scene_key_has_no_conflict() {
    use atlas_ui::commands::{CommandCatalog, Sequence};
    // Every command of the Studio and of the open project, by its registered key.
    let r = rig("scenes-new-key");
    let catalog = r.studio().catalog_for_tests();
    let key = |id: &str| {
        let text = catalog.info(id).and_then(|i| i.shortcut.clone())?;
        Sequence::parse(&text).ok()
    };
    let want = Sequence::parse("Ctrl+N").ok();
    let holders: Vec<&str> = catalog.ids().filter(|id| key(id) == want).collect();
    assert_eq!(holders, ["studio.scene.new"]);
    assert_eq!(
        key("studio.scene.save_as"),
        None,
        "Save Scene As has no key"
    );
    assert!(catalog.info("studio.scene.save_as").is_some());
}
