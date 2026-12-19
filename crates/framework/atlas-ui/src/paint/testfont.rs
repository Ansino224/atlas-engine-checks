//! Test doubles for the glyph and image sources: a 5x7 bitmap font for a few characters (a run
//! id is the text itself packed in eight bytes) and two tiny images.

use crate::paint::list::{GlyphRunId, ImageHandle};
use crate::paint::surface::{GlyphBitmap, GlyphSource, ImageSource, ImageView};

/// The run id of a text of at most eight ASCII characters.
pub fn run_id(text: &str) -> GlyphRunId {
    let mut v = 0u64;
    for b in text.bytes().take(8) {
        v = (v << 8) | u64::from(b);
    }
    GlyphRunId(v)
}

fn text_of(run: GlyphRunId) -> Vec<u8> {
    let mut bytes = run.0.to_be_bytes().to_vec();
    while bytes.first() == Some(&0) {
        bytes.remove(0);
    }
    bytes
}

/// Five-bit rows, top to bottom; an unknown character is a filled box.
fn rows(c: u8) -> [u8; 7] {
    match c {
        b'H' => [17, 17, 17, 31, 17, 17, 17],
        b'i' => [4, 0, 12, 4, 4, 4, 14],
        b'4' => [2, 6, 10, 18, 31, 2, 2],
        b'2' => [14, 17, 1, 2, 4, 8, 31],
        b' ' => [0; 7],
        _ => [31; 7],
    }
}

/// Renders runs with the 5x7 table, scaled by nearest neighbour to the physical scale.
#[derive(Default)]
pub struct TestFont {
    pixels: Vec<u8>,
}

impl GlyphSource for TestFont {
    fn bitmap(&mut self, run: GlyphRunId, scale: f32) -> Option<GlyphBitmap<'_>> {
        let text = text_of(run);
        if text.is_empty() {
            return None;
        }
        let cell = |i: usize| ((i as f32) * 6.0 * scale).round() as usize;
        let width = cell(text.len());
        let height = (7.0 * scale).round() as usize;
        self.pixels = vec![0; width * height];
        for (i, c) in text.iter().enumerate() {
            let (x0, x1) = (cell(i), cell(i + 1));
            let cw = x1 - x0;
            let glyph = rows(*c);
            for oy in 0..height {
                let row = glyph[oy * 7 / height];
                for ox in 0..cw {
                    let col = ox * 6 / cw;
                    if col < 5 && row >> (4 - col) & 1 == 1 {
                        self.pixels[oy * width + x0 + ox] = 255;
                    }
                }
            }
        }
        Some(GlyphBitmap {
            width: u32::try_from(width).ok()?,
            height: u32::try_from(height).ok()?,
            left: 0,
            top: 0,
            alpha: &self.pixels,
        })
    }
}

const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const WHITE: [u8; 4] = [255, 255, 255, 255];

/// Handle 1: 2x2 red, green / blue, white. Handle 2: 4x2, a red to blue ramp.
pub struct TestImages {
    two: Vec<u8>,
    ramp: Vec<u8>,
}

impl Default for TestImages {
    fn default() -> Self {
        let two = [RED, GREEN, BLUE, WHITE].concat();
        let ramp = (0..8u8)
            .flat_map(|i| {
                let t = (i % 4) * 85;
                [255 - t, 0, t, 255]
            })
            .collect();
        Self { two, ramp }
    }
}

impl ImageSource for TestImages {
    fn image(&self, handle: ImageHandle) -> Option<ImageView<'_>> {
        match handle.0 {
            1 => Some(ImageView {
                width: 2,
                height: 2,
                rgba: &self.two,
            }),
            2 => Some(ImageView {
                width: 4,
                height: 2,
                rgba: &self.ramp,
            }),
            _ => None,
        }
    }
}
