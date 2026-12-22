//! The fonts installed on the machine (feature `system-fonts`). These read the machine, so they
//! are ignored by default (a CI machine may have no fonts); run them by hand with
//! `cargo test -p atlas-text --features system-fonts -- --ignored`.

use crate::{FontQuery, FontSystem, ParleyEngine, TextLayoutEngine, TextStyle};

/// UI families of the three desktop systems; a machine with fonts has one of them or a
/// sans-serif default.
const FAMILIES: [&str; 5] = ["Segoe UI", "Arial", "Helvetica", "DejaVu Sans", "Noto Sans"]; // fixed: common UI faces

#[test]
#[ignore = "reads the fonts installed on the machine; run by hand with --features system-fonts -- --ignored"]
fn a_label_in_a_system_family_is_not_zero_wide_and_draws_from_a_system_face() {
    let mut fs = FontSystem::new();
    fs.load_system_fonts();
    let mut engine = ParleyEngine::new();
    let layout = engine
        .layout(&mut fs, "Hello", &TextStyle::new(&FAMILIES, 14.0), None)
        .unwrap();
    assert!(layout.width() > 10.0, "width {}", layout.width());
    assert!(layout.height() > 10.0, "height {}", layout.height());
    for run in layout.runs() {
        let face = fs
            .face(run.font)
            .expect("every run names a face of the system");
        assert!(face.metrics().glyph_count > 0);
    }
    assert!(fs.match_face(&FontQuery::new(&FAMILIES)).is_some());
}

#[test]
#[ignore = "reads the fonts installed on the machine; run by hand with --features system-fonts -- --ignored"]
fn an_unknown_family_falls_back_to_the_system_sans_serif() {
    let mut fs = FontSystem::new();
    fs.load_system_fonts();
    let layout = ParleyEngine::new()
        .layout(
            &mut fs,
            "Hello",
            &TextStyle::new(&["No Such Family 7f3a"], 14.0),
            None,
        )
        .unwrap();
    assert!(layout.width() > 10.0, "width {}", layout.width());
}

#[test]
#[ignore = "reads the fonts installed on the machine; run by hand with --features system-fonts -- --ignored"]
fn a_script_the_first_face_lacks_is_drawn_from_a_fallback_face() {
    let mut fs = FontSystem::new();
    fs.load_system_fonts();
    // lang-ignore: Greek and CJK sample text for the fallback
    let text = "Hi \u{03b1}\u{03b2}\u{03b3} \u{6f22}\u{5b57}";
    let layout = ParleyEngine::new()
        .layout(&mut fs, text, &TextStyle::new(&FAMILIES, 14.0), None)
        .unwrap();
    assert!(layout.width() > 20.0);
    // No UI face of the list covers Han: the Han run comes from another (adopted) face.
    let faces: std::collections::BTreeSet<u32> = layout.runs().iter().map(|r| r.font.0).collect();
    assert!(faces.len() >= 2, "one face for every script: {faces:?}");
    for run in layout.runs() {
        let face = fs
            .face(run.font)
            .expect("a fallback face is adopted, not face 0");
        for g in layout.run_glyphs(run) {
            assert!(
                g.id < u32::from(face.metrics().glyph_count),
                "glyph {} of {}",
                g.id,
                face.info().family
            );
        }
    }
}

#[test]
#[ignore = "reads the fonts installed on the machine; run by hand with --features system-fonts -- --ignored"]
fn two_faces_of_one_collection_file_are_two_faces() {
    let mut fs = FontSystem::new();
    fs.load_system_fonts();
    let ids: Vec<_> = fs.context.collection.family_ids().collect();
    let font = ids
        .into_iter()
        .filter_map(|id| fs.context.collection.family(id))
        .find_map(|f| f.fonts().iter().find(|i| i.index() > 0).cloned())
        .expect("the machine has a font collection file (.ttc)");
    let blob = font.load(Some(&mut fs.context.source_cache)).unwrap();
    let first = fs.adopt(&blob, 0).unwrap();
    let other = fs.adopt(&blob, font.index()).unwrap();
    assert_ne!(first, other);
    assert_eq!(fs.adopt(&blob, font.index()), Some(other));
}
