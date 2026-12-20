//! Golden images of the widgets at scales 1.0 and 2.0, through the style pass, the layout pass,
//! the paint pass and the software painter. Texts are not drawn (no font in the tests), so the
//! pictures show frames, fills, rings, thumbs and menus. Regenerate on purpose with
//! `ATLAS_UI_UPDATE_GOLDEN=1` and look at the pictures before committing them.

use atlas_ui_style::component::StateFlags;

use super::test_support::metrics;
use super::{
    button, menu, scroll_bar, slider, tabs, ButtonStyle, Choice, MenuEntry, MenuItemSpec, Output,
    Side, Widget, Widgets,
};
use crate::layout::{Axis, LayoutStyle, LayoutSurface, Len, NoMeasure, Rect};
use crate::paint::golden::check;
use crate::paint::{NoHooks, PaintFrame, PaintState, SoftPainter, Surface, UiPainter};
use crate::{Decl, InputRouter, NodeKind, UiTree};

const SCALES: [(f32, &str); 2] = [(1.0, "1x"), (2.0, "2x")]; // fixed: the scale factors of the widget golden set

struct Scene {
    tree: UiTree,
    router: InputRouter,
    widgets: Widgets,
}

fn scene(widget: &Widget, size: [f32; 2], scale: f32) -> Scene {
    let root = Decl::named("root", NodeKind::Panel).child(widget.decl.clone());
    let mut tree = UiTree::new();
    tree.reconcile(&root).expect("declares");
    tree.set_layout_surface(LayoutSurface {
        width: size[0],
        height: size[1],
        scale,
        ..LayoutSurface::default()
    })
    .expect("surface");
    let r = tree.root().expect("a root");
    let mut st = LayoutStyle::column().sized(Len::Px(size[0]), Len::Px(size[1]));
    st.shrink = 0.0;
    tree.set_layout_style(r, st).expect("style");
    let mut router = InputRouter::new();
    let mut widgets = Widgets::new();
    let at = tree.children(r).next().expect("the widget");
    widgets
        .bind(&mut tree, &mut router, at, widget, None)
        .expect("binds");
    Scene {
        tree,
        router,
        widgets,
    }
}

fn render(name: &str, size: [f32; 2], widget: &Widget, tweak: impl Fn(&mut Scene)) {
    for (scale, tag) in SCALES {
        let mut sc = scene(widget, size, scale);
        sc.tree.layout_pass(&mut NoMeasure).expect("layout");
        tweak(&mut sc);
        sc.tree.style_pass();
        sc.tree.layout_pass(&mut NoMeasure).expect("layout");
        let mut state = PaintState::new();
        let mut frame = PaintFrame::default();
        sc.tree.paint_pass(&mut state, &mut NoHooks, &mut frame);
        let mut surface = Surface::new((size[0] * scale) as u32, (size[1] * scale) as u32, scale);
        let bounds = surface.bounds();
        SoftPainter::new().paint(&frame.list, &mut surface, &[bounds]);
        check(&format!("widgets_{name}_{tag}"), &surface);
    }
}

fn flag(sc: &mut Scene, path: &[&str], f: StateFlags) {
    let mut node = sc.tree.root().expect("root");
    for seg in path {
        node = sc
            .tree
            .children(node)
            .find(|c| sc.tree.local_key(*c) == Some(crate::LocalKey::named(seg)))
            .expect("a child");
    }
    let now = sc.tree.flags(node).expect("live");
    let mut next = now;
    next = next.with(f);
    sc.tree.set_flags(node, next).expect("flags");
}

#[test]
fn golden_buttons_in_every_state() {
    let m = metrics();
    let mut row = Widget::new(Decl::named("row", NodeKind::Panel));
    row.root().layout = Some(LayoutStyle::row());
    for (i, style) in [
        ButtonStyle::Secondary,
        ButtonStyle::Secondary,
        ButtonStyle::Secondary,
        ButtonStyle::Secondary,
        ButtonStyle::Secondary,
        ButtonStyle::Primary,
        ButtonStyle::Ghost,
        ButtonStyle::Danger,
    ]
    .into_iter()
    .enumerate()
    {
        let mut b = button(&format!("b{i}"), &m, style, "x", None, None);
        b.root().layout.as_mut().expect("layout").min_width = Len::Px(28.0);
        row = row.child(b);
    }
    render("buttons", [8.0 * 28.0, 24.0], &row, |sc| {
        for (i, f) in [
            StateFlags::NONE,
            StateFlags::HOVER,
            StateFlags::PRESSED,
            StateFlags::FOCUSED,
            StateFlags::DISABLED,
        ]
        .into_iter()
        .enumerate()
        {
            flag(sc, &["row", &format!("b{i}")], f);
        }
    });
}

#[test]
fn golden_a_menu_open() {
    let m = metrics();
    let mut checked = MenuItemSpec::new("b", "b");
    checked.checked = Some(true);
    let mut off = MenuItemSpec::new("c", "c");
    off.enabled = false;
    let entries = vec![
        MenuEntry::Item(MenuItemSpec::new("a", "a")),
        MenuEntry::Item(checked),
        MenuEntry::Separator,
        MenuEntry::Item(off),
    ];
    let w = menu("ctx", &m, &entries);
    render("menu", [240.0, 120.0], &w, |sc| {
        let key = sc
            .tree
            .key(
                sc.tree
                    .children(sc.tree.root().expect("r"))
                    .next()
                    .expect("m"),
            )
            .expect("k");
        let mut out = Output::default();
        let anchor = Rect {
            x: 4.0,
            y: 4.0,
            w: 30.0,
            h: 8.0,
        };
        let (tree, router, widgets) = (&mut sc.tree, &mut sc.router, &mut sc.widgets);
        assert!(widgets.open_popup(tree, router, key, anchor, Side::Below, None, &mut out));
        flag(sc, &["ctx", "a"], StateFlags::HOVER);
    });
}

#[test]
fn golden_a_tab_strip() {
    let items = [
        Choice {
            id: "a",
            name_key: "a",
        },
        Choice {
            id: "b",
            name_key: "b",
        },
        Choice {
            id: "c",
            name_key: "c",
        },
    ];
    let mut w = tabs("strip", &metrics(), "strip", &items, 1);
    for n in ["a", "b", "c"] {
        w.at(&[n]).layout.as_mut().expect("layout").min_width = Len::Px(36.0);
    }
    render("tabs", [3.0 * 36.0, 24.0], &w, |sc| {
        flag(sc, &["strip", "b"], StateFlags::FOCUSED);
    });
}

#[test]
fn golden_a_slider_and_a_scroll_bar() {
    let m = metrics();
    let mut holder = Widget::new(Decl::named("h", NodeKind::Panel));
    holder.root().layout = Some(LayoutStyle::row());
    let mut s = slider("s", &m, "s", 4.0, [0.0, 10.0], 1.0);
    s.root().layout.as_mut().expect("layout").width = Len::Px(80.0);
    let mut bar = scroll_bar("bar", &m, Axis::Column);
    bar.root().layout.as_mut().expect("layout").height = Len::Px(40.0);
    let holder = holder.child(s).child(bar);
    render("range", [96.0, 40.0], &holder, |sc| {
        // A scroll bar of a third of the track at the middle: ratios as the driver sets them.
        let bar = sc
            .tree
            .children(
                sc.tree
                    .children(sc.tree.root().expect("r"))
                    .next()
                    .expect("h"),
            )
            .nth(1)
            .expect("bar");
        let kids: Vec<_> = sc.tree.children(bar).collect();
        let styles = super::range::thumb_layout(Axis::Column, 300.0, 100.0, 100.0, m.bar);
        for (k, st) in kids.into_iter().zip(styles) {
            sc.tree.set_layout_style(k, st).expect("style");
        }
    });
}
