//! The cost of shaping and laying out text, and of rasterising glyphs. No gate: these are the
//! first measurements. One item is one character (layout) or one glyph (rasteriser).

#![expect(
    clippy::unwrap_used,
    reason = "a benchmark that cannot build its input has nothing to measure"
)]

use atlas_text::test_font::TestFontSpec;
use atlas_text::{
    FontId, FontSystem, GlyphRasteriser, OutlineRasteriser, ParleyEngine, TextLayoutEngine,
    TextStyle,
};
use divan::counter::ItemsCount;

fn main() {
    divan::main();
}

fn system() -> FontSystem {
    let mut fs = FontSystem::new();
    fs.add_font_bytes(TestFontSpec::default().build(), "CC0-1.0")
        .unwrap();
    fs
}

fn paragraph(chars: usize) -> String {
    let words = [
        "alpha", "beta", "gamma", "delta", "epsilon", "wiwi", "mimi", "oolo",
    ];
    let mut s = String::new();
    let mut i = 0;
    while s.len() < chars {
        s.push_str(words[i % words.len()]);
        s.push(' ');
        i += 1;
    }
    s.truncate(chars);
    s
}

#[divan::bench]
fn shape_and_wrap_a_paragraph_of_10000_characters(b: divan::Bencher<'_, '_>) {
    let text = paragraph(10_000);
    let mut fs = system();
    let mut e = ParleyEngine::new();
    let style = TextStyle::new(&["Atlas Test"], 14.0);
    b.counter(ItemsCount::new(text.len()))
        .bench_local(|| e.layout(&mut fs, &text, &style, Some(600.0)).unwrap());
}

#[divan::bench]
fn rewrap_a_paragraph_without_reshaping(b: divan::Bencher<'_, '_>) {
    let text = paragraph(10_000);
    let mut fs = system();
    let style = TextStyle::new(&["Atlas Test"], 14.0);
    let mut layout = ParleyEngine::new()
        .layout(&mut fs, &text, &style, Some(600.0))
        .unwrap();
    let mut w = 400.0;
    b.counter(ItemsCount::new(text.len())).bench_local(|| {
        w = if w > 700.0 { 400.0 } else { w + 37.0 };
        layout.relayout(Some(w));
    });
}

#[divan::bench]
fn lay_out_a_block_of_200_lines(b: divan::Bencher<'_, '_>) {
    let line = paragraph(60);
    let text = vec![line; 200].join("\n");
    let mut fs = system();
    let mut e = ParleyEngine::new();
    let style = TextStyle::new(&["Atlas Test"], 14.0);
    b.counter(ItemsCount::new(text.len()))
        .bench_local(|| e.layout(&mut fs, &text, &style, Some(2000.0)).unwrap());
}

#[divan::bench]
fn hit_test_in_a_paragraph(b: divan::Bencher<'_, '_>) {
    let text = paragraph(10_000);
    let mut fs = system();
    let style = TextStyle::new(&["Atlas Test"], 14.0);
    let layout = ParleyEngine::new()
        .layout(&mut fs, &text, &style, Some(600.0))
        .unwrap();
    b.bench_local(|| layout.hit_test(300.0, 400.0));
}

#[divan::bench(args = [12.0, 24.0, 64.0])]
fn rasterise_a_curved_glyph(b: divan::Bencher<'_, '_>, size: f32) {
    let fs = system();
    let face = fs.face(FontId(0)).unwrap();
    let glyph = face.glyph_for_char('o').unwrap();
    b.counter(ItemsCount::new(1_usize))
        .bench_local(|| OutlineRasteriser.raster(face, glyph, size, 1));
}

#[divan::bench(sample_count = 5)]
fn type_1000_characters_into_a_field(b: divan::Bencher<'_, '_>) {
    let mut fs = system();
    let mut e = ParleyEngine::new();
    let style = TextStyle::new(&["Atlas Test"], 14.0);
    let text = paragraph(1000);
    b.counter(ItemsCount::new(text.len())).bench_local(|| {
        let mut seg = atlas_text::LayoutSegmenter {
            fonts: &mut fs,
            engine: &mut e,
            style: &style,
        };
        let mut edit = atlas_text::TextEdit::new("", &mut seg);
        for (t, c) in text.chars().enumerate() {
            let op = atlas_text::EditOp::Insert(c.to_string());
            edit.apply(&op, &mut seg, t as u64 * 10);
        }
        edit
    });
}

#[divan::bench]
fn move_the_caret_once_in_a_line_of_10000_characters(b: divan::Bencher<'_, '_>) {
    let mut fs = system();
    let mut e = ParleyEngine::new();
    let style = TextStyle::new(&["Atlas Test"], 14.0);
    let text = paragraph(10_000);
    let mut seg = atlas_text::LayoutSegmenter {
        fonts: &mut fs,
        engine: &mut e,
        style: &style,
    };
    let mut edit = atlas_text::TextEdit::new(&text, &mut seg);
    let mut right = false;
    b.bench_local(|| {
        right = !right;
        let motion = if right {
            atlas_text::Motion::Right
        } else {
            atlas_text::Motion::Left
        };
        let op = atlas_text::EditOp::Move {
            motion,
            extend: false,
        };
        edit.apply(&op, &mut seg, 0)
    });
}
