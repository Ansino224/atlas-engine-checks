//! Colour roles and the built-in themes.
//!
//! A theme gives one colour to each [`ColorRole`]. Components never name a colour, only a role,
//! so a theme (built in, from a document, or from an extension) restyles everything. The
//! built-in themes are authored in OKLCH and converted once; their contrast is proven by
//! [`crate::audit_theme`].

use crate::color::{relative_luminance, Oklch, Rgba};

macro_rules! color_roles {
    ($($variant:ident = $name:literal, $doc:literal;)+) => {
        /// A named place for a colour in a theme.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum ColorRole {
            $(#[doc = $doc] $variant,)+
        }

        impl ColorRole {
            /// Every role in declaration order.
            pub const ALL: [Self; color_roles!(@count $($variant)+)] = [$(Self::$variant,)+];

            /// The number of roles.
            // fixed: the number of colour roles
            pub const COUNT: usize = Self::ALL.len();

            /// The stable token name used in documents and CSS.
            #[must_use]
            pub const fn name(self) -> &'static str {
                match self { $(Self::$variant => $name,)+ }
            }

            /// The role with this token name.
            #[must_use]
            pub fn from_name(name: &str) -> Option<Self> {
                match name { $($name => Some(Self::$variant),)+ _ => None }
            }

            const fn index(self) -> usize {
                self as usize
            }
        }
    };
    (@count) => { 0 };
    (@count $head:ident $($tail:ident)*) => { 1 + color_roles!(@count $($tail)*) };
}

color_roles! {
    BgApp = "bg_app", "The window and the strips between panels.";
    BgPanel = "bg_panel", "The default surface of a panel.";
    BgBand = "bg_band", "A group header band and other quiet strips on a panel.";
    BgRaised = "bg_raised", "Buttons, headers and cards above a panel.";
    BgInput = "bg_input", "The inside of fields and boxes.";
    BgOverlay = "bg_overlay", "Menus, popovers, dialogs and toasts.";
    BgHover = "bg_hover", "A row or button under the pointer.";
    BgPressed = "bg_pressed", "A row or button being pressed.";
    BgSelected = "bg_selected", "A selected row or toggled button (a neutral step, not a colour).";
    BgKeycap = "bg_keycap", "The fill of a keycap chip.";
    Border = "border", "Dividers: findable, never loud (the divider minimum).";
    BorderStrong = "border_strong", "The edge of a button, chip or keycap whose label identifies it (the soft minimum).";
    BorderControl = "border_control", "The edge that makes a control visible (3:1 against its surface).";
    Text = "text", "Primary text.";
    TextMuted = "text_muted", "Secondary text and labels.";
    TextTertiary = "text_tertiary", "Metadata: ids, units, hints, placeholders and section labels.";
    TextDisabled = "text_disabled", "Text of unavailable controls.";
    TextOnAccent = "text_on_accent", "Text and glyphs on an accent fill.";
    Accent = "accent", "Selection, primary actions and indicators.";
    AccentHover = "accent_hover", "Accent under the pointer.";
    AccentPressed = "accent_pressed", "Accent while pressed.";
    FocusRing = "focus_ring", "The keyboard focus ring.";
    Danger = "danger", "Destructive actions and errors (fill).";
    DangerHover = "danger_hover", "Danger under the pointer.";
    DangerPressed = "danger_pressed", "Danger while pressed.";
    TextOnDanger = "text_on_danger", "Text on a danger fill.";
    TextDanger = "text_danger", "Error text on ordinary surfaces.";
    Success = "success", "Success status fill.";
    Warning = "warning", "Warning status fill.";
    TextOnStatus = "text_on_status", "Text on a success or warning fill.";
    OverrideMarker = "override_marker", "The mark beside a value that differs from its default.";
    PlayFrame = "play_frame", "The frame around the Scene and Game views while a run is live (a green apart from the accent).";
    Scrim = "scrim", "The translucent backdrop behind a modal.";
}

/// Which built-in family a theme belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ThemeKind {
    /// Dark neutral grey with a slight cool bias (default).
    Dark,
    /// Light neutral.
    Light,
    /// Maximum contrast on black.
    HighContrast,
}

/// The smallest contrast ratios a theme promises.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Minimums {
    /// Text against its background.
    pub text: f64,
    /// Control edges, fills, indicators and the focus ring against their surface.
    pub ui: f64,
    /// Text of disabled controls (WCAG exempts it; the library does not).
    pub disabled: f64,
    /// A divider or a selected-row fill against its surface: findable, never loud.
    pub divider: f64,
    /// The edge of a control whose label identifies it (button, chip, keycap).
    pub soft: f64,
    /// A selected-row or keycap fill against its surface.
    pub fill: f64,
}

impl ThemeKind {
    /// Every kind.
    pub const ALL: [Self; 3] = [Self::Dark, Self::Light, Self::HighContrast];

    /// Stable name used in documents.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Dark => "dark",
            Self::Light => "light",
            Self::HighContrast => "high-contrast",
        }
    }

    /// The kind with this name.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.name() == name)
    }

    /// The contrast promised by themes of this kind.
    #[must_use]
    pub const fn minimums(self) -> Minimums {
        match self {
            Self::Dark | Self::Light => Minimums {
                text: 4.5,
                ui: 3.0,
                disabled: 3.0,
                divider: 1.15,
                soft: 1.3,
                fill: 1.15,
            },
            Self::HighContrast => Minimums {
                text: 7.0,
                ui: 4.5,
                disabled: 4.5,
                divider: 3.0,
                soft: 4.5,
                fill: 1.3,
            },
        }
    }
}

/// One colour per role, and the step the small type sizes grow by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Theme {
    /// The family this theme starts from.
    pub kind: ThemeKind,
    colors: [Rgba; ColorRole::COUNT],
    type_bump: u8,
}

/// The Studio's dark palette (the owner's approved canvas, 2026-11-29): exact sRGB values,
/// audited like the built-in themes (studio-visual-language section 5.6).
const STUDIO: [(ColorRole, u32); 32] = [
    (ColorRole::BgApp, 0x12_14_19),
    (ColorRole::BgPanel, 0x1a_1d_23),
    (ColorRole::BgBand, 0x1f_23_2a),
    (ColorRole::BgRaised, 0x26_2a_33),
    (ColorRole::BgInput, 0x23_27_2f),
    (ColorRole::BgOverlay, 0x20_24_2b),
    (ColorRole::BgHover, 0x2a_2f_39),
    (ColorRole::BgPressed, 0x30_35_3f),
    (ColorRole::BgSelected, 0x26_37_54),
    (ColorRole::BgKeycap, 0x30_35_3f),
    (ColorRole::Border, 0x32_38_45),
    (ColorRole::BorderStrong, 0x3c_42_50),
    (ColorRole::BorderControl, 0x71_78_87),
    (ColorRole::Text, 0xe8_ea_ee),
    (ColorRole::TextMuted, 0xa9_af_ba),
    (ColorRole::TextTertiary, 0x9b_a2_ae),
    (ColorRole::TextDisabled, 0x6e_75_81),
    (ColorRole::TextOnAccent, 0x0b_12_20),
    (ColorRole::Accent, 0x4c_8d_ff),
    (ColorRole::AccentHover, 0x6a_9f_ff),
    (ColorRole::AccentPressed, 0x3d_7a_e6),
    (ColorRole::FocusRing, 0x7f_b0_ff),
    (ColorRole::Danger, 0xf2_55_5a),
    (ColorRole::DangerHover, 0xf4_6f_73),
    (ColorRole::DangerPressed, 0xd9_4a_4f),
    (ColorRole::TextOnDanger, 0x14_08_0a),
    (ColorRole::TextDanger, 0xff_7b_7f),
    (ColorRole::Success, 0x5c_c4_6b),
    (ColorRole::Warning, 0xf0_b4_29),
    (ColorRole::TextOnStatus, 0x14_12_0a),
    (ColorRole::OverrideMarker, 0x4c_8d_ff),
    (ColorRole::PlayFrame, 0x2f_d1_8c),
]; // fixed: the approved canvas palette; the scrim stays the dark theme's

/// The Studio's type step: body 14, caption 12, subtitle 15 (owner decision, 2026-11-28).
const STUDIO_TYPE_BUMP: u8 = 1; // fixed: the 14 px body of the approved canvas

type Tone = (f64, f64, f64);

const fn pick(kind: ThemeKind, dark: Tone, light: Tone, high: Tone) -> Tone {
    match kind {
        ThemeKind::Dark => dark,
        ThemeKind::Light => light,
        ThemeKind::HighContrast => high,
    }
}

/// The OKLCH tone of a role in a built-in theme.
#[expect(
    clippy::too_many_lines,
    reason = "one table of tones per theme is easier to audit than helper layers"
)]
fn tone(kind: ThemeKind, role: ColorRole) -> Tone {
    use ColorRole as R;
    match role {
        R::BgApp => pick(
            kind,
            (0.195, 0.006, 265.0),
            (0.955, 0.003, 265.0),
            (0.0, 0.0, 0.0),
        ),
        R::BgPanel => pick(
            kind,
            (0.225, 0.006, 265.0),
            (0.985, 0.002, 265.0),
            (0.14, 0.0, 0.0),
        ),
        R::BgBand => pick(
            kind,
            (0.25, 0.006, 265.0),
            (0.962, 0.003, 265.0),
            (0.18, 0.0, 0.0),
        ),
        R::BgRaised => pick(
            kind,
            (0.265, 0.006, 265.0),
            (1.0, 0.0, 0.0),
            (0.2, 0.0, 0.0),
        ),
        R::BgInput => pick(
            kind,
            (0.175, 0.006, 265.0),
            (1.0, 0.0, 0.0),
            (0.0, 0.0, 0.0),
        ),
        R::BgOverlay => pick(
            kind,
            (0.255, 0.006, 265.0),
            (1.0, 0.0, 0.0),
            (0.16, 0.0, 0.0),
        ),
        R::BgHover => pick(
            kind,
            (0.285, 0.006, 265.0),
            (0.935, 0.004, 265.0),
            (0.32, 0.0, 0.0),
        ),
        R::BgPressed => pick(
            kind,
            (0.3, 0.006, 265.0),
            (0.885, 0.005, 265.0),
            (0.34, 0.0, 0.0),
        ),
        R::BgSelected => pick(
            kind,
            (0.31, 0.006, 265.0),
            (0.905, 0.005, 265.0),
            (0.3, 0.12, 250.0),
        ),
        R::BgKeycap => pick(
            kind,
            (0.325, 0.006, 265.0),
            (0.93, 0.004, 265.0),
            (0.31, 0.0, 0.0),
        ),
        R::Border => pick(
            kind,
            (0.32, 0.006, 265.0),
            (0.905, 0.004, 265.0),
            (0.62, 0.0, 0.0),
        ),
        R::BorderStrong => pick(
            kind,
            (0.42, 0.006, 265.0),
            (0.85, 0.005, 265.0),
            (0.8, 0.0, 0.0),
        ),
        R::BorderControl => pick(
            kind,
            (0.56, 0.008, 265.0),
            (0.6, 0.008, 265.0),
            (0.9, 0.0, 0.0),
        ),
        R::Text => pick(
            kind,
            (0.95, 0.004, 265.0),
            (0.22, 0.01, 265.0),
            (1.0, 0.0, 0.0),
        ),
        R::TextMuted => pick(
            kind,
            (0.775, 0.006, 265.0),
            (0.42, 0.01, 265.0),
            (0.93, 0.0, 0.0),
        ),
        R::TextTertiary => pick(
            kind,
            (0.68, 0.006, 265.0),
            (0.48, 0.01, 265.0),
            (0.9, 0.0, 0.0),
        ),
        R::TextDisabled => pick(
            kind,
            (0.55, 0.006, 265.0),
            (0.62, 0.008, 265.0),
            (0.75, 0.0, 0.0),
        ),
        R::TextOnAccent => pick(kind, (0.16, 0.02, 235.0), (0.99, 0.0, 0.0), (0.0, 0.0, 0.0)),
        R::Accent | R::OverrideMarker => pick(
            kind,
            (0.74, 0.11, 235.0),
            (0.5, 0.14, 240.0),
            (0.86, 0.12, 235.0),
        ),
        R::AccentHover => pick(
            kind,
            (0.79, 0.1, 235.0),
            (0.45, 0.14, 240.0),
            (0.92, 0.1, 235.0),
        ),
        R::AccentPressed => pick(
            kind,
            (0.68, 0.11, 235.0),
            (0.4, 0.13, 240.0),
            (0.8, 0.12, 235.0),
        ),
        R::FocusRing => pick(
            kind,
            (0.82, 0.1, 230.0),
            (0.5, 0.14, 240.0),
            (0.95, 0.17, 95.0),
        ),
        R::Danger => pick(
            kind,
            (0.66, 0.19, 25.0),
            (0.5, 0.19, 27.0),
            (0.75, 0.19, 25.0),
        ),
        R::DangerHover => pick(
            kind,
            (0.72, 0.17, 25.0),
            (0.45, 0.19, 27.0),
            (0.82, 0.17, 25.0),
        ),
        R::DangerPressed => pick(
            kind,
            (0.6, 0.18, 25.0),
            (0.4, 0.18, 27.0),
            (0.71, 0.19, 25.0),
        ),
        R::TextOnDanger => pick(kind, (0.15, 0.02, 25.0), (0.99, 0.0, 0.0), (0.0, 0.0, 0.0)),
        R::TextDanger => pick(
            kind,
            (0.76, 0.15, 25.0),
            (0.46, 0.18, 27.0),
            (0.82, 0.15, 25.0),
        ),
        R::PlayFrame => pick(
            kind,
            (0.77, 0.16, 160.0),
            (0.56, 0.14, 160.0),
            (0.88, 0.18, 160.0),
        ),
        R::Success => pick(
            kind,
            (0.74, 0.14, 150.0),
            (0.55, 0.13, 150.0),
            (0.85, 0.17, 150.0),
        ),
        R::Warning => pick(
            kind,
            (0.82, 0.14, 85.0),
            (0.57, 0.12, 75.0),
            (0.92, 0.15, 95.0),
        ),
        R::TextOnStatus => pick(
            kind,
            (0.15, 0.02, 90.0),
            (0.05, 0.01, 90.0),
            (0.0, 0.0, 0.0),
        ),
        R::Scrim => (0.0, 0.0, 0.0),
    }
}

/// Alpha of a role: only the scrim is translucent.
fn alpha(kind: ThemeKind, role: ColorRole) -> u8 {
    if role != ColorRole::Scrim {
        return 255;
    }
    match kind {
        ThemeKind::Dark => 150,
        ThemeKind::Light => 110,
        ThemeKind::HighContrast => 200,
    }
}

impl Theme {
    /// The built-in theme of this kind.
    #[must_use]
    pub fn builtin(kind: ThemeKind) -> Self {
        let mut colors = [Rgba::rgb(0, 0, 0); ColorRole::COUNT];
        for role in ColorRole::ALL {
            let (l, c, h) = tone(kind, role);
            let opaque = Oklch::new(l, c, h).to_rgba();
            colors[role.index()] = Rgba {
                a: alpha(kind, role),
                ..opaque
            };
        }
        Self {
            kind,
            colors,
            type_bump: 0,
        }
    }

    /// The Studio's dark theme: the palette of the approved canvas (a dark theme with the
    /// dark minimums) and the 14 px body.
    #[must_use]
    pub fn studio() -> Self {
        let mut theme = Self::dark();
        for (role, rgb) in STUDIO {
            let [_, r, g, b] = rgb.to_be_bytes();
            theme.colors[role.index()] = Rgba::rgb(r, g, b);
        }
        theme.type_bump = STUDIO_TYPE_BUMP;
        theme
    }

    /// Pixels the small type steps (caption, body, subtitle) grow by in this theme.
    #[must_use]
    pub const fn type_bump(&self) -> u8 {
        self.type_bump
    }

    /// This theme with the small type steps grown by `bump` pixels.
    #[must_use]
    pub const fn with_type_bump(mut self, bump: u8) -> Self {
        self.type_bump = bump;
        self
    }

    /// The default dark theme.
    #[must_use]
    pub fn dark() -> Self {
        Self::builtin(ThemeKind::Dark)
    }

    /// The light theme.
    #[must_use]
    pub fn light() -> Self {
        Self::builtin(ThemeKind::Light)
    }

    /// The high-contrast theme.
    #[must_use]
    pub fn high_contrast() -> Self {
        Self::builtin(ThemeKind::HighContrast)
    }

    /// The colour of a role.
    #[must_use]
    pub const fn color(&self, role: ColorRole) -> Rgba {
        self.colors[role.index()]
    }

    /// This theme with one role changed.
    #[must_use]
    pub const fn with(mut self, role: ColorRole, color: Rgba) -> Self {
        self.colors[role.index()] = color;
        self
    }

    /// This theme with another of the canvas's accents: the accent family, the override marker,
    /// the focus ring (not high contrast's yellow one) and a selected fill that carries a hue
    /// take the accent's hue, each keeping its own lightness so the contrast the audit proved
    /// holds; the chroma is the smaller of the role's and the accent's. Blue is every theme's own
    /// accent and changes nothing.
    #[must_use]
    pub fn with_accent(mut self, accent: Accent) -> Self {
        if accent == Accent::Blue {
            return self;
        }
        let target = Oklch::from_rgba(accent.canvas());
        for role in [
            ColorRole::Accent,
            ColorRole::AccentHover,
            ColorRole::AccentPressed,
            ColorRole::OverrideMarker,
            ColorRole::BgSelected,
            ColorRole::FocusRing,
        ] {
            let own = Oklch::from_rgba(self.color(role));
            let yellow_ring = role == ColorRole::FocusRing && self.kind == ThemeKind::HighContrast;
            if own.c <= NEUTRAL_CHROMA || yellow_ring {
                continue;
            }
            let luminance = relative_luminance(self.color(role));
            self.colors[role.index()] = at_luminance(own.c.min(target.c), target.h, luminance);
        }
        self
    }
}

/// The colour of chroma `c` and hue `h` whose relative luminance is nearest `y`: OKLCH
/// lightness alone does not keep luminance across hues, and contrast is a ratio of luminances.
fn at_luminance(c: f64, h: f64, y: f64) -> Rgba {
    let at = |l: f64| Oklch::new(l, c, h).to_rgba();
    let (mut lo, mut hi) = (0.0, 1.0);
    // fixed: 30 halvings narrow lightness far below one 8-bit step
    for _ in 0..30 {
        let mid = 0.5 * (lo + hi);
        if relative_luminance(at(mid)) < y {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let (below, above) = (at(lo), at(hi));
    if y - relative_luminance(below) <= relative_luminance(above) - y {
        below
    } else {
        above
    }
}

/// The chroma at or under which a colour is a neutral grey (a selected fill of the built-in
/// dark and light themes): an accent choice leaves it grey.
const NEUTRAL_CHROMA: f64 = 0.02; // fixed: the visual language's neutral bound (section 3)

/// The accents a person can choose for the Studio: the four of the approved canvas
/// (2026-11-29). The chosen one recolours a theme with [`Theme::with_accent`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Accent {
    /// The canvas's blue, every theme's own accent (the default).
    Blue,
    /// Violet.
    Violet,
    /// Teal.
    Teal,
    /// Orange.
    Orange,
}

impl Accent {
    /// Every accent, in the canvas's order.
    pub const ALL: [Self; 4] = [Self::Blue, Self::Violet, Self::Teal, Self::Orange];

    /// The stable name used in documents.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Blue => "blue",
            Self::Violet => "violet",
            Self::Teal => "teal",
            Self::Orange => "orange",
        }
    }

    /// The accent with this name.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|a| a.name() == name)
    }

    /// The colour the canvas gives this accent; its hue is the one every theme takes.
    #[must_use]
    pub const fn canvas(self) -> Rgba {
        match self {
            Self::Blue => Rgba::rgb(0x4c, 0x8d, 0xff),
            Self::Violet => Rgba::rgb(0x8b, 0x7c, 0xf6),
            Self::Teal => Rgba::rgb(0x2b, 0xb3, 0xa3),
            Self::Orange => Rgba::rgb(0xf0, 0x8a, 0x3c),
        }
    }

    /// The next accent, after the last the first.
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Blue => Self::Violet,
            Self::Violet => Self::Teal,
            Self::Teal => Self::Orange,
            Self::Orange => Self::Blue,
        }
    }
}
