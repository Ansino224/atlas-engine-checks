//! Fonts, shaping, bidirectional text, line breaking and layout of text, and CPU glyph bitmaps.
//!
//! - [`system`]: [`FontSystem`], the fonts a project owns, and family and style matching.
//! - [`face`]: [`FontFace`], the face queries and outlines (over `skrifa`).
//! - [`manifest`]: [`FontManifest`], the fonts shipped with their licences and hashes.
//! - [`style`], [`engine`], [`layout`]: [`TextStyle`], [`TextLayoutEngine`] (Parley behind our
//!   trait) and [`TextLayout`] with its queries.
//! - [`raster`]: [`GlyphRasteriser`], the coverage rasteriser and the glyph cache.
//! - [`edit`]: [`TextEdit`], the editing model of a text field (caret, selection, undo,
//!   composition), independent of any interface.
//! - [`errors`]: the `TEXT` error registry.
//! - `default_font()`: the bundled default font (Noto Sans Regular, Latin and Latin-1, SIL Open
//!   Font License 1.1), with the Cargo feature `default-font` (on by default).
//!
//! No global state: a [`FontSystem`] is a value the app owns, and nothing is read from the
//! machine unless the Cargo feature `system-fonts` is on and the app asks for it. The crate
//! prints nothing and localises nothing. Design: `docs/design/studio/text-and-fonts.md`.

#![expect(
    clippy::missing_errors_doc,
    reason = "every fallible function returns the one coded error of the TEXT domain and its summary says what it refuses"
)]

pub mod edit;
pub mod engine;
pub mod errors;
pub mod face;
pub mod layout;
pub mod manifest;
pub mod raster;
pub mod style;
pub mod system;
#[cfg(any(test, feature = "test-fonts"))]
pub mod test_font;

pub use edit::{Caret, Change, EditOp, LayoutSegmenter, Motion, Segmenter, Segments, TextEdit};
pub use engine::{ParleyEngine, TextLayoutEngine};
pub use face::{FaceMetrics, FontFace, FontId, PathSink, SkrifaFace};
pub use layout::{Affinity, GlyphRunInfo, Hit, LineInfo, PlacedGlyph, Rect, TextLayout};
pub use manifest::{source_hash, FontManifest, ManifestEntry};
pub use raster::{GlyphBitmap, GlyphCache, GlyphKey, GlyphRasteriser, OutlineRasteriser};
pub use style::{Direction, LineHeight, TextAlign, TextStyle, WrapMode};
pub use system::{FontQuery, FontSystem, SYSTEM_LICENCE};

/// The family name of the bundled default font.
#[cfg(feature = "default-font")]
pub const DEFAULT_FONT_FAMILY: &str = "Noto Sans"; // fixed: the name table of the bundled file
/// The SPDX licence id of the bundled default font.
#[cfg(feature = "default-font")]
pub const DEFAULT_FONT_LICENCE: &str = "OFL-1.1"; // fixed: SIL Open Font License 1.1
/// The licence text of the bundled default font; an export ships it next to the font
/// (build-system section 6.1 item 1).
#[cfg(feature = "default-font")]
pub const DEFAULT_FONT_LICENCE_TEXT: &str = include_str!("../fonts/OFL.txt"); // fixed: the file of the Noto release

/// The bundled default font: Noto Sans Regular 2.015, cut to Basic Latin, Latin-1, the common
/// combining accents and a few punctuation marks (the source, the cut command and the hashes are
/// in `docs/dependencies.md`, section "Noto Sans"). Load it with [`DEFAULT_FONT_LICENCE`].
#[cfg(feature = "default-font")]
#[must_use]
pub fn default_font() -> &'static [u8] {
    include_bytes!("../fonts/NotoSans-Regular.ttf")
}

#[cfg(all(test, feature = "default-font"))]
mod default_font_tests;
#[cfg(test)]
mod engine_tests;
#[cfg(test)]
mod face_tests;
#[cfg(test)]
mod law_tests;
#[cfg(test)]
mod raster_tests;
#[cfg(all(test, feature = "system-fonts"))]
mod system_tests;
#[cfg(test)]
mod test_support;
