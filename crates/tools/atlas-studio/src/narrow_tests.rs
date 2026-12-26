//! Narrow windows and large scales (SA-7): the bars never cut a control, what does not fit is in
//! their overflow menus, Play, Pause and Stop always show, the view's bar stays off the axis
//! gizmo, the console yields before the view and the numbers of a vector are readable.

use atlas_platform::{ButtonState, Key as PKey, PlatformEvent};
use atlas_ui::layout::{Avail, Constraint, MeasureCall, Rect};
use atlas_ui::{LocalKey, NodeKind, UiNode};
use atlas_ui_text::NodeText;

use crate::docking_tests::{card, left, rect};
use crate::panels::{console, inspector};
use crate::play::tests::{FakeLauncher, Shared as FakeState};
use crate::play::{Frame, PlayState};
use crate::session::{Session, SessionOptions, ThemeChoice};
use crate::strings::Lang;
use crate::studio_support::{components, Folder, Rig, SCENE};
use crate::viewport::panel as viewport;

/// The window sizes, in physical pixels.
const SIZES: [(u32, u32); 8] = [
    (1024, 640),
    (1100, 900),
    (1280, 720),
    (1366, 768),
    (1600, 900),
    (1920, 1080),
    (2200, 1200),
    (2560, 1440),
];
const SCALES: [f64; 5] = [1.0, 1.25, 1.5, 1.75, 2.0];

/// The controls of the title bar and of the toolbar row, in a window wide enough for all.
const HEADER: [&str; 15] = [
    "file",
    "edit",
    "view",
    "run",
    "ws_scene",
    "ws_script",
    "ws_interface",
    "ws_animation",
    "ws_audio",
    "ws_add",
    "play",
    "pause",
    "stop",
    "target",
    "layout",
];
const TOOLBAR: [&str; 13] = [
    "select",
    "move",
    "rotate",
    "scale",
    "global",
    "local",
    "pivot",
    "snap",
    "snap_move",
    "snap_rotate",
    "snap_scale",
    "new",
    "search",
];
const VIEW: [&str; 6] = [
    "projection",
    "shading",
    "grid",
    "axis_x",
    "axis_y",
    "axis_z",
];

fn rig_at(test: &str, size: (u32, u32), scale: f64, lang: Lang) -> Rig {
    rig_of(test, SCENE, size, scale, lang)
}

fn rig_of(test: &str, scene: &str, size: (u32, u32), scale: f64, lang: Lang) -> Rig {
    let dir = Folder::project(test, scene);
    let mut s = Session::studio(
        crate::tests::bridge(),
        &SessionOptions {
            size,
            scale,
            lang,
            theme: ThemeChoice::Dark,
        },
    );
    s.app_mut().set_components(components());
    s.app_mut().open(dir.path()).unwrap();
    let mut r = Rig { s, dir };
    r.settle();
    r
}

fn resize(r: &mut Rig, (width, height): (u32, u32)) {
    r.events(&[PlatformEvent::Resized { width, height }]);
    r.settle();
}

/// The node named `name` shown under `from`, not inside a closed popup.
fn shown(r: &Rig, from: UiNode, name: &str) -> Option<UiNode> {
    let tree = r.tree();
    let mut stack = vec![from];
    while let Some(n) = stack.pop() {
        if tree.is_visible(n) != Some(true) || tree.kind(n) == Some(NodeKind::Popup) {
            continue;
        }
        if n != from && tree.local_key(n) == Some(LocalKey::named(name)) {
            return Some(n);
        }
        stack.extend(tree.children(n));
    }
    None
}

/// The node named `name` anywhere under `from`, in closed popups too.
fn any(r: &Rig, from: UiNode, name: &str) -> Option<UiNode> {
    let tree = r.tree();
    let mut stack: Vec<UiNode> = tree.children(from).collect();
    while let Some(n) = stack.pop() {
        if tree.local_key(n) == Some(LocalKey::named(name)) {
            return Some(n);
        }
        stack.extend(tree.children(n));
    }
    None
}

/// A click on `node` in a window of `scale` (a platform event is in physical pixels).
fn click(r: &mut Rig, node: UiNode, scale: f64) {
    let (x, y) = r.centre(node);
    r.events(&[
        PlatformEvent::MouseMove {
            x: f64::from(x) * scale,
            y: f64::from(y) * scale,
        },
        left(ButtonState::Pressed),
        left(ButtonState::Released),
    ]);
    r.settle();
}

fn bar(r: &Rig, name: &str) -> UiNode {
    r.s.node(&["studio", name]).expect("the bar")
}

/// Where the menu of what does not fit hangs: the bar's own node `more`.
fn more(r: &Rig, bar: UiNode) -> Option<UiNode> {
    shown(r, bar, "more")
}

fn inside(a: Rect, b: Rect) -> bool {
    a.x >= b.x - 0.6
        && a.y >= b.y - 0.6
        && a.x + a.w <= b.x + b.w + 0.6
        && a.y + a.h <= b.y + b.h + 0.6
}

fn meets(a: Rect, b: Rect) -> bool {
    a.x + a.w > b.x + 0.6 && b.x + b.w > a.x + 0.6 && a.y + a.h > b.y + 0.6 && b.y + b.h > a.y + 0.6
}

/// Every text under `from` fits its box.
fn texts_fit(r: &Rig, from: UiNode, at: &str) {
    let tree = r.tree();
    let mut text = crate::tests::bridge();
    let mut stack = vec![from];
    while let Some(n) = stack.pop() {
        if tree.is_visible(n) != Some(true) || tree.kind(n) == Some(NodeKind::Popup) {
            continue;
        }
        stack.extend(tree.children(n));
        let (Some(t), Some(kind), Some(style)) = (tree.text(n), tree.kind(n), tree.style(n)) else {
            continue;
        };
        if t.is_empty() || !matches!(kind, NodeKind::Label | NodeKind::Button) {
            continue;
        }
        let call = MeasureCall {
            node: n,
            kind,
            text: t,
            constraint: Constraint {
                known_w: None,
                known_h: None,
                avail_w: Avail::MaxContent,
                avail_h: Avail::MaxContent,
            },
        };
        let wide = text.measure_node(&call, NodeText::of(style)).w;
        let room = rect(r, n).w - f32::from(style.pad_x);
        assert!(wide <= room + 0.6, "{at}: {t:?} needs {wide}, has {room}");
    }
}

/// The controls `names` of the bar `bar`: whole, apart, and those that are not shown in the
/// bar's menu. `whole` is where they must be.
fn controls(r: &Rig, bar: UiNode, names: &[&str], whole: Rect, at: &str) {
    let menu = more(r, bar);
    let mut seen: Vec<(String, Rect)> = Vec::new();
    for name in names {
        match shown(r, bar, name).filter(|n| menu.is_none_or(|m| any(r, m, name) != Some(*n))) {
            Some(n) => seen.push(((*name).to_owned(), rect(r, n))),
            None => assert!(
                menu.is_some_and(|m| any(r, m, name).is_some()),
                "{at}: {name} is nowhere"
            ),
        }
    }
    if let Some(m) = menu {
        seen.push(("more".to_owned(), rect(r, m)));
    }
    for (name, c) in &seen {
        assert!(c.w > 8.0 && c.h > 8.0, "{at}: {name} has no room: {c:?}");
        assert!(inside(*c, whole), "{at}: {name} is cut: {c:?} in {whole:?}");
    }
    for (i, (a, ra)) in seen.iter().enumerate() {
        for (b, rb) in &seen[i + 1..] {
            assert!(!meets(*ra, *rb), "{at}: {a} {ra:?} meets {b} {rb:?}");
        }
    }
    for name in names {
        if let Some(n) = shown(r, bar, name) {
            whole_inside(r, n, rect(r, n), at);
        }
    }
}

/// Everything under `from` (no closed popup) is inside `frame`.
fn whole_inside(r: &Rig, from: UiNode, frame: Rect, at: &str) {
    for c in r.tree().children(from) {
        if r.tree().is_visible(c) != Some(true) || r.tree().kind(c) == Some(NodeKind::Popup) {
            continue;
        }
        let part = rect(r, c);
        assert!(inside(part, frame), "{at}: {part:?} leaves {frame:?}");
        // A field scrolls its text inside its box.
        if r.tree().kind(c) != Some(NodeKind::TextInput) {
            whole_inside(r, c, frame, at);
        }
    }
}

fn check_bars(r: &Rig, at: &str) {
    for (name, names) in [("header", &HEADER[..]), ("toolbar", &TOOLBAR[..])] {
        let node = bar(r, name);
        controls(r, node, names, rect(r, node), at);
        texts_fit(r, node, at);
    }
}

fn check_view(r: &Rig, at: &str) {
    let content = r.panel(viewport::ID).expect("the view");
    let view = r.under(content, &[viewport::VIEW]).expect("the picture");
    let whole = rect(r, view);
    let mut seen: Vec<(String, Rect)> = Vec::new();
    for name in VIEW.into_iter().chain(["view_more"]) {
        let node = shown(r, view, name);
        if let Some(n) = node {
            // The balls move with the camera; their plate stands for them.
            let part = if name.starts_with("axis_") {
                shown(r, view, "axes").expect("the plate")
            } else {
                n
            };
            seen.push((name.to_owned(), rect(r, part)));
        } else if name != "view_more" {
            assert!(
                shown(r, view, "view_more").is_some()
                    && any(r, content, &format!("{name}_item")).is_some(),
                "{at}: {name} is nowhere"
            );
        }
    }
    let plate = |n: &str| n.starts_with("axis_");
    for (i, (a, ra)) in seen.iter().enumerate() {
        assert!(inside(*ra, whole), "{at}: {a} is cut: {ra:?} in {whole:?}");
        for (b, rb) in &seen[i + 1..] {
            if !(plate(a) && plate(b)) {
                assert!(!meets(*ra, *rb), "{at}: {a} {ra:?} meets {b} {rb:?}");
            }
        }
    }
    if let Some(b) = shown(r, view, "view_bar") {
        texts_fit(r, b, at);
    }
}

/// Every size, scale and language, each with a state of the run.
fn sweep(test: &str, check: impl Fn(&mut Rig, &str)) {
    for scale in SCALES {
        for lang in [Lang::En, Lang::Es] {
            let mut r = rig_at(test, SIZES[0], scale, lang);
            for size in SIZES {
                resize(&mut r, size);
                check(&mut r, &format!("{size:?} at {scale} in {lang:?}"));
            }
        }
    }
}

/// A paused run that shows its longest chip.
fn pause(r: &mut Rig) {
    let fake = FakeState::default();
    r.s.app_mut()
        .set_launcher(Box::new(FakeLauncher(fake.clone())));
    r.key(PKey::F(5), &[]);
    fake.borrow_mut()
        .pending
        .push("atlas run: started fixture scene scenes/main.atl entities 4".into());
    r.settle();
    let size = fake.borrow().sizes.last().copied().unwrap_or((8, 8));
    fake.borrow_mut().frames.push(Frame {
        width: size.0,
        height: size.1,
        tick: 123_456,
        pixels: vec![0; (size.0 * size.1 * 4) as usize],
        pointer: false,
    });
    r.settle();
    r.key(PKey::F(6), &[]);
    r.settle();
    assert_eq!(r.studio().shared().play.state(), PlayState::Paused);
}

#[test]
fn no_control_is_cut_at_any_size() {
    sweep("narrow-cut", |r, at| check_bars(r, at));
}

#[test]
fn play_pause_and_stop_are_always_visible() {
    for (scale, lang) in [
        (1.0, Lang::En),
        (1.0, Lang::Es),
        (1.5, Lang::Es),
        (2.0, Lang::Es),
    ] {
        let mut r = rig_at("narrow-play", (1600, 900), scale, lang);
        pause(&mut r);
        for size in SIZES {
            resize(&mut r, size);
            let at = format!("paused, {size:?} at {scale} in {lang:?}");
            check_bars(&r, &at);
            let header = bar(&r, "header");
            for name in ["play", "pause", "stop"] {
                let n = shown(&r, header, name).unwrap_or_else(|| panic!("{at}: no {name}"));
                assert!(inside(rect(&r, n), rect(&r, header)), "{at}: {name}");
            }
        }
        // While it stops, the stop says so or shows its icon, whole.
        r.s.app_mut().play_control(crate::play::PlayEvent::Stop);
        r.settle();
        for size in SIZES {
            resize(&mut r, size);
            let at = format!("stopping, {size:?} at {scale} in {lang:?}");
            let header = bar(&r, "header");
            let n = shown(&r, header, "stop").unwrap_or_else(|| panic!("{at}: no stop"));
            assert!(inside(rect(&r, n), rect(&r, header)), "{at}");
            texts_fit(&r, header, &at);
        }
    }
}

#[test]
fn the_paused_chip_is_readable() {
    let mut r = rig_at("narrow-chip", (1280, 720), 1.0, Lang::Es);
    pause(&mut r);
    for size in [(1280, 720), (1600, 900)] {
        resize(&mut r, size);
        let chip = shown(&r, bar(&r, "header"), "chip").expect("the chip");
        let tick = shown(&r, chip, "tick").expect("the tick of the pause");
        assert!(r.tree().text(tick).unwrap_or("").contains("123456"));
        texts_fit(&r, chip, &format!("{size:?}"));
    }
}

#[test]
fn what_folds_is_in_the_overflow_menu() {
    let mut r = rig_at("narrow-menu", (1280, 720), 2.0, Lang::Es);
    // Wide, nothing folds and there is no menu.
    resize(&mut r, (3200, 1600));
    for name in ["header", "toolbar"] {
        assert!(more(&r, bar(&r, name)).is_none(), "{name}");
    }
    resize(&mut r, (1024, 640));
    let open = |r: &mut Rig, name: &str| {
        let m = more(r, bar(r, name)).unwrap_or_else(|| panic!("no menu in {name}"));
        click(r, m, 2.0);
        let popup = any(r, m, "open_menu").expect("its menu");
        assert_eq!(r.tree().is_visible(popup), Some(true), "{name} opens");
        for item in r.tree().children(popup).collect::<Vec<_>>() {
            texts_fit(r, item, name);
        }
        popup
    };
    // A workspace chosen there is shown.
    let popup = open(&mut r, "header");
    let item = any(&r, popup, "ws_script").expect("the Script workspace");
    click(&mut r, item, 2.0);
    assert_eq!(
        r.studio().panels().preset(),
        Some(crate::layouts::Preset::Script)
    );
    // The run target switches there.
    let popup = open(&mut r, "header");
    if let Some(item) = any(&r, popup, "target") {
        // The folded target is a submenu: it opens, and one of its targets is chosen.
        let before = r.studio().shared().play.mode();
        click(&mut r, item, 2.0);
        let other = if before == crate::play::PlayMode::Window {
            "game"
        } else {
            "window"
        };
        let choice = any(&r, popup, other).expect("the targets of the submenu");
        click(&mut r, choice, 2.0);
        assert_ne!(r.studio().shared().play.mode(), before);
    } else {
        r.key(PKey::Escape, &[]);
    }
    // The pivot switches there.
    let popup = open(&mut r, "toolbar");
    let item = any(&r, popup, "pivot").expect("the pivot");
    let before = r.studio().shared().view.gizmo().pivot_mode;
    click(&mut r, item, 2.0);
    assert_ne!(r.studio().shared().view.gizmo().pivot_mode, before);
}

#[test]
fn the_view_bar_never_meets_the_gizmo() {
    sweep("narrow-view", |r, at| check_view(r, at));
    // What folds there works.
    let mut r = rig_at("narrow-view-menu", (1024, 640), 2.0, Lang::Es);
    let content = r.panel(viewport::ID).unwrap();
    let button = any(&r, content, "view_more").expect("the view's menu");
    click(&mut r, button, 2.0);
    let content = r.panel(viewport::ID).unwrap();
    let item = any(&r, content, "grid_item").expect("the grid");
    let before = r.studio().shared().view.camera().grid;
    click(&mut r, item, 2.0);
    assert_ne!(r.studio().shared().view.camera().grid, before);
}

#[test]
fn the_console_yields_before_the_view() {
    let mut r = rig_at("narrow-yield", (1280, 720), 1.0, Lang::En);
    let tall = card(&r, console::ID).h;
    resize(&mut r, (1280, 460));
    let (view, console) = (card(&r, viewport::ID).h, card(&r, console::ID).h);
    assert!(
        console < tall - 40.0,
        "the console gave: {tall} to {console}"
    );
    assert!(view > console, "the view {view} over the console {console}");
    resize(&mut r, (1280, 720));
    assert!(
        (card(&r, console::ID).h - tall).abs() < 1.0,
        "and comes back"
    );
}

/// The levels can be filtered and counted in the console of a small window and of a large scale,
/// with nothing over the panel's menu, whatever the counts; the rest is in that menu.
#[test]
fn a_narrow_console_keeps_its_filters() {
    let chips = [console::ERRORS, console::WARNINGS, console::MESSAGES];
    for (size, scale, lang) in [
        ((1024, 640), 1.0, Lang::En),
        ((1024, 640), 1.0, Lang::Es),
        ((1600, 900), 1.5, Lang::En),
        ((1600, 900), 1.5, Lang::Es),
    ] {
        let at = format!("{size:?} x{scale} {lang:?}");
        let mut r = rig_at("narrow-filters", size, scale, lang);
        let check = |r: &Rig, wanted: &[&str]| {
            let slot = r.slot(console::ID).unwrap();
            let menu = rect(
                r,
                r.under(slot, &[crate::look::HEADER, crate::look::MORE])
                    .unwrap(),
            );
            let bar = r
                .under(r.panel(console::ID).unwrap(), &[console::FILTER])
                .unwrap();
            for name in wanted {
                let chip = shown(r, bar, name).unwrap_or_else(|| panic!("{at}: no {name}"));
                let icon = rect(r, shown(r, chip, "icon").expect("its icon"));
                let count = rect(r, shown(r, chip, "count").expect("its count"));
                assert!(icon.x + icon.w <= count.x + 0.5, "{at}: {name}");
                let chip = rect(r, chip);
                assert!(count.x + count.w <= chip.x + chip.w + 0.5, "{at}: {name}");
                assert!(
                    chip.x + chip.w <= menu.x + 0.5,
                    "{at}: {name} over the menu"
                );
            }
            bar
        };
        let bar = check(&r, &chips);
        let error = |i: u32| {
            let e = atlas_core::AtlasError::NotFound(i.to_string());
            crate::panel::Diagnostic::of(&e, None)
        };
        let listed = |r: &Rig| {
            let content = r.panel(console::ID).unwrap();
            r.under(content, &[console::LIST]).is_some()
        };
        r.s.app_mut().shared_mut().report(error(0));
        r.settle();
        assert!(listed(&r), "{at}");
        let chip = shown(&r, bar, console::ERRORS).unwrap();
        click(&mut r, chip, scale);
        assert!(!listed(&r), "{at}: the chip filters");
        click(&mut r, chip, scale);
        assert!(listed(&r), "{at}: and shows them again");
        // Many errors: what there is room for stays, whole, the errors first.
        for i in 0..1_234 {
            r.s.app_mut().shared_mut().report(error(i % 7));
        }
        r.settle();
        check(&r, &chips[..1]);
    }
}

#[test]
fn the_inspector_head_is_whole() {
    for scale in SCALES {
        for lang in [Lang::En, Lang::Es] {
            let mut r = rig_of("narrow-head", VECTORS, SIZES[0], scale, lang);
            let name = r.under(r.row("ent_short"), &["name"]).unwrap();
            click(&mut r, name, scale);
            for (complete, size) in SIZES.into_iter().flat_map(|s| [(false, s), (true, s)]) {
                let panel = r.panel(inspector::ID).unwrap();
                let mode = [inspector::SIMPLE, inspector::COMPLETE][usize::from(complete)];
                let mode = any(&r, panel, mode).unwrap();
                click(&mut r, mode, scale);
                resize(&mut r, size);
                let at = format!("{size:?} at {scale} in {lang:?}, complete {complete}");
                let panel = r.panel(inspector::ID).unwrap();
                let head = r.under(panel, &[inspector::HEAD]).expect("the head");
                let frame = rect(&r, panel);
                whole_inside(&r, head, frame, &at);
                let parts: Vec<(UiNode, Rect)> =
                    r.tree().children(head).map(|c| (c, rect(&r, c))).collect();
                for (i, (_, a)) in parts.iter().enumerate() {
                    for (_, b) in &parts[i + 1..] {
                        assert!(!meets(*a, *b), "{at}: {a:?} meets {b:?}");
                    }
                }
                texts_fit(&r, any(&r, head, inspector::MODE).unwrap(), &at);
                let id = any(&r, head, inspector::ENTITY_ID);
                assert_eq!(id.is_some(), complete, "{at}");
                if let Some(id) = id {
                    texts_fit(&r, id, &at);
                }
            }
        }
    }
}

/// The numbers of the vector row `key` of the inspector: the box of each, and its text.
fn numbers(r: &Rig, key: &str) -> Vec<(UiNode, UiNode)> {
    let panel = r.panel(inspector::ID).unwrap();
    let row = r.under(panel, &[inspector::GRID, key]).expect("the row");
    (0..3)
        .map(|i| {
            let b = any(r, row, &format!("{key}#{i}")).expect("a box");
            (b, any(r, b, "value").expect("its text"))
        })
        .collect()
}

const VECTORS: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_short\", name: \"One\", transform: { position: [1.209, 2.0, 3.5], rotation: [0.0, 0.0, 0.0, 1.0], scale: [1.0, 1.0, 1.0] } },
    { id: \"ent_long1\", name: \"Two\", transform: { position: [-123.45678, 0.0001, 12.5], rotation: [0.0, 0.0, 0.0, 1.0], scale: [1.0, 1.0, 1.0] } },
  ],
}
";

#[test]
fn vector_numbers_are_readable_when_narrow() {
    for (size, scale) in [
        ((1600, 900), 1.0),
        ((1280, 720), 1.0),
        ((1024, 640), 1.0),
        ((1280, 720), 1.5),
        ((1280, 720), 2.0),
        ((1024, 640), 2.0),
    ] {
        let at = format!("{size:?} at {scale}");
        let mut r = rig_of("narrow-vector", VECTORS, size, scale, Lang::Es);
        for id in ["ent_short", "ent_long1"] {
            let name = r.under(r.row(id), &["name"]).unwrap();
            click(&mut r, name, scale);
            let found = numbers(&r, "f:transform.position");
            for (b, t) in &found {
                let style = *r.tree().style(*t).unwrap();
                let mut text = crate::tests::bridge();
                let mut wide = |s: &str| {
                    let call = MeasureCall {
                        node: *t,
                        kind: NodeKind::Label,
                        text: s,
                        constraint: Constraint {
                            known_w: None,
                            known_h: None,
                            avail_w: Avail::MaxContent,
                            avail_h: Avail::MaxContent,
                        },
                    };
                    text.measure_node(&call, NodeText::of(&style)).w
                };
                let room = rect(&r, *t).w - f32::from(style.pad_x);
                assert!(
                    wide("0.000") <= room + 0.6,
                    "{at}: five characters in {room}"
                );
                let shown = r.tree().text(*t).unwrap_or("").to_owned();
                assert!(wide(&shown) <= room + 0.6, "{at}: {shown} is cut in {room}");
                assert!(inside(rect(&r, *t), rect(&r, *b)), "{at}: {shown}");
            }
        }
        // The full value is a pause of the pointer away (where the grid shows the number).
        let (b, _) = numbers(&r, "f:transform.position")[0];
        let panel = r.panel(inspector::ID).unwrap();
        let grid = rect(&r, r.under(panel, &[inspector::GRID]).unwrap());
        let (x, y) = r.centre(b);
        if y < grid.y || y > grid.y + grid.h {
            continue;
        }
        r.events(&[PlatformEvent::MouseMove {
            x: f64::from(x) * scale,
            y: f64::from(y) * scale,
        }]);
        for _ in 0..80 {
            r.s.frame(&[], crate::studio_support::FRAME);
        }
        let tip = r.s.node(&["studio", "tips", "text"]).expect("a tooltip");
        assert_eq!(r.tree().text(tip), Some("-123.45678"), "{at}");
    }
}

#[test]
fn what_is_behind_another_tab_stays_as_it_was() {
    let mut r = rig_of("narrow-behind", VECTORS, (1280, 720), 1.0, Lang::En);
    let run = |r: &mut Rig, id: &str, args: &[(&str, &str)]| {
        crate::docking_tests::run(r, id, args);
    };
    r.click_row("ent_short", &[]);
    r.s.app_mut()
        .shared_mut()
        .report(crate::panel::Diagnostic::run_line(
            String::new(),
            format!("error: {}", "a long line ".repeat(30)),
        ));
    let target = [
        ("panel", console::ID),
        ("to", "tab"),
        ("target", inspector::ID),
    ];
    run(&mut r, "studio.panel.move", &target);
    // The text of the console's line, its search and the bar of the view.
    let line = |r: &Rig| {
        let c = r.panel(console::ID).expect("the console");
        let row = r.under(c, &[console::LIST, "d0"]).expect("the line");
        r.tree()
            .text(any(r, row, "text").unwrap())
            .unwrap()
            .to_owned()
    };
    let before = line(&r);
    assert!(before.contains('\n'), "{before}");
    for over in [inspector::ID, console::ID, inspector::ID] {
        run(&mut r, "studio.panel.activate", &[("panel", over)]);
        assert_eq!(line(&r), before, "{over} in front");
    }
    run(&mut r, "studio.panel.activate", &[("panel", console::ID)]);
    let shape = |r: &Rig, id: &str| {
        let mut out = Vec::new();
        let mut stack = vec![r.panel(id).expect("a panel")];
        while let Some(n) = stack.pop() {
            out.push((r.tree().local_key(n), r.tree().text(n).map(str::to_owned)));
            stack.extend(r.tree().children(n));
        }
        out
    };
    // The view behind the game, the inspector behind the console: the same nodes as in front.
    run(&mut r, "studio.panel.activate", &[("panel", inspector::ID)]);
    let (view, inspected) = (shape(&r, viewport::ID), shape(&r, inspector::ID));
    run(
        &mut r,
        "studio.panel.toggle",
        &[("panel", crate::panels::game::ID)],
    );
    assert_eq!(shape(&r, viewport::ID), view);
    run(&mut r, "studio.panel.activate", &[("panel", console::ID)]);
    let wrapped = |r: &Rig| {
        let panel = r.panel(inspector::ID).unwrap();
        let row = r.under(panel, &[inspector::GRID, "f:transform.position"]);
        row.and_then(|n| r.tree().layout_style(n).map(|s| s.height))
    };
    let behind = wrapped(&r);
    run(&mut r, "studio.panel.activate", &[("panel", inspector::ID)]);
    assert!(behind.is_some() && behind == wrapped(&r));
    assert_eq!(shape(&r, inspector::ID), inspected);
}
