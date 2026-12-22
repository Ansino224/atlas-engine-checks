//! Icon nodes: an image node that names an icon of the Studio set draws its strokes in the
//! node's text colour, and never its name as text.

use atlas_ui_style::stroke_icons::StudioIcon;
use atlas_ui_style::Rgba;

use crate::paint::golden::check;
use crate::paint::list::{DrawCmd, DrawList, Fill};
use crate::paint::tests_pass::{build, paint, settle, sized};
use crate::paint::{PaintState, SoftPainter, Surface, UiPainter};
use crate::{Decl, NodeKind, StyleOverrides};

const INK: Rgba = Rgba::rgb(240, 200, 40);

/// The surface of one icon node `side` logical pixels wide at `scale`.
fn painted(icon: &str, side: f32, scale: f32) -> (Vec<DrawCmd>, Surface) {
    let decl = Decl::named("icon", NodeKind::Image)
        .text(icon)
        .overrides(StyleOverrides {
            fg: Some(INK),
            ..StyleOverrides::NONE
        });
    let mut tree = build(&decl, side, side, scale);
    let root = tree.root().expect("a root");
    sized(&mut tree, root, side, side);
    settle(&mut tree);
    let frame = paint(&mut tree, &mut PaintState::new());
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a small test surface"
    )]
    let px = (side * scale).round() as u32;
    let mut surface = Surface::new(px, px, scale);
    let all = surface.bounds();
    SoftPainter::new().paint(&frame.list, &mut surface, &[all]);
    (frame.list.cmds, surface)
}

fn inked(s: &Surface) -> usize {
    let mut n = 0;
    for y in 0..s.height {
        for x in 0..s.width {
            let p = s.pixel(x, y);
            if p[0] > 128 && p[1] > 100 && p[2] < 100 {
                n += 1;
            }
        }
    }
    n
}

#[test]
fn every_icon_of_the_set_paints() {
    for icon in StudioIcon::ALL {
        let (cmds, surface) = painted(icon.name(), 24.0, 1.0);
        assert!(
            cmds.iter()
                .any(|c| matches!(c, DrawCmd::Polyline { color, .. } if *color == INK)),
            "{} draws no stroke",
            icon.name()
        );
        assert!(
            !cmds.iter().any(|c| matches!(c, DrawCmd::GlyphRun { .. })),
            "{} draws its name",
            icon.name()
        );
        assert!(inked(&surface) >= 6, "{} leaves no ink", icon.name());
    }
}

fn width(cmds: &[DrawCmd]) -> Option<u16> {
    cmds.iter().find_map(|c| match c {
        DrawCmd::Polyline { width, .. } => Some(*width),
        _ => None,
    })
}

#[test]
fn icon_strokes_scale_with_the_surface() {
    // 1.75 grid units of 24: 1.17 px at 16 px, 2.33 at 32, 7 at 96.
    let (one, s1) = painted("grid", 16.0, 1.0);
    let (two, s2) = painted("grid", 16.0, 2.0);
    assert_eq!(width(&one), Some(1));
    assert_eq!(width(&two), Some(2));
    let (big, _) = painted("grid", 48.0, 2.0);
    assert_eq!(width(&big), Some(7));
    assert!(
        inked(&s2) > inked(&s1) * 2,
        "{} vs {}",
        inked(&s2),
        inked(&s1)
    );
}

/// Pixels of a surface whose alpha is full, and pixels partly covered.
fn full_and_partial(s: &Surface) -> (usize, usize) {
    let (mut full, mut part) = (0, 0);
    for y in 0..s.height {
        for x in 0..s.width {
            match s.pixel(x, y)[3] {
                0 => {}
                255 => full += 1,
                _ => part += 1,
            }
        }
    }
    (full, part)
}

#[test]
fn odd_stroke_on_pixel_centres() {
    // An odd width centred on pixel centres covers whole pixels: a straight one-pixel line
    // is one row at full strength, not two half-lit rows (L-studio-31).
    let mut list = DrawList::new();
    list.push(DrawCmd::Polyline {
        first: 0,
        len: 2,
        width: 1,
        color: INK,
        centred: true,
    });
    list.points.extend([[2, 5], [10, 5]]);
    let mut surface = Surface::new(14, 10, 1.0);
    let all = surface.bounds();
    SoftPainter::new().paint(&list, &mut surface, &[all]);
    for x in 3..10 {
        assert_eq!(surface.pixel(x, 5)[3], 255, "x {x}");
        assert_eq!(surface.pixel(x, 4)[3], 0, "x {x}");
        assert_eq!(surface.pixel(x, 6)[3], 0, "x {x}");
    }
    // The same line on pixel corners is two half-lit rows.
    let mut corners = list.clone();
    corners.cmds[0] = DrawCmd::Polyline {
        first: 0,
        len: 2,
        width: 1,
        color: INK,
        centred: false,
    };
    let mut half = Surface::new(14, 10, 1.0);
    SoftPainter::new().paint(&corners, &mut half, &[all]);
    assert_eq!(half.pixel(5, 5)[3], half.pixel(5, 4)[3]);
    assert!(half.pixel(5, 5)[3] < 200);
    // The icons at 16 and 18 px on a 100 % screen: a one-pixel stroke on pixel centres, so
    // their straight parts are whole pixels.
    for side in [16.0, 18.0] {
        let (cmds, s) = painted("grid", side, 1.0);
        assert_eq!(width(&cmds), Some(1));
        assert!(cmds
            .iter()
            .all(|c| !matches!(c, DrawCmd::Polyline { centred: false, .. })));
        let (full, part) = full_and_partial(&s);
        assert!(full > part, "{side}: {full} full, {part} partial");
    }
    // An even width keeps the corners.
    let (cmds, _) = painted("grid", 16.0, 1.5);
    assert_eq!(width(&cmds), Some(2));
    assert!(cmds
        .iter()
        .all(|c| !matches!(c, DrawCmd::Polyline { centred: true, .. })));
}

/// The colour of the Studio's panel and of its icons (`text_muted`), as the sheet draws them.
const PANEL: Rgba = Rgba::rgb(0x1a, 0x1d, 0x23);
const MUTED: Rgba = Rgba::rgb(0xa9, 0xaf, 0xba);
/// Room of one icon of the sheet, in logical pixels.
const CELL: f32 = 24.0; // fixed: room for an 18 px icon and its margin

/// One icon `side` logical pixels wide, centred in a cell on the panel colour.
fn sheet_cell(icon: StudioIcon, side: f32, scale: f32, px: u32) -> Surface {
    let decl = Decl::named("icon", NodeKind::Image)
        .text(icon.name())
        .overrides(StyleOverrides {
            fg: Some(MUTED),
            ..StyleOverrides::NONE
        });
    let mut tree = build(&decl, side, side, scale);
    let root = tree.root().expect("a root");
    sized(&mut tree, root, side, side);
    settle(&mut tree);
    let frame = paint(&mut tree, &mut PaintState::new());
    let mut cell = Surface::new(px, px, scale);
    let all = cell.bounds();
    // The icon's square sits in the middle of the cell.
    let side_px = (side * scale).round() as i32;
    let off = (i32::try_from(px).unwrap() - side_px) / 2;
    let mut list = DrawList::new();
    list.push(DrawCmd::Rect {
        rect: all,
        radii: [0; 4],
        fill: Fill::Solid(PANEL),
    });
    // Only the strokes: the node's own box is not part of the icon.
    list.cmds.extend(
        frame
            .list
            .cmds
            .into_iter()
            .filter(|c| matches!(c, DrawCmd::Polyline { .. })),
    );
    list.points
        .extend(frame.list.points.iter().map(|p| [p[0] + off, p[1] + off]));
    SoftPainter::new().paint(&list, &mut cell, &[all]);
    cell
}

/// Every icon of the set at 16 px (first row) and 18 px (second row) on the Studio's panel.
fn icon_sheet(scale: f32) -> Surface {
    let px = (CELL * scale).round() as u32;
    let n = StudioIcon::ALL.len() as u32;
    let mut sheet = Surface::new(px * n, px * 2, scale);
    for (row, side) in [16.0_f32, 18.0].into_iter().enumerate() {
        for (col, icon) in StudioIcon::ALL.iter().enumerate() {
            let cell = sheet_cell(*icon, side, scale, px);
            let (ox, oy) = (px as usize * col, px as usize * row);
            for y in 0..px as usize {
                let from = y * cell.stride;
                let to = (oy + y) * sheet.stride + ox * 4;
                sheet.data[to..to + px as usize * 4]
                    .copy_from_slice(&cell.data[from..from + px as usize * 4]);
            }
        }
    }
    sheet
}

#[test]
fn golden_icon_sheet() {
    // Review the pictures at 100 percent: every icon reads and no stroke fills a gap.
    check("icon_sheet_1x", &icon_sheet(1.0));
    check("icon_sheet_1_5x", &icon_sheet(1.5));
}

#[test]
fn an_image_node_with_another_name_keeps_its_old_behaviour() {
    let (cmds, _) = painted("not_an_icon", 24.0, 1.0);
    assert!(!cmds.iter().any(|c| matches!(c, DrawCmd::Polyline { .. })));
}
