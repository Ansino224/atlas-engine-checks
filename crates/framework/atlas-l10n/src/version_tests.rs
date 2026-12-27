//! Tests of the version counter: it moves on every successful load, replace and option change
//! (locale or pseudo), and never on a failed load.

use crate::{Locale, Translator};

const EN: &str = r#"//! atlas catalogue 1
{
  locale: "en",
  messages: [ { key: "menu.start", text: "Start" } ],
}
"#;

const ES: &str = r#"//! atlas catalogue 1
{
  locale: "es",
  messages: [ { key: "menu.start", text: "Empezar" } ],
}
"#;

#[test]
fn version_increments_on_successful_load() {
    let mut translator = Translator::new();
    let start = translator.version();
    translator.load("en.l10n.atl", EN).unwrap();
    assert_eq!(translator.version(), start + 1);
    translator.load("es.l10n.atl", ES).unwrap();
    assert_eq!(translator.version(), start + 2);
    // A replace of the same locale is a successful load too.
    translator.load("en.l10n.atl", EN).unwrap();
    assert_eq!(translator.version(), start + 3);
}

#[test]
fn version_does_not_change_on_failed_load() {
    let mut translator = Translator::new();
    translator.load("en.l10n.atl", EN).unwrap();
    let before = translator.version();
    let bad_key = "//! atlas catalogue 1\n{ locale: \"en\", messages: [ { key: \"Bad Key\", text: \"x\" } ] }";
    assert!(translator.load("bad.l10n.atl", bad_key).is_err());
    assert!(translator.load("junk.l10n.atl", "not a catalogue").is_err());
    assert_eq!(translator.version(), before);
}

#[test]
fn version_increments_on_locale_change() {
    let mut translator = Translator::new();
    let before = translator.version();
    translator.set_locale(Locale::parse("es").unwrap());
    assert_eq!(translator.version(), before + 1);
    assert_eq!(*translator.locale(), Locale::parse("es").unwrap());
    // Setting the same locale again is not a change.
    translator.set_locale(Locale::parse("es").unwrap());
    assert_eq!(translator.version(), before + 1);
    // The pseudo option changes what is rendered, so it counts too.
    translator.set_pseudo(true);
    assert_eq!(translator.version(), before + 2);
}
