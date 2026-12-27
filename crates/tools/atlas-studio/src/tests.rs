//! The Studio shell without a window: strings, command line, the demo panel driven by scripts,
//! and the screenshot goldens. The text uses the Studio's bundled faces (the same on every
//! machine, so the goldens show the real look); system fonts are never read.

use atlas_ui::NodeKind;
use atlas_ui_text::TextBridge;

use crate::cli::{parse, Command, HELP};
use crate::demo::{ADD, DIVIDER_0, LANG, LIST, ROWS, THEME};
use crate::session::{studio_text, Session, SessionOptions, ThemeChoice};
use crate::strings::{Lang, Strings, KEYS};

pub(crate) fn bridge() -> TextBridge {
    studio_text().unwrap()
}

fn options(size: (u32, u32), scale: f64, lang: Lang, theme: ThemeChoice) -> SessionOptions {
    SessionOptions {
        size,
        scale,
        lang,
        theme,
    }
}

fn session() -> Session {
    let mut s = Session::new(
        bridge(),
        &options((800, 500), 1.0, Lang::En, ThemeChoice::Dark),
    );
    s.settle();
    s
}

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_owned()).collect()
}

fn centre(s: &Session, path: &[&str]) -> (f32, f32) {
    let node = s.node(path).unwrap_or_else(|| panic!("no node {path:?}"));
    let r = s.host().tree().layout_abs_rect(node).unwrap();
    (r.x + r.w / 2.0, r.y + r.h / 2.0)
}

fn click(s: &mut Session, path: &[&str]) {
    let (x, y) = centre(s, path);
    s.run_script(&format!("move {x} {y}; down left; up left"))
        .unwrap();
}

fn text(s: &Session, path: &[&str]) -> String {
    let node = s.node(path).unwrap();
    s.host().tree().text(node).unwrap().to_owned()
}

#[test]
fn both_languages_have_every_key() {
    let strings = Strings::new().unwrap();
    for lang in [Lang::En, Lang::Es] {
        for key in KEYS {
            let args = [
                ("count", "1"),
                ("n", "1"),
                ("rev", "1"),
                ("time", "1"),
                ("min", "0"),
                ("max", "1"),
                ("name", "x"),
                ("code", "x"),
                ("day", "1"),
                ("month", "x"),
                ("year", "1"),
                ("message", "x"),
                ("term", "x"),
                ("type", "x"),
                ("value", "x"),
            ];
            let text = strings.get(lang, key, &args);
            assert_ne!(text, *key, "{key} is missing in {lang:?}");
        }
    }
    assert_ne!(
        strings.get(Lang::En, "add", &[]),
        strings.get(Lang::Es, "add", &[])
    );
    assert_eq!(Lang::parse("es"), Some(Lang::Es));
    assert_eq!(Lang::parse("fr"), None);
}

#[test]
fn the_command_line_reads_every_option() {
    let Ok(Command::Screenshot(o)) = parse(&args(&[
        "--screenshot",
        "out.png",
        "--size",
        "640x360",
        "--scale",
        "1.5",
        "--lang",
        "es",
        "--theme",
        "light",
        "--script",
        "move 1 2",
    ])) else {
        panic!("a screenshot command")
    };
    assert_eq!(o.path.to_str(), Some("out.png"));
    assert_eq!(o.session.size, (640, 360));
    assert_eq!(o.session.lang, Lang::Es);
    assert_eq!(o.session.theme, ThemeChoice::Light);
    assert_eq!(o.script.as_deref(), Some("move 1 2"));
    assert!((o.session.scale - 1.5).abs() < f64::EPSILON);
    assert!(matches!(parse(&args(&["--help"])), Ok(Command::Help)));
    assert!(matches!(parse(&args(&[])), Ok(Command::Window(_))));
}

#[test]
fn screenshot_takes_runner_like_window() {
    let Ok(Command::Screenshot(o)) = parse(&args(&["--screenshot", "o.png", "--runner", "r.exe"]))
    else {
        panic!("a screenshot command")
    };
    assert_eq!(o.runner, Some(std::path::PathBuf::from("r.exe")));
    let Ok(Command::Window(w)) = parse(&args(&["--runner", "r.exe"])) else {
        panic!("a window command")
    };
    assert_eq!(w.runner, o.runner);
    assert!(HELP.contains("--runner PATH     the atlas executable Play"));
}

#[test]
fn usage_errors_name_the_problem_and_a_fix() {
    let bad: [&[&str]; 11] = [
        &["--screenshot"],
        &["--size", "10x"],
        &["--size", "0x5"],
        &["--size", "axb"],
        &["--scale", "0"],
        &["--scale", "x"],
        &["--lang", "fr"],
        &["--theme", "blue"],
        &["--bogus"],
        &["--script"],
        &["extra"],
    ];
    for case in bad {
        let Err(usage) = parse(&args(case)) else {
            panic!("{case:?} should be refused")
        };
        let lines = usage.lines();
        assert!(lines[0].starts_with("error: ") && lines[1].starts_with("  fix: "));
    }
}

#[test]
fn the_help_names_every_option_and_the_theme_key() {
    for option in [
        "--screenshot",
        "--size",
        "--scale",
        "--lang",
        "--theme",
        "--script",
        "--stats",
        "--hidden",
        "--frames",
        "--help",
        "Ctrl+T",
        "Ctrl+L",
    ] {
        assert!(HELP.contains(option), "{option}");
    }
}

#[test]
fn the_demo_has_three_docked_panes_a_title_a_button_and_a_virtual_list() {
    let s = session();
    for path in [
        &["dock", "p0", LIST, ROWS][..],
        &["dock", "p1", "main", "title"],
        &["dock", "p1", "main", ADD],
        &["dock", "p2", "side", THEME],
        &["dock", "p2", "side", LANG],
    ] {
        assert!(s.node(path).is_some(), "{path:?}");
    }
    // 500 rows, but only a window of them is declared.
    let rows = s.node(&["dock", "p0", LIST, ROWS]).unwrap();
    let declared = s.host().tree().children(rows).count();
    assert!((2..80).contains(&declared), "{declared} children");
    assert_eq!(s.host().tree().kind(rows), Some(NodeKind::List));
}

#[test]
fn clicking_the_button_counts_and_enter_on_the_focused_button_counts_too() {
    let mut s = session();
    assert_eq!(text(&s, &["dock", "p1", "main", "count"]), "0");
    click(&mut s, &["dock", "p1", "main", ADD]);
    assert_eq!(text(&s, &["dock", "p1", "main", "count"]), "1");
    s.run_script("key Enter").unwrap();
    assert_eq!(text(&s, &["dock", "p1", "main", "count"]), "2");
}

#[test]
fn the_wheel_scrolls_the_list_and_new_rows_are_declared() {
    let mut s = session();
    let (x, y) = centre(&s, &["dock", "p0", LIST, ROWS]);
    let rows = s.node(&["dock", "p0", LIST, ROWS]).unwrap();
    let first = |s: &Session| {
        let node = s.node(&["dock", "p0", LIST, ROWS]).unwrap();
        s.host()
            .tree()
            .children(node)
            .filter_map(|c| s.host().tree().text(c).map(str::to_owned))
            .find(|t| !t.is_empty())
            .unwrap()
    };
    let before = first(&s);
    s.run_script(&format!("move {x} {y}")).unwrap();
    for _ in 0..60 {
        s.run_script("wheel 0 40").unwrap();
    }
    let offset = s.host().tree().scroll_offset(rows).unwrap();
    assert!(offset[1] >= 1800.0, "{offset:?}");
    assert_ne!(first(&s), before);
}

#[test]
fn tab_walks_the_three_buttons_and_wraps() {
    let mut s = session();
    let names = [ADD, THEME, LANG];
    let focused = |s: &Session| {
        let key = s.host().router().focused()?;
        names.iter().position(|n| {
            let path: &[&str] = match *n {
                ADD => &["dock", "p1", "main", ADD],
                THEME => &["dock", "p2", "side", THEME],
                _ => &["dock", "p2", "side", LANG],
            };
            s.node(path).and_then(|node| s.host().tree().key(node)) == Some(key)
        })
    };
    let mut seen = Vec::new();
    for _ in 0..4 {
        s.run_script("key Tab").unwrap();
        seen.push(focused(&s));
    }
    assert_eq!(seen, [Some(0), Some(1), Some(2), Some(0)]);
}

#[test]
fn dragging_the_divider_moves_it() {
    let mut s = session();
    let list = ["dock", "p0"];
    let width = |s: &Session| {
        let node = s.node(&list).unwrap();
        s.host().tree().layout_abs_rect(node).unwrap().w
    };
    let before = width(&s);
    let (x, y) = centre(&s, &["dock", DIVIDER_0]);
    s.run_script(&format!(
        "move {x} {y}; down left; move {} {y}; move {} {y}; up left",
        x + 20.0,
        x + 60.0
    ))
    .unwrap();
    let after = width(&s);
    assert!((after - before - 60.0).abs() < 2.0, "{before} -> {after}");
}

#[test]
fn ctrl_t_switches_the_theme_and_ctrl_l_the_language() {
    let mut s = session();
    let dark = s.png();
    s.run_script("key ctrl+t").unwrap();
    assert_eq!(s.app().theme(), ThemeChoice::Light);
    assert_ne!(s.png(), dark);
    assert_eq!(text(&s, &["dock", "p2", "side", THEME]), "Light");
    s.run_script("key ctrl+l").unwrap();
    assert_eq!(s.app().lang(), Lang::Es);
    assert_eq!(text(&s, &["dock", "p1", "main", ADD]), "Sumar");
}

#[test]
fn a_scripted_session_is_deterministic() {
    let run = || {
        let mut s = session();
        click(&mut s, &["dock", "p1", "main", ADD]);
        s.run_script("key Tab; key Tab; wheel 0 80").unwrap();
        s.png()
    };
    assert_eq!(run(), run());
}

#[test]
fn a_script_error_names_the_statement() {
    let mut s = session();
    let e = s.run_script("jump 3").unwrap_err();
    assert!(e.to_string().contains("jump 3"));
}

/// Exact comparison with the committed PNG; `ATLAS_STUDIO_UPDATE_GOLDEN=1` rewrites it.
pub(crate) fn golden(name: &str, png: &[u8]) {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("golden")
        .join(format!("{name}.png"));
    if std::env::var_os("ATLAS_STUDIO_UPDATE_GOLDEN").is_some() {
        std::fs::write(&path, png).unwrap();
    }
    let want = std::fs::read(&path).unwrap_or_default();
    if want != png {
        let dir = std::env::temp_dir().join("atlas-studio-golden");
        std::fs::create_dir_all(&dir).unwrap();
        let actual = dir.join(format!("{name}.actual.png"));
        std::fs::write(&actual, png).unwrap();
        panic!(
            "{name} differs from {}; actual: {}; review it, then rerun with ATLAS_STUDIO_UPDATE_GOLDEN=1",
            path.display(),
            actual.display()
        );
    }
}

fn shot(lang: Lang, theme: ThemeChoice, scale: f64, script: &str) -> Vec<u8> {
    let mut s = Session::new(bridge(), &options((800, 500), scale, lang, theme));
    s.settle();
    s.run_script(script).unwrap();
    s.png()
}

#[test]
fn the_demo_panel_matches_the_golden_screenshots() {
    golden(
        "demo_en_dark_1x",
        &shot(Lang::En, ThemeChoice::Dark, 1.0, ""),
    );
    golden(
        "demo_es_light_1x",
        &shot(Lang::Es, ThemeChoice::Light, 1.0, ""),
    );
    golden(
        "demo_en_light_2x",
        &shot(Lang::En, ThemeChoice::Light, 2.0, ""),
    );
    golden(
        "demo_es_dark_2x",
        &shot(Lang::Es, ThemeChoice::Dark, 2.0, ""),
    );
}

#[test]
fn a_hovered_pressed_and_focused_button_matches_its_golden_screenshot() {
    let mut s = Session::new(
        bridge(),
        &options((800, 500), 1.0, Lang::En, ThemeChoice::Dark),
    );
    s.settle();
    let (x, y) = centre(&s, &["dock", "p1", "main", ADD]);
    s.run_script(&format!("move {x} {y}; down left")).unwrap();
    golden("demo_pressed_1x", &s.png());
}

#[test]
fn the_profile_command_measures_every_case_and_row() {
    match parse(&args(&["--profile", "--frames", "3", "--size", "400x300"])).unwrap() {
        Command::Profile(p) => {
            assert_eq!(p.frames, 3);
            assert_eq!(p.session.size, (400, 300));
        }
        other => panic!("not a profile: {other:?}"),
    }
    let opts = crate::profile::ProfileOptions {
        session: options((400, 300), 1.0, Lang::En, ThemeChoice::Dark),
        frames: 3,
        project: None,
    };
    let table = crate::profile::run(&opts, &bridge()).unwrap();
    for row in [
        "first frame",
        "scroll",
        "drag",
        "opaque fill",
        "glyph source: layout",
        "replay overhead",
        "pixel writes",
        "outside the damage",
    ] {
        assert!(table.contains(row), "no {row} in\n{table}");
    }
    let pixels = table
        .lines()
        .find(|l| l.starts_with("pixel writes"))
        .unwrap();
    // Only the idle case paints nothing.
    assert_eq!(pixels.matches(" 0 / 0").count(), 1, "{pixels}");
}
