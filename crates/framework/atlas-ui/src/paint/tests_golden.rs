//! Golden images at scales 1.0, 1.5 and 2.0. Regenerate on purpose with
//! `ATLAS_UI_UPDATE_GOLDEN=1` and review the pictures before committing them.

use atlas_ui_style::Rgba;

use crate::paint::golden::check;
use crate::paint::list::{DrawCmd, DrawList, Fill, Filter, Fit, Gradient, ImageHandle};
use crate::paint::testfont::run_id;
use crate::paint::tests_soft::{painter, r};
use crate::paint::{Surface, UiPainter};

const W: f32 = 40.0; // fixed: the logical size of every golden scene
const H: f32 = 28.0; // fixed: the logical size of every golden scene
const SCALES: [(f32, &str); 3] = [(1.0, "1x"), (1.5, "1_5x"), (2.0, "2x")]; // fixed: the scale factors of the golden set

fn rgb(r: u8, g: u8, b: u8) -> Rgba {
    Rgba::rgb(r, g, b)
}

/// A scene builder: logical numbers in, physical numbers out.
struct Scene {
    s: f32,
    list: DrawList,
}

impl Scene {
    fn p(&self, v: f32) -> i32 {
        (v * self.s).round() as i32
    }
    fn u(&self, v: f32) -> u16 {
        self.p(v) as u16
    }
    fn rect(&self, x: f32, y: f32, w: f32, h: f32) -> crate::layout::PhysRect {
        let (x0, y0) = (self.p(x), self.p(y));
        r(x0, y0, self.p(x + w) - x0, self.p(y + h) - y0)
    }
    fn push(&mut self, c: DrawCmd) {
        self.list.push(c);
    }
}

fn render(name: &str, scene: impl Fn(&mut Scene)) {
    for (s, tag) in SCALES {
        let mut sc = Scene {
            s,
            list: DrawList::new(),
        };
        scene(&mut sc);
        let mut surface = Surface::new((W * s) as u32, (H * s) as u32, s);
        let bounds = surface.bounds();
        let backdrop = Fill::Solid(rgb(235, 238, 243));
        let mut all = DrawList::new();
        all.push(DrawCmd::Rect {
            rect: bounds,
            radii: [0; 4],
            fill: backdrop,
        });
        all.cmds.extend(sc.list.cmds);
        all.points.extend(sc.list.points);
        painter().paint(&all, &mut surface, &[bounds]);
        check(&format!("{name}_{tag}"), &surface);
    }
}

#[test]
fn golden_card_with_rounded_border_and_shadow() {
    render("card", |s| {
        let card = s.rect(6.0, 5.0, 28.0, 18.0);
        let radii = [s.u(5.0); 4];
        s.push(DrawCmd::Shadow {
            rect: card,
            radii,
            blur: s.u(6.0),
            spread: 0,
            offset: [0, s.p(2.0) as i16],
            color: Rgba {
                r: 20,
                g: 30,
                b: 60,
                a: 90,
            },
        });
        s.push(DrawCmd::Rect {
            rect: card,
            radii,
            fill: Fill::Solid(rgb(255, 255, 255)),
        });
        let bw = s.u(1.0);
        s.push(DrawCmd::Border {
            rect: card,
            widths: [bw; 4],
            radii,
            color: rgb(150, 160, 185),
        });
    });
}

#[test]
fn golden_gradient_button() {
    render("button", |s| {
        let b = s.rect(8.0, 8.0, 24.0, 12.0);
        let g = Gradient::vertical(
            b.h,
            &[rgb(110, 160, 255), rgb(60, 100, 220), rgb(40, 70, 170)],
        )
        .expect("three stops");
        let radii = [s.u(4.0); 4];
        s.push(DrawCmd::Rect {
            rect: b,
            radii,
            fill: Fill::Linear(g),
        });
        let bw = s.u(1.0);
        s.push(DrawCmd::Border {
            rect: b,
            widths: [bw; 4],
            radii,
            color: rgb(30, 50, 120),
        });
    });
}

#[test]
fn golden_clipped_scroll_list() {
    render("scroll", |s| {
        let view = s.rect(6.0, 4.0, 28.0, 20.0);
        s.push(DrawCmd::PushClip {
            rect: view,
            radii: [s.u(4.0); 4],
        });
        for i in 0..6 {
            let y = 2.0 + i as f32 * 5.5;
            let c = if i % 2 == 0 {
                rgb(255, 255, 255)
            } else {
                rgb(210, 220, 240)
            };
            let row = s.rect(5.0, y, 30.0, 5.0);
            s.push(DrawCmd::Rect {
                rect: row,
                radii: [0; 4],
                fill: Fill::Solid(c),
            });
        }
        s.push(DrawCmd::PopClip);
    });
}

#[test]
fn golden_nested_opacity() {
    render("opacity", |s| {
        s.push(DrawCmd::PushOpacity { alpha: 160 });
        let a = s.rect(5.0, 5.0, 18.0, 14.0);
        s.push(DrawCmd::Rect {
            rect: a,
            radii: [s.u(3.0); 4],
            fill: Fill::Solid(rgb(220, 40, 40)),
        });
        s.push(DrawCmd::PushOpacity { alpha: 128 });
        let b = s.rect(14.0, 10.0, 20.0, 14.0);
        s.push(DrawCmd::Rect {
            rect: b,
            radii: [s.u(3.0); 4],
            fill: Fill::Solid(rgb(30, 60, 220)),
        });
        s.push(DrawCmd::PopOpacity);
        s.push(DrawCmd::PopOpacity);
    });
}

#[test]
fn golden_image_fits() {
    render("images", |s| {
        let uv = [0, 0, 1 << 16, 1 << 16];
        let tint = rgb(255, 255, 255);
        let cells = [
            (3.0, 3.0, Fit::Stretch, Filter::Nearest),
            (22.0, 3.0, Fit::Stretch, Filter::Bilinear),
            (3.0, 16.0, Fit::Contain, Filter::Nearest),
            (22.0, 16.0, Fit::Cover, Filter::Bilinear),
        ];
        for (x, y, fit, filter) in cells {
            let rect = s.rect(x, y, 15.0, 9.0);
            let image = ImageHandle(if matches!(fit, Fit::Cover | Fit::Contain) {
                2
            } else {
                1
            });
            s.push(DrawCmd::Image {
                rect,
                image,
                uv,
                tint,
                fit,
                filter,
            });
        }
    });
}

#[test]
fn golden_glyph_run_with_the_test_font() {
    render("glyphs", |s| {
        let clip = s.rect(4.0, 4.0, 32.0, 20.0);
        s.push(DrawCmd::GlyphRun {
            origin: [s.p(6.0), s.p(8.0)],
            color: rgb(20, 30, 60),
            run: run_id("Hi 42"),
            clip,
        });
        s.push(DrawCmd::GlyphRun {
            origin: [s.p(6.0), s.p(18.0)],
            color: rgb(200, 40, 40),
            run: run_id("H"),
            clip,
        });
    });
}

#[test]
fn a_tree_painted_through_the_pass_matches_its_golden() {
    use crate::layout::{LayoutStyle, Len};
    use crate::paint::{NoHooks, PaintFrame, PaintState};
    use crate::{Decl, NodeKind, StyleOverrides, UiTree};
    for (scale, tag) in [(1.0f32, "1x"), (2.0, "2x")] {
        let decl = Decl::named("root", NodeKind::Panel)
            .overrides(StyleOverrides {
                bg: Some(rgb(250, 250, 252)),
                ..StyleOverrides::NONE
            })
            .child(
                Decl::named("a", NodeKind::Container).overrides(StyleOverrides {
                    bg: Some(rgb(200, 60, 60)),
                    ..StyleOverrides::NONE
                }),
            )
            .child(
                Decl::named("b", NodeKind::Container).overrides(StyleOverrides {
                    bg: Some(rgb(60, 90, 200)),
                    opacity_pct: Some(50),
                    ..StyleOverrides::NONE
                }),
            );
        let mut tree = UiTree::new();
        tree.reconcile(&decl).expect("declares");
        tree.set_layout_surface(crate::LayoutSurface {
            width: W,
            height: H,
            scale,
            ..Default::default()
        })
        .expect("surface");
        let at = |t: &UiTree, n: &str| {
            let root = t.root().expect("root");
            t.children(root)
                .find(|c| t.local_key(*c) == Some(crate::LocalKey::named(n)))
                .expect("child")
        };
        for (n, x, y, w, h) in [("a", 6.0, 6.0, 18.0, 12.0), ("b", 14.0, 12.0, 20.0, 12.0)] {
            let node = at(&tree, n);
            let mut st = LayoutStyle::column().sized(Len::Px(w), Len::Px(h));
            st.position = crate::layout::Position::Absolute(crate::layout::Edges {
                start: Len::Px(x),
                end: Len::Auto,
                top: Len::Px(y),
                bottom: Len::Auto,
            });
            tree.set_layout_style(node, st).expect("style");
        }
        tree.style_pass();
        tree.layout_pass(&mut crate::layout::NoMeasure)
            .expect("layout");
        let mut frame = PaintFrame::default();
        tree.paint_pass(&mut PaintState::new(), &mut NoHooks, &mut frame);
        let mut surface = Surface::new((W * scale) as u32, (H * scale) as u32, scale);
        let bounds = surface.bounds();
        painter().paint(&frame.list, &mut surface, &[bounds]);
        check(&format!("tree_{tag}"), &surface);
    }
}
