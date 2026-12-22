//! A scrolled frame of the host moves the drawn pixels and paints little; a part of the tree is
//! declared again on its own.

use std::time::Duration;

use atlas_platform::PlatformEvent;
use atlas_text::test_font::TestFontSpec;
use atlas_text::{FontSystem, TextStyle};
use atlas_ui::layout::{LayoutStyle, Len};
use atlas_ui::{Decl, LocalKey, NodeKind, WidgetKey};
use atlas_ui_style::Theme;
use atlas_ui_text::TextBridge;

use crate::{FrameReport, HostConfig, Ui, UiApp, UiHost, View};

const SIZE: (u32, u32) = (200, 160);

fn host() -> UiHost {
    let mut fonts = FontSystem::new();
    fonts
        .add_font_bytes(TestFontSpec::default().build(), "CC0-1.0")
        .unwrap();
    UiHost::new(
        TextBridge::new(fonts, TextStyle::new(&["Atlas Test"], 10.0)),
        &HostConfig {
            size: SIZE,
            scale: 1.0,
            theme: Theme::dark(),
            pad_text: true,
        },
    )
}

fn list_key() -> WidgetKey {
    WidgetKey::root(LocalKey::named("root"), NodeKind::Panel)
        .child(LocalKey::named("list"), NodeKind::List)
}

/// A list of 40 labels of 10 in a viewport of 120, beside one label.
#[derive(Default)]
struct Rows {
    declared: bool,
    /// The list the next frame declares on its own.
    part: Option<Decl>,
}

impl Rows {
    fn list(text: &str) -> Decl {
        Decl::named("list", NodeKind::List).children(
            (0..40)
                .map(|i| Decl::named(&format!("r{i}"), NodeKind::Label).text(format!("{text}{i}"))),
        )
    }
}

impl UiApp for Rows {
    fn declare(&mut self, _view: &View<'_>) -> Decl {
        Decl::named("root", NodeKind::Panel)
            .child(Self::list("a"))
            .child(Decl::named("side", NodeKind::Label).text("side"))
    }

    fn declare_if_changed(&mut self, view: &View<'_>) -> Option<Decl> {
        (!std::mem::replace(&mut self.declared, true)).then(|| self.declare(view))
    }

    fn declare_parts(&mut self, _view: &View<'_>) -> Vec<(WidgetKey, Decl)> {
        let part = self.part.take();
        part.map(|list| (list_key(), list)).into_iter().collect()
    }

    fn configure(&mut self, ui: &mut Ui<'_>) {
        let list = ui.tree.find(list_key()).unwrap();
        let mut style = LayoutStyle::column().sized(Len::Px(150.0), Len::Px(120.0));
        style.shrink = 0.0;
        ui.tree.set_layout_style(list, style).unwrap();
        for row in ui.tree.children(list).collect::<Vec<_>>() {
            let mut style = LayoutStyle::for_kind(NodeKind::Label);
            style.height = Len::Px(10.0);
            style.shrink = 0.0;
            ui.tree.set_layout_style(row, style).unwrap();
        }
    }

    fn on_action(&mut self, _ui: &mut Ui<'_>, _action: &atlas_ui::Action) {}
}

fn frame(host: &mut UiHost, app: &mut Rows, events: &[PlatformEvent]) -> FrameReport {
    let report = host.frame(app, events, Duration::ZERO);
    assert_eq!(report.error, None);
    report
}

#[test]
fn a_scrolled_frame_paints_little_and_equals_a_full_repaint() {
    let (mut host, mut app) = (host(), Rows::default());
    let first = frame(&mut host, &mut app, &[]);
    frame(
        &mut host,
        &mut app,
        &[PlatformEvent::MouseMove { x: 50.0, y: 50.0 }],
    );
    for dy in [-1.0, -0.5, -1.0, 1.0, -0.25] {
        let report = frame(
            &mut host,
            &mut app,
            &[PlatformEvent::Scroll { dx: 0.0, dy }],
        );
        assert!(
            report.paint.pixels_written * 2 < first.paint.pixels_written,
            "{} of {}",
            report.paint.pixels_written,
            first.paint.pixels_written
        );
        // The host uploads the whole list: all of it changed on the screen.
        assert!(
            report.damage.iter().any(|d| d.w >= 140 && d.h >= 110),
            "{:?}",
            report.damage
        );
    }
    let drawn = host.surface().data.clone();
    // A new size and back repaints everything.
    for width in [SIZE.0 + 1, SIZE.0] {
        let report = frame(
            &mut host,
            &mut app,
            &[PlatformEvent::Resized {
                width,
                height: SIZE.1,
            }],
        );
        assert!(report.resized);
    }
    assert!(
        host.surface().data == drawn,
        "the scrolled pixels are right"
    );
}

#[test]
fn a_part_is_declared_on_its_own() {
    let (mut host, mut app) = (host(), Rows::default());
    frame(&mut host, &mut app, &[]);
    let idle = frame(&mut host, &mut app, &[]);
    assert_eq!(idle.declared, 0);
    app.part = Some(Rows::list("b"));
    let report = frame(&mut host, &mut app, &[]);
    assert_eq!(report.declared, 41, "the list and its rows, not the rest");
    assert_eq!(report.reconcile.updated, 40);
    let list = host.tree().find(list_key()).unwrap();
    let row = host.tree().children(list).next().unwrap();
    assert_eq!(host.tree().text(row), Some("b0"));
}

#[test]
fn a_part_reports_what_it_changed_and_forgets_the_rows_that_went() {
    let (mut host, mut app) = (host(), Rows::default());
    frame(&mut host, &mut app, &[]);
    let row = |n: &str, text: &str| Decl::named(n, NodeKind::Label).text(text);
    app.part = Some(Decl::named("list", NodeKind::List).children([
        row("r1", "a1"),
        row("r0", "a0"),
        row("new", "new"),
    ]));
    let done = frame(&mut host, &mut app, &[]).reconcile;
    assert_eq!((done.created, done.removed, done.updated), (1, 38, 0));
    assert!(done.moved > 0, "two rows changed places");
    assert!(host.styled_nodes().count() > 0);
    assert!(host.styled_nodes().all(|n| host.tree().contains(n)));
}
