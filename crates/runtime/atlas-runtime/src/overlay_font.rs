//! The overlay's built-in font and painter: a 5x7 bitmap font of the printable ASCII characters
//! (lowercase letters are drawn as capitals; anything else is a box), scaled by whole steps, and
//! a painter that blends a draw list into a premultiplied RGBA picture. Drawn on the CPU, so the
//! overlay looks the same on every machine and needs no font file.

use atlas_ui::paint::Surface;

use crate::overlay::{OverlayDraw, CELL_W};

/// The rows of a glyph, top to bottom, five bits each (the highest bit is the left column).
fn glyph(c: char) -> [u8; 7] {
    match c.to_ascii_uppercase() {
        ' ' => [0, 0, 0, 0, 0, 0, 0],
        '!' => [4, 4, 4, 4, 4, 0, 4],
        '"' => [10, 10, 0, 0, 0, 0, 0],
        '#' => [10, 10, 31, 10, 31, 10, 10],
        '$' => [4, 15, 20, 14, 5, 30, 4],
        '%' => [24, 25, 2, 4, 8, 19, 3],
        '&' => [12, 18, 20, 8, 21, 18, 13],
        '\'' => [4, 4, 0, 0, 0, 0, 0],
        '(' => [2, 4, 8, 8, 8, 4, 2],
        ')' => [8, 4, 2, 2, 2, 4, 8],
        '*' => [0, 4, 21, 14, 21, 4, 0],
        '+' => [0, 4, 4, 31, 4, 4, 0],
        ',' => [0, 0, 0, 0, 12, 4, 8],
        '-' => [0, 0, 0, 31, 0, 0, 0],
        '.' => [0, 0, 0, 0, 0, 12, 12],
        '/' => [0, 1, 2, 4, 8, 16, 0],
        '0' => [14, 17, 19, 21, 25, 17, 14],
        '1' => [4, 12, 4, 4, 4, 4, 14],
        '2' => [14, 17, 1, 2, 4, 8, 31],
        '3' => [31, 2, 4, 2, 1, 17, 14],
        '4' => [2, 6, 10, 18, 31, 2, 2],
        '5' => [31, 16, 30, 1, 1, 17, 14],
        '6' => [6, 8, 16, 30, 17, 17, 14],
        '7' => [31, 1, 2, 4, 8, 8, 8],
        '8' => [14, 17, 17, 14, 17, 17, 14],
        '9' => [14, 17, 17, 15, 1, 2, 12],
        ':' => [0, 12, 12, 0, 12, 12, 0],
        ';' => [0, 12, 12, 0, 12, 4, 8],
        '<' => [2, 4, 8, 16, 8, 4, 2],
        '=' => [0, 0, 31, 0, 31, 0, 0],
        '>' => [8, 4, 2, 1, 2, 4, 8],
        '?' => [14, 17, 1, 2, 4, 0, 4],
        '@' => [14, 17, 1, 13, 21, 21, 14],
        'A' => [14, 17, 17, 31, 17, 17, 17],
        'B' => [30, 17, 17, 30, 17, 17, 30],
        'C' => [14, 17, 16, 16, 16, 17, 14],
        'D' => [28, 18, 17, 17, 17, 18, 28],
        'E' => [31, 16, 16, 30, 16, 16, 31],
        'F' => [31, 16, 16, 30, 16, 16, 16],
        'G' => [14, 17, 16, 23, 17, 17, 15],
        'H' => [17, 17, 17, 31, 17, 17, 17],
        'I' => [14, 4, 4, 4, 4, 4, 14],
        'J' => [7, 2, 2, 2, 2, 18, 12],
        'K' => [17, 18, 20, 24, 20, 18, 17],
        'L' => [16, 16, 16, 16, 16, 16, 31],
        'M' => [17, 27, 21, 21, 17, 17, 17],
        'N' => [17, 17, 25, 21, 19, 17, 17],
        'O' => [14, 17, 17, 17, 17, 17, 14],
        'P' => [30, 17, 17, 30, 16, 16, 16],
        'Q' => [14, 17, 17, 17, 21, 18, 13],
        'R' => [30, 17, 17, 30, 20, 18, 17],
        'S' => [15, 16, 16, 14, 1, 1, 30],
        'T' => [31, 4, 4, 4, 4, 4, 4],
        'U' => [17, 17, 17, 17, 17, 17, 14],
        'V' => [17, 17, 17, 17, 17, 10, 4],
        'W' => [17, 17, 17, 21, 21, 21, 10],
        'X' => [17, 17, 10, 4, 10, 17, 17],
        'Y' => [17, 17, 17, 10, 4, 4, 4],
        'Z' => [31, 1, 2, 4, 8, 16, 31],
        '[' => [14, 8, 8, 8, 8, 8, 14],
        '\\' => [0, 16, 8, 4, 2, 1, 0],
        ']' => [14, 2, 2, 2, 2, 2, 14],
        '^' => [4, 10, 17, 0, 0, 0, 0],
        '_' => [0, 0, 0, 0, 0, 0, 31],
        '`' => [8, 4, 0, 0, 0, 0, 0],
        '{' => [2, 4, 4, 8, 4, 4, 2],
        '|' => [4, 4, 4, 4, 4, 4, 4],
        '}' => [8, 4, 4, 2, 4, 4, 8],
        '~' => [0, 0, 8, 21, 2, 0, 0],
        _ => [31, 17, 17, 17, 17, 17, 31],
    }
}

/// `src` (premultiplied) over the pixel at byte `i` of `data`.
fn blend(data: &mut [u8], i: usize, src: [u8; 4]) {
    let Some(dst) = data.get_mut(i..i + 4) else {
        return;
    };
    let keep = 255 - u32::from(src[3]);
    for (d, s) in dst.iter_mut().zip(src) {
        *d = (u32::from(s) + (u32::from(*d) * keep + 127) / 255).min(255) as u8;
    }
}

/// Fills the rectangle at `(x, y)` of `w` by `h` pixels of `surface` with `rgba`, clipped.
fn fill(surface: &mut Surface, rect: (u32, u32, u32, u32), rgba: [u8; 4]) {
    let (left, top, width, height) = rect;
    let right = left.saturating_add(width).min(surface.width);
    let bottom = top.saturating_add(height).min(surface.height);
    for row in top.min(bottom)..bottom {
        for col in left.min(right)..right {
            let at = row as usize * surface.stride + col as usize * 4;
            blend(&mut surface.data, at, rgba);
        }
    }
}

/// Paints `draw` into `surface`: its rectangles, then its text, blended over what is there.
pub fn paint(draw: &OverlayDraw, surface: &mut Surface) {
    let scale = draw.scale.max(1);
    for r in &draw.rects {
        fill(surface, (r.x, r.y, r.w, r.h), r.rgba);
    }
    for t in &draw.texts {
        for (i, c) in t.text.chars().enumerate() {
            let left = t.x.saturating_add(i as u32 * CELL_W * scale);
            if left >= surface.width {
                break;
            }
            for (row, bits) in glyph(c).into_iter().enumerate() {
                for col in 0..5 {
                    if bits >> (4 - col) & 1 == 1 {
                        let at = (
                            left + col * scale,
                            t.y.saturating_add(row as u32 * scale),
                            scale,
                            scale,
                        );
                        fill(surface, at, t.rgba);
                    }
                }
            }
        }
    }
}
