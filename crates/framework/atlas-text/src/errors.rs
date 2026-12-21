//! Error registry for the `TEXT` domain (fonts, shaping and layout). The numbers follow the
//! design list (section 14 of text-and-fonts); 0009 and 0010 are added by this crate.

use atlas_core::define_errors;

define_errors! {
    REGISTRY;
    FONT_PARSE_FAILED = "TEXT", 1, Content, Error, "the font data is damaged or unsupported: {reason}", "Use a TrueType or OpenType font file that opens in other tools; the font was not added.";
    FONT_TOO_LARGE = "TEXT", 2, Content, Error, "the font data is {len} bytes and the limit is {max}", "Use a smaller font file or a subset of it; the font was not added.";
    FONT_LICENCE_MISSING = "TEXT", 3, Content, Error, "the font entry `{family}` has no licence id", "Write the SPDX licence id of the font in its manifest entry; a font without a licence is not bundled.";
    FONT_MANIFEST_DAMAGED = "TEXT", 9, Content, Error, "the font manifest is damaged at line {line}: {reason}", "Restore the manifest from a backup or write it again with `FontManifest::to_text`; the manifest was not changed.";
    INVALID_TEXT_INPUT = "TEXT", 10, Usage, Error, "invalid text input: {reason}", "Give a finite font size above zero, a finite layout width of zero or more, and a language tag only of letters, digits and hyphens.";
}

#[cfg(test)]
mod tests {
    #[test]
    fn registry_is_valid() {
        atlas_core::validate_registry(super::REGISTRY).unwrap();
    }
}
