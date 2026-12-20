//! The system dialogs in the Studio (package HS-5), over the fake of `atlas-platform`: the Choose
//! button of the open field and of the New project form, and Show in folder of the Files menu and
//! of a recent project. No test opens a real dialog.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use atlas_platform::{DialogKind, Dialogs, FakeDialogs, Key as PKey};

use crate::chrome::{OPEN_POPUP, PATH};
use crate::commands::{FOLDER_CHOOSE, SHOW_IN_FOLDER};
use crate::session::Session;
use crate::shell::Studio;
use crate::start::recent::RecentProjects;
use crate::start::view;
use crate::start_tests::{project_in, start, text_of, Rig2, State};
use crate::strings::Lang;
use crate::studio_support::{CTRL, FRAME};

/// A fake given to `s`.
fn fake(s: &mut Session<Studio>) -> FakeDialogs {
    let fake = FakeDialogs::new();
    s.app_mut().set_dialogs(Dialogs::new(fake.clone()));
    for _ in 0..3 {
        s.frame(&[], FRAME);
    }
    fake
}

/// The person answers; frames run until the Studio has the answer.
#[track_caller]
fn answer(s: &mut Session<Studio>, fake: &FakeDialogs, picked: Option<&Path>) {
    fake.answer(picked.map(|p| vec![p.to_path_buf()]));
    let end = Instant::now() + Duration::from_secs(20);
    while s.app().dialog_open() {
        assert!(Instant::now() < end, "the answer never came");
        s.frame(&[], FRAME);
    }
    for _ in 0..4 {
        s.frame(&[], FRAME);
    }
    assert!(s.app().fault().is_none(), "{:?}", s.app().fault());
}

/// The argument of the file manager for `path`.
fn select(path: &Path) -> String {
    format!(
        "/select,\"{}\"",
        path.display().to_string().replace('/', "\\")
    )
}

fn codes(s: &Session<Studio>) -> Vec<String> {
    let said = &s.app().shared().diagnostics;
    said.iter().map(|d| d.code.clone()).collect()
}

fn choose_of_open(r: &Rig2) -> Option<atlas_ui::UiNode> {
    r.s.node(&["studio", OPEN_POPUP, "box", view::CHOOSE])
}

/// Presses the Choose button of the open field.
#[track_caller]
fn press_choose(r: &mut Rig2) {
    let node = choose_of_open(r).expect("Choose in the open field");
    r.click_node(node);
}

#[track_caller]
fn press_open(r: &mut Rig2) {
    r.click(&[view::ACTIONS, view::OPEN]);
}

#[test]
fn open_project_uses_the_picked_folder() {
    let state = State::new("pick_open");
    let dir = project_in(&state.0, "picked, with a comma");
    let mut r = start(&state, Lang::En);
    let fake = fake(&mut r.s);
    press_open(&mut r);
    press_choose(&mut r);
    assert!(r.studio().dialog_open());
    let asked = fake.requests();
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].kind, DialogKind::Folder);
    assert_eq!(asked[0].title, "Project folder");
    // The frames go on while the dialog is open.
    r.settle();
    assert!(r.studio().shared().project.is_none());
    answer(&mut r.s, &fake, Some(&dir));
    let project = r.studio().shared().project.as_ref().expect("opened");
    assert_eq!(project.root(), Some(dir.as_path()));
    assert_eq!(state.list().entries()[0].path, text_of(&dir));
    assert!(codes(&r.s).is_empty(), "{:?}", codes(&r.s));
    // File > Open with a project open: the same button.
    let other = project_in(&state.0, "other");
    r.events(&[
        crate::studio_support::key(CTRL, true),
        crate::studio_support::key(PKey::Char('O'), true),
    ]);
    r.events(&[
        crate::studio_support::key(PKey::Char('O'), false),
        crate::studio_support::key(CTRL, false),
    ]);
    press_choose(&mut r);
    // It starts where the person's last project is.
    assert_eq!(
        fake.requests()[1].start,
        dir.parent().map(Path::to_path_buf)
    );
    answer(&mut r.s, &fake, Some(&other));
    let project = r.studio().shared().project.as_ref().expect("opened");
    assert_eq!(project.root(), Some(other.as_path()));
}

#[test]
fn a_cancelled_choice_changes_nothing() {
    let state = State::new("pick_cancel");
    let mut r = start(&state, Lang::En);
    let fake = fake(&mut r.s);
    press_open(&mut r);
    press_choose(&mut r);
    answer(&mut r.s, &fake, None);
    assert!(r.studio().shared().project.is_none());
    assert!(codes(&r.s).is_empty(), "{:?}", codes(&r.s));
    // The typed path stays: the field is still there.
    let field = [OPEN_POPUP, "box", PATH];
    assert!(r
        .s
        .node(&["studio", field[0], field[1], field[2]])
        .is_some());
    // And a second choice works.
    press_choose(&mut r);
    assert_eq!(fake.requests().len(), 2);
}

#[test]
fn a_second_choice_while_one_is_open_is_refused() {
    let state = State::new("pick_twice");
    let mut r = start(&state, Lang::En);
    let fake = fake(&mut r.s);
    press_open(&mut r);
    press_choose(&mut r);
    press_choose(&mut r);
    assert_eq!(fake.requests().len(), 1);
    assert_eq!(codes(&r.s), ["ATL-PLATFORM-0005"]);
}

#[test]
fn a_picked_folder_with_no_project_says_so_where_it_was_asked() {
    let state = State::new("pick_none");
    let none = state.0.join("nothing");
    std::fs::create_dir_all(&none).unwrap();
    let mut r = start(&state, Lang::En);
    let fake = fake(&mut r.s);
    press_open(&mut r);
    press_choose(&mut r);
    answer(&mut r.s, &fake, Some(&none));
    assert_eq!(codes(&r.s), ["ATL-PROJECT-0004"]);
    assert!(choose_of_open(&r).is_some(), "the field is still open");
    // With a project open and the field closed meanwhile, the field opens again with the reason.
    let dir = project_in(&state.0, "one");
    press_choose(&mut r);
    answer(&mut r.s, &fake, Some(&dir));
    assert!(r.studio().shared().project.is_some());
    r.s.app_mut()
        .shared_mut()
        .run(FOLDER_CHOOSE, crate::project::obj(&[]))
        .unwrap();
    r.events(&[crate::studio_support::key(PKey::F(12), true)]);
    assert!(r.studio().dialog_open(), "the command opens it");
    answer(&mut r.s, &fake, Some(&none));
    assert!(r.studio().open_field_shown());
    assert!(r.studio().shared().project.is_some(), "the project stays");
}

#[test]
fn a_new_project_goes_in_the_picked_folder() {
    let state = State::new("pick_new");
    let dir = state.0.join("new game");
    std::fs::create_dir_all(&dir).unwrap();
    let mut r = start(&state, Lang::En);
    let fake = fake(&mut r.s);
    r.click(&[view::ACTIONS, view::NEW]);
    r.click(&[view::FORM, view::NEW_PATH]);
    r.events(&[atlas_platform::PlatformEvent::Text("C:/typed".to_owned())]);
    r.click(&[view::FORM, view::CHOOSE]);
    assert_eq!(fake.requests()[0].title, "New project folder");
    // Cancel leaves what was typed.
    answer(&mut r.s, &fake, None);
    let field = r.node(&[view::FORM, view::NEW_PATH]).unwrap();
    let shown = |r: &Rig2| r.studio().fields_text_for_tests(r.s.host().tree(), field);
    assert_eq!(shown(&r).as_deref(), Some("C:/typed"));
    r.click(&[view::FORM, view::CHOOSE]);
    answer(&mut r.s, &fake, Some(&dir));
    assert_eq!(shown(&r), Some(text_of(&dir)));
    assert!(r.studio().shared().project.is_none(), "Create makes it");
    // Create has the focus: `Enter` makes it.
    r.events(&[
        crate::studio_support::key(PKey::Enter, true),
        crate::studio_support::key(PKey::Enter, false),
    ]);
    let project = r.studio().shared().project.as_ref().expect("created");
    assert_eq!(project.root(), Some(dir.as_path()));
    assert!(codes(&r.s).is_empty(), "{:?}", codes(&r.s));
    // The next form is empty.
    r.s.app_mut().close_project();
    r.settle();
    r.click(&[view::ACTIONS, view::NEW]);
    let field = r.node(&[view::FORM, view::NEW_PATH]).unwrap();
    let shown = r.studio().fields_text_for_tests(r.s.host().tree(), field);
    assert_eq!(shown.as_deref(), Some(""));
}

#[test]
fn locate_uses_the_picked_folder() {
    let state = State::new("pick_locate");
    let moved = state.0.join("old").join("moved");
    let real = project_in(&state.0, "here");
    let mut list = RecentProjects::default();
    list.touch(&text_of(&moved), "fixture", 5);
    list.save(&state.file()).unwrap();
    let mut r = start(&state, Lang::En);
    let fake = fake(&mut r.s);
    r.click(&[view::LIST, "r0", view::LOCATE]);
    press_choose(&mut r);
    answer(&mut r.s, &fake, Some(&real));
    assert!(r.studio().shared().project.is_some(), "opened");
    assert_eq!(state.list().entries().len(), 1);
    assert_eq!(state.list().entries()[0].path, text_of(&real));
}

#[test]
fn without_dialogs_there_is_no_button() {
    let state = State::new("pick_absent");
    let dir = project_in(&state.0, "one");
    let mut list = RecentProjects::default();
    list.touch(&text_of(&dir), "one", 5);
    list.save(&state.file()).unwrap();
    let mut r = start(&state, Lang::En);
    r.click(&[view::ACTIONS, view::NEW]);
    assert!(r.node(&[view::FORM, view::NEW_PATH]).is_some());
    assert!(r.node(&[view::FORM, view::CHOOSE]).is_none());
    assert!(r.node(&[view::LIST, "r0", view::SHOW]).is_none());
    press_open(&mut r);
    assert!(choose_of_open(&r).is_none());
    let _fake = fake(&mut r.s);
    assert!(r.node(&[view::FORM, view::CHOOSE]).is_some());
    assert!(r.node(&[view::LIST, "r0", view::SHOW]).is_some());
    assert!(choose_of_open(&r).is_some());
}

#[test]
fn a_recent_project_shows_in_its_folder() {
    let state = State::new("show_recent");
    let dir = project_in(&state.0, "a, b c");
    let gone = state.0.join("gone");
    let mut list = RecentProjects::default();
    list.touch(&text_of(&dir), "one", 9);
    list.touch(&text_of(&gone), "two", 5);
    list.save(&state.file()).unwrap();
    let mut r = start(&state, Lang::En);
    let fake = fake(&mut r.s);
    assert!(r.node(&[view::LIST, "r1", view::SHOW]).is_none(), "gone");
    let show = r.node(&[view::LIST, "r0", view::SHOW]).unwrap();
    let shown = r.s.host().tree().text(show);
    assert_eq!(shown, Some("Show folder"));
    r.click(&[view::LIST, "r0", view::SHOW]);
    let launched = fake.launched();
    assert_eq!(launched.len(), 1);
    assert_eq!(launched[0].argument, select(&dir));
    // It went away since the list was shown: the reason is there, nothing starts.
    std::fs::remove_dir_all(&dir).unwrap();
    r.click(&[view::LIST, "r0", view::SHOW]);
    assert_eq!(fake.launched().len(), 1);
    assert_eq!(codes(&r.s), ["ATL-PLATFORM-0007"]);
}

#[test]
fn a_file_shows_in_its_folder() {
    let mut r = crate::files_tests::rig("show_file");
    assert!(
        !crate::files_tests::items(&mut r, "models/box.gltf").contains(&"show_in_folder"),
        "nothing to show it with"
    );
    let fake = fake(&mut r.s);
    crate::files_tests::choose(&mut r, "models/box.gltf", "show_in_folder");
    let launched = fake.launched();
    assert_eq!(launched.len(), 1);
    assert_eq!(
        launched[0].argument,
        select(&r.dir.path().join("models/box.gltf"))
    );
    // The command alone shows the project's folder.
    r.s.app_mut()
        .shared_mut()
        .run(SHOW_IN_FOLDER, crate::project::obj(&[]))
        .unwrap();
    r.key(PKey::F(12), &[]);
    assert_eq!(fake.launched()[1].argument, select(r.dir.path()));
}

#[test]
fn the_labels_fit_and_exist_in_both_languages() {
    let state = State::new("pick_labels");
    let dir = project_in(&state.0, "one");
    let mut list = RecentProjects::default();
    list.touch(&text_of(&dir), "one", 5);
    list.save(&state.file()).unwrap();
    let mut words = Vec::new();
    for lang in [Lang::En, Lang::Es] {
        let mut r = start(&state, lang);
        let _fake = fake(&mut r.s);
        r.click(&[view::ACTIONS, view::NEW]);
        for path in [
            &[view::FORM, view::CHOOSE][..],
            &[view::LIST, "r0", view::SHOW][..],
        ] {
            let node = r.node(path).unwrap();
            let tree = r.s.host().tree();
            words.push(tree.text(node).unwrap().to_owned());
            let button = tree.layout_abs_rect(node).unwrap();
            let row = tree.layout_abs_rect(tree.parent(node).unwrap()).unwrap();
            assert!(button.x >= row.x && button.x + button.w <= row.x + row.w + 0.5);
        }
        press_open(&mut r);
        let node = choose_of_open(&r).unwrap();
        let tree = r.s.host().tree();
        let button = tree.layout_abs_rect(node).unwrap();
        let popup = r.s.node(&["studio", OPEN_POPUP]).unwrap();
        let popup = tree.layout_abs_rect(popup).unwrap();
        assert!(button.y + button.h <= popup.y + popup.h, "inside the popup");
    }
    assert_ne!(words[0], words[2]);
    assert_ne!(words[1], words[3]);
    assert!(words.iter().all(|w| !w.contains('.')), "{words:?}");
}

#[test]
fn the_dialog_starts_where_the_moved_project_was() {
    let state = State::new("pick_start");
    let parent = state.0.join("old");
    std::fs::create_dir_all(&parent).unwrap();
    let mut list = RecentProjects::default();
    list.touch(&text_of(&parent.join("moved")), "fixture", 5);
    list.save(&state.file()).unwrap();
    let mut r = start(&state, Lang::En);
    let fake = fake(&mut r.s);
    r.click(&[view::LIST, "r0", view::LOCATE]);
    press_choose(&mut r);
    assert_eq!(fake.requests()[0].start, Some(PathBuf::from(&parent)));
}

#[test]
fn the_start_screen_with_dialogs_matches_its_golden_screenshot() {
    let state = State::new("pick_golden");
    let mut list = RecentProjects::default();
    list.touch("C:/work/harbor-demo", "harbor-demo", 1_764_300_000);
    list.save(&state.file()).unwrap();
    let mut r = start(&state, Lang::Es);
    r.s.app_mut().set_recent_probe(|_| true, |_| None);
    let _fake = fake(&mut r.s);
    r.click(&[view::ACTIONS, view::NEW]);
    press_open(&mut r);
    r.s.settle();
    crate::tests::golden("studio_start_dialogs_es_dark", &r.s.png());
}
