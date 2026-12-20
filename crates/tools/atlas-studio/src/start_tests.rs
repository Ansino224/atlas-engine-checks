//! The start screen (Jasper lesson 1, adapted): the recent projects of the person, New project
//! through `project.create`, Open, locate a moved project and open without the last scene; the
//! console's `project.check` after a save; Play's runner with the debug overlay.

use std::path::{Path, PathBuf};

use atlas_platform::{ButtonState, Key as PKey, MouseButton, PlatformEvent};
use atlas_ui::UiNode;

use crate::chrome::BODY;
use crate::session::{Session, ThemeChoice};
use crate::shell::Studio;
use crate::start::recent::{RecentProject, RecentProjects, RECENT_FILE};
use crate::start::view;
use crate::strings::Lang;
use crate::studio_support::{components, key, options, Folder, Rig, FRAME, SCENE};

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

fn entry(path: &str, name: &str, opened: u64, pinned: bool) -> RecentProject {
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

/// A Studio session with no project and the start screen over `state`.
pub(crate) fn start(state: &State, lang: Lang) -> Rig2 {
    let mut s = Session::studio(
        crate::tests::bridge(),
        &options((1280, 720), lang, ThemeChoice::Dark),
    );
    s.app_mut().set_components(components());
    s.app_mut().set_clock(1_764_500_000);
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

    pub(crate) fn click_node(&mut self, node: UiNode) {
        let r = self.s.host().tree().layout_abs_rect(node).unwrap();
        let (x, y) = (f64::from(r.x + r.w / 2.0), f64::from(r.y + r.h / 2.0));
        self.events(&[
            PlatformEvent::MouseMove { x, y },
            PlatformEvent::MouseButton {
                button: MouseButton::Left,
                state: ButtonState::Pressed,
            },
            PlatformEvent::MouseButton {
                button: MouseButton::Left,
                state: ButtonState::Released,
            },
        ]);
    }

    pub(crate) fn events(&mut self, events: &[PlatformEvent]) {
        self.s.frame(events, FRAME);
        self.s.frame(&[], FRAME);
        self.s.frame(&[], FRAME);
    }

    pub(crate) fn type_line(&mut self, text: &str) {
        self.events(&[PlatformEvent::Text(text.to_owned())]);
        self.events(&[key(PKey::Enter, true), key(PKey::Enter, false)]);
    }

    pub(crate) fn studio(&self) -> &Studio {
        self.s.app()
    }
}

/// A project folder `name` inside `parent` (made with the data template).
pub(crate) fn project_in(parent: &Path, name: &str) -> PathBuf {
    let dir = parent.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    atlas_project::create_project(&dir).unwrap();
    std::fs::write(dir.join("scenes/main.atl"), SCENE).unwrap();
    dir
}

#[test]
fn start_screen_shows_when_no_project_is_given() {
    let state = State::new("shows");
    let args: Vec<String> = ["--state", &text_of(&state.0)]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
    let crate::cli::Command::Window(window) = crate::cli::parse(&args).unwrap() else {
        panic!("not the window command");
    };
    assert_eq!(window.state.as_deref(), Some(state.0.as_path()));
    assert!(window.project.is_none());
    let r = start(&state, Lang::En);
    assert!(r.node(&[view::ACTIONS, view::NEW]).is_some(), "New project");
    assert!(r.node(&[view::ACTIONS, view::OPEN]).is_some(), "Open");
    assert!(r.node(&[view::ACTIONS, view::NO_SCENE]).is_some());
    assert!(r.node(&[view::LIST]).is_some(), "the recent list");
    // With a project the dock replaces it.
    let dir = Folder::project("start_shows", SCENE);
    let mut r = r;
    r.s.app_mut().open(dir.path()).unwrap();
    r.settle();
    assert!(r.node(&[view::ACTIONS]).is_none());
    // Closing the project brings it back, the project first in the list.
    r.s.app_mut().close_project();
    r.settle();
    assert!(r.node(&[view::LIST, "r0", view::NAME]).is_some());
    assert_eq!(state.list().entries()[0].path, text_of(dir.path()));
}

#[test]
fn recent_projects_round_trip_and_keep_pins_first() {
    let mut list = RecentProjects::default();
    list.touch("C:/a", "a", 10);
    list.touch("C:/b", "b", 20);
    list.touch("C:/c", "c", 30);
    let order = |l: &RecentProjects| -> Vec<String> {
        l.entries().iter().map(|e| e.name.clone()).collect()
    };
    assert_eq!(order(&list), ["c", "b", "a"], "newest first");
    assert!(list.toggle_pin("C:/a"));
    assert_eq!(order(&list), ["a", "c", "b"], "pins first");
    list.touch("C:/b", "b2", 40);
    assert_eq!(
        order(&list),
        ["a", "b2", "c"],
        "a touch moves it up and renames it"
    );
    assert!(list.entries()[0].pinned, "a touch keeps the pin");
    assert!(!list.toggle_pin("C:/none"));
    // The text reads back to the same list, and only the canonical text is written.
    let text = list.to_text().unwrap();
    assert!(text.starts_with("//! atlas recent 1\n"), "{text}");
    let back = RecentProjects::parse("recent.atl", &text).unwrap();
    assert_eq!(back, list);
    assert_eq!(back.to_text().unwrap(), text);
    // The file round trip; a missing file is an empty list with no problem.
    let state = State::new("round");
    list.save(&state.file()).unwrap();
    assert_eq!(state.list(), list);
    let (none, problem) = RecentProjects::load(&state.0.join("missing.atl"));
    assert_eq!(none, RecentProjects::default());
    assert!(problem.is_none());
    // A damaged file is an empty list and a coded problem naming the file; never a stop.
    std::fs::write(
        state.file(),
        "//! atlas recent 1\n{ projects: [ { path: 3 } ] }\n",
    )
    .unwrap();
    let (empty, problem) = RecentProjects::load(&state.file());
    assert!(empty.entries().is_empty());
    let problem = problem.expect("a problem").to_string();
    assert!(problem.starts_with("ATL-STUDIO-0008"), "{problem}");
    assert!(problem.contains("projects[0].path"), "{problem}");
    // A newer version is refused by name.
    let newer = RecentProjects::parse("r.atl", "//! atlas recent 2\n{ projects: [] }\n");
    assert!(newer
        .unwrap_err()
        .to_string()
        .starts_with("ATL-FORMAT-0007"));
    // Unpinned entries beyond the limit drop off, the oldest first; pins never do.
    let mut long = RecentProjects::default();
    long.touch("P:/pinned", "pinned", 0);
    long.toggle_pin("P:/pinned");
    for i in 1..=40_u64 {
        long.touch(&format!("P:/{i}"), &format!("p{i}"), i);
    }
    let kept = long.entries();
    assert_eq!(kept.len(), crate::start::recent::RECENT_KEPT + 1);
    assert_eq!(kept[0].name, "pinned");
    assert_eq!(kept[1].name, "p40");
    assert_eq!(kept.last().unwrap().name, "p21");
    // Removing never deletes files: the entry only.
    assert!(list.remove("C:/c"));
    assert!(!list.remove("C:/c"));
    assert_eq!(order(&list), ["a", "b2"]);
}

#[test]
fn a_missing_recent_project_can_be_located() {
    let state = State::new("locate");
    let moved = state.0.join("moved");
    let real = project_in(&state.0, "here");
    let mut list = RecentProjects::default();
    list.touch(&text_of(&moved), "fixture", 5);
    list.toggle_pin(&text_of(&moved));
    list.save(&state.file()).unwrap();
    let mut r = start(&state, Lang::En);
    assert!(
        r.node(&[view::LIST, "r0", view::LOCATE]).is_some(),
        "locate"
    );
    assert!(
        r.node(&[view::LIST, "r0", view::PIN]).is_none(),
        "no pin while missing"
    );
    // A folder that holds no project is refused and the entry stays.
    let none = state.0.join("nothing");
    std::fs::create_dir_all(&none).unwrap();
    r.click(&[view::LIST, "r0", view::LOCATE]);
    r.type_line(&text_of(&none));
    assert!(r.studio().shared().project.is_none());
    assert!(
        r.studio()
            .shared()
            .diagnostics
            .iter()
            .any(|d| d.code == "ATL-PROJECT-0004"),
        "{:?}",
        r.studio().shared().diagnostics
    );
    assert_eq!(state.list().entries()[0].path, text_of(&moved));
    // The field stays open on the entry: the corrected folder points the entry at it, keeps
    // its pin, and the project opens.
    assert!(r.studio().start().unwrap().locating.is_some());
    r.events(&[key(PKey::Control, true), key(PKey::Char('A'), true)]);
    r.events(&[key(PKey::Char('A'), false), key(PKey::Control, false)]);
    r.type_line(&text_of(&real));
    assert!(r.studio().shared().project.is_some(), "opened");
    let list = state.list();
    assert_eq!(list.entries().len(), 1);
    assert_eq!(list.entries()[0].path, text_of(&real));
    assert!(list.entries()[0].pinned);
    assert_eq!(list.entries()[0].name, "here");
}

/// Every file of a folder by relative path with its bytes, without the Studio's own state.
fn files(root: &Path) -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for e in std::fs::read_dir(&dir).unwrap() {
            let path = e.unwrap().path();
            let rel = path
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            if rel.starts_with(".atlas") {
                continue;
            }
            if path.is_dir() {
                stack.push(path);
            } else {
                out.push((rel, std::fs::read(&path).unwrap()));
            }
        }
    }
    out.sort();
    out
}

#[test]
fn new_project_from_the_start_screen_matches_project_create() {
    let state = State::new("new");
    let by_studio = state.0.join("studio").join("my-game");
    let by_command = state.0.join("command").join("my-game");
    let mut r = start(&state, Lang::En);
    // A template is shown only when it exists, one per entry of the template list.
    for t in atlas_cli::TEMPLATES {
        assert!(
            r.node(&[view::TEMPLATES, &format!("t_{t}")]).is_some(),
            "template {t}"
        );
    }
    // Choosing a template opens the New project form.
    r.click(&[view::TEMPLATES, &format!("t_{}", atlas_cli::TEMPLATES[0])]);
    assert!(r.node(&[view::FORM]).is_some());
    r.click(&[view::FORM, view::NEW_PATH]);
    r.type_line(&text_of(&by_studio));
    let opened = r.studio().shared().project.as_ref().expect("opened");
    assert_eq!(opened.name(), "my-game");
    assert_eq!(state.list().entries()[0].path, text_of(&by_studio));
    // The same command from the CLI and the MCP server gives the same files.
    let mut registry = atlas_command::Registry::new();
    atlas_project::register(&mut registry).unwrap();
    atlas_cli::register_project_commands(&mut registry).unwrap();
    let mut d = atlas_command::Dispatcher::new(registry, atlas_command::HostKind::Headless);
    d.set_default_grants(atlas_command::Grants::all());
    let mut host = atlas_project::ProjectHost::default();
    let ana = atlas_command::Actor::person("ana").unwrap();
    let args = crate::project::obj(&[
        ("path", crate::project::text(&text_of(&by_command))),
        ("template", crate::project::text(atlas_cli::TEMPLATES[0])),
    ]);
    d.run(
        &mut host,
        &ana,
        &atlas_command::Request::new("project.create", args),
    )
    .unwrap();
    assert_eq!(files(&by_studio), files(&by_command));
    assert!(!files(&by_studio).is_empty());
    // A folder that already holds a project is refused with the command's own code.
    r.s.app_mut().close_project();
    r.settle();
    r.click(&[view::ACTIONS, view::NEW]);
    r.click(&[view::FORM, view::NEW_PATH]);
    r.type_line(&text_of(&by_command));
    assert!(r.studio().shared().project.is_none());
    assert!(r
        .studio()
        .shared()
        .diagnostics
        .iter()
        .any(|d| d.code == "ATL-PROJECT-0008"));
}

#[test]
fn open_without_the_last_scene_opens_an_empty_view() {
    let state = State::new("noscene");
    let dir = project_in(&state.0, "plain");
    let mut list = RecentProjects::default();
    list.touch(&text_of(&dir), "plain", 5);
    list.save(&state.file()).unwrap();
    let mut r = start(&state, Lang::En);
    r.click(&[view::ACTIONS, view::NO_SCENE]);
    assert!(r.studio().start().is_some_and(|s| s.without_scene));
    r.click(&[view::LIST, "r0", view::NAME]);
    let shared = r.studio().shared();
    let project = shared.project.as_ref().expect("opened");
    assert!(project.scene().is_none(), "no scene was opened");
    assert!(Studio::hierarchy_names(r.s.host().tree()).is_empty());
    assert!(r.studio().fault().is_none());
    assert_eq!(state.list().entries()[0].opened, 1_764_500_000);
    // The next open, with the option off, opens the scene again.
    r.s.app_mut().close_project();
    r.settle();
    r.click(&[view::ACTIONS, view::NO_SCENE]);
    r.click(&[view::LIST, "r0", view::NAME]);
    let project = r.studio().shared().project.as_ref().expect("opened");
    assert!(project.scene().is_some());
}

#[test]
fn old_recent_projects_fixtures_load() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/formats/recent/v1/recent-projects.atl");
    let text = std::fs::read_to_string(path).unwrap();
    let list = RecentProjects::parse("recent-projects.atl", &text).unwrap();
    assert_eq!(
        list.entries(),
        [
            entry("C:/work/harbor", "harbor", 1_764_400_000, true),
            entry("D:/atlas/sandbox", "sandbox", 1_764_410_000, false),
        ]
    );
}

#[test]
fn play_runs_with_the_debug_overlay() {
    // `cargo studio` builds the runner and the Studio in one cargo call, so they share one
    // feature set: the Studio turns the overlay on for the runtime the runner links.
    const {
        assert!(
            crate::play::RUNNER_DEBUG_OVERLAY,
            "Play's runner has the overlay"
        );
        assert!(
            atlas_runtime::DEBUG_OVERLAY,
            "the runtime of this build has it"
        );
    };
}

#[test]
fn console_lists_project_check_after_save() {
    let mut r = Rig::new("check_after_save");
    std::fs::write(
        r.dir.path().join("scenes/broken.atl"),
        "//! atlas scene 1\n{ entities: [ \n",
    )
    .unwrap();
    let checked = |r: &Rig| -> Vec<crate::panel::Diagnostic> {
        r.studio()
            .shared()
            .diagnostics
            .iter()
            .filter(|d| d.origin == "check")
            .cloned()
            .collect()
    };
    assert!(checked(&r).is_empty(), "nothing before a save");
    r.key(PKey::Char('S'), &[crate::studio_support::CTRL]);
    let found = checked(&r);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].code.starts_with("ATL-FORMAT-"), "{found:?}");
    assert!(
        found[0].message.starts_with("scenes/broken.atl: "),
        "{found:?}"
    );
    assert!(
        !found[0].message.contains(&found[0].code),
        "the code is shown once"
    );
    // The console shows it with the other lines.
    let c = r.panel(crate::panels::console::ID).expect("console");
    assert!(r.under(c, &[crate::panels::console::LIST, "d0"]).is_some());
    // A second save lists the problems again instead of adding them twice.
    r.key(PKey::Char('S'), &[crate::studio_support::CTRL]);
    assert_eq!(checked(&r).len(), 1);
    // Fixed: the next save clears them.
    std::fs::remove_file(r.dir.path().join("scenes/broken.atl")).unwrap();
    r.key(PKey::Char('S'), &[crate::studio_support::CTRL]);
    assert!(checked(&r).is_empty(), "{:?}", checked(&r));
}

#[test]
fn start_screen_lists_the_templates_centred() {
    let state = State::new("templates");
    let mut list = RecentProjects::default();
    list.touch("C:/work/harbor-demo", "harbor-demo", 1_764_300_000);
    list.save(&state.file()).unwrap();
    for (lang, titles) in [
        (Lang::En, ["Data", "Native (Rust)"]),
        (Lang::Es, ["Datos", "Nativo (Rust)"]),
    ] {
        let r = start(&state, lang);
        // The templates are listed before New is pressed, with their localised titles.
        for (id, title) in atlas_cli::TEMPLATES.iter().zip(titles) {
            let t = r
                .node(&[view::TEMPLATES, &format!("t_{id}")])
                .unwrap_or_else(|| panic!("template {id}"));
            assert_eq!(r.s.host().tree().text(t), Some(title));
        }
        // One centred column: the actions, the templates, then the recent projects.
        let rect = |path: &[&str]| {
            let n = r.node(path).unwrap_or_else(|| panic!("no {path:?}"));
            r.s.host().tree().layout_abs_rect(n).unwrap()
        };
        let body = r.s.node(&["studio", BODY]).unwrap();
        let body = r.s.host().tree().layout_abs_rect(body).unwrap();
        let centre = body.x + body.w / 2.0;
        let (actions, templates, recent) = (
            rect(&[view::ACTIONS]),
            rect(&[view::TEMPLATES]),
            rect(&[view::LIST]),
        );
        for (name, part) in [
            ("actions", actions),
            ("templates", templates),
            ("recent", recent),
        ] {
            assert!(
                (part.x + part.w / 2.0 - centre).abs() < 1.0,
                "{name} is not centred: {part:?} in {body:?}"
            );
            assert!(part.x > body.x + 24.0, "{name} is left-aligned");
        }
        assert!(actions.y < templates.y && templates.y < recent.y);
    }
}

#[test]
fn the_start_screen_matches_its_golden_screenshots() {
    use crate::tests::golden;
    let state = State::new("golden");
    let mut list = RecentProjects::default();
    list.touch("C:/work/harbor-demo", "harbor-demo", 1_764_300_000);
    list.touch("C:/dev/sandbox", "sandbox", 1_764_400_000);
    list.touch("D:/atlas/physics-tests", "physics-tests", 1_764_200_000);
    list.toggle_pin("C:/work/harbor-demo");
    list.save(&state.file()).unwrap();
    for (lang, name) in [
        (Lang::En, "studio_start_en_dark"),
        (Lang::Es, "studio_start_es_dark"),
    ] {
        let mut s = Session::studio(
            crate::tests::bridge(),
            &options((1280, 720), lang, ThemeChoice::Dark),
        );
        // Every listed folder counts as present and shows the same grey thumbnail.
        s.app_mut().set_recent_probe(
            |_| true,
            |_| {
                Some(crate::start::thumbnail::Picture::solid(
                    128,
                    72,
                    [70, 90, 110, 255],
                ))
            },
        );
        s.app_mut().set_recent_file(state.file());
        s.app_mut().set_clock(1_764_500_000);
        s.sync_images();
        s.settle();
        s.settle();
        assert!(s.app().fault().is_none());
        golden(name, &s.png());
    }
}
