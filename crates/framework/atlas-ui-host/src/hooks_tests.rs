//! The optional hooks of `UiApp`: routing before the router, actions as one batch, a second
//! layout pass on request and the app's own glyph runs.

use std::cell::Cell;
use std::time::Duration;

use atlas_platform::{ButtonState, MouseButton, PlatformEvent};
use atlas_text::test_font::TestFontSpec;
use atlas_text::{FontSystem, TextStyle};
use atlas_ui::input::Key;
use atlas_ui::layout::{LayoutStyle, Len, Rect};
use atlas_ui::paint::{Stamp, TextPlacement};
use atlas_ui::{Action, Decl, InputEvent, LocalKey, NodeKind, NodeProps, UiNode, WidgetKey};
use atlas_ui_style::{resolve_flags, Component, StateFlags, Theme};
use atlas_ui_text::TextBridge;

use crate::{HostConfig, Ui, UiApp, UiHost, View};

fn host() -> UiHost {
    let mut fonts = FontSystem::new();
    fonts
        .add_font_bytes(TestFontSpec::default().build(), "CC0-1.0")
        .unwrap();
    let text = TextBridge::new(fonts, TextStyle::new(&["Atlas Test"], 10.0));
    UiHost::new(
        text,
        &HostConfig {
            size: (200, 100),
            scale: 1.0,
            theme: Theme::dark(),
            pad_text: true,
        },
    )
}

fn key(name: &str, kind: NodeKind) -> WidgetKey {
    WidgetKey::root(LocalKey::named("root"), NodeKind::Panel).child(LocalKey::named(name), kind)
}

#[derive(Default)]
struct Hooks {
    route_keys: bool,
    batches: Vec<Vec<String>>,
    widen_once: bool,
    widened: bool,
    flag_after_layout: Option<StateFlags>,
    glyph_asks: Cell<u32>,
    canvas: Option<UiNode>,
    marks: Vec<Stamp>,
}

fn name(action: &Action) -> String {
    match action {
        Action::Command(c) => format!("command {c}"),
        Action::Event(d) => format!("event {:?}", std::mem::discriminant(&d.event)),
        other => format!("{:?}", std::mem::discriminant(other)),
    }
}

impl UiApp for Hooks {
    fn declare(&mut self, _view: &View<'_>) -> Decl {
        Decl::named("root", NodeKind::Panel)
            .child(Decl::named("btn", NodeKind::Button).text("go"))
            .child(Decl::named("box", NodeKind::Container))
            .child(Decl::named("sheet", NodeKind::Canvas).component(Component::Panel))
    }

    fn configure(&mut self, ui: &mut Ui<'_>) {
        let btn = key("btn", NodeKind::Button);
        ui.router.set_props(btn, NodeProps::new().command("inc"));
        if let Some(node) = ui.tree.find(key("sheet", NodeKind::Canvas)) {
            let style = LayoutStyle::column().sized(Len::Px(60.0), Len::Px(20.0));
            ui.tree.set_layout_style(node, style).unwrap();
        }
        if let Some(node) = ui.tree.find(key("box", NodeKind::Container)) {
            let width = if self.widened { 120.0 } else { 20.0 };
            let style = LayoutStyle::column().sized(Len::Px(width), Len::Px(10.0));
            ui.tree.set_layout_style(node, style).unwrap();
        }
    }

    fn on_action(&mut self, _ui: &mut Ui<'_>, action: &Action) {
        self.batches.push(vec![name(action)]);
    }

    fn on_actions(&mut self, _ui: &mut Ui<'_>, actions: &[Action]) {
        self.batches.push(actions.iter().map(name).collect());
    }

    fn route(&mut self, ui: &mut Ui<'_>, input: &InputEvent) -> bool {
        if self.route_keys && matches!(input, InputEvent::Key(_)) {
            ui.out.push(Action::Command("routed".into()));
            return true;
        }
        false
    }

    fn after_layout(&mut self, ui: &mut Ui<'_>) -> bool {
        if let (Some(flags), Some(node)) = (
            self.flag_after_layout,
            ui.tree.find(key("btn", NodeKind::Button)),
        ) {
            ui.tree.set_flags(node, flags).unwrap();
        }
        if let Some(sheet) = self.canvas {
            ui.tree.mark_paint(sheet).unwrap();
        }
        if self.widen_once && !self.widened {
            self.widened = true;
            if let Some(node) = ui.tree.find(key("box", NodeKind::Container)) {
                let style = LayoutStyle::column().sized(Len::Px(120.0), Len::Px(10.0));
                ui.tree.set_layout_style(node, style).unwrap();
            }
            return true;
        }
        false
    }

    fn glyph_run(&self, _node: UiNode) -> Option<TextPlacement> {
        self.glyph_asks.set(self.glyph_asks.get() + 1);
        None
    }

    fn stamps(&self, node: UiNode) -> &[Stamp] {
        if self.canvas == Some(node) {
            &self.marks
        } else {
            &[]
        }
    }
}

fn frame(host: &mut UiHost, app: &mut Hooks, events: &[PlatformEvent]) {
    let report = host.frame(app, events, Duration::from_millis(16));
    assert!(report.error.is_none(), "{:?}", report.error);
}

#[test]
fn an_app_that_routes_a_key_replaces_the_router_for_it() {
    let (mut h, mut app) = (host(), Hooks::default());
    app.route_keys = true;
    frame(&mut h, &mut app, &[]);
    frame(
        &mut h,
        &mut app,
        &[PlatformEvent::Key {
            key: atlas_platform::Key::Char('A'),
            state: ButtonState::Pressed,
            repeat: false,
        }],
    );
    let all: Vec<String> = app.batches.concat();
    assert!(all.contains(&"command routed".to_owned()), "{all:?}");
    let _ = Key::Tab;
}

#[test]
fn a_click_and_its_command_arrive_in_one_batch() {
    let (mut h, mut app) = (host(), Hooks::default());
    frame(&mut h, &mut app, &[]);
    frame(&mut h, &mut app, &[]);
    app.batches.clear();
    let press = |state| PlatformEvent::MouseButton {
        button: MouseButton::Left,
        state,
    };
    frame(
        &mut h,
        &mut app,
        &[
            PlatformEvent::MouseMove { x: 4.0, y: 4.0 },
            press(ButtonState::Pressed),
            press(ButtonState::Released),
        ],
    );
    let batch = app
        .batches
        .iter()
        .find(|b| b.contains(&"command inc".to_owned()))
        .expect("the command arrived");
    assert!(
        batch.len() > 1,
        "the click came with its command: {batch:?}"
    );
}

#[test]
fn after_layout_asking_again_lays_out_twice_in_one_frame() {
    let (mut h, mut app) = (host(), Hooks::default());
    app.widen_once = true;
    frame(&mut h, &mut app, &[]);
    let node = h.tree().find(key("box", NodeKind::Container)).unwrap();
    let rect = h.tree().layout_abs_rect(node).unwrap();
    assert!((rect.w - 120.0).abs() < 0.5, "{rect:?}");
}

#[test]
fn the_paint_pass_asks_the_app_for_glyph_runs() {
    let (mut h, mut app) = (host(), Hooks::default());
    frame(&mut h, &mut app, &[]);
    assert!(app.glyph_asks.get() > 0);
}

#[test]
fn a_flag_set_after_the_layout_is_drawn_in_the_same_frame() {
    // The field system sets a field's hint flag after the layout; without a style pass before
    // the paint, the paint pass drew the old style and cleared the node's paint bit, so the
    // hint kept the value's tone (L-ui-44).
    let (mut h, mut app) = (host(), Hooks::default());
    frame(&mut h, &mut app, &[]);
    app.flag_after_layout = Some(StateFlags::SELECTED);
    frame(&mut h, &mut app, &[]);
    let node = h.tree().find(key("btn", NodeKind::Button)).unwrap();
    let want = resolve_flags(
        Component::ButtonSecondary,
        StateFlags::SELECTED,
        &Theme::dark(),
        h.tree().style_context().density(),
    );
    assert_eq!(h.tree().style(node).map(|s| s.bg), Some(want.bg));
}

/// The marks an app gives for a canvas are drawn in it at the scale of the host, text and all,
/// and go where they move with a paint mark alone.
#[test]
fn the_marks_of_a_canvas_are_drawn_at_the_scale_of_the_host() {
    for scale in [1.0_f64, 2.0] {
        let mut host = host();
        host.set_scale(scale);
        let mut app = Hooks::default();
        frame(&mut host, &mut app, &[]);
        let sheet = host.tree().find(key("sheet", NodeKind::Canvas)).unwrap();
        let r = host.tree().layout_abs_rect(sheet).unwrap();
        let decl = Decl::named("mark", NodeKind::Label)
            .component(Component::Badge)
            .text("go");
        let mark = |host: &UiHost, x: f32| {
            let at = Rect {
                x: r.x + x,
                y: r.y,
                w: 12.0,
                h: 12.0,
            };
            Stamp::new(&decl, at, host.tree().style_context())
        };
        let shot = |host: &UiHost| host.surface().data.clone();
        let empty = shot(&host);
        app.canvas = Some(sheet);
        app.marks = vec![mark(&host, 4.0)];
        frame(&mut host, &mut app, &[]);
        let first = shot(&host);
        assert_ne!(first, empty, "scale {scale}: the mark is drawn");
        app.marks = vec![mark(&host, 30.0)];
        frame(&mut host, &mut app, &[]);
        assert_ne!(shot(&host), first, "scale {scale}: it moved");
        app.marks.clear();
        frame(&mut host, &mut app, &[]);
        assert!(
            shot(&host) == empty,
            "scale {scale}: it left nothing behind"
        );
    }
}
