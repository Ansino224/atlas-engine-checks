//! T1: manifest, faces, the font system and its matching order.

use crate::errors::{
    FONT_LICENCE_MISSING, FONT_MANIFEST_DAMAGED, FONT_PARSE_FAILED, FONT_TOO_LARGE,
};
use crate::system::MAX_FONT_BYTES;
use crate::test_font::TestFontSpec;
use crate::test_support::{system, Rng};
use crate::{source_hash, FontManifest, FontQuery, FontSystem, ManifestEntry};

fn add(
    fs: &mut FontSystem,
    family: &str,
    weight: u16,
    italic: bool,
    width_class: u16,
) -> crate::FontId {
    let spec = TestFontSpec {
        family: family.to_owned(),
        weight,
        italic,
        width_class,
        ..TestFontSpec::default()
    };
    fs.add_font_bytes(spec.build(), "CC0-1.0").unwrap()[0]
}

#[test]
fn face_queries() {
    let fs = system();
    let face = fs.face(fs.ids().next().unwrap()).unwrap();
    let m = face.metrics();
    assert_eq!(
        (m.units_per_em, m.ascent, m.descent, m.line_gap),
        (1000, 800.0, -200.0, 100.0)
    );
    assert_eq!(face.info().family, "Atlas Test");
    assert_eq!(
        (face.info().weight, face.info().stretch, face.info().italic),
        (400, 100, false)
    );
    let a = face.glyph_for_char('A').unwrap();
    let i = face.glyph_for_char('i').unwrap();
    assert_ne!(a, i);
    assert_eq!(face.advance(a), Some(600.0));
    assert_eq!(face.advance(i), Some(300.0));
    assert_eq!(face.advance(face.glyph_for_char('m').unwrap()), Some(900.0));
    assert_eq!(face.glyph_for_char('\u{1F600}'), None);
    assert_eq!(
        face.glyph_for_char('\u{4e00}')
            .and_then(|g| face.advance(g)),
        Some(1000.0)
    );
}

#[test]
fn manifest_round_trips_and_rejects_damage() {
    let mut fs = FontSystem::new();
    add(&mut fs, "Atlas Test", 400, false, 5);
    add(&mut fs, "Other Family", 700, true, 3);
    let m = fs.manifest();
    assert_eq!(m.entries.len(), 2);
    assert_eq!(m.entries[1].family, "Other Family");
    assert_eq!((m.entries[1].weight, m.entries[1].italic), (700, true));
    assert_eq!(m.entries[1].stretch, 75);
    assert_eq!(m.entries[0].licence, "CC0-1.0");
    let text = m.to_text();
    assert!(text.starts_with("atlas-fonts 1\nfont "));
    assert_eq!(FontManifest::from_text(&text).unwrap(), m);
    assert_eq!(
        FontManifest::from_text(&m.to_text()).unwrap().to_text(),
        text
    );
    fs.check_manifest(&m).unwrap();

    let hash = format!("{:016x}", m.entries[0].source_hash);
    let bad = [
        String::new(),
        "atlas-fonts 9\n".to_owned(),
        "atlas-fonts one\n".to_owned(),
        "atlas-fonts 1\nfont zz 400 100 normal MIT Name\n".to_owned(),
        format!("atlas-fonts 1\nfont {hash} 0 100 normal MIT Name\n"),
        format!("atlas-fonts 1\nfont {hash} 400 100 slanted MIT Name\n"),
        format!("atlas-fonts 1\nfont {hash} 400 100 normal MIT\n"),
        format!("atlas-fonts 1\nsomething {hash}\n"),
    ];
    for t in &bad {
        let e = FontManifest::from_text(t).unwrap_err();
        assert_eq!(e.code(), FONT_MANIFEST_DAMAGED.code, "{t:?}");
    }
}

#[test]
fn manifest_needs_a_licence_and_the_bytes() {
    let mut fs = system();
    let mut m = fs.manifest();
    m.entries[0].licence = String::new();
    let e = FontManifest::from_text(&m.to_text())
        .unwrap()
        .check_licences()
        .unwrap_err();
    assert_eq!(e.code(), FONT_LICENCE_MISSING.code);
    let mut other = fs.manifest();
    other.entries[0].source_hash ^= 1;
    assert!(fs.check_manifest(&other).is_err());
    // Only the default font is bundled, and only with its feature.
    assert_eq!(
        FontManifest::bundled().entries.len(),
        usize::from(cfg!(feature = "default-font"))
    );
    assert_eq!(source_hash(b""), 0xcbf2_9ce4_8422_2325);
    assert_ne!(source_hash(b"a"), source_hash(b"b"));
    fs.set_default_families(&["Atlas Test"]);
}

#[test]
fn damaged_fonts_are_errors_not_panics() {
    let mut fs = FontSystem::new();
    for junk in [&b""[..], b"not a font", &[0u8; 64][..]] {
        assert_eq!(
            fs.add_font_bytes(junk, "MIT").unwrap_err().code(),
            FONT_PARSE_FAILED.code
        );
    }
    let font = TestFontSpec::default().build();
    // Truncations and byte flips: every one is an error or a valid font, never a panic.
    let mut rng = Rng(7);
    for cut in (0..font.len()).step_by(37) {
        let _ = FontSystem::new().add_font_bytes(font[..cut].to_vec(), "MIT");
    }
    for _ in 0..200 {
        let mut f = font.clone();
        for _ in 0..4 {
            let at = rng.below(f.len());
            f[at] = rng.next() as u8;
        }
        let mut s = FontSystem::new();
        if let Ok(ids) = s.add_font_bytes(f, "MIT") {
            let face = s.face(ids[0]).unwrap();
            let _ = (
                face.glyph_for_char('A'),
                face.advance(5),
                face.outline(5, &mut Null),
            );
        }
    }
    let big = vec![0u8; MAX_FONT_BYTES + 1];
    assert_eq!(
        fs.add_font_bytes(big, "MIT").unwrap_err().code(),
        FONT_TOO_LARGE.code
    );
    assert!(fs.ids().next().is_none());
}

struct Null;
impl crate::PathSink for Null {
    fn move_to(&mut self, _: f32, _: f32) {}
    fn line_to(&mut self, _: f32, _: f32) {}
    fn quad_to(&mut self, _: f32, _: f32, _: f32, _: f32) {}
    fn curve_to(&mut self, _: f32, _: f32, _: f32, _: f32, _: f32, _: f32) {}
    fn close(&mut self) {}
}

#[test]
fn same_bytes_are_added_once_and_paths_are_read() {
    let mut fs = FontSystem::new();
    let bytes = TestFontSpec::default().build();
    let a = fs.add_font_bytes(bytes.clone(), "MIT").unwrap();
    let b = fs.add_font_bytes(bytes.clone(), "MIT").unwrap();
    assert_eq!(a, b);
    assert_eq!(fs.ids().count(), 1);

    let dir = std::env::temp_dir().join(format!("atlas-text-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("t.ttf");
    std::fs::write(&path, TestFontSpec::named("From Disk").build()).unwrap();
    let ids = fs.add_font_path(&path, "OFL-1.1").unwrap();
    assert_eq!(fs.face(ids[0]).unwrap().info().family, "From Disk");
    assert_eq!(fs.face(ids[0]).unwrap().info().licence, "OFL-1.1");
    assert!(fs.add_font_path(&dir.join("missing.ttf"), "MIT").is_err());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn system_fonts_are_not_visible_by_default() {
    let fs = FontSystem::new();
    assert!(fs.ids().next().is_none());
    assert!(fs
        .match_face(&FontQuery::new(&["Arial", "Segoe UI", "DejaVu Sans"]))
        .is_none());
    assert!(fs.manifest().entries.is_empty());
}

fn q(
    fs: &FontSystem,
    fams: &[&str],
    weight: u16,
    stretch: u16,
    italic: bool,
) -> Option<crate::FontId> {
    let mut q = FontQuery::new(fams);
    q.weight = weight;
    q.stretch = stretch;
    q.italic = italic;
    fs.match_face(&q)
}

#[test]
fn matching_order() {
    let mut fs = FontSystem::new();
    let regular = add(&mut fs, "Alpha", 400, false, 5);
    let bold = add(&mut fs, "Alpha", 700, false, 5);
    let italic = add(&mut fs, "Alpha", 400, true, 5);
    let light = add(&mut fs, "Alpha", 300, false, 5);
    let condensed = add(&mut fs, "Alpha", 400, false, 3);
    let beta = add(&mut fs, "Beta", 500, false, 5);
    // The family order wins over the style.
    assert_eq!(q(&fs, &["Beta", "Alpha"], 700, 100, false), Some(beta));
    assert_eq!(
        q(&fs, &["alpha"], 400, 100, false),
        Some(regular),
        "family names ignore case"
    );
    // Within a family: exact weight, then the CSS direction.
    assert_eq!(q(&fs, &["Alpha"], 700, 100, false), Some(bold));
    assert_eq!(
        q(&fs, &["Alpha"], 900, 100, false),
        Some(bold),
        "above 500: heavier first, then lighter"
    );
    assert_eq!(
        q(&fs, &["Alpha"], 200, 100, false),
        Some(light),
        "below 400: lighter first"
    );
    assert_eq!(q(&fs, &["Alpha"], 600, 100, false), Some(bold));
    assert_eq!(q(&fs, &["Alpha"], 400, 100, true), Some(italic));
    assert_eq!(
        q(&fs, &["Alpha"], 700, 100, true),
        Some(italic),
        "style is chosen before weight"
    );
    assert_eq!(q(&fs, &["Alpha"], 400, 75, false), Some(condensed));
    assert_eq!(
        q(&fs, &["Alpha"], 400, 60, false),
        Some(condensed),
        "stretch below 100 prefers narrower"
    );
    assert_eq!(
        q(&fs, &["Alpha"], 400, 150, false),
        Some(regular),
        "wider wanted: the widest there is"
    );
    // Unknown family: the default family (the first added), then the first face.
    assert_eq!(q(&fs, &["Nope"], 400, 100, false), Some(regular));
    fs.set_default_families(&["Beta"]);
    assert_eq!(q(&fs, &["Nope"], 400, 100, false), Some(beta));
    fs.set_default_families(&["Also Nope"]);
    assert_eq!(
        q(&fs, &["Nope"], 400, 100, false),
        Some(regular),
        "last: the first face added"
    );
    assert_eq!(q(&fs, &[], 400, 100, false), Some(regular));
}

#[test]
fn generation_changes_with_the_fonts() {
    let mut fs = FontSystem::new();
    let g0 = fs.generation();
    add(&mut fs, "Alpha", 400, false, 5);
    assert_ne!(fs.generation(), g0);
    let g1 = fs.generation();
    let bytes = TestFontSpec::named("Alpha").build();
    fs.add_font_bytes(bytes, "CC0-1.0").unwrap();
    assert_eq!(fs.generation(), g1, "the same bytes change nothing");
    let _ = ManifestEntry {
        family: String::new(),
        weight: 400,
        stretch: 100,
        italic: false,
        licence: String::new(),
        source_hash: 0,
    };
}
