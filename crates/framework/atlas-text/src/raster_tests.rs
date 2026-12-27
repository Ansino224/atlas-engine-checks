//! The coverage rasteriser and the glyph cache. At 10 px the test font maps one pixel to 100
//! units: the glyph `A` is the square from (1, 0) to (5, 7) pixels, `w` the right triangle with
//! corners (1, 0), (8, 0) and (1, 7) (a 45 degree edge through pixel corners), `o` a rounded
//! shape of area 23.333 square pixels.

#![expect(
    clippy::float_cmp,
    reason = "the layout of the test font is exact in binary floating point: the expected numbers are exact"
)]

use crate::test_font::TestFontSpec;
use crate::test_support::{system, Rng};
use crate::{FontId, GlyphCache, GlyphKey, GlyphRasteriser, OutlineRasteriser};

fn raster(c: char, size: f32, bucket: u8) -> crate::GlyphBitmap {
    let fs = system();
    let face = fs.face(FontId(0)).unwrap();
    OutlineRasteriser
        .raster(face, face.glyph_for_char(c).unwrap(), size, bucket)
        .unwrap()
}

fn rows(b: &crate::GlyphBitmap) -> Vec<Vec<u8>> {
    b.alpha
        .chunks(b.width as usize)
        .map(<[u8]>::to_vec)
        .collect()
}

#[test]
fn a_square_aligned_to_pixels_is_full() {
    let b = raster('A', 10.0, 0);
    assert_eq!((b.left, b.top, b.width, b.height), (1, -7, 4, 7));
    assert!(b.alpha.iter().all(|a| *a == 255));
}

#[test]
fn a_diagonal_through_pixel_corners_is_half() {
    let b = raster('w', 10.0, 0);
    assert_eq!((b.left, b.top, b.width, b.height), (1, -7, 7, 7));
    for (j, row) in rows(&b).iter().enumerate() {
        let expect: Vec<u8> = (0..7)
            .map(|c| match c.cmp(&j) {
                std::cmp::Ordering::Less => 255,
                std::cmp::Ordering::Equal => 128,
                std::cmp::Ordering::Greater => 0,
            })
            .collect();
        assert_eq!(*row, expect, "row {j}");
    }
}

#[test]
fn sub_pixel_buckets_shift_by_quarters() {
    let col = |b: u8| rows(&raster('A', 10.0, b))[0].clone();
    assert_eq!(col(0), [255, 255, 255, 255]);
    assert_eq!(col(1), [191, 255, 255, 255, 64]);
    assert_eq!(col(2), [128, 255, 255, 255, 128]);
    assert_eq!(col(3), [64, 255, 255, 255, 191]);
    assert_eq!(raster('A', 10.0, 2).left, 1);
    assert_eq!(
        raster('A', 10.0, 9).alpha,
        raster('A', 10.0, 3).alpha,
        "buckets above 3 clamp"
    );
}

#[test]
fn curves_have_the_analytic_area() {
    let b = raster('o', 10.0, 0);
    let area: f32 = b.alpha.iter().map(|a| f32::from(*a) / 255.0).sum();
    assert!((area - 23.333).abs() < 0.15, "area {area}");
    // Symmetric about the vertical axis of the shape at bucket 0 (centre at 3 px): a mirror
    // image within one coverage step, not a different shape.
    for row in rows(&b) {
        let n = row.len();
        for i in 0..n / 2 {
            assert!(row[i].abs_diff(row[n - 1 - i]) <= 3, "{row:?}");
        }
    }
}

#[test]
fn area_scales_with_the_square_of_the_size() {
    let mut rng = Rng(5);
    for _ in 0..60 {
        let size = 4.0 + (rng.below(2000) as f32) / 20.0;
        let b = raster('A', size, rng.below(4) as u8);
        let area: f32 = b.alpha.iter().map(|a| f32::from(*a) / 255.0).sum();
        let exact = 280_000.0 * (size / 1000.0).powi(2);
        assert!(
            (area - exact).abs() <= 0.01 * exact + 0.5,
            "size {size}: {area} against {exact}"
        );
        assert_eq!(b.alpha.len(), (b.width * b.height) as usize);
    }
}

#[test]
fn no_outline_and_bad_sizes_give_nothing() {
    let fs = system();
    let face = fs.face(FontId(0)).unwrap();
    let space = face.glyph_for_char(' ').unwrap();
    assert!(OutlineRasteriser.raster(face, space, 10.0, 0).is_none());
    assert!(OutlineRasteriser.raster(face, 9999, 10.0, 0).is_none());
    for s in [0.0, -3.0, f32::NAN, f32::INFINITY] {
        assert!(OutlineRasteriser.raster(face, 5, s, 0).is_none());
    }
    // A huge size is bounded by the bitmap it asks for only in the caller; a tiny one works.
    assert!(OutlineRasteriser
        .raster(face, face.glyph_for_char('A').unwrap(), 0.01, 0)
        .is_some());
}

#[test]
fn rasterising_is_repeatable() {
    let a = raster('o', 13.37, 1);
    assert_eq!(a, raster('o', 13.37, 1));
    let spec = TestFontSpec::default();
    assert_eq!(spec.build(), spec.build());
}

#[test]
fn the_cache_hits_evicts_and_stays_bounded() {
    let fs = system();
    let face = fs.face(FontId(0)).unwrap();
    let glyph = |c: char| face.glyph_for_char(c).unwrap();
    let mut cache = GlyphCache::new(60);
    let key = |c: char, size: f32, x: f32| GlyphKey::new(FontId(0), glyph(c), size, x);
    assert_eq!(key('A', 10.0, 3.0).bucket, 0);
    assert_eq!(key('A', 10.0, 3.3).bucket, 1);
    assert_eq!(key('A', 10.0, 3.99).bucket, 3);
    assert_eq!(
        key('A', 10.0, -0.25).bucket,
        3,
        "the fraction of a negative position"
    );
    assert_eq!(key('A', 10.0, 0.0).size_px(), 10.0);

    let first = cache
        .get(&OutlineRasteriser, face, key('A', 10.0, 0.0))
        .unwrap();
    assert_eq!((cache.misses, cache.hits), (1, 0));
    let again = cache
        .get(&OutlineRasteriser, face, key('A', 10.0, 0.0))
        .unwrap();
    assert_eq!((cache.misses, cache.hits), (1, 1));
    assert_eq!(first, again);
    assert!(
        cache
            .get(&OutlineRasteriser, face, key(' ', 10.0, 0.0))
            .is_none(),
        "a space has no bitmap"
    );
    for size in [10.0, 11.0, 12.0, 13.0, 14.0, 15.0] {
        cache
            .get(&OutlineRasteriser, face, key('w', size, 0.0))
            .unwrap();
        assert!(
            cache.bytes() <= 60 || cache.len() == 1,
            "{} bytes",
            cache.bytes()
        );
    }
    assert!(cache.evictions > 0);
    assert!(!cache.is_empty());
    // The most recently used entry survives.
    let hits = cache.hits;
    cache
        .get(&OutlineRasteriser, face, key('w', 15.0, 0.0))
        .unwrap();
    assert_eq!(cache.hits, hits + 1);
}
