//! Localisation, version 0: locales (`en`, `es`, with an optional region), string tables in
//! `.atl` catalogues, named arguments, cardinal plurals and a fallback chain. Design:
//! [localisation-and-game-accessibility](../../../../docs/design/studio/localisation-and-game-accessibility.md)
//! sections 6, 9 and 13; decision: [ADR 0018](../../../../docs/adr/0018-english-internal-studio-en-es.md).
//!
//! ```
//! # fn main() -> atlas_core::Result<()> {
//! use atlas_l10n::{Locale, StringTable, Translator};
//!
//! let en = r#"//! atlas catalogue 1
//! { locale: "en", messages: [
//!   { key: "greeting", text: "Hello, {name}!" },
//!   { key: "files", one: "{count} file", other: "{count} files" },
//! ] }"#;
//! let es = r#"//! atlas catalogue 1
//! { locale: "es", messages: [
//!   { key: "greeting", text: "Hola, {name}!" },
//!   { key: "files", one: "{count} fichero", other: "{count} ficheros" },
//! ] }"#;
//! let mut translator = Translator::new();
//! translator.insert(StringTable::parse("en.l10n.atl", en)?);
//! translator.insert(StringTable::parse("es.l10n.atl", es)?);
//!
//! let ana = [("name", "Ana")];
//! assert_eq!(translator.translate(&Locale::parse("en")?, "greeting", &ana)?, "Hello, Ana!");
//! assert_eq!(translator.translate(&Locale::parse("es")?, "greeting", &ana)?, "Hola, Ana!");
//! // es-MX has no table: it falls back to es, then to en.
//! assert_eq!(translator.translate(&Locale::parse("es-MX")?, "greeting", &ana)?, "Hola, Ana!");
//! assert_eq!(translator.translate_plural(&Locale::parse("es")?, "files", 1, &[])?, "1 fichero");
//! assert_eq!(translator.translate_plural(&Locale::parse("en")?, "files", 3, &[])?, "3 files");
//! # Ok(())
//! # }
//! ```
//!
//! A label binds a key to arguments and resolves through the translator. The pseudo-locale
//! renders the same message with accented letters, lengthened and in brackets, so a UI can be
//! checked for truncation before a translation exists; placeholders are kept:
//!
//! ```
//! # fn main() -> atlas_core::Result<()> {
//! use atlas_l10n::{Label, Locale, Translator};
//!
//! let mut translator = Translator::new();
//! translator.load("en.l10n.atl", r#"//! atlas catalogue 1
//! { locale: "en", messages: [ { key: "greeting", text: "Hello, {name}!" } ] }"#)?;
//! translator.load("es.l10n.atl", r#"//! atlas catalogue 1
//! { locale: "es", messages: [ { key: "greeting", text: "Hola, {name}!" } ] }"#)?;
//!
//! let mut label = Label::new("greeting").with_arg("name", "Ana");
//! assert_eq!(label.resolve(&translator, &Locale::parse("en")?), "Hello, Ana!");
//! assert_eq!(label.resolve(&translator, &Locale::parse("es")?), "Hola, Ana!");
//! // Eight visible characters, padded by three: "[" + accented text + "Ana!" + "~~~" + "]".
//! assert_eq!(
//!     label.resolve(&translator, &Locale::pseudo()),
//!     "[\u{124}\u{e9}\u{13c}\u{13c}\u{f6}, Ana!~~~]"
//! );
//! # Ok(())
//! # }
//! ```

mod diagnostics;
#[cfg(test)]
mod diagnostics_tests;
pub mod errors;
#[cfg(test)]
mod errors_tests;
mod label;
#[cfg(test)]
mod label_tests;
mod locale;
#[cfg(test)]
mod locale_tests;
mod pattern;
mod plural;
mod pseudo;
#[cfg(test)]
mod pseudo_tests;
mod table;
#[cfg(test)]
mod table_tests;
mod translator;
#[cfg(test)]
mod translator_tests;
#[cfg(test)]
mod version_tests;

pub use diagnostics::{hint_key, message_key, missing_codes, source_table, translate_diagnostic};
pub use label::Label;
pub use locale::Locale;
pub use plural::{cardinal, PluralCategory};
pub use table::{Message, StringTable};
pub use translator::Translator;
