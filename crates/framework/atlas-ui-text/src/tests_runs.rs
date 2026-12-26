//! The run texts: kept while a surface draws them, dropped when none does, never mixed up.

use atlas_text::test_font::TestFontSpec;
use atlas_text::{source_hash, FontSystem, TextStyle};
use atlas_ui::paint::GlyphSource;

use crate::{NodeText, TextBridge, RUN_TEXTS};

fn bridge() -> TextBridge {
    let mut fonts = FontSystem::new();
    fonts
        .add_font_bytes(TestFontSpec::default().build(), "CC0-1.0")
        .unwrap();
    TextBridge::new(fonts, TextStyle::new(&["Atlas Test"], 10.0))
}

const PLAIN: NodeText = NodeText {
    size: 12,
    line_height: 0,
    weight: 400,
    mono: false,
    letter_spacing_milli: 0,
};

/// A clock that shows another text each frame for an hour keeps the texts on the screen.
#[test]
fn a_text_no_surface_draws_is_dropped() {
    let b = bridge();
    let (screen, other) = (b.surface_runs(), b.surface_runs());
    let title = b.run_node("title", PLAIN);
    let panel = b.run_node("panel", PLAIN);
    b.keep_runs(&other, [panel]);
    let mut most = 0;
    for frame in 0..20 * RUN_TEXTS {
        let clock = b.run_node(&format!("t {frame}"), PLAIN);
        b.keep_runs(&screen, [title, clock]);
        most = most.max(b.run_count());
    }
    assert!(most <= 3 * RUN_TEXTS, "{most} texts are kept");
    let mut painter = b.clone();
    assert!(painter.bitmap(title, 1.0).is_some(), "drawn all the time");
    assert!(
        painter.bitmap(panel, 1.0).is_some(),
        "drawn by a surface that had no new frame"
    );
    assert!(painter.bitmap(b.run_node("t 0", PLAIN), 1.0).is_some());
    // What a surface drew goes with the surface.
    drop(other);
    for frame in 0..8 * RUN_TEXTS {
        let clock = b.run_node(&format!("u {frame}"), PLAIN);
        b.keep_runs(&screen, [title, clock]);
    }
    assert!(b.clone().bitmap(panel, 1.0).is_none());
    assert!(b.clone().bitmap(title, 1.0).is_some());
}

/// A run asked for since the last sweep stays until its surface can say that it draws it, the
/// second time it is asked for too.
#[test]
fn a_run_just_asked_for_is_kept() {
    let b = bridge();
    let screen = b.surface_runs();
    let again = b.run_node("again", PLAIN);
    let fill = |name: &str| {
        for i in 0..=RUN_TEXTS {
            b.run_node(&format!("{name} {i}"), PLAIN);
        }
    };
    fill("a");
    b.keep_runs(&screen, []);
    assert!(b.run_count() > RUN_TEXTS, "all asked for since the last");
    let soon = b.run_node("soon", PLAIN);
    b.run_node("again", PLAIN);
    b.keep_runs(&screen, []);
    assert_eq!(b.run_count(), 2, "what nobody asked for is gone");
    let mut painter = b.clone();
    assert!(painter.bitmap(soon, 1.0).is_some());
    assert!(painter.bitmap(again, 1.0).is_some());
}

/// Surfaces that come and go leave nothing behind.
#[test]
fn a_closed_surface_is_forgotten() {
    let b = bridge();
    let kept = b.surface_runs();
    for _ in 0..100 {
        drop(b.surface_runs());
    }
    assert!(b.lock().runs.surfaces() <= 2);
    drop(kept);
}

/// A surface that draws more texts than the bound keeps them all.
#[test]
fn every_drawn_text_is_kept_however_many() {
    let b = bridge();
    let screen = b.surface_runs();
    let drawn: Vec<_> = (0..3 * RUN_TEXTS)
        .map(|i| b.run_node(&i.to_string(), PLAIN))
        .collect();
    for frame in 0..4 * RUN_TEXTS {
        b.run_node(&format!("gone {frame}"), PLAIN);
        if frame % 512 == 0 {
            b.keep_runs(&screen, drawn.iter().copied());
        }
    }
    let mut painter = b.clone();
    for run in drawn.iter().step_by(97) {
        assert!(painter.bitmap(*run, 1.0).is_some());
    }
}

/// The id of a run says its text and its whole style: another text, size, weight, spacing,
/// line height or family is another run, and the same ones are the same run on any path.
#[test]
fn a_run_id_names_its_text_and_style() {
    let b = bridge();
    b.set_mono_families(&["Atlas Mono"]);
    let styles = [
        PLAIN,
        NodeText { size: 13, ..PLAIN },
        NodeText {
            weight: 700,
            ..PLAIN
        },
        NodeText {
            mono: true,
            ..PLAIN
        },
        NodeText {
            line_height: 20,
            ..PLAIN
        },
        NodeText {
            letter_spacing_milli: 50,
            ..PLAIN
        },
    ];
    let mut seen = Vec::new();
    for text in ["a", "b", "ab", ""] {
        for t in styles {
            let run = b.run_node(text, t);
            let style = b.node_style(t);
            assert_eq!(run, b.run_styled(text, &style));
            let full = source_hash(format!("{text}\0{style:?}").as_bytes());
            assert_eq!(run.0, full, "{text:?} {t:?}");
            assert!(!seen.contains(&run), "{text:?} {t:?}");
            seen.push(run);
            assert_eq!(b.run_node(text, t), run, "the second time");
        }
    }
    // More styles than the bridge interns: the ids still say the style.
    for i in 0..=255u8 {
        let t = NodeText {
            size: 50 + i % 20,
            line_height: 50 + i / 20,
            ..PLAIN
        };
        let full = source_hash(format!("a\0{:?}", b.node_style(t)).as_bytes());
        assert_eq!(b.run_node("a", t).0, full, "style {i}");
    }
    // Another monospace family is another style of the same node values.
    let mono = NodeText {
        mono: true,
        ..PLAIN
    };
    let before = b.run_node("a", mono);
    b.set_mono_families(&["Other Mono"]);
    assert_ne!(b.run_node("a", mono), before);
    assert_eq!(b.run_node("a", PLAIN), seen[0]);
}

/// A trim keeps the texts on the screen and nothing else, and what comes after looks the same.
#[test]
fn a_trim_keeps_what_is_drawn_and_changes_no_picture() {
    let b = bridge();
    let screen = b.surface_runs();
    let title = b.run_node("title", PLAIN);
    let gone = b.run_node("gone", PLAIN);
    b.keep_runs(&screen, [title]);
    let mut painter = b.clone();
    let picture = |b: &mut TextBridge, run| {
        b.bitmap(run, 1.0)
            .map(|p| (p.width, p.height, p.alpha.to_vec()))
    };
    let before = picture(&mut painter, title);
    assert!(before.is_some() && picture(&mut painter, gone).is_some());
    painter.trim();
    let ((measures, _), (runs, bytes, _)) = painter.text_cache_counters();
    assert_eq!((measures, runs, bytes, painter.run_count()), (0, 0, 0, 1));
    assert_eq!(picture(&mut painter, title), before);
    assert_eq!(picture(&mut painter, gone), None, "nobody draws it");
}
