//! The faces the Studio bundles (L-studio-01, lead decision 2026-11-30): Inter for the
//! interface and `JetBrains Mono` for numbers, ids, paths and code, the faces of the approved
//! canvas. Both are unchanged files of their official releases under the SIL Open Font License
//! 1.1, compiled into the binary with their licence texts (sources and hashes in
//! `docs/dependencies.md`, section "Inter and `JetBrains Mono`"). A game never draws with them:
//! its interface keeps the default font of `atlas-text` (Noto Sans).

use atlas_core::Result;
use atlas_text::FontSystem;

/// The family of the interface text.
pub const UI_FAMILY: &str = "Inter"; // fixed: the name table of the bundled files
/// The family of monospace text (`FontFamily::Mono` of a node's style).
pub const MONO_FAMILY: &str = "JetBrains Mono"; // fixed: the name table of the bundled files
/// The SPDX licence id of every bundled face.
pub const FONT_LICENCE: &str = "OFL-1.1"; // fixed: SIL Open Font License 1.1
/// The licence of Inter, as its release ships it.
pub const INTER_LICENCE_TEXT: &str = include_str!("../fonts/inter/LICENSE.txt"); // fixed: the file of the Inter 4.1 release
/// The licence of `JetBrains Mono`, as its release ships it.
pub const MONO_LICENCE_TEXT: &str = include_str!("../fonts/jetbrains-mono/OFL.txt"); // fixed: the file of the JetBrains Mono 2.304 release

/// The bundled faces: the weights of the type scale (400 body, 500 labels and buttons, 600
/// headings) and of the monospace components (400, 500 for keycaps and badges).
const FACES: [&[u8]; 5] = [
    include_bytes!("../fonts/inter/Inter-Regular.ttf"),
    include_bytes!("../fonts/inter/Inter-Medium.ttf"),
    include_bytes!("../fonts/inter/Inter-SemiBold.ttf"),
    include_bytes!("../fonts/jetbrains-mono/JetBrainsMono-Regular.ttf"),
    include_bytes!("../fonts/jetbrains-mono/JetBrainsMono-Medium.ttf"),
]; // fixed: Inter 4.1 and JetBrains Mono 2.304, unchanged

/// A font system with the Studio's faces and nothing of the machine: the same text on every
/// machine (the tests, the goldens and `--screenshot` draw with it).
///
/// # Errors
/// A bundled file does not load (a damaged build).
pub fn bundled_fonts() -> Result<FontSystem> {
    let mut fonts = FontSystem::new();
    for face in FACES {
        fonts.add_font_bytes(face, FONT_LICENCE)?;
    }
    Ok(fonts)
}

/// The licence notices of the bundled faces, as (file name, text): what a distribution of the
/// Studio writes next to the executable (OFL condition 2, build-system section 6.1 item 1).
#[must_use]
pub fn licence_notices() -> [(&'static str, &'static str); 2] {
    [
        ("Inter-OFL.txt", INTER_LICENCE_TEXT),
        ("JetBrainsMono-OFL.txt", MONO_LICENCE_TEXT),
    ]
}
