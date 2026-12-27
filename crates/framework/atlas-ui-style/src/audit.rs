//! Contrast audit: every text and control colour pair of a theme against its minimums.
//!
//! Two kinds of pair are checked: the fixed [`role_pairs`] (a text role on every surface it is
//! allowed on) and the colours [`resolve`](crate::resolve) produces for every component in every
//! state. A theme from a document can be audited the same way before it is offered to a user.

use crate::color::{contrast_ratio, Rgba};
use crate::component::{checks, resolve, surface_role, Boundary, Component};
use crate::theme::{ColorRole, Theme};
use crate::tokens::{Density, State};

/// How much contrast a pair needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Need {
    /// Text: the text minimum of the theme.
    Text,
    /// Control edge, fill, indicator or focus ring: the UI minimum.
    Ui,
    /// Text of a disabled control.
    Disabled,
    /// A divider against its surface: findable, never loud.
    Divider,
    /// A selected-row or keycap fill against its surface.
    Fill,
    /// The edge of a control whose label identifies it.
    Soft,
}

/// A foreground role that must be readable on a background role.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pair {
    /// The foreground role.
    pub fg: ColorRole,
    /// The background role.
    pub bg: ColorRole,
    /// The promise.
    pub need: Need,
}

/// What a violation is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Subject {
    /// A fixed pair of roles.
    Pair(Pair),
    /// The text of a component in a state.
    ComponentText(Component, State),
    /// The edge of a component in a state against its surface.
    ComponentEdge(Component, State),
    /// The fill of a component in a state against its surface.
    ComponentFill(Component, State),
    /// The focus ring of a component against its surface.
    ComponentFocus(Component),
}

/// A pair below its minimum.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Violation {
    /// What was checked.
    pub subject: Subject,
    /// The measured ratio.
    pub ratio: f64,
    /// The ratio that was needed.
    pub required: f64,
}

const SURFACES: [ColorRole; 6] = [
    ColorRole::BgApp,
    ColorRole::BgPanel,
    ColorRole::BgBand,
    ColorRole::BgRaised,
    ColorRole::BgInput,
    ColorRole::BgOverlay,
];

const INTERACTIVE: [ColorRole; 3] = [
    ColorRole::BgHover,
    ColorRole::BgPressed,
    ColorRole::BgSelected,
];

const INDICATORS: [ColorRole; 7] = [
    ColorRole::Accent,
    ColorRole::FocusRing,
    ColorRole::Danger,
    ColorRole::Success,
    ColorRole::Warning,
    ColorRole::OverrideMarker,
    ColorRole::BorderControl,
];

/// The fixed pairs every theme must satisfy, in a stable order.
#[must_use]
pub fn role_pairs() -> Vec<Pair> {
    let mut pairs = Vec::new();
    let mut add = |fg, bg, need| pairs.push(Pair { fg, bg, need });
    for bg in SURFACES.into_iter().chain(INTERACTIVE) {
        add(ColorRole::Text, bg, Need::Text);
        add(ColorRole::TextTertiary, bg, Need::Text);
    }
    for bg in INTERACTIVE {
        add(ColorRole::TextMuted, bg, Need::Text);
    }
    for fg in [ColorRole::Text, ColorRole::TextMuted] {
        add(fg, ColorRole::BgKeycap, Need::Text);
    }
    // Quiet structure: dividers, soft edges, the selected row and the keycap fill.
    for bg in [
        ColorRole::BgApp,
        ColorRole::BgPanel,
        ColorRole::BgBand,
        ColorRole::BgRaised,
        ColorRole::BgOverlay,
    ] {
        add(ColorRole::Border, bg, Need::Divider);
        add(ColorRole::BorderStrong, bg, Need::Soft);
    }
    // A field's selection is the selected fill inside the field (L-studio-101).
    for bg in [
        ColorRole::BgApp,
        ColorRole::BgPanel,
        ColorRole::BgOverlay,
        ColorRole::BgInput,
    ] {
        add(ColorRole::BgSelected, bg, Need::Fill);
    }
    for bg in [
        ColorRole::BgPanel,
        ColorRole::BgOverlay,
        ColorRole::BgRaised,
    ] {
        add(ColorRole::BgKeycap, bg, Need::Fill);
    }
    // Status colours must stay legible on a hovered or selected row.
    for fg in [
        ColorRole::Accent,
        ColorRole::Success,
        ColorRole::Warning,
        ColorRole::Danger,
    ] {
        for bg in INTERACTIVE {
            add(fg, bg, Need::Ui);
        }
    }
    for bg in SURFACES {
        add(ColorRole::TextMuted, bg, Need::Text);
        add(ColorRole::TextDanger, bg, Need::Text);
        add(ColorRole::TextDisabled, bg, Need::Disabled);
        for fg in INDICATORS {
            add(fg, bg, Need::Ui);
        }
    }
    for (fg, bgs) in [
        (
            ColorRole::TextOnAccent,
            [
                ColorRole::Accent,
                ColorRole::AccentHover,
                ColorRole::AccentPressed,
            ],
        ),
        (
            ColorRole::TextOnDanger,
            [
                ColorRole::Danger,
                ColorRole::DangerHover,
                ColorRole::DangerPressed,
            ],
        ),
        (
            ColorRole::TextOnStatus,
            [ColorRole::Success, ColorRole::Warning, ColorRole::Warning],
        ),
    ] {
        for bg in bgs {
            add(fg, bg, Need::Text);
        }
    }
    for fill in [
        ColorRole::AccentHover,
        ColorRole::AccentPressed,
        ColorRole::DangerHover,
        ColorRole::DangerPressed,
    ] {
        for bg in [ColorRole::BgPanel, ColorRole::BgOverlay] {
            add(fill, bg, Need::Ui);
        }
    }
    pairs
}

/// Every pair and component state of `theme` that misses its minimum; empty means the theme
/// keeps all its promises.
#[must_use]
pub fn audit_theme(theme: &Theme) -> Vec<Violation> {
    let min = theme.kind.minimums();
    let need = |n: Need| match n {
        Need::Text => min.text,
        Need::Ui => min.ui,
        Need::Disabled => min.disabled,
        Need::Divider => min.divider,
        Need::Fill => min.fill,
        Need::Soft => min.soft,
    };
    let mut out = Vec::new();
    let mut check = |subject: Subject, a: Rgba, b: Rgba, required: f64| {
        let ratio = contrast_ratio(a, b);
        if ratio < required {
            out.push(Violation {
                subject,
                ratio,
                required,
            });
        }
    };
    for pair in role_pairs() {
        check(
            Subject::Pair(pair),
            theme.color(pair.fg),
            theme.color(pair.bg),
            need(pair.need),
        );
    }
    for component in Component::ALL {
        let promises = checks(component);
        for state in State::ALL {
            let v = resolve(component, state, theme, Density::Comfortable);
            let disabled = state == State::Disabled;
            if promises.text {
                let required = if disabled { min.disabled } else { min.text };
                check(
                    Subject::ComponentText(component, state),
                    v.fg,
                    v.bg,
                    required,
                );
            }
            if disabled {
                continue;
            }
            match promises.boundary {
                Boundary::Edge => check(
                    Subject::ComponentEdge(component, state),
                    v.border,
                    v.surface,
                    min.ui,
                ),
                Boundary::Fill => check(
                    Subject::ComponentFill(component, state),
                    v.bg,
                    v.surface,
                    min.ui,
                ),
                Boundary::Soft => check(
                    Subject::ComponentEdge(component, state),
                    v.border,
                    v.surface,
                    min.soft,
                ),
                Boundary::None => {}
            }
        }
        let ring = resolve(component, State::Focused, theme, Density::Comfortable);
        check(
            Subject::ComponentFocus(component),
            ring.focus_ring,
            theme.color(surface_role(component)),
            min.ui,
        );
    }
    out
}
