//! The style library of Atlas Studio and of in-game interfaces: design tokens and component
//! styles as pure, deterministic data.
//!
//! - [`color`]: 8-bit colours, the OKLCH perceptual space, WCAG contrast.
//! - [`tokens`]: density, spacing, type, radius, elevation, motion, layers, icon sizes and the
//!   Studio's canvas sizes.
//! - [`theme`]: colour roles and the dark, light and high-contrast themes.
//! - [`component`]: [`resolve`] turns (component, state, theme, density) into [`StyleValues`]
//!   without allocating.
//! - [`responsive`]: breakpoints by panel width and the order in which things collapse.
//! - [`audit`]: every text and control pair of a theme against the contrast minimums.
//! - [`icons`]: the thin line icon set on a 16 px grid.
//! - [`stroke_icons`]: the Studio's icon set on a 24 px grid and the path reader that turns
//!   its strokes into polylines.
//! - [`status`]: status rings (shape and colour per status).
//! - [`viewport`]: the axis colours of the 3D view.
//! - [`serial`]: themes as `.atl` documents of type `theme`, read strictly.
//! - [`gallery`]: a static HTML reference rendering of everything above.
//! - [`mockup_css`]: the mockup kit, one CSS file with every value of the Studio theme.
//!
//! The crate depends on no renderer and no window system; it draws nothing.
//! Design: `docs/design/studio/ui-style-library.md`.

pub mod audit;
pub mod color;
pub mod component;
pub mod errors;
pub mod gallery;
mod gallery_showcase;
mod gallery_tokens;
pub mod icons;
pub mod mockup_css;
pub mod responsive;
pub mod serial;
mod spec;
pub mod status;
pub mod stroke_icons;
pub mod theme;
pub mod tokens;
pub mod viewport;

#[cfg(test)]
mod audit_tests;
#[cfg(test)]
mod color_tests;
#[cfg(test)]
mod component_tests;
#[cfg(test)]
mod fuzz_tests;
#[cfg(test)]
mod gallery_tests;
#[cfg(test)]
mod icons_tests;
#[cfg(test)]
mod mockup_css_tests;
#[cfg(test)]
mod responsive_tests;
#[cfg(test)]
mod serial_tests;
#[cfg(test)]
mod status_tests;
#[cfg(test)]
mod stroke_icons_tests;
#[cfg(test)]
mod studio_theme_tests;
#[cfg(test)]
mod theme_tests;
#[cfg(test)]
mod tokens_tests;
#[cfg(test)]
mod viewport_tests;

pub use audit::{audit_theme, Violation};
pub use color::{contrast_ratio, Oklch, Rgba};
pub use component::{resolve, resolve_flags, Component, StateFlags, StyleValues};
pub use responsive::{breakpoint_for_width, Breakpoint, Collapse};
pub use stroke_icons::StudioIcon;
pub use theme::{Accent, ColorRole, Theme, ThemeKind};
pub use tokens::{Density, State};
