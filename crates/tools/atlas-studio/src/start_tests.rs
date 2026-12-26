//! The start screen (the Hub's Projects section in the Studio, `hub.md` HS-1): the recent
//! projects at the left and the selected one at the right, selection by click and keys, open by
//! Enter, double click and Open, the missing state with Locate, the more menu (open without the
//! last scene, pin, show folder, copy path, remove with Undo), the New project view through
//! `project.create`; the console's `project.check` after a save; Play's runner with the overlay.

use std::path::{Path, PathBuf};

use atlas_platform::{ButtonState, Key as PKey, MouseButton, PlatformEvent};
use atlas_ui::UiNode;
use atlas_ui_style::component::StateFlags;

use crate::chrome::BODY;
use crate::session::{Session, ThemeChoice};
use crate::shell::Studio;
use crate::start::recent::{RecentProject, RecentProjects, RECENT_FILE};
use crate::start::view;
use crate::strings::Lang;
use crate::studio_support::{components, key, options, FRAME, SCENE};

/// A state folder of the person, deleted on drop.
pub(crate) struct State(pub(crate) PathBuf);

impl State {
    pub(crate) fn new(test: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("atlas-studio-state-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    pub(crate) fn file(&self) -> PathBuf {
        self.0.join(RECENT_FILE)
    }

    pub(crate) fn list(&self) -> RecentProjects {
        let (list, problem) = RecentProjects::load(&self.file());
        assert!(problem.is_none(), "{problem:?}");
        list
    }
}

impl Drop for State {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(crate) fn entry(path: &str, name: &str, opened: u64, pinned: bool) -> RecentProject {
    RecentProject {
        path: path.to_owned(),
        name: name.to_owned(),
        opened,
        pinned,
    }
}

pub(crate) fn text_of(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

/// The clock of the start tests: 2025-11-30 10:53 UTC.
pub(crate) const NOW: u64 = 1_764_500_000;

/// A Studio session with no project and the start screen over `state`.
pub(crate) fn start(state: &State, lang: Lang) -> Rig2 {
    let mut s = Session::studio(
        crate::tests::bridge(),
        &options((1280, 800), lang, ThemeChoice::Dark),
    );
    s.app_mut().set_components(components());
    s.app_mut().set_clock(NOW);
    s.app_mut().set_recent_file(state.file());
    let mut r = Rig2 { s };
    r.settle();
    r
}

/// The start-screen twin of [`Rig`]: the same clicks and keys with no project open.
pub(crate) struct Rig2 {
    pub(crate) s: Session<Studio>,
}

impl Rig2 {
    pub(crate) fn settle(&mut self) {
        for _ in 0..3 {
            self.s.frame(&[], FRAME);
        }
        assert!(self.s.app().fault().is_none(), "{:?}", self.s.app().fault());
    }

    pub(crate) fn node(&self, path: &[&str]) -> Option<UiNode> {
        let mut full = vec!["studio", BODY];
        full.extend_from_slice(path);
        self.s.node(&full)
    }

    pub(crate) fn click(&mut self, path: &[&str]) {
        let node = self
            .node(path)
            .unwrap_or_else(|| panic!("no node {path:?}"));
        self.click_node(node);
    }

    fn press(node_rect: atlas_ui::layout::Rect, times: usize) -> Vec<PlatformEvent> {
        let (x, y) = (
            f64::from(node_rect.x + node_rect.w / 2.0),
            f64::from(node_rect.y + node_rect.h / 2.0),
        );
        let mut events = vec![PlatformEvent::MouseMove { x, y }];
        for _ in 0..times {
            for state in [ButtonState::Pressed, ButtonState::Released] {
                events.push(PlatformEvent::MouseButton {
                    button: MouseButton::Left,
                    state,
                });
            }
        }
        events
    }

    pub(crate) fn click_node(&mut self, node: UiNode) {
        let r = self.s.host().tree().layout_abs_rect(node).unwrap();
        self.events(&Self::press(r, 1));
    }

    pub(crate) fn double_click(&mut self, path: &[&str]) {
        let node = self.node(path).unwrap_or_else(|| panic!("no {path:?}"));
        let r = self.s.host().tree().layout_abs_rect(node).unwrap();
        self.events(&Self::press(r, 2));
    }

    pub(crate) fn events(&mut self, events: &[PlatformEvent]) {
        self.s.frame(events, FRAME);
        self.s.frame(&[], FRAME);
        self.s.frame(&[], FRAME);
    }

    pub(crate) fn press_key(&mut self, k: PKey) {
        self.events(&[key(k, true), key(k, false)]);
    }

    pub(crate) fn type_line(&mut self, text: &str) {
        self.events(&[PlatformEvent::Text(text.to_owned())]);
        self.press_key(PKey::Enter);
    }

    pub(crate) fn studio(&self) -> &Studio {
        self.s.app()
    }

    /// The folder of the selected project.
    pub(crate) fn selected(&self) -> Option<String> {
        self.studio().start().and_then(|s| s.selected.clone())
    }

    /// The text of a node.
    pub(crate) fn text(&self, path: &[&str]) -> Option<String> {
        let n = self.node(path)?;
        self.s.host().tree().text(n).map(str::to_owned)
    }

    /// The opened project's folder.
    pub(crate) fn opened(&self) -> Option<PathBuf> {
        let p = self.studio().shared().project.as_ref()?;
        p.root().map(Path::to_path_buf)
    }
}

/// The node name of the row of project `name`.
pub(crate) fn row(name: &str) -> String {
    format!("{}{name}", view::ROW_PREFIX)
}

/// A project folder `name` inside `parent` (made with the data template).
pub(crate) fn project_in(parent: &Path, name: &str) -> PathBuf {
    let dir = parent.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    atlas_project::create_project(&dir).unwrap();
    std::fs::write(dir.join("scenes/main.atl"), SCENE).unwrap();
    dir
}

/// Three real projects in the state folder: `harbor` pinned and opened first, `sandbox` opened
/// last, `physics` between. The list shows harbor, sandbox, physics.
pub(crate) fn three(state: &State) -> [PathBuf; 3] {
    let dirs = [
        project_in(&state.0, "harbor"),
        project_in(&state.0, "sandbox"),
        project_in(&state.0, "physics"),
    ];
    let mut list = RecentProjects::default();
    list.touch(&text_of(&dirs[0]), "harbor", NOW - 3_600);
    list.touch(&text_of(&dirs[1]), "sandbox", NOW - 600);
    list.touch(&text_of(&dirs[2]), "physics", NOW - 7_200);
    list.toggle_pin(&text_of(&dirs[0]));
    list.save(&state.file()).unwrap();
    dirs
}

#[test]
fn start_shows_without_a_recent_file() {
    // No state folder at all: the start screen still shows, as the first run.
    let mut s = Session::studio(
        crate::tests::bridge(),
        &options((1280, 800), Lang::En, ThemeChoice::Dark),
    );
    s.settle();
    s.settle();
    assert!(s.app().start().is_some(), "a start screen in memory");
    assert!(s.node(&["studio", BODY, view::LIST]).is_some());
    assert!(s.node(&["studio", BODY, view::DETAIL]).is_some());
    assert!(
        s.node(&["studio", BODY, crate::chrome::PATH]).is_none(),
        "never the bare folder field"
    );
    // A state folder with no list file: the same, and the list is written on the first open.
    let state = State::new("nofile");
    let r = start(&state, Lang::En);
    assert!(r.studio().start().is_some_and(|s| s.first_run));
    assert!(r.node(&[view::LIST, view::HEAD]).is_some());
    assert!(!state.file().exists(), "nothing written before an open");
}

#[test]
fn start_selects_the_last_opened_project() {
    let state = State::new("select_last");
    let dirs = three(&state);
    let r = start(&state, Lang::En);
    // The pinned project is first in the list, but the last opened one is selected.
    assert_eq!(r.selected(), Some(text_of(&dirs[1])));
    assert!(r.node(&[view::LIST, view::LABEL_PINNED]).is_some());
    assert!(r.node(&[view::LIST, view::LABEL_RECENT]).is_some());
    let tree = r.s.host().tree();
    let selected = |name: &str| {
        let n = r.node(&[view::LIST, &row(name)]).unwrap();
        tree.flags(n).unwrap().contains(StateFlags::SELECTED)
    };
    assert!(selected("sandbox"));
    assert!(!selected("harbor") && !selected("physics"));
    assert_eq!(
        r.text(&[view::DETAIL, view::BLOCK, view::TITLE, view::NAME])
            .as_deref(),
        Some("sandbox")
    );
    // The list has the keyboard focus.
    let list = r.node(&[view::LIST]).and_then(|n| tree.key(n));
    assert_eq!(r.s.host().router().focused(), list);
    // With no pinned project there are no group labels.
    let state = State::new("select_nopin");
    let mut list = RecentProjects::default();
    list.touch("C:/one", "one", 5);
    list.save(&state.file()).unwrap();
    let r = start(&state, Lang::En);
    assert!(r.node(&[view::LIST, view::LABEL_PINNED]).is_none());
    assert!(r.node(&[view::LIST, view::LABEL_RECENT]).is_none());
}

#[test]
fn start_arrows_move_the_selection() {
    let state = State::new("arrows");
    let dirs = three(&state);
    let mut r = start(&state, Lang::En);
    let at = |r: &Rig2| r.selected().unwrap();
    r.press_key(PKey::Down);
    assert_eq!(at(&r), text_of(&dirs[2]), "down");
    r.press_key(PKey::Down);
    assert_eq!(at(&r), text_of(&dirs[2]), "the last row stays");
    r.press_key(PKey::Up);
    assert_eq!(at(&r), text_of(&dirs[1]), "up");
    r.press_key(PKey::Home);
    assert_eq!(at(&r), text_of(&dirs[0]), "home");
    r.press_key(PKey::Up);
    assert_eq!(at(&r), text_of(&dirs[0]), "the first row stays");
    r.press_key(PKey::End);
    assert_eq!(at(&r), text_of(&dirs[2]), "end");
    r.press_key(PKey::PageUp);
    assert_eq!(at(&r), text_of(&dirs[0]), "page up");
    r.press_key(PKey::PageDown);
    assert_eq!(at(&r), text_of(&dirs[2]), "page down");
    // A click selects and opens nothing; the right panel follows.
    r.click(&[view::LIST, &row("harbor")]);
    assert_eq!(at(&r), text_of(&dirs[0]));
    assert!(r.opened().is_none());
    assert_eq!(
        r.text(&[view::DETAIL, view::BLOCK, view::TITLE, view::NAME])
            .as_deref(),
        Some("harbor")
    );
    // The keys still move after a click.
    r.press_key(PKey::Down);
    assert_eq!(at(&r), text_of(&dirs[1]));
}

/// The width of the focus ring the node at `path` (under the body) draws.
fn ring(r: &Rig2, path: &[&str]) -> u8 {
    let n = r.node(path).unwrap_or_else(|| panic!("no {path:?}"));
    r.s.host().tree().style(n).map_or(0, |s| s.focus_ring_width)
}

#[test]
fn list_panel_draws_no_focus_ring_at_start() {
    // hub.md 11.8: the list keeps the keyboard focus, and no ring is drawn round a panel, nor on
    // a row before a key.
    let state = State::new("ring_start");
    let _dirs = three(&state);
    let r = start(&state, Lang::En);
    let tree = r.s.host().tree();
    let list = r.node(&[view::LIST]).and_then(|n| tree.key(n));
    assert_eq!(
        r.s.host().router().focused(),
        list,
        "the list has the focus"
    );
    assert_eq!(ring(&r, &[view::LIST]), 0, "a ring round the list");
    for name in ["harbor", "sandbox", "physics"] {
        assert_eq!(ring(&r, &[view::LIST, &row(name)]), 0, "{name}");
    }
}

#[test]
fn keyboard_focus_rings_the_selected_row() {
    let state = State::new("ring_key");
    let dirs = three(&state);
    let mut r = start(&state, Lang::En);
    r.press_key(PKey::Down);
    assert!(ring(&r, &[view::LIST, &row("physics")]) >= 2, "after a key");
    assert_eq!(ring(&r, &[view::LIST, &row("sandbox")]), 0);
    assert_eq!(ring(&r, &[view::LIST]), 0, "never round the panel");
    r.press_key(PKey::Up);
    assert!(ring(&r, &[view::LIST, &row("sandbox")]) >= 2, "it follows");
    assert_eq!(ring(&r, &[view::LIST, &row("physics")]), 0);
    // A click selects with no ring; the next key brings it back on the selected row.
    r.click(&[view::LIST, &row("harbor")]);
    assert_eq!(ring(&r, &[view::LIST, &row("harbor")]), 0, "after a click");
    r.press_key(PKey::Down);
    assert!(ring(&r, &[view::LIST, &row("sandbox")]) >= 2, "a key again");
    // Enter on a ringed row opens it once.
    r.press_key(PKey::Enter);
    assert_eq!(r.opened(), Some(dirs[1].clone()));
}

#[test]
fn start_enter_opens_the_selected_project() {
    let state = State::new("enter");
    let dirs = three(&state);
    let mut r = start(&state, Lang::En);
    r.press_key(PKey::Down);
    r.press_key(PKey::Enter);
    assert_eq!(r.opened(), Some(dirs[2].clone()), "the selected one");
    assert_eq!(state.list().newest().unwrap().path, text_of(&dirs[2]));
    // Open in the right panel does the same.
    r.s.app_mut().close_project();
    r.settle();
    assert_eq!(r.selected(), Some(text_of(&dirs[2])), "the last opened");
    r.click(&[view::LIST, &row("harbor")]);
    r.click(&[view::DETAIL, view::BLOCK, view::TITLE, view::OPEN]);
    assert_eq!(r.opened(), Some(dirs[0].clone()));
}

#[test]
fn start_double_click_opens() {
    let state = State::new("double");
    let dirs = three(&state);
    let mut r = start(&state, Lang::En);
    r.double_click(&[view::LIST, &row("physics")]);
    assert_eq!(r.opened(), Some(dirs[2].clone()));
}

#[test]
fn start_missing_project_shows_locate_in_place_of_open() {
    let state = State::new("missing");
    let dirs = three(&state);
    std::fs::remove_dir_all(&dirs[2]).unwrap();
    let mut r = start(&state, Lang::En);
    let title = [view::DETAIL, view::BLOCK, view::TITLE];
    // A present project: Open, and no state icon in its row.
    assert!(r.node(&[&title[..], &[view::OPEN]].concat()).is_some());
    assert!(r
        .node(&[view::LIST, &row("sandbox"), view::STATE])
        .is_none());
    // The missing one: the error icon in its row, Locate in place of Open.
    let state_icon = [view::LIST, &row("physics"), view::STATE];
    assert_eq!(r.text(&state_icon).as_deref(), Some("error"));
    r.click(&[view::LIST, &row("physics")]);
    assert!(r.node(&[&title[..], &[view::OPEN]].concat()).is_none());
    assert!(r.node(&[&title[..], &[view::LOCATE]].concat()).is_some());
    // Enter is the state's action: Locate asks for the folder; nothing opens.
    r.press_key(PKey::Enter);
    assert!(r.opened().is_none());
    assert_eq!(
        r.studio().start().unwrap().locating.as_deref(),
        Some(text_of(&dirs[2]).as_str())
    );
}

#[test]
fn start_first_run_shows_new_project() {
    let state = State::new("first_run");
    let mut r = start(&state, Lang::En);
    let block = [view::DETAIL, view::BLOCK];
    // The New project view: the folder field and Create; no way back to an empty list.
    assert!(r
        .node(&[&block[..], &[view::TITLE, view::CREATE]].concat())
        .is_some());
    assert!(
        r.node(&view::NEW_PATH_AT[1..]).is_some(),
        "the folder field"
    );
    assert!(r.node(&[view::LIST, view::HEAD, view::OPEN]).is_some());
    assert!(r.node(&[view::LIST, view::HEAD, view::BACK]).is_none());
    // Create makes the project in the typed folder and opens it.
    let dir = state.0.join("first");
    r.click(&view::NEW_PATH_AT[1..]);
    r.type_line(&text_of(&dir));
    assert_eq!(r.opened(), Some(dir.clone()));
    // With projects, New shows the same view with a way back; Escape goes back too.
    r.s.app_mut().close_project();
    r.settle();
    assert!(r
        .node(&[&block[..], &[view::TITLE, view::OPEN]].concat())
        .is_some());
    r.click(&[view::LIST, view::HEAD, view::NEW]);
    assert!(r
        .node(&[&block[..], &[view::TITLE, view::CREATE]].concat())
        .is_some());
    r.click(&[view::LIST, view::HEAD, view::BACK]);
    assert!(r
        .node(&[&block[..], &[view::TITLE, view::OPEN]].concat())
        .is_some());
    r.click(&[view::LIST, view::HEAD, view::NEW]);
    r.press_key(PKey::Escape);
    assert!(r
        .node(&[&block[..], &[view::TITLE, view::OPEN]].concat())
        .is_some());
    // Every project removed: the list shows one action, New, beside the New project panel.
    r.click(&[view::DETAIL, view::BLOCK, view::TITLE, view::MORE]);
    r.click(&[view::MORE_MENU, view::ITEM_REMOVE]);
    assert!(state.list().entries().is_empty());
    assert!(r.node(&[view::LIST, view::EMPTY, view::NEW]).is_some());
    assert!(r
        .node(&[&block[..], &[view::TITLE, view::CREATE]].concat())
        .is_some());
}

#[test]
fn start_remove_can_be_undone() {
    let state = State::new("remove_undo");
    let dirs = three(&state);
    let before = state.list();
    let mut r = start(&state, Lang::En);
    r.click(&[view::LIST, &row("harbor")]);
    r.click(&[view::DETAIL, view::BLOCK, view::TITLE, view::MORE]);
    r.click(&[view::MORE_MENU, view::ITEM_REMOVE]);
    assert!(state.list().get(&text_of(&dirs[0])).is_none(), "removed");
    assert!(
        dirs[0].join(atlas_project::MANIFEST_FILE).is_file(),
        "files stay"
    );
    assert!(r.node(&[view::LIST, &row("harbor")]).is_none());
    // The selection moves to a listed project; the notice offers Undo.
    assert_eq!(r.selected(), Some(text_of(&dirs[1])));
    r.click(&[view::LIST, view::NOTICE, view::UNDO]);
    assert_eq!(state.list(), before, "back with its pin and its time");
    assert!(r.node(&[view::LIST, view::NOTICE]).is_none());
    // Delete removes the selected one too.
    r.press_key(PKey::Delete);
    assert!(state.list().get(&text_of(&dirs[1])).is_none());
    assert!(r.node(&[view::LIST, view::NOTICE, view::UNDO]).is_some());
}

#[test]
fn start_opens_once_without_a_scene() {
    let state = State::new("noscene");
    let dirs = three(&state);
    let mut r = start(&state, Lang::En);
    r.click(&[view::DETAIL, view::BLOCK, view::TITLE, view::MORE]);
    r.click(&[view::MORE_MENU, view::ITEM_NO_SCENE]);
    assert_eq!(r.opened(), Some(dirs[1].clone()));
    let project = r.studio().shared().project.as_ref().unwrap();
    assert!(project.scene().is_none(), "no scene was opened");
    assert!(Studio::hierarchy_names(r.s.host().tree()).is_empty());
    // Only once: the next open opens the scene.
    r.s.app_mut().close_project();
    r.settle();
    r.press_key(PKey::Enter);
    let project = r.studio().shared().project.as_ref().expect("opened");
    assert!(project.scene().is_some());
    // The rest of the menu: pin, copy path.
    r.s.app_mut().close_project();
    r.settle();
    r.click(&[view::DETAIL, view::BLOCK, view::TITLE, view::PIN]);
    assert!(state.list().get(&text_of(&dirs[1])).unwrap().pinned);
    r.click(&[view::DETAIL, view::BLOCK, view::TITLE, view::MORE]);
    r.click(&[view::MORE_MENU, view::ITEM_COPY]);
    let copied = r.s.app_mut().clipboard_for_tests();
    assert_eq!(copied, Some(text_of(&dirs[1])));
}

#[test]
fn start_times_follow_the_catalogue() {
    // NOW is 2025-11-30 10:53 UTC.
    let cases = [
        (NOW - 600, "Today 10:43", "Hoy 10:43"),
        (NOW - 86_400, "Yesterday 10:53", "Ayer 10:53"),
        (NOW - 3 * 86_400, "27 Nov", "27 nov"),
        (NOW - 400 * 86_400, "26 Oct 2024", "26 oct 2024"),
    ];
    for (lang, pick) in [(Lang::En, 0), (Lang::Es, 1)] {
        let state = State::new(&format!("times_{pick}"));
        let mut list = RecentProjects::default();
        for (i, (opened, _, _)) in cases.iter().enumerate() {
            list.touch(&format!("C:/p{i}"), &format!("p{i}"), *opened);
        }
        list.save(&state.file()).unwrap();
        let r = start(&state, lang);
        for (i, case) in cases.iter().enumerate() {
            let want = if pick == 0 { case.1 } else { case.2 };
            let got = r.text(&[view::LIST, &row(&format!("p{i}")), view::TIME]);
            assert_eq!(got.as_deref(), Some(want), "{lang:?} p{i}");
        }
    }
}

#[test]
fn start_smallest_window_shows_the_list_alone() {
    let state = State::new("smallest");
    three(&state);
    let mut s = Session::studio(
        crate::tests::bridge(),
        &options((720, 480), Lang::En, ThemeChoice::Dark),
    );
    s.app_mut().set_clock(NOW);
    s.app_mut().set_recent_file(state.file());
    let mut r = Rig2 { s };
    r.settle();
    r.settle();
    assert!(r.node(&[view::LIST]).is_some());
    assert!(r.node(&[view::DETAIL]).is_none(), "the list alone");
    // The selected row grows and carries the state's action; the others do not.
    let tree = r.s.host().tree();
    let h = |name: &str| {
        let n = r.node(&[view::LIST, &row(name)]).unwrap();
        tree.layout_abs_rect(n).unwrap().h
    };
    assert!(
        h("sandbox") > h("harbor"),
        "{} {}",
        h("sandbox"),
        h("harbor")
    );
    assert!(r
        .node(&[view::LIST, &row("sandbox"), view::ACTION])
        .is_some());
    assert!(r
        .node(&[view::LIST, &row("harbor"), view::ACTION])
        .is_none());
    // Between 760 and 960 wide the right panel keeps the project block without the picture.
    let mut s = Session::studio(
        crate::tests::bridge(),
        &options((900, 600), Lang::En, ThemeChoice::Dark),
    );
    s.app_mut().set_clock(NOW);
    s.app_mut().set_recent_file(state.file());
    let mut r = Rig2 { s };
    r.settle();
    r.settle();
    assert!(r.node(&[view::DETAIL, view::BLOCK]).is_some());
    assert!(r.node(&[view::DETAIL, view::PICTURE]).is_none());
}

#[test]
fn start_strings_exist_in_en_and_es() {
    let strings = crate::strings::Strings::new().unwrap();
    let args = [
        ("name", "x"),
        ("time", "1"),
        ("day", "1"),
        ("month", "x"),
        ("year", "1"),
    ];
    for key in view::KEYS {
        for lang in [Lang::En, Lang::Es] {
            let text = strings.get(lang, key, &args);
            assert_ne!(text, *key, "{key} is missing in {lang:?}");
        }
        assert!(crate::strings::KEYS.contains(key), "{key} is not listed");
    }
    // The months, for the times.
    for m in 1..=12 {
        let key = format!("start.month.{m}");
        assert!(strings.has(Lang::En, &key) && strings.has(Lang::Es, &key));
    }
}

/// The owner's recent list of 2026-12-04 as the Hub critique saw it (`hub.md` 11.1): the engine
/// sample, three `third-person` copies under the system temp folder and a `gate` copy under the
/// engine's `target/`; with the person's own pinned project and a scratch folder pinned on
/// purpose. `{temp}`, `{repo}` and `{home}` stand for the test's folders.
const OWNER_LIST: &str = r#"//! atlas recent 1
{
  projects: [
    { path: "{repo}/samples/third-person", name: "third-person", opened: 1796332600, pinned: false },
    { path: "{temp}/claude/d1/scratchpad/third-person", name: "third-person", opened: 1796332500, pinned: false },
    { path: "{temp}/claude/d2/scratchpad/third-person", name: "third-person", opened: 1796332400, pinned: false },
    { path: "{temp}/atlas-studio-copy/third-person", name: "third-person", opened: 1796332300, pinned: false },
    { path: "{repo}/target/gate/gate", name: "gate", opened: 1796332200, pinned: false },
    { path: "{home}/games/harbor", name: "harbor", opened: 1796332100, pinned: true },
    { path: "{temp}/lab", name: "lab", opened: 1796332000, pinned: true },
  ],
}
"#;

/// The folders of the scratch tests in `state`: the system temp folder, an engine repository
/// and the person's home.
fn scratch_folders(state: &State) -> (PathBuf, PathBuf, PathBuf) {
    let (temp, repo, home) = (
        state.0.join("temp"),
        state.0.join("Atlas"),
        state.0.join("home"),
    );
    for dir in [&temp, &repo.join("crates"), &home] {
        std::fs::create_dir_all(dir).unwrap();
    }
    std::fs::write(repo.join("Cargo.toml"), "[workspace]\n").unwrap();
    (temp, repo, home)
}

/// [`start`] with `temp` as the system temporary folder.
fn start_scratch(state: &State, temp: &Path) -> Rig2 {
    let mut s = Session::studio(
        crate::tests::bridge(),
        &options((1280, 800), Lang::En, ThemeChoice::Dark),
    );
    s.app_mut().set_components(components());
    s.app_mut().set_clock(NOW);
    s.app_mut().set_scratch_folder(temp.to_path_buf());
    s.app_mut().set_recent_file(state.file());
    let mut r = Rig2 { s };
    r.settle();
    r
}

/// The paths of the list the start screen holds.
fn listed(r: &Rig2) -> Vec<String> {
    let s = r.studio().start().unwrap();
    s.recent.entries().iter().map(|e| e.path.clone()).collect()
}

#[test]
fn load_drops_unpinned_scratch_entries() {
    let state = State::new("scratch_load");
    let (temp, repo, home) = scratch_folders(&state);
    let slash = |p: &Path| text_of(p).replace('\\', "/");
    let text = OWNER_LIST
        .replace("{temp}", &slash(&temp))
        .replace("{repo}", &slash(&repo))
        .replace("{home}", &slash(&home));
    std::fs::write(state.file(), &text).unwrap();
    let r = start_scratch(&state, &temp);
    // The four scratch rows leave; the sample, the person's project and the pinned folder stay.
    let paths = listed(&r);
    assert_eq!(
        paths,
        [
            format!("{}/games/harbor", slash(&home)),
            format!("{}/lab", slash(&temp)),
            format!("{}/samples/third-person", slash(&repo)),
        ],
        "{paths:#?}"
    );
    // Loading writes nothing; the next write of the list keeps it clean.
    assert_eq!(std::fs::read_to_string(state.file()).unwrap(), text);
}

#[test]
fn opening_a_scratch_project_is_not_recorded() {
    let state = State::new("scratch_open");
    let (temp, repo, _) = scratch_folders(&state);
    let dirs = three(&state);
    let before = std::fs::read_to_string(state.file()).unwrap();
    let mut r = start_scratch(&state, &temp);
    // A copy under the temp folder and one under the engine's target/ open, and the list file
    // is left as it was.
    let copy = project_in(&temp.join("claude"), "third-person");
    let gate = project_in(&repo.join("target").join("gate"), "gate");
    for dir in [&copy, &gate] {
        r.s.app_mut().open(dir).unwrap();
        r.settle();
        assert_eq!(r.opened().as_deref(), Some(dir.as_path()));
        assert_eq!(std::fs::read_to_string(state.file()).unwrap(), before);
        r.s.app_mut().close_project();
        r.settle();
        assert_eq!(listed(&r).len(), 3, "{:?}", listed(&r));
    }
    // A project of the person's own is recorded as before.
    let own = project_in(&state.0.join("home"), "mine");
    r.s.app_mut().open(&own).unwrap();
    r.settle();
    assert_ne!(std::fs::read_to_string(state.file()).unwrap(), before);
    assert_eq!(state.list().entries().len(), dirs.len() + 1);
}

#[test]
fn pinned_scratch_project_stays() {
    let state = State::new("scratch_pinned");
    let (temp, _, _) = scratch_folders(&state);
    let lab = project_in(&temp, "lab");
    let mut list = RecentProjects::default();
    list.touch(&text_of(&lab), "lab", NOW - 600);
    list.toggle_pin(&text_of(&lab));
    list.save(&state.file()).unwrap();
    let mut r = start_scratch(&state, &temp);
    assert_eq!(listed(&r), [text_of(&lab)], "a pinned scratch folder loads");
    r.s.app_mut().open(&lab).unwrap();
    r.settle();
    // The open is recorded: the entry keeps its pin and takes the new time.
    let saved = state.list();
    let e = saved.get(&text_of(&lab)).expect("still listed");
    assert!(e.pinned);
    assert_eq!(e.opened, NOW);
}

#[test]
fn screenshot_run_writes_no_recent_list() {
    let state = State::new("scratch_shot");
    let lab = project_in(&state.0, "lab");
    let mut list = RecentProjects::default();
    list.touch(&text_of(&lab), "lab", NOW - 600);
    list.toggle_pin(&text_of(&lab));
    list.save(&state.file()).unwrap();
    let before = std::fs::read_to_string(state.file()).unwrap();
    // A pinned project would be recorded by an open; a screenshot only looks.
    let shot = crate::cli::ScreenshotOptions {
        path: state.0.join("shot.png"),
        session: options((640, 400), Lang::En, ThemeChoice::Dark),
        script: None,
        project: Some(lab.clone()),
        runner: None,
        state: Some(state.0.clone()),
    };
    let session = crate::cli::screenshot_session(&shot, crate::tests::bridge()).unwrap();
    let opened = session
        .app()
        .shared()
        .project
        .as_ref()
        .and_then(|p| p.root());
    assert_eq!(opened, Some(lab.as_path()));
    assert_eq!(std::fs::read_to_string(state.file()).unwrap(), before);
    // Without a list file, none is made either (the first session's lock goes with it).
    drop(session);
    std::fs::remove_file(state.file()).unwrap();
    let session = crate::cli::screenshot_session(&shot, crate::tests::bridge()).unwrap();
    drop(session);
    assert!(!state.file().exists());
}

#[test]
fn new_project_has_no_code_row() {
    let state = State::new("no_code");
    let r = start(&state, Lang::En);
    let block = [view::DETAIL, view::BLOCK];
    assert!(r
        .node(&[&block[..], &[view::TITLE, view::CREATE]].concat())
        .is_some());
    assert!(r.node(&[&block[..], &["prop:code"]].concat()).is_none());
    for t in atlas_cli::TEMPLATES {
        let kind = format!("t_{t}");
        assert!(r
            .node(&[&block[..], &["prop:code", view::VALUE, &kind]].concat())
            .is_none());
    }
    // Create makes the project with the default template, as `project.create` does.
    let dir = state.0.join("made");
    let mut r = r;
    r.click(&view::NEW_PATH_AT[1..]);
    r.type_line(&text_of(&dir));
    assert_eq!(r.opened(), Some(dir.clone()));
    assert!(!dir.join("Cargo.toml").exists(), "no native crate");
}

#[test]
fn code_kind_strings_are_gone_from_both_catalogues() {
    let strings = crate::strings::Strings::new().unwrap();
    for key in ["start.code", "template.data", "template.native"] {
        for lang in [Lang::En, Lang::Es] {
            assert!(!strings.has(lang, key), "{key} is still in {lang:?}");
        }
        assert!(!view::KEYS.contains(&key), "{key} is still a start key");
        assert!(
            !crate::strings::KEYS.contains(&key),
            "{key} is still listed"
        );
    }
}
