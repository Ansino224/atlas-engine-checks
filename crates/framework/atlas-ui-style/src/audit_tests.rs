//! The contrast audit: the built-in themes pass, and a broken theme is caught precisely.

use crate::audit::{audit_theme, role_pairs, Need, Pair, Subject};
use crate::color::{contrast_ratio, Rgba};
use crate::component::{resolve, Component};
use crate::theme::{ColorRole, Theme, ThemeKind};
use crate::tokens::{Density, State};

fn describe(theme: &Theme) -> String {
    audit_theme(theme)
        .iter()
        .map(|v| format!("{:?}: {:.2} < {:.1}", v.subject, v.ratio, v.required))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn every_builtin_theme_meets_the_minimums_in_every_state() {
    for kind in ThemeKind::ALL {
        let theme = Theme::builtin(kind);
        let report = describe(&theme);
        assert!(report.is_empty(), "{kind:?} violates:\n{report}");
    }
}

#[test]
fn text_is_4_5_to_1_and_edges_3_to_1_without_the_audit_helping() {
    // An independent restatement of the promise for the pairs people read most.
    let t = Theme::dark();
    for bg in [
        ColorRole::BgApp,
        ColorRole::BgPanel,
        ColorRole::BgRaised,
        ColorRole::BgInput,
        ColorRole::BgOverlay,
    ] {
        assert!(contrast_ratio(t.color(ColorRole::Text), t.color(bg)) >= 4.5);
        assert!(contrast_ratio(t.color(ColorRole::TextMuted), t.color(bg)) >= 4.5);
        assert!(contrast_ratio(t.color(ColorRole::BorderControl), t.color(bg)) >= 3.0);
    }
    for comp in Component::ALL {
        for state in State::ALL {
            let v = resolve(comp, state, &t, Density::Comfortable);
            if state != State::Disabled && crate::component::checks(comp).text {
                assert!(contrast_ratio(v.fg, v.bg) >= 4.5, "{comp:?} {state:?}");
            }
        }
    }
    let high = Theme::high_contrast();
    assert!(
        contrast_ratio(
            high.color(ColorRole::TextMuted),
            high.color(ColorRole::BgRaised)
        ) >= 7.0
    );
}

#[test]
fn the_pair_list_is_stable_and_covers_every_text_role() {
    let pairs = role_pairs();
    assert_eq!(pairs.len(), 129);
    for fg in [
        ColorRole::Text,
        ColorRole::TextMuted,
        ColorRole::TextTertiary,
        ColorRole::TextDisabled,
        ColorRole::TextDanger,
        ColorRole::TextOnAccent,
        ColorRole::TextOnDanger,
        ColorRole::TextOnStatus,
    ] {
        assert!(pairs.iter().any(|p| p.fg == fg), "{fg:?} is never checked");
    }
    assert!(pairs.contains(&Pair {
        fg: ColorRole::Text,
        bg: ColorRole::BgSelected,
        need: Need::Text
    }));
    assert!(pairs.contains(&Pair {
        fg: ColorRole::BorderControl,
        bg: ColorRole::BgInput,
        need: Need::Ui
    }));
    assert!(pairs.contains(&Pair {
        fg: ColorRole::TextDisabled,
        bg: ColorRole::BgApp,
        need: Need::Disabled
    }));
    assert!(
        !pairs
            .iter()
            .any(|p| p.fg == ColorRole::Border && p.need != Need::Divider),
        "dividers only promise to be findable"
    );
    assert!(!pairs
        .iter()
        .any(|p| p.fg == ColorRole::Scrim || p.bg == ColorRole::Scrim));
}

#[test]
fn a_low_contrast_text_role_is_reported_with_the_pair() {
    let broken = Theme::dark().with(
        ColorRole::TextMuted,
        Theme::dark().color(ColorRole::BgPanel),
    );
    let found = audit_theme(&broken);
    assert!(found.iter().any(|v| v.subject
        == Subject::Pair(Pair {
            fg: ColorRole::TextMuted,
            bg: ColorRole::BgPanel,
            need: Need::Text
        })
        && (v.ratio - 1.0).abs() < 1e-9
        && (v.required - 4.5).abs() < 1e-9));
}

#[test]
fn a_flat_accent_breaks_the_filled_button_and_the_focus_ring_is_checked() {
    let panel = Theme::dark().color(ColorRole::BgPanel);
    let broken = Theme::dark().with(ColorRole::Accent, panel);
    let found = audit_theme(&broken);
    assert!(found
        .iter()
        .any(|v| v.subject == Subject::ComponentFill(Component::ButtonPrimary, State::Rest)));
    let ring = Theme::dark().with(ColorRole::FocusRing, panel);
    assert!(audit_theme(&ring)
        .iter()
        .any(|v| v.subject == Subject::ComponentFocus(Component::TextField)));
}

#[test]
fn an_invisible_field_edge_and_unreadable_labels_are_reported() {
    let input = Theme::dark().color(ColorRole::BgPanel);
    let broken = Theme::dark().with(ColorRole::BorderControl, input);
    assert!(audit_theme(&broken)
        .iter()
        .any(|v| v.subject == Subject::ComponentEdge(Component::TextField, State::Rest)));
    let black_text = Theme::dark().with(ColorRole::Text, Rgba::rgb(20, 20, 20));
    assert!(audit_theme(&black_text)
        .iter()
        .any(|v| v.subject == Subject::ComponentText(Component::TextField, State::Rest)));
}

#[test]
fn disabled_text_is_held_to_its_own_minimum() {
    let panel = Theme::dark().color(ColorRole::BgApp);
    let broken = Theme::dark().with(ColorRole::TextDisabled, panel);
    let found = audit_theme(&broken);
    assert!(found.iter().any(|v| v.subject
        == Subject::ComponentText(Component::TextField, State::Disabled)
        && (v.required - 3.0).abs() < 1e-9));
    // A disabled control needs no edge contrast: breaking the disabled border reports nothing new.
    let quiet = Theme::dark().with(ColorRole::Border, Theme::dark().color(ColorRole::BgPanel));
    assert!(!audit_theme(&quiet)
        .iter()
        .any(|v| matches!(v.subject, Subject::ComponentEdge(_, State::Disabled))));
}

#[test]
fn the_high_contrast_theme_is_held_to_7_to_1() {
    // Dark-theme muted text on raised surfaces is about 8:1 but a 5:1 pair must fail in HC.
    let weak = Theme::high_contrast().with(ColorRole::TextMuted, Rgba::rgb(150, 150, 150));
    let found = audit_theme(&weak);
    assert!(found.iter().any(|v| (v.required - 7.0).abs() < 1e-9));
    assert!(found.iter().all(|v| v.ratio < v.required));
}

#[test]
fn the_new_system_pairs_are_in_the_list() {
    let pairs = role_pairs();
    let has = |fg, bg, need| pairs.contains(&Pair { fg, bg, need });
    // Tertiary text on every surface a row can sit on, including the selected row.
    for bg in [
        ColorRole::BgApp,
        ColorRole::BgPanel,
        ColorRole::BgBand,
        ColorRole::BgRaised,
        ColorRole::BgInput,
        ColorRole::BgOverlay,
        ColorRole::BgHover,
        ColorRole::BgPressed,
        ColorRole::BgSelected,
    ] {
        assert!(has(ColorRole::TextTertiary, bg, Need::Text), "{bg:?}");
        assert!(has(ColorRole::Text, bg, Need::Text), "{bg:?}");
    }
    for bg in [
        ColorRole::BgSelected,
        ColorRole::BgHover,
        ColorRole::BgPressed,
    ] {
        assert!(has(ColorRole::TextMuted, bg, Need::Text), "{bg:?}");
    }
    // A keycap: its text and its fill.
    assert!(has(ColorRole::Text, ColorRole::BgKeycap, Need::Text));
    assert!(has(ColorRole::TextMuted, ColorRole::BgKeycap, Need::Text));
    for bg in [
        ColorRole::BgPanel,
        ColorRole::BgOverlay,
        ColorRole::BgRaised,
    ] {
        assert!(has(ColorRole::BgKeycap, bg, Need::Fill), "{bg:?}");
    }
    // The selected row is visible on the surfaces it appears on; a field's selection is the
    // same fill inside the field (L-studio-101).
    for bg in [
        ColorRole::BgApp,
        ColorRole::BgPanel,
        ColorRole::BgOverlay,
        ColorRole::BgInput,
    ] {
        assert!(has(ColorRole::BgSelected, bg, Need::Fill), "{bg:?}");
    }
    // Dividers and soft edges on every surface.
    for bg in [
        ColorRole::BgApp,
        ColorRole::BgPanel,
        ColorRole::BgBand,
        ColorRole::BgRaised,
        ColorRole::BgOverlay,
    ] {
        assert!(has(ColorRole::Border, bg, Need::Divider), "{bg:?}");
        assert!(has(ColorRole::BorderStrong, bg, Need::Soft), "{bg:?}");
    }
    // Status colours stay legible on hovered and selected rows.
    for fg in [
        ColorRole::Accent,
        ColorRole::Success,
        ColorRole::Warning,
        ColorRole::Danger,
    ] {
        for bg in [ColorRole::BgHover, ColorRole::BgSelected, ColorRole::BgBand] {
            assert!(has(fg, bg, Need::Ui), "{fg:?} {bg:?}");
        }
    }
}

#[test]
fn the_new_minimums_are_the_documented_numbers() {
    // The audit helps nobody if its thresholds drift: restate them here.
    let t = Theme::dark();
    let c = |a, b| contrast_ratio(t.color(a), t.color(b));
    assert!(c(ColorRole::TextTertiary, ColorRole::BgSelected) >= 4.5);
    assert!(c(ColorRole::Border, ColorRole::BgPanel) >= 1.15);
    assert!(c(ColorRole::BorderStrong, ColorRole::BgPanel) >= 1.3);
    assert!(c(ColorRole::BgSelected, ColorRole::BgPanel) >= 1.15);
    assert!(c(ColorRole::BgKeycap, ColorRole::BgOverlay) >= 1.15);
    let l = Theme::light();
    let cl = |a, b| contrast_ratio(l.color(a), l.color(b));
    assert!(cl(ColorRole::TextTertiary, ColorRole::BgSelected) >= 4.5);
    assert!(cl(ColorRole::Border, ColorRole::BgApp) >= 1.15);
    let h = Theme::high_contrast();
    let ch = |a, b| contrast_ratio(h.color(a), h.color(b));
    assert!(ch(ColorRole::Border, ColorRole::BgRaised) >= 3.0);
    assert!(ch(ColorRole::BorderStrong, ColorRole::BgRaised) >= 4.5);
    assert!(ch(ColorRole::TextTertiary, ColorRole::BgSelected) >= 7.0);
}

#[test]
fn tertiary_text_that_is_too_faint_is_reported() {
    let t = Theme::dark();
    let broken = t.with(ColorRole::TextTertiary, t.color(ColorRole::TextDisabled));
    let found = audit_theme(&broken);
    assert!(found.iter().any(|v| v.subject
        == Subject::Pair(Pair {
            fg: ColorRole::TextTertiary,
            bg: ColorRole::BgSelected,
            need: Need::Text
        })));
}

#[test]
fn an_invisible_divider_or_selection_is_reported() {
    let t = Theme::dark();
    let flat = t.with(ColorRole::Border, t.color(ColorRole::BgPanel));
    assert!(audit_theme(&flat).iter().any(|v| v.subject
        == Subject::Pair(Pair {
            fg: ColorRole::Border,
            bg: ColorRole::BgPanel,
            need: Need::Divider
        })
        && (v.required - 1.15).abs() < 1e-9));
    let lost = t.with(ColorRole::BgSelected, t.color(ColorRole::BgPanel));
    assert!(audit_theme(&lost).iter().any(|v| v.subject
        == Subject::Pair(Pair {
            fg: ColorRole::BgSelected,
            bg: ColorRole::BgPanel,
            need: Need::Fill
        })));
    let keycap = t.with(ColorRole::BgKeycap, t.color(ColorRole::BgOverlay));
    assert!(audit_theme(&keycap).iter().any(|v| v.subject
        == Subject::Pair(Pair {
            fg: ColorRole::BgKeycap,
            bg: ColorRole::BgOverlay,
            need: Need::Fill
        })));
    let soft = t.with(ColorRole::BorderStrong, t.color(ColorRole::BgPanel));
    assert!(audit_theme(&soft).iter().any(|v| v.subject
        == Subject::Pair(Pair {
            fg: ColorRole::BorderStrong,
            bg: ColorRole::BgPanel,
            need: Need::Soft
        })
        && (v.required - 1.3).abs() < 1e-9));
}

#[test]
fn selection_fill_contrast_is_checked_by_the_audit() {
    // A text field's selection is drawn in `bg_selected` under the field's `text` (L-studio-101):
    // a theme whose selection fill is under the text minimum against that text is reported, in
    // every built-in theme and the Studio's. The accent, the fill the selection first took, is
    // the example: `text` on it is far under the minimum in every theme.
    for theme in [
        Theme::dark(),
        Theme::light(),
        Theme::high_contrast(),
        Theme::studio(),
    ] {
        let min = theme.kind.minimums().text;
        let accent = theme.with(ColorRole::BgSelected, theme.color(ColorRole::Accent));
        let pair = Subject::Pair(Pair {
            fg: ColorRole::Text,
            bg: ColorRole::BgSelected,
            need: Need::Text,
        });
        assert!(
            audit_theme(&accent)
                .iter()
                .any(|v| v.subject == pair && (v.required - min).abs() < 1e-9),
            "{:?}: {}",
            theme.kind,
            describe(&accent)
        );
        let own = contrast_ratio(
            theme.color(ColorRole::Text),
            theme.color(ColorRole::BgSelected),
        );
        assert!(own >= min, "{:?}: {own:.2}", theme.kind);
    }
}

#[test]
fn the_high_contrast_theme_has_loud_dividers() {
    // In high contrast a divider needs 3:1 and a soft edge 4.5:1.
    let h = Theme::high_contrast();
    let weak = h.with(
        ColorRole::Border,
        h.color(ColorRole::BgPanel).over(Rgba::rgb(0, 0, 0)),
    );
    let found = audit_theme(&weak);
    assert!(found.iter().any(|v| (v.required - 3.0).abs() < 1e-9));
}
