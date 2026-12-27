//! The software painter: coverage, blending, clips, groups, images, glyphs, damage and batching.

use atlas_ui_style::Rgba;

use crate::layout::PhysRect;
use crate::paint::list::{DrawCmd, DrawList, Fill, Filter, Fit, Gradient, ImageHandle};
use crate::paint::testfont::{run_id, TestFont, TestImages};
use crate::paint::{raster, SoftPainter, Surface, UiPainter};

pub fn r(x: i32, y: i32, w: i32, h: i32) -> PhysRect {
    PhysRect { x, y, w, h }
}

pub fn solid(rect: PhysRect, radii: [u16; 4], c: Rgba) -> DrawCmd {
    DrawCmd::Rect {
        rect,
        radii,
        fill: Fill::Solid(c),
    }
}

pub fn painter() -> SoftPainter {
    SoftPainter::new()
        .with_glyphs(Box::new(TestFont::default()))
        .with_images(Box::new(TestImages::default()))
}

pub fn paint(list: &DrawList, w: u32, h: u32) -> Surface {
    let mut s = Surface::new(w, h, 1.0);
    let b = s.bounds();
    painter().paint(list, &mut s, &[b]);
    s
}

fn list(cmds: &[DrawCmd]) -> DrawList {
    DrawList {
        cmds: cmds.to_vec(),
        points: Vec::new(),
    }
}

const RED: Rgba = Rgba::rgb(255, 0, 0);
const BLUE: Rgba = Rgba::rgb(0, 0, 255);
const WHITE: Rgba = Rgba::rgb(255, 255, 255);
const BLACK: Rgba = Rgba::rgb(0, 0, 0);

#[test]
fn div255_is_exact_rounding_for_every_product() {
    for x in 0..=65025u32 {
        assert_eq!(raster::div255(x), (x + 127) / 255, "x = {x}");
    }
}

#[test]
fn a_solid_rectangle_covers_exactly_its_pixels() {
    let s = paint(&list(&[solid(r(2, 3, 4, 5), [0; 4], RED)]), 10, 10);
    for y in 0..10 {
        for x in 0..10 {
            let inside = (2..6).contains(&x) && (3..8).contains(&y);
            assert_eq!(
                s.pixel(x, y),
                if inside { [255, 0, 0, 255] } else { [0; 4] }
            );
        }
    }
}

#[test]
fn a_translucent_fill_is_premultiplied() {
    let s = paint(
        &list(&[solid(
            r(0, 0, 2, 2),
            [0; 4],
            Rgba {
                r: 255,
                g: 255,
                b: 255,
                a: 128,
            },
        )]),
        2,
        2,
    );
    assert_eq!(s.pixel(0, 0), [128, 128, 128, 128]);
}

#[test]
fn source_over_uses_the_integer_rule() {
    let s = paint(
        &list(&[
            solid(r(0, 0, 2, 2), [0; 4], WHITE),
            solid(
                r(0, 0, 2, 2),
                [0; 4],
                Rgba {
                    r: 0,
                    g: 0,
                    b: 0,
                    a: 128,
                },
            ),
        ]),
        2,
        2,
    );
    assert_eq!(s.pixel(1, 1), [127, 127, 127, 255]);
}

#[test]
fn rounded_corners_are_antialiased_and_symmetric() {
    let s = paint(&list(&[solid(r(0, 0, 20, 20), [8; 4], WHITE)]), 20, 20);
    assert_eq!(s.pixel(0, 0)[3], 0);
    assert_eq!(s.pixel(10, 10)[3], 255);
    assert_eq!(s.pixel(10, 0)[3], 255);
    let partial = (0..20)
        .flat_map(|y| (0..20).map(move |x| (x, y)))
        .filter(|&(x, y)| (1..255).contains(&s.pixel(x, y)[3]))
        .count();
    assert!(partial > 4, "{partial}");
    for y in 0..20 {
        for x in 0..20 {
            let p = s.pixel(x, y);
            assert_eq!(p, s.pixel(19 - x, y));
            assert_eq!(p, s.pixel(x, 19 - y));
            assert_eq!(p, s.pixel(19 - x, 19 - y));
        }
    }
}

#[test]
fn a_border_is_a_ring_with_per_side_widths() {
    let cmd = DrawCmd::Border {
        rect: r(0, 0, 12, 12),
        widths: [1, 2, 3, 4],
        radii: [0; 4],
        color: RED,
    };
    let s = paint(&list(&[cmd]), 12, 12);
    assert_eq!(s.pixel(0, 6)[3], 255, "left edge");
    assert_eq!(s.pixel(1, 6)[3], 0);
    assert_eq!(s.pixel(6, 1)[3], 255, "top edge, 2 wide");
    assert_eq!(s.pixel(6, 2)[3], 0);
    assert_eq!(s.pixel(10, 6)[3], 255, "right edge, 3 wide");
    assert_eq!(s.pixel(8, 6)[3], 0);
    assert_eq!(s.pixel(6, 8)[3], 255, "bottom edge, 4 wide");
    assert_eq!(s.pixel(6, 7)[3], 0);
}

#[test]
fn gradient_endpoints_are_exact_and_the_ramp_is_monotonic() {
    let g = Gradient::new(
        [0, 2],
        [0, 8],
        &[
            crate::paint::GradientStop { at: 0, color: RED },
            crate::paint::GradientStop {
                at: u16::MAX,
                color: BLUE,
            },
        ],
    )
    .expect("two stops");
    let s = paint(
        &list(&[DrawCmd::Rect {
            rect: r(0, 0, 4, 10),
            radii: [0; 4],
            fill: Fill::Linear(g),
        }]),
        4,
        10,
    );
    for y in [0, 1] {
        assert_eq!(s.pixel(1, y), [255, 0, 0, 255]);
    }
    for y in [8, 9] {
        assert_eq!(s.pixel(1, y), [0, 0, 255, 255]);
    }
    for y in 1..10 {
        assert!(s.pixel(0, y)[0] <= s.pixel(0, y - 1)[0]);
        assert!(s.pixel(0, y)[2] >= s.pixel(0, y - 1)[2]);
    }
    assert!(Gradient::new([0, 0], [0, 1], &[]).is_none());
}

#[test]
fn a_shadow_is_symmetric_soft_and_never_under_its_rectangle() {
    let cmd = DrawCmd::Shadow {
        rect: r(10, 10, 20, 20),
        radii: [4; 4],
        blur: 8,
        spread: 0,
        offset: [0, 0],
        color: BLACK,
    };
    let s = paint(&list(&[cmd]), 40, 40);
    for y in 0..40 {
        for x in 0..40 {
            assert_eq!(s.pixel(x, y), s.pixel(39 - x, y));
            assert_eq!(s.pixel(x, y), s.pixel(x, 39 - y));
        }
    }
    assert_eq!(s.pixel(20, 20)[3], 0, "inside the caster");
    assert_eq!(s.pixel(0, 20)[3], 0, "far away");
    assert!(s.pixel(9, 20)[3] > 0, "next to the edge");
    for x in 1..10 {
        assert!(
            s.pixel(x - 1, 20)[3] <= s.pixel(x, 20)[3],
            "falls off outward"
        );
    }
}

#[test]
fn nothing_outside_a_clip_changes_and_nested_clips_intersect() {
    let all = r(0, 0, 20, 20);
    let one = list(&[
        DrawCmd::PushClip {
            rect: r(4, 4, 8, 8),
            radii: [0; 4],
        },
        solid(all, [0; 4], RED),
        DrawCmd::PopClip,
    ]);
    let s = paint(&one, 20, 20);
    for y in 0..20 {
        for x in 0..20 {
            let inside = (4..12).contains(&x) && (4..12).contains(&y);
            assert_eq!(s.pixel(x, y)[3], if inside { 255 } else { 0 });
        }
    }
    let two = list(&[
        DrawCmd::PushClip {
            rect: r(0, 0, 10, 10),
            radii: [0; 4],
        },
        DrawCmd::PushClip {
            rect: r(5, 5, 10, 10),
            radii: [0; 4],
        },
        solid(all, [0; 4], RED),
        DrawCmd::PopClip,
        solid(r(0, 0, 2, 2), [0; 4], BLUE),
        DrawCmd::PopClip,
    ]);
    let s = paint(&two, 20, 20);
    assert_eq!(s.pixel(7, 7)[3], 255);
    assert_eq!(s.pixel(12, 12)[3], 0, "outside the first clip");
    assert_eq!(s.pixel(2, 7)[3], 0, "outside the second clip");
    assert_eq!(s.pixel(0, 0), [0, 0, 255, 255], "the pop restores the clip");
}

#[test]
fn a_rounded_clip_softens_its_corners() {
    let l = list(&[
        DrawCmd::PushClip {
            rect: r(0, 0, 16, 16),
            radii: [6; 4],
        },
        solid(r(0, 0, 16, 16), [0; 4], RED),
        DrawCmd::PopClip,
    ]);
    let s = paint(&l, 16, 16);
    assert_eq!(s.pixel(0, 0)[3], 0);
    assert_eq!(s.pixel(8, 8)[3], 255);
    assert!(
        (1..255).any(|i| (0..6).any(|j| s.pixel(i % 6, j)[3] != 0 && s.pixel(i % 6, j)[3] < 255))
    );
}

#[test]
fn an_opacity_group_composites_as_a_whole() {
    let l = list(&[
        DrawCmd::PushOpacity { alpha: 128 },
        solid(r(0, 0, 4, 4), [0; 4], RED),
        solid(r(2, 2, 4, 4), [0; 4], BLUE),
        DrawCmd::PopOpacity,
    ]);
    let s = paint(&l, 8, 8);
    assert_eq!(
        s.pixel(3, 3),
        [0, 0, 128, 128],
        "the red below does not show through"
    );
    assert_eq!(s.pixel(0, 0), [128, 0, 0, 128]);
    let nested = list(&[
        DrawCmd::PushOpacity { alpha: 128 },
        DrawCmd::PushOpacity { alpha: 128 },
        solid(r(0, 0, 2, 2), [0; 4], BLUE),
        DrawCmd::PopOpacity,
        DrawCmd::PopOpacity,
    ]);
    assert_eq!(paint(&nested, 2, 2).pixel(0, 0), [0, 0, 64, 64]);
}

#[test]
fn images_sample_nearest_and_bilinear_and_fit() {
    let img = |rect, fit, filter| DrawCmd::Image {
        rect,
        image: ImageHandle(1),
        uv: [0, 0, 1 << 16, 1 << 16],
        tint: WHITE,
        fit,
        filter,
    };
    let s = paint(
        &list(&[img(r(0, 0, 4, 4), Fit::Stretch, Filter::Nearest)]),
        4,
        4,
    );
    assert_eq!(s.pixel(0, 0), [255, 0, 0, 255]);
    assert_eq!(s.pixel(3, 0), [0, 255, 0, 255]);
    assert_eq!(s.pixel(0, 3), [0, 0, 255, 255]);
    assert_eq!(s.pixel(3, 3), [255, 255, 255, 255]);
    let s = paint(
        &list(&[img(r(0, 0, 4, 4), Fit::Stretch, Filter::Bilinear)]),
        4,
        4,
    );
    assert_eq!(s.pixel(0, 0), [255, 0, 0, 255], "clamped at the edge");
    let mid = s.pixel(1, 1);
    assert!(mid[0] > 0 && mid[1] > 0 && mid[2] > 0, "{mid:?}");
    let s = paint(
        &list(&[img(r(0, 0, 8, 4), Fit::Contain, Filter::Nearest)]),
        8,
        4,
    );
    assert_eq!(s.pixel(1, 2)[3], 0, "bars at the sides");
    assert_eq!(s.pixel(2, 0), [255, 0, 0, 255]);
    assert_eq!(s.pixel(5, 3), [255, 255, 255, 255]);
    let s = paint(
        &list(&[img(r(0, 0, 8, 4), Fit::Cover, Filter::Nearest)]),
        8,
        4,
    );
    assert!((0..8).all(|x| s.pixel(x, 0)[3] == 255 && s.pixel(x, 3)[3] == 255));
    let s = paint(
        &list(&[img(r(0, 0, 8, 8), Fit::Natural, Filter::Nearest)]),
        8,
        8,
    );
    assert_eq!(s.pixel(0, 0)[3], 0);
    assert_eq!(s.pixel(3, 3), [255, 0, 0, 255]);
    assert_eq!(s.pixel(4, 4), [255, 255, 255, 255]);
    assert_eq!(s.pixel(5, 5)[3], 0);
    let tinted = DrawCmd::Image {
        rect: r(0, 0, 2, 2),
        image: ImageHandle(1),
        uv: [0, 0, 1 << 16, 1 << 16],
        tint: Rgba {
            r: 255,
            g: 255,
            b: 255,
            a: 128,
        },
        fit: Fit::Stretch,
        filter: Filter::Nearest,
    };
    assert_eq!(paint(&list(&[tinted]), 2, 2).pixel(0, 0), [128, 0, 0, 128]);
}

#[test]
fn a_glyph_run_blits_its_coverage_inside_its_clip() {
    let run = |clip| DrawCmd::GlyphRun {
        origin: [2, 2],
        color: WHITE,
        run: run_id("H"),
        clip,
    };
    let s = paint(&list(&[run(r(0, 0, 20, 20))]), 12, 12);
    assert_eq!(s.pixel(2, 2), [255, 255, 255, 255]);
    assert_eq!(s.pixel(3, 2)[3], 0);
    assert_eq!(s.pixel(3, 5), [255, 255, 255, 255], "the bar of the H");
    let s = paint(&list(&[run(r(0, 0, 4, 20))]), 12, 12);
    assert_eq!(s.pixel(2, 2)[3], 255);
    assert_eq!(s.pixel(6, 2)[3], 0, "outside the clip");
}

#[test]
fn a_line_is_centred_on_its_points() {
    let l = list(&[DrawCmd::Line {
        a: [2, 5],
        b: [12, 5],
        width: 2,
        color: RED,
    }]);
    let s = paint(&l, 16, 10);
    assert_eq!(s.pixel(7, 4), [255, 0, 0, 255]);
    assert_eq!(s.pixel(7, 5), [255, 0, 0, 255]);
    assert_eq!(s.pixel(7, 3)[3], 0);
    assert_eq!(s.pixel(7, 6)[3], 0);
    assert_eq!(s.pixel(14, 5)[3], 0);
    let mut p = DrawList::new();
    p.polyline(&[[2, 2], [10, 2], [10, 8]], 2, RED);
    let s = paint(&p, 16, 10);
    assert_eq!(s.pixel(6, 1)[3], 255);
    assert_eq!(s.pixel(9, 6)[3], 255);
    assert_eq!(s.pixel(4, 6)[3], 0);
}

#[test]
fn unbalanced_pops_are_ignored() {
    let l = list(&[
        DrawCmd::PopClip,
        DrawCmd::PopOpacity,
        solid(r(0, 0, 2, 2), [0; 4], RED),
    ]);
    assert_eq!(paint(&l, 2, 2).pixel(1, 1), [255, 0, 0, 255]);
    let open = list(&[
        DrawCmd::PushClip {
            rect: r(0, 0, 1, 1),
            radii: [0; 4],
        },
        solid(r(0, 0, 2, 2), [0; 4], RED),
    ]);
    assert_eq!(paint(&open, 2, 2).pixel(1, 1)[3], 0);
}

#[test]
fn painting_replaces_only_the_damage() {
    let before = list(&[solid(r(0, 0, 8, 8), [0; 4], RED)]);
    let after = list(&[solid(r(0, 0, 8, 8), [0; 4], BLUE)]);
    let mut s = Surface::new(8, 8, 1.0);
    let full = s.bounds();
    painter().paint(&before, &mut s, &[full]);
    let stats = painter().paint(&after, &mut s, &[r(2, 2, 3, 3)]);
    assert_eq!(s.pixel(0, 0), [255, 0, 0, 255]);
    assert_eq!(s.pixel(3, 3), [0, 0, 255, 255]);
    assert_eq!(s.pixel(5, 5), [255, 0, 0, 255]);
    assert_eq!(stats.damage_rects, 1);
    assert_eq!(stats.commands, 1);
    assert_eq!(stats.pixels_written, 9);
    let none = painter().paint(&after, &mut s, &[]);
    assert_eq!(none.pixels_written, 0);
}

#[test]
fn batched_execution_paints_the_same_pixels() {
    let l = list(&[
        solid(r(0, 0, 12, 12), [3; 4], RED),
        DrawCmd::Image {
            rect: r(8, 8, 8, 8),
            image: ImageHandle(1),
            uv: [0, 0, 1 << 16, 1 << 16],
            tint: WHITE,
            fit: Fit::Stretch,
            filter: Filter::Bilinear,
        },
        solid(r(20, 0, 8, 8), [0; 4], BLUE),
        DrawCmd::PushOpacity { alpha: 100 },
        solid(r(4, 4, 10, 10), [2; 4], BLUE),
        DrawCmd::PopOpacity,
        solid(r(0, 20, 8, 8), [0; 4], RED),
    ]);
    let plain = paint(&l, 32, 32);
    let mut p = painter();
    p.set_batching(true);
    let mut s = Surface::new(32, 32, 1.0);
    let b = s.bounds();
    let stats = p.paint(&l, &mut s, &[b]);
    assert_eq!(s, plain);
    assert!(stats.batches > 0);
}

#[test]
fn a_round_border_and_a_run_stay_inside_a_rounded_clip() {
    let all = r(0, 0, 40, 40);
    let clip = DrawCmd::PushClip {
        rect: all,
        radii: [20; 4],
    };
    let border = DrawCmd::Border {
        rect: all,
        widths: [2; 4],
        radii: [2; 4],
        color: RED,
    };
    let run = DrawCmd::GlyphRun {
        origin: [0, 0],
        color: WHITE,
        run: run_id("##"),
        clip: all,
    };
    for cmd in [border, run] {
        let s = paint(&list(&[clip, cmd, DrawCmd::PopClip]), 40, 40);
        let open = paint(&list(&[cmd]), 40, 40);
        assert_eq!(open.pixel(3, 1)[3], 255, "drawn there without the clip");
        assert_eq!(s.pixel(3, 1), [0; 4], "outside the arc of the clip");
    }
    let s = paint(&list(&[clip, border, DrawCmd::PopClip]), 40, 40);
    // Half a pixel from where the arc touches the edge it covers 254 of 255.
    assert_eq!(s.pixel(20, 0), [254, 0, 0, 254]);
}
