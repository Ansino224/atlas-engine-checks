//! The host frame loop with the scripted frame driver: no window, no GPU.

use std::time::Duration;

use atlas_platform::{run_scripted, App, ButtonState, Flow, FrameContext, InputState};
use atlas_platform::{MouseButton, PlatformEvent};
use atlas_text::test_font::TestFontSpec;
use atlas_text::{FontSystem, TextStyle};
use atlas_ui::layout::{Align, LayoutStyle, Len, PhysRect};
use atlas_ui::{Action, Decl, LocalKey, NodeKind, NodeProps, UiNode, UiTree, WidgetKey};
use atlas_ui_style::Theme;
use atlas_ui_text::TextBridge;

use crate::{HostConfig, Ui, UiApp, UiHost, View};

pub(crate) fn bridge() -> TextBridge {
    let mut fonts = FontSystem::new();
    fonts
        .add_font_bytes(TestFontSpec::default().build(), "CC0-1.0")
        .unwrap();
    TextBridge::new(fonts, TextStyle::new(&["Atlas Test"], 10.0))
}

pub(crate) fn config(w: u32, h: u32, scale: f64) -> HostConfig {
    HostConfig {
        size: (w, h),
        scale,
        theme: Theme::dark(),
        pad_text: true,
    }
}

/// A button, a label with the click count and a scroll viewport with tall content.
#[derive(Default)]
struct Probe {
    clicks: u32,
    commands: Vec<String>,
}

fn root_key() -> WidgetKey {
    WidgetKey::root(LocalKey::named("root"), NodeKind::Panel)
}

fn key(name: &str, kind: NodeKind) -> WidgetKey {
    root_key().child(LocalKey::named(name), kind)
}

impl UiApp for Probe {
    fn declare(&mut self, _view: &View<'_>) -> Decl {
        Decl::named("root", NodeKind::Panel)
            .child(Decl::named("btn", NodeKind::Button).text("go"))
            .child(Decl::named("label", NodeKind::Label).text(self.clicks.to_string()))
            .child(
                Decl::named("scroll", NodeKind::Scroll)
                    .child(Decl::named("tall", NodeKind::Container)),
            )
    }

    fn configure(&mut self, ui: &mut Ui<'_>) {
        let set = |tree: &mut UiTree, name: &str, kind, w: f32, h: f32| {
            let node: UiNode = tree.find(key(name, kind)).unwrap();
            let mut style = LayoutStyle::for_kind(kind).sized(Len::Px(w), Len::Px(h));
            style.align_self = Some(Align::Start);
            tree.set_layout_style(node, style).unwrap();
        };
        set(ui.tree, "btn", NodeKind::Button, 80.0, 24.0);
        set(ui.tree, "label", NodeKind::Label, 40.0, 16.0);
        set(ui.tree, "scroll", NodeKind::Scroll, 100.0, 60.0);
        let tall = ui
            .tree
            .find(
                key("scroll", NodeKind::Scroll).child(LocalKey::named("tall"), NodeKind::Container),
            )
            .unwrap();
        let mut style = LayoutStyle::column().sized(Len::Px(100.0), Len::Px(800.0));
        style.shrink = 0.0;
        ui.tree.set_layout_style(tall, style).unwrap();
        ui.router.set_props(
            key("btn", NodeKind::Button),
            NodeProps::new().command("inc"),
        );
    }

    fn on_action(&mut self, _ui: &mut Ui<'_>, action: &Action) {
        if let Action::Command(c) = action {
            self.commands.push(c.clone());
            self.clicks += 1;
        }
    }
}

fn frame(host: &mut UiHost, app: &mut Probe, events: &[PlatformEvent]) -> crate::FrameReport {
    host.frame(app, events, Duration::from_millis(16))
}

fn mv(x: f64, y: f64) -> PlatformEvent {
    PlatformEvent::MouseMove { x, y }
}

fn click() -> [PlatformEvent; 2] {
    [ButtonState::Pressed, ButtonState::Released].map(|state| PlatformEvent::MouseButton {
        button: MouseButton::Left,
        state,
    })
}

fn label_text(host: &UiHost) -> String {
    let node = host.tree().find(key("label", NodeKind::Label)).unwrap();
    host.tree().text(node).unwrap().to_owned()
}

fn bounds(host: &UiHost) -> PhysRect {
    host.surface().bounds()
}

#[test]
fn the_first_frame_paints_everything() {
    let (mut host, mut app) = (
        UiHost::new(bridge(), &config(200, 100, 1.0)),
        Probe::default(),
    );
    let report = frame(&mut host, &mut app, &[]);
    assert!(report.damage.contains(&bounds(&host)));
    assert!(report.paint.pixels_written > 0);
    // The root fills the surface with the theme, so no pixel stays transparent.
    assert_eq!(host.surface().pixel(199, 99)[3], 255);
}

#[test]
fn a_click_on_the_button_changes_the_label_after_one_frame() {
    let (mut host, mut app) = (
        UiHost::new(bridge(), &config(200, 100, 1.0)),
        Probe::default(),
    );
    frame(&mut host, &mut app, &[]);
    assert_eq!(label_text(&host), "0");
    let [down, up] = click();
    let report = frame(&mut host, &mut app, &[mv(10.0, 10.0), down, up]);
    assert_eq!(app.commands, ["inc"]);
    assert_eq!(label_text(&host), "1");
    assert!(report.actions >= 1 && !report.damage.is_empty());
}

#[test]
fn a_click_outside_the_button_does_nothing() {
    let (mut host, mut app) = (
        UiHost::new(bridge(), &config(200, 100, 1.0)),
        Probe::default(),
    );
    frame(&mut host, &mut app, &[]);
    let [down, up] = click();
    frame(&mut host, &mut app, &[mv(190.0, 90.0), down, up]);
    assert!(app.commands.is_empty());
}

#[test]
fn the_scale_maps_physical_pointer_positions_to_logical_ones() {
    let (mut host, mut app) = (
        UiHost::new(bridge(), &config(400, 200, 2.0)),
        Probe::default(),
    );
    frame(&mut host, &mut app, &[]);
    let [down, up] = click();
    // Physical (20, 20) is logical (10, 10): inside the 80 x 24 button.
    frame(&mut host, &mut app, &[mv(20.0, 20.0), down, up]);
    assert_eq!(app.clicks, 1);
    // Physical (100, 20) is logical (50, 10): still inside; physical (200, 20) is outside.
    let [down, up] = click();
    frame(&mut host, &mut app, &[mv(200.0, 20.0), down, up]);
    assert_eq!(app.clicks, 1);
}

#[test]
fn a_wheel_over_the_viewport_scrolls_it_by_lines() {
    let (mut host, mut app) = (
        UiHost::new(bridge(), &config(200, 200, 1.0)),
        Probe::default(),
    );
    frame(&mut host, &mut app, &[]);
    let scroll = host.tree().find(key("scroll", NodeKind::Scroll)).unwrap();
    // The viewport sits under the button and the label: find its centre.
    let r = host.tree().layout_abs_rect(scroll).unwrap();
    let (x, y) = (f64::from(r.x + 10.0), f64::from(r.y + 10.0));
    frame(
        &mut host,
        &mut app,
        &[mv(x, y), PlatformEvent::Scroll { dx: 0.0, dy: -1.0 }],
    );
    assert_eq!(host.tree().scroll_offset(scroll), Some([0.0, 40.0]));
    frame(
        &mut host,
        &mut app,
        &[PlatformEvent::Scroll { dx: 0.0, dy: 1.0 }],
    );
    assert_eq!(host.tree().scroll_offset(scroll), Some([0.0, 0.0]));
}

#[test]
fn a_resize_relays_out_and_recreates_the_surface() {
    let (mut host, mut app) = (
        UiHost::new(bridge(), &config(200, 100, 1.0)),
        Probe::default(),
    );
    frame(&mut host, &mut app, &[]);
    let report = frame(
        &mut host,
        &mut app,
        &[PlatformEvent::Resized {
            width: 400,
            height: 300,
        }],
    );
    assert!(report.resized);
    assert_eq!((host.surface().width, host.surface().height), (400, 300));
    let root = host.tree().root().unwrap();
    let r = host.tree().layout_rect(root).unwrap();
    assert_eq!((r.w, r.h), (400.0, 300.0));
    assert!(report.damage.contains(&bounds(&host)));
}

#[test]
fn a_zero_size_is_a_minimised_window_and_nothing_is_painted() {
    let (mut host, mut app) = (
        UiHost::new(bridge(), &config(200, 100, 1.0)),
        Probe::default(),
    );
    frame(&mut host, &mut app, &[]);
    let report = frame(
        &mut host,
        &mut app,
        &[PlatformEvent::Resized {
            width: 0,
            height: 0,
        }],
    );
    assert!(report.minimised && report.damage.is_empty());
    assert_eq!((host.surface().width, host.surface().height), (200, 100));
    // Restoring the old size keeps the pixels: nothing to repaint, the window redraws them.
    let report = frame(
        &mut host,
        &mut app,
        &[PlatformEvent::Resized {
            width: 200,
            height: 100,
        }],
    );
    assert!(!report.minimised && report.error.is_none());
}

#[test]
fn a_scale_change_repaints_everything_and_halves_the_logical_size() {
    let (mut host, mut app) = (
        UiHost::new(bridge(), &config(400, 200, 1.0)),
        Probe::default(),
    );
    frame(&mut host, &mut app, &[]);
    let report = frame(&mut host, &mut app, &[PlatformEvent::ScaleChanged(2.0)]);
    assert!(report.damage.contains(&bounds(&host)));
    let root = host.tree().root().unwrap();
    let r = host.tree().layout_rect(root).unwrap();
    assert_eq!((r.w, r.h), (200.0, 100.0));
    // The picture is the one a host started at that scale paints (corners, strokes and text
    // follow the surface's own scale).
    let mut fresh = UiHost::new(bridge(), &config(400, 200, 2.0));
    frame(&mut fresh, &mut Probe::default(), &[]);
    assert!((host.surface().scale - 2.0).abs() < f32::EPSILON);
    assert!(
        host.surface().data == fresh.surface().data,
        "the picture at the new scale is a fresh host's"
    );
}

#[test]
fn an_idle_frame_paints_nothing() {
    let (mut host, mut app) = (
        UiHost::new(bridge(), &config(200, 100, 1.0)),
        Probe::default(),
    );
    frame(&mut host, &mut app, &[]);
    let report = frame(&mut host, &mut app, &[]);
    assert!(report.damage.is_empty(), "{:?}", report.damage);
    assert_eq!(report.paint.pixels_written, 0);
    assert_eq!(report.actions, 0);
}

/// Scales a 32-bit float cannot hold (a 110 percent interface, a window whose size is no
/// multiple of the reference): the surface keeps its picture from frame to frame, so an idle
/// frame and a hover leave every pixel outside their damage as it was (owner, 2026-12-11: the
/// HUD and the menu bar showed only the part that had just changed).
#[test]
fn the_picture_stays_whole_at_a_scale_a_float_cannot_hold() {
    for scale in [1.1, 1.3, 1.0 / 0.6, 1.958_333_333_333_333_3] {
        let (mut host, mut app) = (
            UiHost::new(bridge(), &config(240, 120, scale)),
            Probe::default(),
        );
        frame(&mut host, &mut app, &[]);
        let first = host.surface().clone();
        assert_eq!(first.pixel(239, 119)[3], 255, "{scale}: the first frame");
        let report = frame(&mut host, &mut app, &[]);
        assert!(report.damage.is_empty(), "{scale}: {:?}", report.damage);
        assert!(
            host.surface().data == first.data,
            "{scale}: an idle frame keeps the picture"
        );
        let report = frame(&mut host, &mut app, &[mv(10.0, 10.0)]);
        let after = host.surface();
        for y in 0..after.height {
            for x in 0..after.width {
                let (px, py) = (i32::try_from(x).unwrap(), i32::try_from(y).unwrap());
                let damaged = report
                    .damage
                    .iter()
                    .any(|r| px >= r.x && py >= r.y && px < r.x + r.w && py < r.y + r.h);
                assert!(
                    damaged || first.pixel(x, y) == after.pixel(x, y),
                    "{scale}: ({x}, {y}) outside the hover's damage changed"
                );
            }
        }
    }
}

#[test]
fn one_hover_repaints_only_the_hover_region() {
    let (mut host, mut app) = (
        UiHost::new(bridge(), &config(200, 100, 1.0)),
        Probe::default(),
    );
    frame(&mut host, &mut app, &[]);
    let before = host.surface().clone();
    let report = frame(&mut host, &mut app, &[mv(10.0, 10.0)]);
    assert!(!report.damage.is_empty());
    let button = host.tree().find(key("btn", NodeKind::Button)).unwrap();
    let b = host.tree().physical_rect(button).unwrap();
    let near = |r: &PhysRect| {
        r.x >= b.x - 8 && r.y >= b.y - 8 && r.x + r.w <= b.x + b.w + 8 && r.y + r.h <= b.y + b.h + 8
    };
    assert!(
        report.damage.iter().all(near),
        "{:?} vs {b:?}",
        report.damage
    );
    // Nothing outside the damage changed, something inside did.
    let after = host.surface();
    let mut changed = false;
    for y in 0..after.height {
        for x in 0..after.width {
            if before.pixel(x, y) != after.pixel(x, y) {
                changed = true;
                let (px, py) = (i32::try_from(x).unwrap(), i32::try_from(y).unwrap());
                assert!(report
                    .damage
                    .iter()
                    .any(|r| px >= r.x && py >= r.y && px < r.x + r.w && py < r.y + r.h));
            }
        }
    }
    assert!(changed, "the hover state is visible");
}

#[test]
fn the_text_of_a_label_reaches_the_surface() {
    let (mut host, mut app) = (
        UiHost::new(bridge(), &config(200, 100, 1.0)),
        Probe::default(),
    );
    frame(&mut host, &mut app, &[]);
    let label = host.tree().find(key("label", NodeKind::Label)).unwrap();
    let r = host.tree().physical_rect(label).unwrap();
    let mut colours = std::collections::BTreeSet::new();
    for y in r.y..r.y + r.h {
        for x in r.x..r.x + r.w {
            colours.insert(host.surface().pixel(x as u32, y as u32));
        }
    }
    assert!(colours.len() >= 2, "a glyph differs from the background");
}

#[test]
fn a_close_request_is_reported_and_the_scripted_driver_runs_the_host_as_an_app() {
    struct Driven {
        host: UiHost,
        probe: Probe,
        seen: u32,
    }
    impl App for Driven {
        fn frame(&mut self, ctx: &FrameContext<'_>, _input: &InputState) -> Flow {
            let report = self.host.frame(&mut self.probe, ctx.events, ctx.delta);
            self.seen += 1;
            if report.close_requested {
                Flow::Exit
            } else {
                Flow::Continue
            }
        }
    }
    let mut app = Driven {
        host: UiHost::new(bridge(), &config(200, 100, 1.0)),
        probe: Probe::default(),
        seen: 0,
    };
    let [down, up] = click();
    let frames = vec![
        vec![],
        vec![mv(10.0, 10.0), down, up],
        vec![PlatformEvent::CloseRequested],
        vec![],
    ];
    assert_eq!(run_scripted((200, 100), frames, &mut app), 3);
    assert_eq!((app.seen, app.probe.clicks), (3, 1));
}

#[test]
fn the_same_events_give_the_same_pixels() {
    let run = || {
        let (mut host, mut app) = (
            UiHost::new(bridge(), &config(200, 100, 1.0)),
            Probe::default(),
        );
        frame(&mut host, &mut app, &[]);
        let [down, up] = click();
        frame(&mut host, &mut app, &[mv(10.0, 10.0), down, up]);
        host.surface().data.clone()
    };
    assert_eq!(run(), run());
}

/// One label with no size of its own: its text decides it.
struct Free;

impl UiApp for Free {
    fn declare(&mut self, _view: &View<'_>) -> Decl {
        Decl::named("root", NodeKind::Panel).child(Decl::named("label", NodeKind::Label).text("Hi"))
    }

    fn configure(&mut self, ui: &mut Ui<'_>) {
        let node = ui.tree.find(key("label", NodeKind::Label)).unwrap();
        let mut style = LayoutStyle::for_kind(NodeKind::Label);
        style.align_self = Some(Align::Start);
        ui.tree.set_layout_style(node, style).unwrap();
    }

    fn on_action(&mut self, _ui: &mut Ui<'_>, _action: &Action) {}
}

#[test]
#[expect(clippy::float_cmp, reason = "a line height token is an exact integer")]
fn a_label_is_measured_in_the_text_style_of_its_node() {
    let mut cfg = config(200, 100, 1.0);
    cfg.pad_text = false;
    let mut host = UiHost::new(bridge(), &cfg);
    host.frame(&mut Free, &[], Duration::from_millis(16));
    let tree = host.tree();
    let node = tree.find(key("label", NodeKind::Label)).unwrap();
    let style = tree.style(node).unwrap();
    // The bridge default is 10 px with the font's own line height; the node's tokens win.
    assert_ne!(style.font_size, 10);
    assert!(style.line_height > 0);
    let r = tree.layout_rect(node).unwrap();
    assert_eq!(r.h, f32::from(style.line_height), "{r:?}");
}
