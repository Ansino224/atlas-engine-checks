//! Status rings: one shape and one colour per status, legible on every row surface.

use crate::color::contrast_ratio;
use crate::status::{Status, StatusGlyph};
use crate::theme::{ColorRole, Theme, ThemeKind};

#[test]
fn names_are_unique_and_read_back() {
    let mut names: Vec<&str> = Status::ALL.iter().map(|s| s.name()).collect();
    for s in Status::ALL {
        assert_eq!(Status::from_name(s.name()), Some(s));
    }
    assert_eq!(
        names,
        ["idle", "queued", "running", "done", "warning", "failed"]
    );
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), Status::ALL.len());
    assert_eq!(Status::from_name("review"), None);
}

#[test]
fn colour_is_never_the_only_signal() {
    // Every status has its own glyph, so a colour-blind reader can tell them apart.
    let mut glyphs: Vec<StatusGlyph> = Status::ALL.iter().map(|s| s.glyph()).collect();
    let before = glyphs.len();
    glyphs.dedup();
    assert_eq!(glyphs.len(), before);
    for (i, a) in Status::ALL.iter().enumerate() {
        for b in &Status::ALL[i + 1..] {
            assert_ne!(a.glyph(), b.glyph(), "{a:?} and {b:?}");
        }
    }
}

#[test]
fn only_meaningful_statuses_use_colour() {
    // Idle and queued are neutral; running is the accent; the rest are the three semantics.
    assert_eq!(Status::Idle.color_role(), ColorRole::TextTertiary);
    assert_eq!(Status::Queued.color_role(), ColorRole::TextMuted);
    assert_eq!(Status::Running.color_role(), ColorRole::Accent);
    assert_eq!(Status::Done.color_role(), ColorRole::Success);
    assert_eq!(Status::Warning.color_role(), ColorRole::Warning);
    assert_eq!(Status::Failed.color_role(), ColorRole::Danger);
    let theme = Theme::dark();
    assert_eq!(Status::Done.color(&theme), theme.color(ColorRole::Success));
}

#[test]
fn glyph_shapes_match_the_documented_set() {
    assert_eq!(Status::Idle.glyph(), StatusGlyph::DashedRing);
    assert_eq!(Status::Queued.glyph(), StatusGlyph::Ring);
    assert_eq!(Status::Running.glyph(), StatusGlyph::HalfRing);
    assert_eq!(Status::Done.glyph(), StatusGlyph::CheckRing);
    assert_eq!(Status::Warning.glyph(), StatusGlyph::BangRing);
    assert_eq!(Status::Failed.glyph(), StatusGlyph::CrossRing);
    for g in [
        StatusGlyph::DashedRing,
        StatusGlyph::Ring,
        StatusGlyph::HalfRing,
        StatusGlyph::CheckRing,
        StatusGlyph::BangRing,
        StatusGlyph::CrossRing,
    ] {
        assert!(g.svg().starts_with("<circle") || g.svg().starts_with("<path"));
        assert!(
            !g.svg().contains("fill=\"#"),
            "colour comes from currentColor"
        );
    }
}

#[test]
fn every_status_is_legible_on_every_row_surface_in_every_theme() {
    for kind in ThemeKind::ALL {
        let theme = Theme::builtin(kind);
        let min = kind.minimums().ui;
        for status in Status::ALL {
            let fg = status.color(&theme);
            for bg in [
                ColorRole::BgPanel,
                ColorRole::BgBand,
                ColorRole::BgRaised,
                ColorRole::BgOverlay,
                ColorRole::BgHover,
                ColorRole::BgSelected,
            ] {
                let ratio = contrast_ratio(fg, theme.color(bg));
                assert!(
                    ratio >= min,
                    "{kind:?} {status:?} on {bg:?}: {ratio:.2} < {min}"
                );
            }
        }
    }
}
