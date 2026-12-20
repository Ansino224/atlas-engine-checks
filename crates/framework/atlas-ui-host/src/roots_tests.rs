//! Declaration roots: a root is declared again when, and only when, something it read changed,
//! and what comes out is what a whole declaration gives, to the pixel.

use std::time::Duration;

use atlas_platform::PlatformEvent;
use atlas_text::test_font::TestFontSpec;
use atlas_text::{FontSystem, TextStyle};
use atlas_ui::input::EventKind;
use atlas_ui::layout::{LayoutStyle, Len};
use atlas_ui::{Action, Decl, LocalKey, NodeKind, UiNode, UiTree, WidgetKey};
use atlas_ui_style::Theme;
use atlas_ui_text::TextBridge;

use crate::{FrameReport, HostConfig, Input, Model, Root, Seen, Ui, UiApp, UiHost, View, Watched};

/// What the panes show.
#[derive(Default)]
struct Data {
    title: Watched<String>,
    count: Watched<u32>,
    rows: Watched<Vec<u32>>,
    /// A pane that comes and goes: the whole declaration says which panes there are.
    extra: Watched<bool>,
}

impl Model for Data {
    fn inputs(&self, each: &mut dyn FnMut(&dyn Input)) {
        let Self {
            title,
            count,
            rows,
            extra,
        } = self;
        each(title);
        each(count);
        each(rows);
        each(extra);
    }
}

/// A small seeded generator (splitmix64).
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        (z ^ (z >> 31)) % n
    }
}

const PANES: [&str; 4] = ["title", "counter", "list", "look"];
const ROW: f32 = 12.0;

/// Four panes, each a root.
#[derive(Default)]
struct Panes {
    data: Data,
    frame: Root,
    roots: [Root; PANES.len()],
    /// The oracle: the whole tree is declared every frame.
    whole: bool,
}

fn root_key() -> WidgetKey {
    WidgetKey::root(LocalKey::named("root"), NodeKind::Panel)
}

fn pane_key(name: &str) -> WidgetKey {
    root_key().child(LocalKey::named(name), NodeKind::Scroll)
}

/// The declaration of a pane.
fn pane(name: &str, data: &Data, seen: &Seen<'_>) -> Decl {
    let label = |name: &str, text: String| Decl::named(name, NodeKind::Label).text(text);
    let decl = Decl::named(name, NodeKind::Scroll);
    match name {
        "title" => decl.child(label("text", data.title.to_string())),
        // What it reads follows what it finds: the title only for an odd count.
        "counter" => {
            let said = if *data.count % 2 == 1 {
                data.title.len()
            } else {
                0
            };
            decl.child(label("text", format!("{} {said}", *data.count)))
        }
        // The rows of its own viewport, read from the layout of the last frame.
        "list" => {
            let node = seen.find(pane_key(name));
            let offset = node
                .and_then(|n| seen.scroll_offset(n))
                .map_or(0.0, |o| o[1]);
            let height = node.and_then(|n| seen.layout_rect(n)).map_or(0.0, |r| r.h);
            let shown = (height / ROW).ceil() as usize;
            let first = (offset / ROW) as usize;
            decl.children(data.rows.iter().enumerate().map(|(i, v)| {
                let near = i >= first && i <= first + shown;
                let text = if near {
                    format!("row {v}")
                } else {
                    String::new()
                };
                label(&format!("r{i}"), text)
            }))
        }
        _ => {
            let dark = *seen.style_context().theme() == Theme::dark();
            decl.child(label("text", format!("dark {dark}")))
        }
    }
}

impl Panes {
    fn build(&mut self, view: &View<'_>) -> Decl {
        let (data, time) = (&self.data, view.time_ms);
        let mut root = self.frame.declare(data, view.tree, time, |_| {
            let root = Decl::named("root", NodeKind::Panel);
            if *data.extra {
                root.child(Decl::named("extra", NodeKind::Label).text("extra"))
            } else {
                root
            }
        });
        for (name, at) in PANES.iter().zip(&mut self.roots) {
            root.children
                .push(at.declare(data, view.tree, time, |seen| pane(name, data, seen)));
        }
        root
    }
}

impl UiApp for Panes {
    fn declare(&mut self, view: &View<'_>) -> Decl {
        self.build(view)
    }

    fn declare_if_changed(&mut self, view: &View<'_>) -> Option<Decl> {
        (self.whole || self.frame.stale(&self.data, view.tree)).then(|| self.build(view))
    }

    fn declare_parts(&mut self, view: &View<'_>) -> Vec<(WidgetKey, Decl)> {
        let data = &self.data;
        let mut parts = Vec::new();
        for (name, root) in PANES.iter().zip(&mut self.roots) {
            if root.stale(data, view.tree) {
                let decl =
                    root.declare(data, view.tree, view.time_ms, |seen| pane(name, data, seen));
                parts.push((pane_key(name), decl));
            }
        }
        parts
    }

    fn configure(&mut self, ui: &mut Ui<'_>) {
        for name in PANES {
            let node = ui.tree.find(pane_key(name)).unwrap();
            let mut style = LayoutStyle::for_kind(NodeKind::Scroll);
            style.grow = 1.0;
            style.basis = Len::Px(0.0);
            style.min_height = Len::Px(0.0);
            ui.tree.set_layout_style(node, style).unwrap();
            for row in ui.tree.children(node).collect::<Vec<_>>() {
                let mut style = LayoutStyle::for_kind(NodeKind::Label);
                style.height = Len::Px(ROW);
                style.shrink = 0.0;
                ui.tree.set_layout_style(row, style).unwrap();
            }
        }
    }

    fn on_action(&mut self, ui: &mut Ui<'_>, action: &Action) {
        // The pointer that enters the counter counts.
        if let Action::Event(d) = action {
            if matches!(d.event, EventKind::Enter { .. }) && d.target == pane_key("counter") {
                assert!(ui.tree.find(d.target).is_some());
                *self.data.count += 1;
            }
        }
    }
}

fn host() -> UiHost {
    let mut fonts = FontSystem::new();
    fonts
        .add_font_bytes(TestFontSpec::default().build(), "CC0-1.0")
        .unwrap();
    UiHost::new(
        TextBridge::new(fonts, TextStyle::new(&["Atlas Test"], 10.0)),
        &HostConfig {
            size: (160, 200),
            scale: 1.0,
            theme: Theme::dark(),
            pad_text: true,
        },
    )
}

fn panes(whole: bool) -> Panes {
    let mut app = Panes {
        whole,
        ..Panes::default()
    };
    app.data.title.assign("Atlas".to_owned());
    app.data.rows.assign((0..30).collect());
    app
}

fn frame(host: &mut UiHost, app: &mut Panes, events: &[PlatformEvent]) -> FrameReport {
    let report = host.frame(app, events, Duration::from_millis(16));
    assert_eq!(report.error, None);
    report
}

/// The panes a frame declared on their own.
fn declared(report: &FrameReport) -> Vec<&'static str> {
    let keys = report.parts.iter().map(|(key, _)| *key);
    keys.map(|k| *PANES.iter().find(|n| pane_key(n) == k).unwrap())
        .collect()
}

/// A host and its app at rest.
fn rest() -> (UiHost, Panes) {
    let (mut host, mut app) = (host(), panes(false));
    for _ in 0..4 {
        frame(&mut host, &mut app, &[]);
    }
    (host, app)
}

#[test]
fn unchanged_root_is_not_declared() {
    let (mut host, mut app) = rest();
    let before: Vec<u64> = app.roots.iter().map(Root::declared).collect();
    let report = frame(&mut host, &mut app, &[]);
    assert_eq!(report.declared, 0, "a frame at rest");
    assert!(report.parts.is_empty());
    app.data.rows.push(99);
    let report = frame(&mut host, &mut app, &[]);
    assert_eq!(declared(&report), ["list"]);
    assert_eq!(report.declared, 32, "the pane and its 31 rows");
    let after: Vec<u64> = app.roots.iter().map(Root::declared).collect();
    assert_eq!(after, [before[0], before[1], before[2] + 1, before[3]]);
    // The same value again is no change, and neither is work that says it did nothing.
    frame(&mut host, &mut app, &[]);
    app.data.title.assign("Atlas".to_owned());
    app.data.rows.change_if(|r| r.len(), |n| *n > 100);
    assert_eq!(frame(&mut host, &mut app, &[]).declared, 0);
}

#[test]
fn root_key_change_redeclares_that_root() {
    let (mut host, mut app) = rest();
    // An even count does not read the title, an odd one does: the key follows the reads.
    app.data.title.assign("New".to_owned());
    assert_eq!(declared(&frame(&mut host, &mut app, &[])), ["title"]);
    frame(&mut host, &mut app, &[]);
    app.data.count.assign(1);
    assert_eq!(declared(&frame(&mut host, &mut app, &[])), ["counter"]);
    frame(&mut host, &mut app, &[]);
    app.data.title.assign("Newer".to_owned());
    let both = frame(&mut host, &mut app, &[]);
    assert_eq!(declared(&both), ["title", "counter"]);
    // Once more over the layout of the change, then rest.
    assert_eq!(
        declared(&frame(&mut host, &mut app, &[])),
        ["title", "counter"]
    );
    assert_eq!(frame(&mut host, &mut app, &[]).declared, 0);
    // What it read of the tree is in the key too: the theme, and the scroll of its viewport.
    host.set_theme(Theme::light());
    assert_eq!(declared(&frame(&mut host, &mut app, &[])), ["look"]);
    frame(&mut host, &mut app, &[]);
    let wheel = [
        PlatformEvent::MouseMove { x: 20.0, y: 110.0 },
        PlatformEvent::Scroll { dx: 0.0, dy: -1.0 },
    ];
    assert_eq!(declared(&frame(&mut host, &mut app, &wheel)), ["list"]);
    frame(&mut host, &mut app, &[]);
    // Which panes there are is the whole declaration's.
    app.data.extra.assign(true);
    let report = frame(&mut host, &mut app, &[]);
    assert!(report.parts.is_empty() && report.declared > 30);
}

#[test]
fn a_root_that_read_the_clock_is_stale_but_asks_for_no_frame() {
    let (host, app) = rest();
    let mut root = Root::default();
    // The first declaration shows a change, the second settles it.
    for _ in 0..2 {
        let read = root.declare(&app.data, host.tree(), 5, |seen| seen.time_ms() + 1);
        assert_eq!(read, 6);
    }
    assert!(root.stale(&app.data, host.tree()));
    assert!(!root.unsettled(&app.data, host.tree()));
}

#[test]
fn a_settled_root_is_declared_once_for_a_change() {
    let (host, mut app) = rest();
    let mut root = Root::default();
    for title in ["One", "Two"] {
        app.data.title.assign(title.to_owned());
        assert!(root.stale(&app.data, host.tree()));
        root.declare(&app.data, host.tree(), 0, |_| app.data.title.len());
        assert!(root.stale(&app.data, host.tree()), "once more by itself");
        root.settle();
        assert!(!root.stale(&app.data, host.tree()));
    }
}

#[test]
fn a_cell_that_is_gone_is_a_change() {
    let (host, _) = rest();
    let mut models = vec![Data::default(), Data::default()];
    let mut root = Root::default();
    for _ in 0..2 {
        root.declare(&&models[..], host.tree(), 0, |_| models[1].title.len());
    }
    assert!(!root.stale(&&models[..], host.tree()));
    models.pop();
    assert!(root.stale(&&models[..], host.tree()));
}

#[test]
fn a_replaced_cell_is_a_change() {
    let (mut host, mut app) = rest();
    app.data.title = Watched::new("Other".to_owned());
    assert_eq!(declared(&frame(&mut host, &mut app, &[])), ["title"]);
    frame(&mut host, &mut app, &[]);
    let tree: &UiTree = host.tree();
    assert!(app.roots.iter().all(|r| !r.stale(&app.data, tree)));
    app.roots[3].mark();
    assert_eq!(declared(&frame(&mut host, &mut app, &[])), ["look"]);
}

/// Every node, in order: its name, kind, text, place and scroll.
fn picture(tree: &UiTree) -> String {
    fn node(tree: &UiTree, n: UiNode, out: &mut String) {
        use std::fmt::Write as _;
        let (rect, scroll) = (tree.layout_abs_rect(n), tree.scroll_offset(n));
        let what = (tree.key(n), tree.kind(n), tree.text(n));
        writeln!(out, "{what:?} {rect:?} {scroll:?}").unwrap();
        tree.children(n).for_each(|c| node(tree, c, out));
    }
    let mut out = String::new();
    tree.root().iter().for_each(|r| node(tree, *r, &mut out));
    out
}

#[test]
fn root_declaration_equals_whole_declaration() {
    let mut parts = 0;
    for seed in 0..24 {
        let mut rng = Rng(seed);
        let mut a = (host(), panes(false));
        let mut b = (host(), panes(true));
        for step in 0..60 {
            let mut events = Vec::new();
            let pick = rng.below(9);
            match pick {
                0 | 1 => events.push(PlatformEvent::MouseMove {
                    x: rng.below(160) as f64,
                    y: rng.below(200) as f64,
                }),
                2 => events.push(PlatformEvent::Scroll {
                    dx: 0.0,
                    dy: rng.below(5) as f64 - 2.0,
                }),
                3 => events.push(PlatformEvent::Resized {
                    width: 120 + rng.below(60) as u32,
                    height: 150 + rng.below(80) as u32,
                }),
                _ => {}
            }
            let (value, light) = (rng.below(40) as u32, rng.below(2) == 0);
            for (host, app) in [&mut a, &mut b] {
                match pick {
                    4 => app.data.title.assign("x".repeat(value as usize % 7)),
                    5 => app.data.count.assign(value % 5),
                    6 => app.data.rows.push(value),
                    7 => app.data.rows.retain(|v| v % 7 != value % 7),
                    8 if light => app.data.extra.assign(value % 2 == 0),
                    8 => host.set_theme(if value % 2 == 0 {
                        Theme::light()
                    } else {
                        Theme::dark()
                    }),
                    _ => {}
                }
            }
            let report = frame(&mut a.0, &mut a.1, &events);
            frame(&mut b.0, &mut b.1, &events);
            parts += report.parts.len();
            let at = format!("seed {seed}, step {step}, action {pick}");
            assert_eq!(picture(a.0.tree()), picture(b.0.tree()), "{at}");
            assert!(a.0.surface().data == b.0.surface().data, "pixels: {at}");
        }
    }
    assert!(parts > 300, "the roots were used: {parts}");
}
