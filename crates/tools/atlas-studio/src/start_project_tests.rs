//! The start screen's list on disk and the project around it: the recent list's round trip
//! and old fixtures, Locate, the New project view through `project.create`, Play's runner with
//! the overlay, the console's `project.check` after a save, and the screen coming back after a
//! project closes.
use std::path::Path;

use atlas_platform::Key as PKey;

use crate::start::recent::RecentProjects;
use crate::start::view;
use crate::start_tests::{entry, project_in, row, start, text_of, State};
use crate::strings::Lang;
use crate::studio_support::{key, Folder, Rig, SCENE};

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
    assert_eq!(
        list.newest().unwrap().name,
        "c",
        "the newest, pinned or not"
    );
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
    // Nothing drops off a long list (a project stays until it is removed): pins first, then
    // the newest down to the oldest.
    let mut long = RecentProjects::default();
    long.touch("P:/pinned", "pinned", 0);
    long.toggle_pin("P:/pinned");
    for i in 1..=40_u64 {
        long.touch(&format!("P:/{i}"), &format!("p{i}"), i);
    }
    let kept = long.entries();
    assert_eq!(kept.len(), 41);
    assert_eq!(kept[0].name, "pinned");
    assert_eq!(kept[1].name, "p40");
    assert_eq!(kept.last().unwrap().name, "p1");
    // Removing never deletes files: the entry only; a removed entry comes back as it was.
    let c = list.get("C:/c").unwrap().clone();
    assert!(list.remove("C:/c"));
    assert!(!list.remove("C:/c"));
    assert_eq!(order(&list), ["a", "b2"]);
    assert!(list.restore(c.clone()));
    assert_eq!(list.get("C:/c"), Some(&c));
    assert!(!list.restore(c), "listed already");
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
    let title = [view::DETAIL, view::BLOCK, view::TITLE];
    assert!(r.node(&[&title[..], &[view::LOCATE]].concat()).is_some());
    assert!(
        r.node(&[&title[..], &[view::PIN]].concat()).is_none(),
        "no pin while missing"
    );
    // A folder that holds no project is refused and the entry stays.
    let none = state.0.join("nothing");
    std::fs::create_dir_all(&none).unwrap();
    r.click(&[&title[..], &[view::LOCATE]].concat());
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
    // The first run starts in the New project view; a project has no code kind (hub.md 11.6),
    // so the Studio makes what `project.create` makes with its default template.
    r.click(&view::NEW_PATH_AT[1..]);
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
    // Each new project draws an id of its own (RR-26): this one is given the first one's.
    let manifest = std::fs::read_to_string(by_studio.join("project.atl")).unwrap();
    let manifest = atlas_project::Manifest::parse("project.atl", &manifest).unwrap();
    let args = crate::project::obj(&[
        ("path", crate::project::text(&text_of(&by_command))),
        ("template", crate::project::text(atlas_cli::TEMPLATES[0])),
        ("id", crate::project::text(&manifest.id.unwrap())),
    ]);
    d.run(
        &mut host,
        &ana,
        &atlas_command::Request::new("project.create", args),
    )
    .unwrap();
    let made = files(&by_studio);
    assert_eq!(made, files(&by_command));
    assert!(!made.is_empty());
    assert!(crate::history::settings::load_sections(&by_studio));
    // A folder that already holds a project is refused with the command's own code.
    r.s.app_mut().close_project();
    r.settle();
    r.click(&[view::LIST, view::HEAD, view::NEW]);
    r.click(&view::NEW_PATH_AT[1..]);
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
fn start_screen_closes_and_comes_back_with_a_project() {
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
    let mut r = start(&state, Lang::En);
    // With a project the dock replaces it.
    let dir = Folder::project("start_shows", SCENE);
    r.s.app_mut().open(dir.path()).unwrap();
    r.settle();
    assert!(r.node(&[view::LIST]).is_none());
    // Closing the project brings it back, the project first in the list and selected.
    r.s.app_mut().close_project();
    r.settle();
    let name = state.list().entries()[0].name.clone();
    assert!(r.node(&[view::LIST, &row(&name), view::NAME]).is_some());
    assert_eq!(state.list().entries()[0].path, text_of(dir.path()));
    assert_eq!(r.selected(), Some(text_of(dir.path())));
}
