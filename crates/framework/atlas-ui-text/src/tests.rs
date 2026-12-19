//! The bridge with the real layout pass and the real software painter.

#![expect(
    clippy::cast_possible_wrap,
    clippy::float_cmp,
    reason = "test sizes are small and the measured sizes are exact"
)]

use atlas_text::test_font::TestFontSpec;
use atlas_text::{FontSystem, TextStyle};
use atlas_ui::layout::{Align, Direction, LayoutStyle, LayoutSurface, PhysRect};
use atlas_ui::paint::png::encode_rgba;
use atlas_ui::paint::{DrawCmd, DrawList, Fill, SoftPainter, Surface, UiPainter};
use atlas_ui::{Decl, NodeKind, UiTree};
use atlas_ui_style::Rgba;

use crate::TextBridge;

fn bridge() -> TextBridge {
    let mut fonts = FontSystem::new();
    fonts
        .add_font_bytes(TestFontSpec::default().build(), "CC0-1.0")
        .unwrap();
    TextBridge::new(fonts, TextStyle::new(&["Atlas Test"], 10.0))
}

fn label_size(text: &str, surface_width: f32) -> (f32, f32) {
    let root = Decl::named("root", NodeKind::Container)
        .child(Decl::named("label", NodeKind::Label).text(text));
    let mut tree = UiTree::new();
    tree.reconcile(&root).unwrap();
    tree.set_layout_surface(LayoutSurface {
        width: surface_width,
        height: 100.0,
        scale: 1.0,
        direction: Direction::Ltr,
        ..LayoutSurface::default()
    })
    .unwrap();
    let node = tree.children(tree.root().unwrap()).next().unwrap();
    let mut style = LayoutStyle::for_kind(NodeKind::Label);
    style.align_self = Some(Align::Start);
    tree.set_layout_style(node, style).unwrap();
    tree.layout_pass(&mut bridge()).unwrap();
    let r = tree.layout_rect(node).unwrap();
    (r.w, r.h)
}

#[test]
fn a_label_gets_the_size_of_its_text_in_the_layout_pass() {
    // "abc" is 18 px wide and one 11 px line high; a long text wraps in a narrow surface.
    let (w, h) = label_size("abc", 200.0);
    assert_eq!((w, h), (18.0, 11.0));
    let (w, h) = label_size("aaa bbb ccc", 200.0);
    assert_eq!((w, h), (60.0, 11.0));
    let (w, h) = label_size("aaa bbb ccc", 40.0);
    assert!(w <= 40.0 && h == 22.0, "wrapped in 40 px: {w} x {h}");
}

#[test]
fn a_label_painted_through_the_software_painter_matches_the_golden_image() {
    let b = bridge();
    let run = b.run("Aw");
    for (scale, tag) in [(1.0_f32, "1x"), (2.0, "2x")] {
        let (w, h) = ((24.0 * scale) as u32, (14.0 * scale) as u32);
        let mut list = DrawList::new();
        list.push(DrawCmd::Rect {
            rect: PhysRect {
                x: 0,
                y: 0,
                w: w as i32,
                h: h as i32,
            },
            radii: [0; 4],
            fill: Fill::Solid(Rgba::rgb(255, 255, 255)),
        });
        list.push(DrawCmd::GlyphRun {
            origin: [(2.0 * scale) as i32, (1.0 * scale) as i32],
            color: Rgba::rgb(20, 30, 60),
            run,
            clip: PhysRect {
                x: 0,
                y: 0,
                w: w as i32,
                h: h as i32,
            },
        });
        let mut surface = Surface::new(w, h, scale);
        let bounds = surface.bounds();
        SoftPainter::new()
            .with_glyphs(Box::new(b.clone()))
            .paint(&list, &mut surface, &[bounds]);
        check(&format!("label_{tag}"), &encode_rgba(w, h, &surface.data));
    }
    let (hits, misses, _) = b.cache_counters();
    assert!(
        misses >= 2 && hits + misses >= 4,
        "the glyph cache served the painter: {hits} {misses}"
    );
}

/// Exact comparison with the committed PNG; `ATLAS_TEXT_UPDATE_GOLDEN=1` rewrites it.
pub(crate) fn check(name: &str, png: &[u8]) {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("golden")
        .join(format!("{name}.png"));
    if std::env::var("ATLAS_TEXT_UPDATE_GOLDEN").is_ok() {
        std::fs::write(&path, png).unwrap();
    }
    let want = std::fs::read(&path).unwrap_or_default();
    assert!(
        want == png,
        "{name} differs from {}; review the picture, then rerun with ATLAS_TEXT_UPDATE_GOLDEN=1",
        path.display()
    );
}

#[test]
fn the_profile_counts_measures_only_while_it_is_on() {
    let mut b = bridge();
    let measure = |b: &mut TextBridge| {
        let root = Decl::named("root", NodeKind::Container)
            .child(Decl::named("label", NodeKind::Label).text("Hello"));
        let mut tree = UiTree::new();
        tree.reconcile(&root).unwrap();
        tree.set_layout_surface(LayoutSurface {
            width: 200.0,
            height: 100.0,
            scale: 1.0,
            direction: Direction::Ltr,
            ..LayoutSurface::default()
        })
        .unwrap();
        let node = tree.children(tree.root().unwrap()).next().unwrap();
        let mut style = LayoutStyle::for_kind(NodeKind::Label);
        style.align_self = Some(Align::Start);
        tree.set_layout_style(node, style).unwrap();
        tree.layout_pass(b).unwrap();
    };
    measure(&mut b);
    assert_eq!(b.take_profile(), crate::TextProfile::default());
    b.set_profiling(true);
    measure(&mut b);
    let p = b.take_profile();
    assert!(p.measures > 0, "{p:?}");
    assert_eq!(b.take_profile(), crate::TextProfile::default());
}
