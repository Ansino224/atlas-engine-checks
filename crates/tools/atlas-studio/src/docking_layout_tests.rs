//! Layouts (CU-1): the presets with `Ctrl+1`, `2` and `3`, layouts saved under a name, per
//! project and per person, old documents and damaged ones.

use atlas_platform::Key as PKey;

use crate::docking_tests::{at, card, child, drag, grip, near, run, text, to};
use crate::layouts;
use crate::panels::{console, hierarchy, inspector};
use crate::session::{Session, ThemeChoice};
use crate::shell::{Studio, LAYOUT_FILE};
use crate::strings::Lang;
use crate::studio_support::{components, options, Folder, Rig, CTRL, FRAME, SCENE};
use crate::viewport::panel as viewport;

#[test]
fn a_queued_layout_command_without_input_keeps_the_frame() {
    let mut r = Rig::new("dock-queued");
    r.settle();
    let toggle = "studio.panel.toggle.console";
    for open in [false, true] {
        // As an agent sends it: no pointer and no key moves.
        let none = crate::project::obj(&[]);
        r.s.app_mut().shared_mut().run(toggle, none).unwrap();
        for frame in 0..3 {
            r.s.frame(&[], FRAME);
            let fault = r.studio().fault();
            assert!(fault.is_none(), "frame {frame}: {fault:?}");
        }
        assert_eq!(r.studio().panels().is_open(console::ID), open);
        assert_eq!(r.slot(console::ID).is_some(), open, "the dock shows it");
    }
}

#[test]
fn layout_presets_switch_with_ctrl_1_2_3() {
    let mut r = Rig::new("dock-presets");
    let scene = text(&r);
    let selected = |r: &Rig, name: &str| {
        let n = r.s.node(&["studio", "header", "workspaces", name]).unwrap();
        r.tree()
            .flags(n)
            .is_some_and(|f| f.contains(atlas_ui_style::StateFlags::SELECTED))
    };
    assert!(selected(&r, "ws_scene"));
    r.key(PKey::Char('2'), &[CTRL]);
    r.settle();
    let script = text(&r);
    assert_ne!(script, scene);
    assert!(selected(&r, "ws_script") && !selected(&r, "ws_scene"));
    assert!(
        !r.studio().panels().is_open(inspector::ID),
        "the canvas's Script"
    );
    r.key(PKey::Char('3'), &[CTRL]);
    r.settle();
    let animation = text(&r);
    assert!(animation != script && animation != scene);
    let (c, i) = (card(&r, console::ID), card(&r, inspector::ID));
    assert!(c.w > 1200.0 && i.y < c.y, "the whole bottom: {c:?}");
    r.key(PKey::Char('1'), &[CTRL]);
    r.settle();
    assert_eq!(text(&r), scene);
    // The switcher's buttons and the layout button do the same.
    let script_button =
        r.s.node(&["studio", "header", "workspaces", "ws_script"])
            .unwrap();
    r.click_node(script_button, &[]);
    r.settle();
    assert_eq!(text(&r), script);
    let button = r.s.node(&["studio", "header", "layout"]).unwrap();
    r.click_node(button, &[]);
    r.settle();
    let menu =
        r.s.node(&["studio", "layoutmenu"])
            .expect("the layout menu");
    assert_eq!(r.tree().is_visible(menu), Some(true));
    let item = child(&r, menu, "studio_layout_animation").expect("Animation");
    r.click_node(item, &[]);
    r.settle();
    assert_eq!(text(&r), animation);
}

#[test]
fn a_layout_is_saved_under_a_name_and_applied() {
    let mut r = Rig::new("dock-named");
    let (from, over) = (grip(&r, console::ID), at(card(&r, inspector::ID), 0.5, 0.5));
    drag(&mut r, from, over);
    let mine = text(&r);
    // Save as: a name is asked for in a field.
    run(&mut r, "studio.layout.save", &[]);
    r.type_text("My wide view");
    r.key(PKey::Enter, &[]);
    r.settle();
    r.key(PKey::Char('1'), &[CTRL]);
    r.settle();
    assert_ne!(text(&r), mine);
    // Kept for the next open, listed in View > Layout.
    let dir = r.dir.path().to_path_buf();
    r.s.app_mut().close_project();
    r.s.app_mut().open(&dir).unwrap();
    r.settle();
    run(&mut r, "studio.layout.apply", &[("name", "My wide view")]);
    assert_eq!(text(&r), mine);
    let button = r.s.node(&["studio", "header", "layout"]).unwrap();
    r.click_node(button, &[]);
    let menu = r.s.node(&["studio", "layoutmenu"]).unwrap();
    let titles: Vec<String> = r
        .tree()
        .children(menu)
        .filter_map(|i| child(&r, i, "title"))
        .filter_map(|t| r.tree().text(t).map(str::to_owned))
        .collect();
    assert!(titles.iter().any(|t| t == "My wide view"), "{titles:?}");
    r.key(PKey::Escape, &[]);
    // Removed.
    run(&mut r, "studio.layout.remove", &[("name", "My wide view")]);
    run(&mut r, "studio.layout.reset", &[]);
    run(&mut r, "studio.layout.apply", &[("name", "My wide view")]);
    assert_ne!(text(&r), mine, "gone");
}

fn open(dir: &std::path::Path) -> Session<Studio> {
    let mut s = Session::studio(
        crate::tests::bridge(),
        &options((1280, 720), Lang::En, ThemeChoice::Dark),
    );
    s.app_mut().set_components(components());
    s.app_mut().open(dir).unwrap();
    s.settle();
    s.settle();
    s
}

#[test]
fn layout_is_saved_per_project() {
    let mut r = Rig::new("dock-project-a");
    let builtin = text(&r);
    let (from, over) = (grip(&r, console::ID), at(card(&r, inspector::ID), 0.5, 0.5));
    drag(&mut r, from, over);
    let moved = text(&r);
    assert_ne!(moved, builtin);
    let a = r.dir.path().to_path_buf();
    let b = Folder::project("dock-project-b", SCENE);
    r.s.app_mut().open(b.path()).unwrap();
    r.settle();
    assert_eq!(text(&r), builtin, "another project has its own layout");
    r.s.app_mut().open(&a).unwrap();
    r.settle();
    assert_eq!(text(&r), moved);
    assert!(
        !b.path().join(LAYOUT_FILE).exists(),
        "nothing written there"
    );
}

/// Two panels side by side, as a project's shared layout.
const PROJECT_LAYOUT: &str = "//! atlas layout 1\n{\n  dock: \"atlas-dock 2\\ndocked px\\n  split row 300 974\\n    stack 0 atlas.inspector\\n    stack 0 atlas.viewport\\n\",\n}\n";

#[test]
fn person_layout_wins_over_project_layout() {
    let dir = Folder::project("dock-person", SCENE);
    std::fs::write(dir.path().join("studio.layout.atl"), PROJECT_LAYOUT).unwrap();
    let s = open(dir.path());
    assert_eq!(
        s.app().panels().dock().panels(),
        [inspector::ID, viewport::ID],
        "the project's layout: {:?}",
        s.app().shared().diagnostics
    );
    drop(s);
    std::fs::create_dir_all(dir.path().join(".atlas")).unwrap();
    std::fs::write(
        dir.path().join(LAYOUT_FILE),
        "atlas-dock 2\ndocked px\n  stack 0 atlas.console\n",
    )
    .unwrap();
    let mut s = open(dir.path());
    assert_eq!(s.app().panels().dock().panels(), [console::ID]);
    // Reset goes back to the project's layout, and Save for the project writes it.
    let queue = |s: &mut Session<Studio>, id: &str| {
        s.app_mut()
            .shared_mut()
            .run(id, crate::project::obj(&[]))
            .unwrap();
        s.frame(&[to(640.0, 70.0)], FRAME);
        s.settle();
    };
    queue(&mut s, "studio.layout.reset");
    assert_eq!(
        s.app().panels().dock().panels(),
        [inspector::ID, viewport::ID]
    );
    queue(&mut s, "studio.layout.script");
    let script = s.app().panels().layout_text();
    queue(&mut s, "studio.layout.save_project");
    drop(s);
    std::fs::remove_file(dir.path().join(LAYOUT_FILE)).unwrap();
    let s = open(dir.path());
    assert_eq!(s.app().panels().layout_text(), script);
}

#[test]
fn old_layout_document_migrates() {
    let dir = Folder::project("dock-old", SCENE);
    std::fs::create_dir_all(dir.path().join(".atlas")).unwrap();
    // What the Studio of 2026-12-02 wrote after a drag at twice the pixels.
    std::fs::write(
        dir.path().join(LAYOUT_FILE),
        "atlas-dock 1\ndocked\n  split row 628 1312 572\n    stack 0 atlas.hierarchy\n    split column 732 440\n      stack 0 atlas.viewport\n      stack 0 atlas.console\n    stack 0 atlas.inspector\n",
    )
    .unwrap();
    let s = open(dir.path());
    let mut r = Rig { s, dir };
    r.settle();
    assert!(r.studio().shared().diagnostics.is_empty());
    let (h, i) = (card(&r, hierarchy::ID), card(&r, inspector::ID));
    assert!(near(h.w, 628.0 / 2512.0 * 1256.0), "{h:?}");
    assert!(near(i.w, 572.0 / 2512.0 * 1256.0), "{i:?}");
    // A change writes the new version.
    let (from, over) = (grip(&r, console::ID), at(i, 0.5, 0.5));
    drag(&mut r, from, over);
    let saved = std::fs::read_to_string(r.dir.path().join(LAYOUT_FILE)).unwrap();
    assert!(saved.starts_with("atlas-dock 2\n"), "{saved}");
}

#[test]
fn a_damaged_layout_falls_back_with_a_code() {
    let dir = Folder::project("dock-damaged", SCENE);
    std::fs::create_dir_all(dir.path().join(".atlas")).unwrap();
    std::fs::write(dir.path().join(LAYOUT_FILE), "atlas-dock 2\nnonsense\n").unwrap();
    std::fs::write(dir.path().join("studio.layout.atl"), PROJECT_LAYOUT).unwrap();
    let codes = |s: &Session<Studio>| -> Vec<String> {
        s.app()
            .shared()
            .diagnostics
            .iter()
            .map(|d| d.code.clone())
            .collect()
    };
    let s = open(dir.path());
    assert_eq!(codes(&s), ["ATL-UI-0012"]);
    assert_eq!(
        s.app().panels().dock().panels(),
        [inspector::ID, viewport::ID],
        "the project's"
    );
    drop(s);
    std::fs::write(dir.path().join("studio.layout.atl"), "{ dock: 3").unwrap();
    let s = open(dir.path());
    assert_eq!(codes(&s).len(), 2, "{:?}", codes(&s));
    assert!(codes(&s).iter().all(|c| c.starts_with("ATL-")));
    assert_eq!(
        s.app().panels().layout_text(),
        crate::panel::PanelHost::new(crate::panels::builtin()).layout_text(),
        "the built-in one"
    );
}

fn fixture(file: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/formats/layout/v1")
        .join(file);
    std::fs::read_to_string(path).unwrap()
}

#[test]
fn old_layout_fixtures_load() {
    let dock = layouts::parse_project("studio.layout.atl", &fixture("studio.layout.atl")).unwrap();
    let mut host = crate::panel::PanelHost::new(crate::panels::builtin());
    host.load_layout(&dock).unwrap();
    assert_eq!(host.dock().panels(), [inspector::ID, viewport::ID]);
    let named = layouts::parse_named("studio-layouts.atl", &fixture("studio-layouts.atl")).unwrap();
    assert_eq!(named.len(), 1);
    assert_eq!(named[0].name, "Ancho \u{f1}"); // lang-ignore
    assert_eq!(
        layouts::named_text(&named).unwrap(),
        fixture("studio-layouts.atl")
    );
    assert_eq!(
        layouts::project_text(&dock).unwrap(),
        fixture("studio.layout.atl")
    );
}

#[test]
fn a_damaged_layouts_document_is_refused_with_its_place() {
    let code = |text: &str| {
        let e = layouts::parse_named("f.atl", text).unwrap_err();
        (e.code().to_string(), e.to_string())
    };
    for (text, place) in [
        ("//! atlas prefs 1\n{ }\n", "header"),
        ("//! atlas layout 1\n{ named: 3 }\n", "named"),
        (
            "//! atlas layout 1\n{ named: [ { dock: \"atlas-dock 2\\n\" } ] }\n",
            "named[0].name",
        ),
        (
            "//! atlas layout 1\n{ named: [ { name: \"a\" } ] }\n",
            "named[0].dock",
        ),
        (
            "//! atlas layout 1\n{ named: [ { name: \"a\", dock: \"x\" } ] }\n",
            "named[0].dock",
        ),
    ] {
        let (code, message) = code(text);
        assert_eq!(code, "ATL-STUDIO-0015", "{text}");
        assert!(message.contains(place), "{message}");
    }
    assert_eq!(code("//! atlas layout 9\n{ }\n").0, "ATL-FORMAT-0007");
    assert!(layouts::parse_project("f.atl", "//! atlas layout 1\n{ }\n").is_err());
    assert!(layouts::parse_named("f.atl", "//! atlas layout 1\n{ }\n")
        .unwrap()
        .is_empty());
    // Two of one name are one; a name is trimmed and has a length.
    let mut list = Vec::new();
    layouts::put(&mut list, "a", "1");
    layouts::put(&mut list, "a", "2");
    assert_eq!((list.len(), list[0].dock.as_str()), (1, "2"));
    assert_eq!(layouts::name_of("  My view \n").as_deref(), Some("My view"));
    let long = "x".repeat(layouts::NAME_MAX);
    assert!(layouts::name_of(&long).is_some());
    assert!(layouts::name_of(&format!("{long}x")).is_none());
    assert!(layouts::name_of(" \t").is_none());
}

#[test]
fn a_project_with_a_layout_passes_atlas_check() {
    let dir = Folder::project("dock-check", SCENE);
    std::fs::write(dir.path().join("studio.layout.atl"), PROJECT_LAYOUT).unwrap();
    let out = atlas_cli::execute(
        &[
            "check".to_owned(),
            dir.path().to_string_lossy().into_owned(),
        ],
        dir.path(),
    );
    assert_eq!(out.code, 0, "{:?} {:?}", out.stdout, out.stderr);
}

/// The pictures of a drag with its preview, the two other presets, a small window and 200 percent.
#[test]
fn the_dock_matches_its_goldens() {
    use crate::docking_tests::{drag_to, release};
    use crate::session::SessionOptions;
    use crate::tests::golden;
    let mut r = Rig::new("dock-golden");
    r.click_row("ent_alpha", &[]);
    let (from, over) = (grip(&r, console::ID), at(card(&r, viewport::ID), 0.85, 0.5));
    drag_to(&mut r, from, over);
    let png = |r: &Rig| {
        let shown =
            crate::cli::composed(&r.s, Some(crate::viewport::composite::fake_view)).unwrap();
        atlas_ui::paint::png::encode_rgba(shown.width, shown.height, &shown.data)
    };
    golden("studio_dock_drag_en_dark", &png(&r));
    release(&mut r);
    for (k, name) in [
        ('2', "studio_layout_script_en_dark"),
        ('3', "studio_layout_animation_en_dark"),
    ] {
        r.key(PKey::Char(k), &[CTRL]);
        r.s.frame(&[to(640.0, 300.0)], FRAME);
        r.settle();
        golden(name, &png(&r));
    }
    for (size, scale, name) in [
        ((1024, 640), 1.0, "studio_small_1024_en_dark"),
        ((1280, 720), 2.0, "studio_scale_200_en_dark"),
    ] {
        let dir = Folder::project("dock-golden-small", SCENE);
        let mut s = Session::studio(
            crate::tests::bridge(),
            &SessionOptions {
                size,
                scale,
                lang: Lang::En,
                theme: ThemeChoice::Dark,
            },
        );
        s.app_mut().set_components(components());
        s.app_mut().open(dir.path()).unwrap();
        let mut r = Rig { s, dir };
        r.settle();
        golden(name, &png(&r));
    }
}
