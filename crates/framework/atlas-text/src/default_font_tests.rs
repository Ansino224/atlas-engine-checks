//! The bundled default font (Noto Sans Regular, cut to Latin and Latin-1): it loads, draws real
//! letter shapes, covers English and Spanish, stays within its size budget and is the one entry
//! of the bundled manifest.

#![expect(
    clippy::unwrap_used,
    reason = "the helpers of a test unwrap what the bundled font must give"
)]

use crate::{
    default_font, FontId, FontManifest, FontSystem, GlyphRasteriser, OutlineRasteriser,
    DEFAULT_FONT_FAMILY, DEFAULT_FONT_LICENCE, DEFAULT_FONT_LICENCE_TEXT,
};

fn system() -> FontSystem {
    let mut fs = FontSystem::new();
    fs.add_font_bytes(default_font(), DEFAULT_FONT_LICENCE)
        .unwrap();
    fs
}

fn bitmap(fs: &FontSystem, c: char) -> crate::GlyphBitmap {
    let face = fs.face(FontId(0)).unwrap();
    let glyph = face.glyph_for_char(c).unwrap();
    OutlineRasteriser.raster(face, glyph, 48.0, 0).unwrap()
}

#[test]
fn default_font_draws_glyphs_not_boxes() {
    let fs = system();
    assert_eq!(
        fs.face(FontId(0)).unwrap().info().family,
        DEFAULT_FONT_FAMILY
    );
    // Every lowercase letter has its own shape: no two of them share a bitmap.
    let shapes: Vec<_> = ('a'..='z').map(|c| bitmap(&fs, c)).collect();
    for (i, a) in shapes.iter().enumerate() {
        for b in &shapes[i + 1..] {
            assert!(
                (a.width, a.height, &a.alpha) != (b.width, b.height, &b.alpha),
                "two letters draw the same picture"
            );
        }
    }
    // An `O` is a ring: its centre is empty and its left edge is drawn.
    let o = bitmap(&fs, 'O');
    let (w, h) = (o.width as usize, o.height as usize);
    assert!(w > 10 && h > 10, "an O at 48 px is a real glyph");
    assert_eq!(o.alpha[h / 2 * w + w / 2], 0, "the centre of an O is empty");
    assert!(o.alpha[h / 2 * w..h / 2 * w + w / 4].contains(&255));
    // An `l` is far narrower than an `m` (a box font gives them one width).
    assert!(bitmap(&fs, 'l').width * 3 < bitmap(&fs, 'm').width);
}

#[test]
fn default_font_covers_english_and_spanish() {
    let fs = system();
    let face = fs.face(FontId(0)).unwrap();
    // The letters and marks of Spanish; the Studio's `es` strings
    // (crates/tools/atlas-studio/locales/es.l10n.atl, read 2026-11-30) use U+00BF, U+00E1,
    // U+00ED, U+00F1, U+00F3 and U+00FA, all among them.
    let spanish = "ÁÉÍÓÚÜÑáéíóúüñ¿¡«»"; // lang-ignore
    let missing: Vec<char> = ('A'..='Z')
        .chain('a'..='z')
        .chain('0'..='9')
        .chain(" .,;:!?'\"()[]{}-+*/=<>@#%&_|~^$\\`".chars())
        .chain(spanish.chars())
        .chain('\u{a0}'..='\u{ff}')
        .filter(|c| face.glyph_for_char(*c).is_none() && *c != '\u{ad}')
        .collect();
    assert!(missing.is_empty(), "no glyph for {missing:?}");
    // The cut keeps the combining marks, so a decomposed `n` + tilde draws too.
    assert!(face.glyph_for_char('\u{303}').is_some());
}

#[test]
fn default_font_fits_its_budget_and_names_its_licence() {
    // fixed by the design (ui-and-hud section 12, GUI1-1): 400 KB.
    assert!(default_font().len() <= 400 * 1024);
    assert_eq!(DEFAULT_FONT_LICENCE, "OFL-1.1");
    assert!(DEFAULT_FONT_LICENCE_TEXT.contains("SIL Open Font License, Version 1.1"));
    assert!(DEFAULT_FONT_LICENCE_TEXT.contains("The Noto Project Authors"));
}

#[test]
fn bundled_manifest_names_the_default_font() {
    let fs = system();
    let bundled = FontManifest::bundled();
    assert_eq!(bundled, fs.manifest());
    assert_eq!(bundled.entries.len(), 1);
    assert_eq!(bundled.entries[0].licence, DEFAULT_FONT_LICENCE);
    fs.check_manifest(&bundled).unwrap();
    // Read back from its text, the manifest is the same.
    assert_eq!(
        FontManifest::from_text(&bundled.to_text()).unwrap(),
        bundled
    );
}
