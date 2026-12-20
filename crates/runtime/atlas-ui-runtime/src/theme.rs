//! The game theme: a built-in theme of `atlas-ui-style` as a base, the game's own surface tones
//! over it (panels and buttons see the scene through them) and the document's colours last. It
//! never changes the Studio's theme: each surface owns its theme.

use atlas_ui_style::{ColorRole, Rgba, Theme, ThemeKind};

/// The surface tones every game theme starts from, over its base.
const GAME_TONES: [(ColorRole, Rgba); 5] = [
    (
        ColorRole::BgPanel,
        Rgba {
            r: 12,
            g: 14,
            b: 20,
            a: 176,
        },
    ),
    (
        ColorRole::BgRaised,
        Rgba {
            r: 34,
            g: 38,
            b: 50,
            a: 224,
        },
    ),
    (
        ColorRole::BgHover,
        Rgba {
            r: 48,
            g: 54,
            b: 70,
            a: 232,
        },
    ),
    (
        ColorRole::BgPressed,
        Rgba {
            r: 24,
            g: 28,
            b: 38,
            a: 240,
        },
    ),
    (
        ColorRole::Text,
        Rgba {
            r: 240,
            g: 242,
            b: 246,
            a: 255,
        },
    ),
]; // fixed: translucent surfaces over a 3D view, bright text

/// The theme of a game interface document.
#[derive(Clone, Debug, PartialEq)]
pub struct GameTheme {
    /// The built-in theme it starts from.
    pub base: ThemeKind,
    /// Colours by role, applied last, in order.
    pub colors: Vec<(ColorRole, Rgba)>,
    /// The project path of the font of the interface (the bundled default font without one).
    pub font: Option<String>,
    /// The text size of labels and buttons, in reference pixels (the type ramp's without one);
    /// an element's own size wins.
    pub size: Option<u8>,
}

impl Default for GameTheme {
    fn default() -> Self {
        Self {
            base: ThemeKind::Dark,
            colors: Vec::new(),
            font: None,
            size: None,
        }
    }
}

impl GameTheme {
    /// The resolved theme: the base, the game tones, the document's colours.
    #[must_use]
    pub fn theme(&self) -> Theme {
        GAME_TONES
            .iter()
            .chain(&self.colors)
            .fold(Theme::builtin(self.base), |t, (role, c)| t.with(*role, *c))
    }
}
