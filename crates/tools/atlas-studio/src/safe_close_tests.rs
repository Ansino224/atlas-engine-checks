//! Leaving unsaved work (package SA-5, findings 17, 18, 54 and 61 of the Studio audit of
//! 2026-12-02): closing the window, opening another project and opening another scene ask Save,
//! Discard or Cancel; a failed save keeps everything open and says why; a project that does not
//! open keeps the open one and says why; one folder is one recent project.

use std::path::{Path, PathBuf};

use atlas_platform::{ButtonState, Key as PKey, MouseButton, PlatformEvent};
use atlas_reflect::Value;
use atlas_ui::UiNode;

use crate::chrome::{BODY, OPEN_POPUP};
use crate::project::{obj, text};
use crate::session::{Session, ThemeChoice};
use crate::shell::Studio;
use crate::start::recent::{RecentProjects, RECENT_FILE};
use crate::start::view;
use crate::strings::Lang;
use crate::studio_support::{components, key, options, Folder, Rig, CTRL, FRAME, SCENE, SHIFT};

/// The dialog under the window's root, its box and its row of buttons.
const DIALOG: &str = "leave";
const ACTIONS: [&str; 3] = [DIALOG, "box", "actions"];
/// The reason a save or an open gave, in the dialog, the open field and the start screen.
const REASON: &str = "reason";
/// The command that opens another scene of the project.
const SCENE_OPEN: &str = "studio.scene.open";

fn at(r: &Rig, path: &[&str]) -> Option<UiNode> {
    let root = r.tree().root()?;
    r.under(root, path)
}

fn text_at(r: &Rig, path: &[&str]) -> Option<String> {
    at(r, path).and_then(|n| r.tree().text(n).map(str::to_owned))
}

/// The lines of the reason at `path`, as one text.
fn reason_at(r: &Rig, path: &[&str]) -> Option<String> {
    at(r, path).map(|n| lines_of(r.tree(), n))
}

fn lines_of(tree: &atlas_ui::UiTree, node: UiNode) -> String {
    let lines: Vec<&str> = tree.children(node).filter_map(|n| tree.text(n)).collect();
    lines.join(" ")
}

/// A button of the dialog.
fn answer(r: &Rig, name: &str) -> UiNode {
    let path: Vec<&str> = ACTIONS.into_iter().chain([name]).collect();
    at(r, &path).unwrap_or_else(|| panic!("no {name}"))
}

/// The dialog is open (declared and shown).
fn asked(r: &Rig) -> bool {
    at(r, &[DIALOG]).is_some_and(|n| r.tree().is_visible(n) == Some(true))
}

fn mouse(pressed: bool) -> PlatformEvent {
    PlatformEvent::MouseButton {
        button: MouseButton::Left,
        state: if pressed {
            ButtonState::Pressed
        } else {
            ButtonState::Released
        },
    }
}

/// A click on a button of the dialog; whether the host was asked to end.
fn press_answer(r: &mut Rig, name: &str) -> bool {
    let (x, y) = r.centre(answer(r, name));
    let (x, y) = (f64::from(x), f64::from(y));
    closes(
        r,
        &[PlatformEvent::MouseMove { x, y }, mouse(true), mouse(false)],
    )
}

/// Runs a Studio command as a menu or an agent does.
fn run(r: &mut Rig, id: &str, args: &[(&str, Value)]) {
    let _ = r.s.app_mut().shared_mut().run(id, obj(args));
    // The shell takes queued commands with the next input (L-studio-59).
    for x in [600.0, 610.0] {
        r.events(&[PlatformEvent::MouseMove { x, y: 5.0 }]);
    }
    r.settle();
}

/// Frames with these events; whether the host was asked to end.
fn closes(r: &mut Rig, events: &[PlatformEvent]) -> bool {
    let mut any = r.s.frame(events, FRAME).close_requested;
    for _ in 0..3 {
        any |= r.s.frame(&[], FRAME).close_requested;
    }
    assert_eq!(r.studio().fault(), None);
    any
}

fn dirty(r: &Rig) -> bool {
    let p = r.studio().shared().project.as_ref();
    p.is_some_and(crate::project::Project::is_dirty)
}

fn edit(r: &mut Rig) -> String {
    r.click_row("ent_gamma", &[]);
    r.key(PKey::Delete, &[]);
    r.settle();
    assert!(dirty(r));
    r.scene_text()
}

fn on_disk(dir: &Path) -> String {
    std::fs::read_to_string(dir.join("scenes/main.atl")).unwrap()
}

fn root(r: &Rig) -> Option<PathBuf> {
    let p = r.studio().shared().project.as_ref()?;
    p.root().map(Path::to_path_buf)
}

fn ctrl_q() -> [PlatformEvent; 4] {
    [
        key(CTRL, true),
        key(PKey::Char('Q'), true),
        key(PKey::Char('Q'), false),
        key(CTRL, false),
    ]
}

fn tap(k: PKey) -> [PlatformEvent; 2] {
    [key(k, true), key(k, false)]
}

/// Whether the next open of `dir` offers work left behind.
fn recovery_offered(dir: &Path) -> bool {
    let mut s = Session::studio(
        crate::tests::bridge(),
        &options((1280, 720), Lang::En, ThemeChoice::Dark),
    );
    s.app_mut().set_components(components());
    s.app_mut().open(dir).unwrap();
    s.app().shared().recovery.is_some()
}

fn codes(s: &Studio) -> Vec<String> {
    let all = &s.shared().diagnostics;
    all.iter().map(|d| d.code.clone()).collect()
}

/// Types `path` into the open field and presses Enter.
fn open_path(r: &mut Rig, path: &Path) {
    let popup = at(r, &[OPEN_POPUP]).unwrap();
    if r.tree().is_visible(popup) != Some(true) {
        r.key(PKey::Char('O'), &[CTRL]);
    }
    r.key(PKey::Char('A'), &[CTRL]);
    r.type_text(&path.to_string_lossy());
    r.key(PKey::Enter, &[]);
    r.settle();
}

/// The reason by the open field, while it is shown.
fn field_reason(r: &Rig) -> Option<String> {
    let popup = at(r, &[OPEN_POPUP])?;
    if r.tree().is_visible(popup) != Some(true) {
        return None;
    }
    reason_at(r, &[OPEN_POPUP, "box", REASON])
}

fn text_of(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

/// File > Close Project by its key (SE-1).
fn ctrl_shift_q(r: &mut Rig) {
    r.key(PKey::Char('Q'), &[CTRL, SHIFT]);
    r.settle();
}

/// No project is open and the start screen's list is shown.
fn start_shown(r: &Rig) -> bool {
    r.studio().shared().project.is_none() && at(r, &[BODY, view::LIST]).is_some()
}

/// Chooses the item `name` of the File menu.
fn file_item(r: &mut Rig, name: &str) {
    let file = r.s.node(&["studio", "header", "menubar", "file"]);
    r.click_node(file.expect("the File menu"), &[]);
    let item =
        r.s.node(&["studio", "header", "menubar", "file_menu", name]);
    r.click_node(item.unwrap_or_else(|| panic!("no {name}")), &[]);
    r.settle();
}

/// Damages the manifest of the project in `dir`.
fn break_manifest(dir: &Path) {
    let file = dir.join(atlas_project::MANIFEST_FILE);
    std::fs::write(file, "//! atlas project 1\n{ name: \n").unwrap();
}

#[test]
fn closing_with_unsaved_work_asks() {
    // Nothing unsaved: Quit closes at once.
    let mut r = Rig::new("close-clean");
    assert!(closes(&mut r, &ctrl_q()));

    // Cancel (Escape) keeps the work and the Studio.
    let mut r = Rig::new("close-ask");
    let edited = edit(&mut r);
    assert!(!closes(&mut r, &ctrl_q()), "it asks first");
    assert!(asked(&r));
    let save = answer(&r, "save");
    assert_eq!(
        r.s.host().router().focused(),
        r.tree().key(save),
        "Enter saves"
    );
    // It is modal: no other shortcut runs under it, no press goes behind it.
    r.key(PKey::Char('Z'), &[CTRL]);
    r.key(PKey::Char('K'), &[CTRL]);
    assert!(!r.studio().palette_open());
    r.click_row("ent_alpha", &[]);
    assert!(r.selected().is_empty(), "{:?}", r.selected());
    assert!(asked(&r), "a press outside the box keeps it");
    assert_eq!(r.scene_text(), edited);
    assert!(!closes(&mut r, &tap(PKey::Escape)));
    assert!(!asked(&r));
    assert!(dirty(&r));
    assert_eq!(r.scene_text(), edited);
    // The Cancel button does the same, from File > Quit.
    let file =
        r.s.node(&["studio", "header", "menubar", "file"])
            .expect("the File menu");
    r.click_node(file, &[]);
    let quit =
        r.s.node(&["studio", "header", "menubar", "file_menu", "studio_quit"])
            .expect("Quit");
    r.click_node(quit, &[]);
    r.settle();
    assert!(asked(&r), "File > Quit asks");
    assert!(!press_answer(&mut r, "cancel"));
    assert!(!asked(&r) && dirty(&r));
    // Enter saves and closes.
    closes(&mut r, &ctrl_q());
    assert!(closes(&mut r, &tap(PKey::Enter)), "Enter saves and closes");
    assert_eq!(on_disk(r.dir.path()), edited);
    assert!(!recovery_offered(r.dir.path()));

    // Discard closes with the file as it was, and the work is not offered again. The words are
    // the catalogue's, in Spanish too.
    let mut r = Rig::with(
        "close-discard",
        SCENE,
        (1280, 720),
        Lang::Es,
        ThemeChoice::Light,
    );
    edit(&mut r);
    closes(&mut r, &ctrl_q());
    for name in ["save", "discard", "cancel"] {
        let key = format!("cmd.studio.leave.{name}");
        let want = r.studio().shared().text(&key, &[]);
        assert_ne!(want, key);
        assert_eq!(r.tree().text(answer(&r, name)), Some(want.as_str()));
    }
    let title = r
        .studio()
        .shared()
        .text("leave.title", &[("name", "fixture")]);
    assert!(title.contains("fixture"), "{title}");
    assert_eq!(text_at(&r, &[DIALOG, "box", "title"]), Some(title));
    assert!(press_answer(&mut r, "discard"));
    assert_eq!(on_disk(r.dir.path()), SCENE);
    assert!(!recovery_offered(r.dir.path()), "discarded for good");
}

#[test]
fn opening_another_project_or_scene_asks() {
    let other = Folder::project("leave-other", SCENE);
    let mut r = Rig::new("leave-open");
    let edited = edit(&mut r);
    let first = root(&r);
    open_path(&mut r, other.path());
    assert!(asked(&r));
    assert_eq!(root(&r), first, "still open");
    closes(&mut r, &tap(PKey::Escape));
    assert_eq!((root(&r), r.scene_text()), (first, edited.clone()));
    open_path(&mut r, other.path());
    press_answer(&mut r, "save");
    assert_eq!(root(&r).as_deref(), Some(other.path()));
    assert_eq!(on_disk(r.dir.path()), edited);
    assert!(!dirty(&r));

    // Another scene of the project.
    let mut r = Rig::new("leave-scene");
    std::fs::write(
        r.dir.path().join("scenes/other.atl"),
        "//! atlas scene 1\n{ entities: [ { id: \"ent_other\", name: \"Other\" } ] }\n",
    )
    .unwrap();
    let open = |r: &mut Rig, path: &str| run(r, SCENE_OPEN, &[("path", text(path))]);
    let edited = edit(&mut r);
    open(&mut r, "scenes/main.atl");
    assert!(!asked(&r), "the scene that is open stays as it is");
    open(&mut r, "scenes/other.atl");
    assert!(asked(&r));
    assert_eq!(r.names(), ["World", "Alpha", "Beta"]);
    closes(&mut r, &tap(PKey::Escape));
    assert_eq!(r.scene_text(), edited);
    open(&mut r, "scenes/other.atl");
    press_answer(&mut r, "discard");
    assert_eq!(r.names(), ["Other"]);
    assert!(!dirty(&r));
    assert_eq!(on_disk(r.dir.path()), SCENE);
    open(&mut r, "scenes/main.atl");
    assert!(!asked(&r), "nothing unsaved");
    assert_eq!(r.names(), ["World", "Alpha", "Beta", "Gamma"]);
    // A scene that does not read keeps the open one, unsaved work and all.
    let edited = edit(&mut r);
    open(&mut r, "scenes/none.atl");
    press_answer(&mut r, "discard");
    assert_eq!(r.scene_text(), edited);
    assert!(
        codes(r.studio()).iter().any(|c| c.starts_with("ATL-")),
        "{:?}",
        codes(r.studio())
    );
    // Saved first, then opened.
    open(&mut r, "scenes/other.atl");
    press_answer(&mut r, "save");
    assert_eq!(r.names(), ["Other"]);
    assert_eq!(on_disk(r.dir.path()), edited);
}

#[test]
fn a_failed_save_on_close_keeps_the_studio_open() {
    let mut r = Rig::new("close-failed");
    let edited = edit(&mut r);
    // The file changed under the session: the save is refused.
    let outside = SCENE.replace("World", "Outside");
    std::fs::write(r.dir.path().join("scenes/main.atl"), &outside).unwrap();
    assert!(!closes(&mut r, &ctrl_q()));
    assert!(reason_at(&r, &[DIALOG, "box", REASON]).is_none());
    assert!(
        !closes(&mut r, &tap(PKey::Enter)),
        "a failed save closes nothing"
    );
    assert!(asked(&r), "the question stays");
    let reason = reason_at(&r, &[DIALOG, "box", REASON]).expect("the reason");
    assert!(reason.contains("ATL-PROJECT-0009"), "{reason}");
    assert!(codes(r.studio()).contains(&"ATL-PROJECT-0009".to_owned()));
    assert_eq!(r.scene_text(), edited, "the work is there");
    assert!(dirty(&r));
    assert_eq!(on_disk(r.dir.path()), outside, "nothing was written");
    closes(&mut r, &tap(PKey::Escape));
    assert!(!asked(&r));
    // The reason is gone when it asks again.
    closes(&mut r, &ctrl_q());
    assert!(asked(&r));
    assert!(reason_at(&r, &[DIALOG, "box", REASON]).is_none());
    closes(&mut r, &tap(PKey::Escape));
    // Opening another project: the same.
    let other = Folder::project("close-failed-other", SCENE);
    let first = root(&r);
    open_path(&mut r, other.path());
    closes(&mut r, &tap(PKey::Enter));
    assert!(asked(&r));
    assert_eq!((root(&r), r.scene_text()), (first, edited));
}

#[test]
fn the_window_close_event_asks_too() {
    let close = [PlatformEvent::CloseRequested];
    let mut r = Rig::new("event-clean");
    assert!(closes(&mut r, &close), "nothing unsaved: it closes");
    assert!(
        r.studio().shared().project.is_none(),
        "the project is closed"
    );

    let mut r = Rig::new("event-ask");
    let edited = edit(&mut r);
    assert!(!closes(&mut r, &close));
    assert!(asked(&r));
    assert!(!closes(&mut r, &close), "a second close asks once");
    assert!(asked(&r));
    closes(&mut r, &tap(PKey::Escape));
    assert!(!asked(&r) && dirty(&r));
    // Over an open popup too: the question is the one that answers.
    r.key(PKey::Char('K'), &[CTRL]);
    assert!(!closes(&mut r, &close));
    assert!(asked(&r) && !r.studio().palette_open());
    assert!(closes(&mut r, &tap(PKey::Enter)));
    assert_eq!(on_disk(r.dir.path()), edited);

    // While a game has the input the game gives it back, so the keys answer the question.
    let mut r = Rig::new("event-game");
    edit(&mut r);
    let fake = crate::play::tests::Shared::default();
    r.s.app_mut()
        .set_launcher(Box::new(crate::play::tests::FakeLauncher(fake.clone())));
    r.key(PKey::F(5), &[]);
    fake.borrow_mut()
        .pending
        .push("atlas run: started fixture scene scenes/main.atl entities 3".into());
    r.settle();
    let (w, h) = *fake.borrow().sizes.last().unwrap();
    fake.borrow_mut().frames.push(crate::play::view::Frame {
        width: w,
        height: h,
        tick: 1,
        pixels: vec![1; usize::try_from(w * h * 4).unwrap()],
        pointer: false,
    });
    r.settle();
    let rect = r.studio().game_rect(r.tree()).unwrap();
    r.events(&[
        PlatformEvent::MouseMove {
            x: f64::from(rect.x + rect.w / 2),
            y: f64::from(rect.y + rect.h / 2),
        },
        mouse(true),
        mouse(false),
    ]);
    assert!(r.studio().game_has_input());
    assert!(!closes(&mut r, &close));
    assert!(asked(&r));
    assert!(!r.studio().game_has_input(), "the keys are the question's");
    closes(&mut r, &tap(PKey::Escape));
    assert!(!asked(&r));
}

#[test]
fn a_wrong_project_keeps_the_open_one_and_says_why() {
    let mut r = Rig::new("wrong-path");
    let first = root(&r);
    let dir = r.dir.path().to_path_buf();
    let names = ["World", "Alpha", "Beta", "Gamma"];
    // A folder that is not there.
    open_path(&mut r, &dir.join("nothing here"));
    assert_eq!(root(&r), first, "the project stays");
    assert_eq!(r.names(), names);
    let reason = field_reason(&r).expect("the reason is by the field");
    assert!(reason.contains("ATL-PROJECT-0004"), "{reason}");
    // Closed and opened again, the reason is gone.
    r.key(PKey::Escape, &[]);
    r.key(PKey::Escape, &[]);
    r.settle();
    r.key(PKey::Char('O'), &[CTRL]);
    assert!(field_reason(&r).is_none());
    // Closing the field without Enter opens nothing.
    r.type_text("half typed");
    let told = codes(r.studio()).len();
    r.key(PKey::Escape, &[]);
    r.key(PKey::Escape, &[]);
    r.settle();
    assert_eq!(root(&r), first);
    assert_eq!(codes(r.studio()).len(), told);
    // Nor does a press elsewhere that closes the field over a good path.
    let good = Folder::project("wrong-good", SCENE);
    r.key(PKey::Char('O'), &[CTRL]);
    r.key(PKey::Char('A'), &[CTRL]);
    r.type_text(&text_of(good.path()));
    r.events(&[
        PlatformEvent::MouseMove { x: 600.0, y: 600.0 },
        mouse(true),
        mouse(false),
    ]);
    r.settle();
    assert_eq!(root(&r), first, "only Enter opens");
    // A broken manifest, and a project whose scene does not read.
    let broken = Folder::project("wrong-broken", SCENE);
    let manifest = broken.path().join(atlas_project::MANIFEST_FILE);
    let good = std::fs::read_to_string(&manifest).unwrap();
    break_manifest(broken.path());
    open_path(&mut r, broken.path());
    assert_eq!(root(&r), first);
    let reason = field_reason(&r).expect("the reason");
    assert!(reason.contains("ATL-FORMAT-"), "{reason}");
    std::fs::write(&manifest, good).unwrap();
    std::fs::write(
        broken.path().join("scenes/main.atl"),
        "//! atlas scene 1\n{ [",
    )
    .unwrap();
    open_path(&mut r, broken.path());
    assert_eq!(root(&r), first);
    assert_eq!(r.names(), names);
    let reason = field_reason(&r).expect("the reason");
    assert!(reason.contains("ATL-"), "{reason}");
    r.key(PKey::Escape, &[]);
    r.key(PKey::Escape, &[]);
    // Unsaved work is not lost to a project that then does not open, whatever the answer.
    let edited = edit(&mut r);
    open_path(&mut r, broken.path());
    assert!(asked(&r));
    press_answer(&mut r, "discard");
    assert_eq!((root(&r), r.scene_text()), (first, edited.clone()));
    assert!(field_reason(&r).is_some(), "it says why");
    r.key(PKey::Escape, &[]);
    r.key(PKey::Escape, &[]);
    // The project is whole: it saves, and it still holds its folder.
    r.key(PKey::Char('S'), &[CTRL]);
    r.settle();
    assert_eq!(on_disk(&dir), edited);
    let held = crate::project::Project::open(&dir, components()).unwrap_err();
    assert!(held.to_string().starts_with("ATL-PROJECT-0003"), "{held}");
    // The folder that is open stays open, whatever its files say now and however it is spelled.
    let edited = {
        r.click_row("ent_alpha", &[]);
        r.key(PKey::Delete, &[]);
        r.scene_text()
    };
    open_path(&mut r, &dir.join("."));
    assert!(!asked(&r), "nothing to leave for");
    assert_eq!(
        (root(&r), r.scene_text()),
        (Some(dir.clone()), edited.clone())
    );
    break_manifest(&dir);
    open_path(&mut r, &dir.join("."));
    assert!(!asked(&r));
    assert_eq!((root(&r), r.scene_text()), (Some(dir), edited));
}

#[test]
fn the_start_screen_says_why_a_project_did_not_open() {
    let state = std::env::temp_dir().join(format!("atlas-studio-wrong-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&state);
    std::fs::create_dir_all(&state).unwrap();
    let gone = text_of(&state.join("gone"));
    let mut list = RecentProjects::default();
    list.touch(&gone, "gone", 3);
    list.save(&state.join(RECENT_FILE)).unwrap();
    let mut s = Session::studio(
        crate::tests::bridge(),
        &options((1280, 720), Lang::En, ThemeChoice::Dark),
    );
    s.app_mut().set_recent_file(state.join(RECENT_FILE));
    s.settle();
    let ask = |s: &mut Session<Studio>, id: &str, args: Value| {
        let _ = s.app_mut().shared_mut().run(id, args);
        for x in [10.0, 20.0] {
            s.frame(&[PlatformEvent::MouseMove { x, y: 400.0 }], FRAME);
        }
        s.settle();
    };
    ask(
        &mut s,
        crate::commands::RECENT_OPEN,
        obj(&[("path", text(&gone))]),
    );
    let n = s
        .node(&["studio", BODY, view::DETAIL, view::BLOCK, REASON])
        .expect("the reason");
    let shown = lines_of(s.host().tree(), n);
    assert!(shown.contains("ATL-PROJECT-0004"), "{shown}");
    // Asking for something else takes the reason away.
    ask(&mut s, crate::commands::PROJECT_NEW, obj(&[]));
    assert!(s
        .node(&["studio", BODY, view::DETAIL, view::BLOCK, REASON])
        .is_none());
    drop(s);
    let _ = std::fs::remove_dir_all(&state);
}

#[test]
fn one_folder_is_one_recent_project() {
    let dir = Folder::project("one-folder", SCENE);
    let plain = text_of(dir.path());
    let dotted = text_of(&dir.path().join("scenes").join(".."));
    let slashed = format!("{plain}/./");
    let mut list = RecentProjects::default();
    list.touch(&dotted, "fixture", 10);
    let shown = list.entries()[0].path.clone();
    assert!(list.toggle_pin(&shown));
    list.touch("P:/another", "another", 15);
    list.touch(&plain, "fixture", 20);
    list.touch(&slashed, "fixture", 30);
    let same: Vec<_> = list
        .entries()
        .iter()
        .filter(|e| e.name == "fixture")
        .collect();
    assert_eq!(same.len(), 1, "{:?}", list.entries());
    assert!(same[0].pinned, "it keeps its pin");
    assert_eq!(same[0].opened, 30);
    if cfg!(windows) {
        list.touch(&plain.to_uppercase().replace('\\', "/"), "fixture", 40);
        assert_eq!(list.entries().len(), 2, "{:?}", list.entries());
    }
    // A list written before holds both spellings: read, it has one, with the pin and the newest
    // time; a folder that is not there is compared by its text.
    let file = dir.path().join("recent.atl");
    let body = format!(
        "//! atlas recent 1\n{{ projects: [ {{ path: {slashed:?}, name: \"fixture\", opened: 5, pinned: false }}, {{ path: {plain:?}, name: \"fixture\", opened: 2, pinned: true }}, {{ path: \"P:/gone\", name: \"gone\", opened: 1, pinned: false }} ] }}\n"
    );
    std::fs::write(&file, body).unwrap();
    let (read, problem) = RecentProjects::load(&file);
    assert!(problem.is_none(), "{problem:?}");
    assert_eq!(read.entries().len(), 2, "{:?}", read.entries());
    assert!(read.entries()[0].pinned);
    assert_eq!(read.entries()[0].opened, 5);
    // The Studio writes a path in full, so the list means the same from any folder.
    let full = crate::start::recent::full_path(Path::new("relative/project"));
    assert!(full.is_absolute(), "{full:?}");
    let state = std::env::temp_dir().join(format!("atlas-studio-one-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&state);
    let mut s = Session::studio(
        crate::tests::bridge(),
        &options((1280, 720), Lang::En, ThemeChoice::Dark),
    );
    s.app_mut().set_recent_file(state.join(RECENT_FILE));
    for spelled in [&slashed, &plain, &dotted] {
        s.app_mut().open(Path::new(spelled)).unwrap();
        s.settle();
        s.app_mut().close_project();
    }
    let (written, _) = RecentProjects::load(&state.join(RECENT_FILE));
    assert_eq!(written.entries().len(), 1, "{:?}", written.entries());
    let _ = std::fs::remove_dir_all(&state);
    // Locate onto a folder the list already has leaves one entry.
    let mut list = RecentProjects::default();
    list.touch(&plain, "fixture", 1);
    list.touch("P:/moved", "moved", 2);
    let moved = list.entries()[0].path.clone();
    list.locate(&moved, Path::new(&slashed)).unwrap();
    assert_eq!(list.entries().len(), 1, "{:?}", list.entries());
}

#[test]
fn close_project_shows_the_start_screen() {
    let mut r = Rig::new("close-project-start");
    ctrl_shift_q(&mut r);
    assert!(start_shown(&r), "the key closes to the start screen");
    // From the File menu too, and nothing of the closed project is left behind.
    let dir = r.dir.path().to_path_buf();
    r.s.app_mut().open(&dir).unwrap();
    r.settle();
    r.key(PKey::Char('S'), &[CTRL, SHIFT]);
    r.click_row("ent_gamma", &[]);
    assert!(!r.studio().shared().versions.is_empty());
    file_item(&mut r, "studio_project_close");
    assert!(start_shown(&r));
    let shared = r.studio().shared();
    assert!(shared.versions.is_empty() && shared.selection.primary().is_none());
}

#[test]
fn close_project_asks_about_unsaved_work() {
    let mut r = Rig::new("close-project-ask");
    let edited = edit(&mut r);
    let first = root(&r);
    ctrl_shift_q(&mut r);
    assert!(asked(&r));
    assert_eq!(root(&r), first, "open while it asks");
    assert!(!press_answer(&mut r, "save"), "the window stays");
    assert!(start_shown(&r));
    assert_eq!(on_disk(r.dir.path()), edited);
}

#[test]
fn close_project_cancel_keeps_the_project() {
    let mut r = Rig::new("close-project-cancel");
    let edited = edit(&mut r);
    let first = root(&r);
    ctrl_shift_q(&mut r);
    assert!(!press_answer(&mut r, "cancel"));
    assert_eq!((root(&r), r.scene_text()), (first.clone(), edited.clone()));
    assert!(dirty(&r));
    // Escape is Cancel too; Discard closes with the file as it was, for good.
    ctrl_shift_q(&mut r);
    closes(&mut r, &tap(PKey::Escape));
    assert_eq!((root(&r), r.scene_text()), (first, edited));
    ctrl_shift_q(&mut r);
    assert!(!press_answer(&mut r, "discard"));
    assert!(start_shown(&r));
    assert_eq!(on_disk(r.dir.path()), SCENE);
    assert!(!recovery_offered(r.dir.path()));
}

#[test]
fn close_project_releases_the_session_lock() {
    let mut r = Rig::new("close-project-lock");
    let held = crate::project::Project::open(r.dir.path(), components()).unwrap_err();
    assert!(held.to_string().starts_with("ATL-PROJECT-0003"), "{held}");
    ctrl_shift_q(&mut r);
    assert!(start_shown(&r));
    assert!(crate::project::Project::open(r.dir.path(), components()).is_ok());
}

#[test]
fn close_project_stops_a_live_run() {
    use crate::play::PlayState;
    let mut r = Rig::new("close-project-run");
    let fake = crate::play::tests::Shared::default();
    r.s.app_mut()
        .set_launcher(Box::new(crate::play::tests::FakeLauncher(fake.clone())));
    r.key(PKey::F(5), &[]);
    fake.borrow_mut()
        .pending
        .push("atlas run: started fixture scene scenes/main.atl entities 3".into());
    r.settle();
    assert_eq!(r.studio().shared().play.state(), PlayState::Running);
    // A runner that honours Stop ends when its input closes.
    fake.borrow_mut().stops_on_close = true;
    ctrl_shift_q(&mut r);
    assert!(start_shown(&r));
    assert!(fake.borrow().closed, "Stop was asked");
    assert_eq!(r.studio().shared().play.state(), PlayState::Stopped);
}

#[test]
fn close_project_selects_it_on_the_start_screen() {
    let state =
        std::env::temp_dir().join(format!("atlas-studio-close-select-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&state);
    let mut list = RecentProjects::default();
    list.touch(&text_of(&state.join("newer")), "newer", 100);
    list.save(&state.join(RECENT_FILE)).unwrap();
    let mut r = Rig::new("close-project-select");
    r.s.app_mut().set_recent_file(state.join(RECENT_FILE));
    r.s.app_mut().set_clock(5);
    let dir = r.dir.path().to_path_buf();
    r.s.app_mut().open(&dir).unwrap();
    r.settle();
    ctrl_shift_q(&mut r);
    assert!(start_shown(&r));
    let start = r.studio().start().unwrap();
    let selected = start.selected_entry().map(|e| e.name.as_str());
    assert_eq!(selected, Some("fixture"), "{:?}", start.recent.entries());
    assert!(!start.form, "the list, not the New project view");
    let _ = std::fs::remove_dir_all(&state);
}
