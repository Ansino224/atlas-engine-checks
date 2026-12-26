//! The Studio of the approved canvas (2026-11-29): 14 px text with a UI scale, the stroke icons
//! in the hierarchy, the inspector, the console, the title bar and the viewport strip, the
//! inspector in two columns with its Simple and Complete modes, the console's level filter,
//! and the workspace goldens.

use atlas_platform::{ButtonState, MouseButton, PlatformEvent};
use atlas_reflect::FieldInfo;
use atlas_ui::{LocalKey, NodeKind, UiNode};

use crate::chrome::{BODY, HEADER, RUN_BAR, TOOLBAR, TOOLS};
use crate::cli::{parse, Command};
use crate::panel::Diagnostic;
use crate::panels::{console, inspector};
use crate::session::{Session, SessionOptions, ThemeChoice};
use crate::strings::Lang;
use crate::studio_support::{components, Folder, Rig, SCENE};

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_owned()).collect()
}

/// A rig of the fixture at `scale` physical pixels per logical pixel.
fn rig_at(test: &str, scale: f64, lang: Lang) -> Rig {
    let dir = Folder::project(test, SCENE);
    let options = SessionOptions {
        size: (1280, 720),
        scale,
        lang,
        theme: ThemeChoice::Dark,
    };
    let mut s = Session::studio(crate::tests::bridge(), &options);
    s.app_mut().set_components(components());
    s.app_mut().open(dir.path()).unwrap();
    let mut rig = Rig { s, dir };
    rig.settle();
    rig
}

fn child(r: &Rig, parent: UiNode, name: &str) -> Option<UiNode> {
    r.tree()
        .children(parent)
        .find(|c| r.tree().local_key(*c) == Some(LocalKey::named(name)))
}

/// The icon an image node shows.
fn icon_of(r: &Rig, node: Option<UiNode>) -> Option<String> {
    let n = node?;
    (r.tree().kind(n) == Some(NodeKind::Image)).then(|| r.tree().text(n).unwrap_or("").to_owned())
}

#[test]
fn text_is_13_and_14_px_at_scale_100_and_scales_to_200() {
    // The UI scale is a percentage on top of the screen's own scale.
    let Ok(Command::Screenshot(o)) = parse(&args(&[
        "--screenshot",
        "o.png",
        "--scale",
        "1.5",
        "--ui-scale",
        "150",
    ])) else {
        panic!("a screenshot command")
    };
    assert!((o.session.scale - 2.25).abs() < 1e-9, "{}", o.session.scale);
    let Ok(Command::Window(w)) = parse(&args(&["--ui-scale", "200"])) else {
        panic!("a window command")
    };
    assert!((w.ui_scale - 2.0).abs() < 1e-9);
    for bad in ["90", "210", "x", "0"] {
        assert!(parse(&args(&["--ui-scale", bad])).is_err(), "{bad}");
    }
    // A label (the row's name) is 13 px and the body (the row) 14 px at 100 % (CG-7), and
    // every pixel doubles at 200 %.
    let one = rig_at("text14", 1.0, Lang::En);
    let name = one.under(one.row("ent_alpha"), &["name"]).unwrap();
    let style = one.tree().style(name).unwrap();
    assert_eq!((style.font_size, style.line_height), (13, 18));
    let row = one.tree().style(one.row("ent_alpha")).unwrap();
    assert_eq!((row.font_size, row.line_height), (14, 20));
    let h1 = one.tree().physical_rect(name).unwrap().h;
    let two = rig_at("text28", 2.0, Lang::En);
    let name2 = two.under(two.row("ent_alpha"), &["name"]).unwrap();
    assert_eq!(two.tree().physical_rect(name2).unwrap().h, h1 * 2);
}

#[test]
fn the_icons_of_the_set_replace_the_shapes() {
    let mut r = Rig::new("icons");
    // Hierarchy: a group (children and no field) is a folder, an entity a cube.
    assert_eq!(
        icon_of(&r, r.under(r.row("ent_world"), &["icon"])).as_deref(),
        Some("folder")
    );
    assert_eq!(
        icon_of(&r, r.under(r.row("ent_gamma"), &["icon"])).as_deref(),
        Some("entity")
    );
    // Inspector: a component header has its chevron and its icon.
    r.click_row("ent_alpha", &[]);
    let insp = r.panel(inspector::ID).unwrap();
    let head = r.under(insp, &[inspector::GRID, "c:Health"]).unwrap();
    assert_eq!(
        icon_of(&r, child(&r, head, "fold")).as_deref(),
        Some("chevron_down")
    );
    assert!(icon_of(&r, child(&r, head, "icon")).is_some());
    // Title bar: play, pause and stop.
    let bar = r.s.node(&["studio", HEADER, RUN_BAR]).expect("the run bar");
    for (button, icon) in [("play", "play"), ("pause", "pause"), ("stop", "stop")] {
        let b = child(&r, bar, button).unwrap_or_else(|| panic!("no {button}"));
        assert_eq!(icon_of(&r, child(&r, b, "icon")).as_deref(), Some(icon));
    }
    // The toolbar row: the tools (CG-1; they were a strip in the viewport).
    let strip = r.s.node(&["studio", TOOLBAR, TOOLS]).unwrap();
    for tool in ["move", "rotate", "scale"] {
        let b = child(&r, strip, tool).unwrap_or_else(|| panic!("no {tool}"));
        assert_eq!(icon_of(&r, child(&r, b, "icon")).as_deref(), Some(tool));
    }
    assert!(r.s.node(&["studio", BODY]).is_some());
}

#[test]
fn inspector_rows_have_label_and_value_columns() {
    let mut r = Rig::new("columns");
    for entity in ["ent_alpha", "ent_bravo"] {
        r.click_row(entity, &[]);
        let insp = r.panel(inspector::ID).unwrap();
        let grid = r.under(insp, &[inspector::GRID]).unwrap();
        let mut columns = Vec::new();
        let keys: Vec<String> = r
            .inspector_rows()
            .into_iter()
            .map(|row| row.key)
            .filter(|k| k.starts_with("f:"))
            .collect();
        for key in keys {
            let Some(row) = child(&r, grid, &key) else {
                continue;
            };
            let kids: Vec<UiNode> = r.tree().children(row).collect();
            assert!(kids.len() >= 2, "{key} has no value");
            assert_eq!(
                r.tree().local_key(kids[0]),
                Some(LocalKey::named("label")),
                "{key} starts with its label"
            );
            let label = r.tree().layout_abs_rect(kids[0]).unwrap();
            let value = r.tree().layout_abs_rect(kids[1]).unwrap();
            // The label column is 40 percent of the row's content (6 px padding each side),
            // kept between 96 and 160 px.
            let content = r.tree().layout_abs_rect(row).unwrap().w - 12.0;
            // The numbers of a vector have no room beside the label here: they are on a line
            // under it (SA-7), which the label's own line starts.
            if key == "f:pos" {
                assert!((label.w - content).abs() < 1.0, "{key}: {label:?}");
                assert!(
                    value.y >= label.y + label.h - 0.5,
                    "{value:?} under {label:?}"
                );
                assert!((value.x - label.x).abs() < 0.5, "{value:?} under {label:?}");
                continue;
            }
            let share = (0.4 * content).clamp(96.0, 160.0);
            assert!(
                (label.w - share).abs() < 1.0,
                "{key}: {} vs {share}",
                label.w
            );
            columns.push((key, label.x, label.w, value.x));
        }
        assert!(columns.len() >= 2, "{entity}: {columns:?}");
        let (_, x, w, vx) = columns[0].clone();
        assert!((96.0..=160.0).contains(&w), "label column {w}");
        for (key, lx, lw, v) in &columns {
            assert!(
                (lx - x).abs() < 0.5 && (lw - w).abs() < 0.5 && (v - vx).abs() < 0.5,
                "{key} is out of the columns: {columns:?}"
            );
        }
    }
}

/// Marks a field of a hand-written reflected type advanced (the derive's `advanced`).
trait Advanced {
    fn advanced(self, on: bool) -> Self;
}

impl Advanced for FieldInfo {
    fn advanced(mut self, on: bool) -> Self {
        self.advanced = on;
        self
    }
}

#[derive(Default)]
pub struct Tuning {
    gain: f32,
    bias: f32,
}
atlas_reflect::reflect!(Tuning {
    gain: f32,
    bias: f32[advanced(true)]
});

const TUNED: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_tuned\", name: \"Tuned\", Tuning: { gain: 1.0, bias: 0.25 } },
  ],
}
";

#[test]
fn simple_mode_hides_advanced_fields() {
    let mut types = components();
    types.register::<Tuning>();
    let dir = Folder::project("simple", TUNED);
    let mut s = Session::studio(
        crate::tests::bridge(),
        &crate::studio_support::options((1280, 720), Lang::En, ThemeChoice::Dark),
    );
    s.app_mut().set_components(types);
    s.app_mut().open(dir.path()).unwrap();
    let mut r = Rig { s, dir };
    r.settle();
    r.click_row("ent_tuned", &[]);
    let shown = |r: &Rig, key: &str| {
        let insp = r.panel(inspector::ID).unwrap();
        let grid = r.under(insp, &[inspector::GRID]).unwrap();
        child(r, grid, key).is_some()
    };
    // Simple is the default: the advanced field is not shown.
    assert!(shown(&r, "f:Tuning.gain"));
    assert!(!shown(&r, "f:Tuning.bias"));
    let insp = r.panel(inspector::ID).unwrap();
    let simple = r
        .under(insp, &[inspector::HEAD, inspector::MODE, inspector::SIMPLE])
        .unwrap();
    assert_eq!(r.tree().text(simple), Some("Simple"));
    let complete = r
        .under(
            insp,
            &[inspector::HEAD, inspector::MODE, inspector::COMPLETE],
        )
        .unwrap();
    r.click_node(complete, &[]);
    assert!(shown(&r, "f:Tuning.bias"));
    // The data side agrees: the rows of a mode.
    let p = r.studio().shared().project.as_ref().unwrap();
    let e = p.scene().unwrap().entity("ent_tuned").unwrap();
    let folded = std::collections::BTreeSet::new();
    let simple = inspector::rows(e, p.components(), &folded, inspector::Mode::Simple);
    assert!(!simple.iter().any(|row| row.key == "f:Tuning.bias"));
    let complete = inspector::rows(e, p.components(), &folded, inspector::Mode::Complete);
    assert!(complete.iter().any(|row| row.key == "f:Tuning.bias"));
    // The shown mode is the filled button of the switch.
    let insp = r.panel(inspector::ID).unwrap();
    let complete = r
        .under(
            insp,
            &[inspector::HEAD, inspector::MODE, inspector::COMPLETE],
        )
        .unwrap();
    assert_eq!(
        r.tree().component(complete),
        Some(atlas_ui_style::Component::ButtonSecondary)
    );
}

#[test]
fn console_shows_warnings_and_errors_by_default() {
    let mut r = Rig::new("console_levels");
    {
        let shared = r.s.app_mut().shared_mut();
        for line in ["info: loaded", "warning: no mips", "error: bad file"] {
            shared.report(Diagnostic::run_line(
                "ATL-RUN-0001".to_owned(),
                line.to_owned(),
            ));
        }
        shared.changed = true;
    }
    r.settle();
    let rows = |r: &Rig| -> Vec<String> {
        let c = r.panel(console::ID).unwrap();
        let list = r.under(c, &[console::LIST]).unwrap();
        r.tree()
            .children(list)
            .filter_map(|row| icon_of(r, child(r, row, "level")))
            .collect()
    };
    assert_eq!(rows(&r), ["error", "warning"]);
    let c = r.panel(console::ID).unwrap();
    let messages = r
        .under(c, &[console::FILTER, console::MESSAGES])
        .expect("the messages chip");
    r.click_node(messages, &[]);
    assert_eq!(rows(&r), ["error", "warning", "info"]);
    // A chip names its count.
    let c = r.panel(console::ID).unwrap();
    let errors = r.under(c, &[console::FILTER, console::ERRORS]).unwrap();
    let count = child(&r, errors, "count").unwrap();
    assert_eq!(r.tree().text(count), Some("1"));
}

#[test]
fn the_workspace_matches_its_goldens_in_both_languages_at_100_and_150() {
    use crate::tests::golden;
    for (lang, tag) in [(Lang::En, "en"), (Lang::Es, "es")] {
        for (scale, pct) in [(1.0, "100"), (1.5, "150")] {
            let mut r = rig_at(&format!("workspace_{tag}_{pct}"), scale, lang);
            // Platform events are physical pixels: the rig's click is logical.
            let name = r.under(r.row("ent_alpha"), &["name"]).unwrap();
            let (x, y) = r.centre(name);
            r.events(&[
                PlatformEvent::MouseMove {
                    x: f64::from(x) * scale,
                    y: f64::from(y) * scale,
                },
                PlatformEvent::MouseButton {
                    button: MouseButton::Left,
                    state: ButtonState::Pressed,
                },
                PlatformEvent::MouseButton {
                    button: MouseButton::Left,
                    state: ButtonState::Released,
                },
            ]);
            assert_eq!(r.selected(), ["ent_alpha"]);
            golden(&format!("studio_workspace_{tag}_dark_{pct}"), &r.s.png());
        }
    }
}

/// Whether a listed folder holds a project in the start goldens: all but `physics-tests`.
fn present_but_physics(dir: &std::path::Path) -> bool {
    !dir.ends_with("physics-tests")
}

/// The thumbnail of a listed folder in the start goldens: a flat colour from its name, none for
/// `ui-prototype` (the entity mark stands in).
fn flat_picture(
    dir: &std::path::Path,
    size: crate::start::thumbnail::Size,
) -> Option<crate::start::thumbnail::Picture> {
    use crate::start::thumbnail::{Picture, Size, PICTURE_SIZE, ROW_SIZE};
    let name = dir.to_string_lossy();
    let shade = u8::try_from(name.len() * 7 % 60).unwrap_or(0);
    let (w, h) = match size {
        Size::Row => ROW_SIZE,
        Size::Large => PICTURE_SIZE,
    };
    (!name.ends_with("ui-prototype"))
        .then(|| Picture::solid(w, h, [70 + shade, 90, 110 + shade, 255]))
}

/// The start screen over `list` at `size` in `lang`, every folder present unless `missing`.
fn start_shot(
    list: &crate::start::recent::RecentProjects,
    size: (u32, u32),
    lang: Lang,
    missing: bool,
) -> crate::start_tests::Rig2 {
    let state = crate::start_tests::State::new(&format!("shot_{}_{lang:?}", size.0));
    list.save(&state.file()).unwrap();
    let mut s = Session::studio(
        crate::tests::bridge(),
        &crate::studio_support::options(size, lang, ThemeChoice::Dark),
    );
    let exists: crate::start::Exists = if missing {
        present_but_physics
    } else {
        |_| true
    };
    s.app_mut().set_recent_probe(exists, flat_picture);
    s.app_mut().set_recent_file(state.file());
    s.app_mut().set_clock(crate::start_tests::NOW);
    s.sync_images();
    s.settle();
    s.settle();
    assert!(s.app().fault().is_none());
    crate::start_tests::Rig2 { s }
}

#[test]
fn the_start_screen_matches_its_goldens() {
    use crate::start::recent::RecentProjects;
    use crate::start::view;
    use crate::tests::golden;
    const NOW: u64 = crate::start_tests::NOW;
    // The Hub mockup's projects: harbor-demo pinned, sandbox opened last, physics-tests.
    let mut three = RecentProjects::default();
    three.touch("C:/work/harbor-demo", "harbor-demo", NOW - 7_200);
    three.touch("C:/dev/sandbox", "sandbox", NOW - 600);
    three.touch("D:/atlas/physics-tests", "physics-tests", NOW - 2 * 86_400);
    three.touch("C:/work/ui-prototype", "ui-prototype", NOW - 4 * 86_400);
    three.toggle_pin("C:/work/harbor-demo");
    // The missing project opened last, so it is the selected one.
    let mut missing = three.clone();
    missing.touch("D:/atlas/physics-tests", "physics-tests", NOW - 60);
    for (lang, tag) in [(Lang::En, "en"), (Lang::Es, "es")] {
        let r = start_shot(&three, (1280, 800), lang, false);
        golden(&format!("studio_start_{tag}_dark"), &r.s.png());
        let r = start_shot(&missing, (1280, 800), lang, true);
        let title = [BODY, view::DETAIL, view::BLOCK, view::TITLE, view::LOCATE];
        assert!(r.s.node(&[&["studio"][..], &title[..]].concat()).is_some());
        golden(&format!("studio_start_missing_{tag}_dark"), &r.s.png());
        let r = start_shot(&RecentProjects::default(), (1280, 800), lang, false);
        golden(&format!("studio_start_none_{tag}_dark"), &r.s.png());
        let mut r = start_shot(&three, (1280, 800), lang, false);
        r.click(&[view::LIST, view::HEAD, view::NEW]);
        r.s.sync_images();
        r.settle();
        golden(&format!("studio_start_new_{tag}_dark"), &r.s.png());
    }
    let r = start_shot(&three, (720, 480), Lang::En, false);
    golden("studio_start_small_en_dark", &r.s.png());
}

/// The start screen over projects `names` (folder `C:/p/<name>`), none with a picture, the last
/// one selected, in `theme`.
fn cover_shot(names: &[&str], theme: ThemeChoice) -> crate::start_tests::Rig2 {
    let mut list = crate::start::recent::RecentProjects::default();
    for (i, name) in names.iter().enumerate() {
        let at = crate::start_tests::NOW - 1000 + u64::try_from(i).unwrap();
        list.touch(&format!("C:/p/{name}"), name, at);
    }
    let state = crate::start_tests::State::new(&format!("cover_{}_{theme:?}", names.len()));
    list.save(&state.file()).unwrap();
    let mut s = Session::studio(
        crate::tests::bridge(),
        &crate::studio_support::options((1280, 800), Lang::En, theme),
    );
    s.app_mut().set_recent_probe(|_| true, |_, _| None);
    s.app_mut().set_recent_file(state.file());
    s.app_mut().set_clock(crate::start_tests::NOW);
    s.settle();
    s.settle();
    crate::start_tests::Rig2 { s }
}

/// The letters of the cover of the row of `name`.
fn cover_letters(r: &crate::start_tests::Rig2, name: &str) -> Option<String> {
    use crate::start::view;
    let row = crate::start_tests::row(name);
    r.text(&[view::LIST, &row, view::PICTURE, view::MONOGRAM])
}

#[test]
fn cover_shows_two_initials() {
    use crate::start::view;
    // hub.md 11.2: the first letters of the first two words, split on space, `-`, `_` and a
    // lower-to-upper change, upper case; in the rows and, large, in the panel.
    let names = ["harbor demo", "physics-tests", "my_game_two", "openWorld"];
    let r = cover_shot(&names, ThemeChoice::Dark);
    for (name, want) in names.iter().zip(["HD", "PT", "MG", "OW"]) {
        assert_eq!(cover_letters(&r, name).as_deref(), Some(want), "{name}");
    }
    let panel = [view::DETAIL, view::PICTURE, view::MONOGRAM];
    assert_eq!(r.text(&panel).as_deref(), Some("OW"), "the selected one");
    let tree = r.s.host().tree();
    let big = r.node(&panel).and_then(|n| tree.style(n)).unwrap();
    assert_eq!(big.font_size, 84, "hub-monogram");
    // No entity mark stands in any more.
    let row = crate::start_tests::row("openWorld");
    assert!(r.node(&[view::LIST, &row, view::PICTURE, "icon"]).is_none());
}

#[test]
fn cover_of_one_word_shows_one_letter() {
    let names = ["sandbox", "x", "Terrain"];
    let r = cover_shot(&names, ThemeChoice::Dark);
    for (name, want) in names.iter().zip(["S", "X", "T"]) {
        assert_eq!(cover_letters(&r, name).as_deref(), Some(want), "{name}");
    }
}

#[test]
fn cover_initials_meet_aa_contrast_on_every_tile_colour() {
    use crate::start::view;
    // Lead decision 2026-12-05: the letters meet WCAG AA (4.5 to 1) on the tile in every theme.
    for theme in [ThemeChoice::Dark, ThemeChoice::Light] {
        let r = cover_shot(&["harbor demo"], theme);
        let tree = r.s.host().tree();
        let row = crate::start_tests::row("harbor demo");
        for path in [
            vec![view::LIST, row.as_str(), view::PICTURE],
            vec![view::DETAIL, view::PICTURE],
        ] {
            let tile = r.node(&path).and_then(|n| tree.style(n)).unwrap();
            let mut letters = path.clone();
            letters.push(view::MONOGRAM);
            let ink = r.node(&letters).and_then(|n| tree.style(n)).unwrap();
            let ratio = atlas_ui_style::contrast_ratio(ink.fg, tile.bg);
            assert!(ratio >= 4.5, "{theme:?} {path:?}: {ratio:.2}");
        }
    }
    // The same pair of roles in every theme the engine ships (high contrast included).
    let (ink, tile) = view::COVER_ROLES;
    for theme in [
        atlas_ui_style::Theme::studio(),
        atlas_ui_style::Theme::dark(),
        atlas_ui_style::Theme::light(),
        atlas_ui_style::Theme::high_contrast(),
    ] {
        let ratio = atlas_ui_style::contrast_ratio(theme.color(ink), theme.color(tile));
        assert!(ratio >= 4.5, "{:?}: {ratio:.2}", theme.kind);
    }
}

/// The fixture picture of the sharpness golden: 1 px light lines every 24 px on a dark ground.
#[expect(clippy::unnecessary_wraps, reason = "the signature of a probe")]
fn lined(
    _: &std::path::Path,
    size: crate::start::thumbnail::Size,
) -> Option<crate::start::thumbnail::Picture> {
    use crate::start::thumbnail::{Picture, Size, PICTURE_SIZE, ROW_SIZE};
    let (w, h) = match size {
        Size::Row => ROW_SIZE,
        Size::Large => PICTURE_SIZE,
    };
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for _ in 0..h {
        for x in 0..w {
            let v = if x % 24 == 12 { 230 } else { 30 };
            rgba.extend_from_slice(&[v, v, v, 255]);
        }
    }
    Some(Picture {
        width: w,
        height: h,
        rgba,
    })
}

#[test]
fn panel_picture_lines_stay_sharp_at_1920_by_1080_and_150() {
    use crate::start::view;
    let state = crate::start_tests::State::new("sharp_150");
    let mut list = crate::start::recent::RecentProjects::default();
    list.touch("C:/dev/sandbox", "sandbox", crate::start_tests::NOW - 600);
    list.save(&state.file()).unwrap();
    let options = SessionOptions {
        size: (1920, 1080),
        scale: 1.5,
        lang: Lang::En,
        theme: ThemeChoice::Dark,
    };
    let mut s = Session::studio(crate::tests::bridge(), &options);
    s.app_mut().set_recent_probe(|_| true, lined);
    s.app_mut().set_recent_file(state.file());
    s.app_mut().set_clock(crate::start_tests::NOW);
    s.sync_images();
    s.settle();
    s.settle();
    let node = s
        .node(&["studio", BODY, view::DETAIL, view::PICTURE])
        .unwrap();
    let pic = s.host().tree().layout_abs_rect(node).unwrap();
    // One line of the panel in physical pixels: every light run is at most 2 px wide.
    #[expect(clippy::cast_possible_truncation, reason = "pixel positions")]
    #[expect(clippy::cast_sign_loss, reason = "pixel positions")]
    let (x0, x1, y) = (
        (pic.x * 1.5).ceil() as u32 + 2,
        ((pic.x + pic.w) * 1.5).floor() as u32 - 2,
        ((pic.y + pic.h / 2.0) * 1.5) as u32,
    );
    let surface = s.host().surface();
    let (mut runs, mut run, mut widest) = (0, 0, 0);
    for x in x0..x1 {
        if surface.pixel(x, y)[0] > 60 {
            run += 1;
        } else if run > 0 {
            runs += 1;
            widest = widest.max(run);
            run = 0;
        }
    }
    assert!(widest <= 2, "a 1 px line drawn {widest} px wide");
    // Every line shows: the panel is about 1 300 px of a picture with a line each 24 of 1 920.
    let expected = (x1 - x0) * 1920 / ((pic.w * 1.5) as u32 * 24);
    assert!(runs + 2 >= expected, "{runs} lines of {expected}");
    crate::tests::golden("studio_start_sharp_en_dark_150", &s.png());
}
