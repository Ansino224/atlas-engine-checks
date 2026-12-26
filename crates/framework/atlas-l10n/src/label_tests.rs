//! Tests of label binding: arguments, the cache keyed by version and locale, the key shown for a
//! missing key, and the pseudo option through a label.

use proptest::prelude::*;

use crate::{Label, Locale, Translator};

const EN: &str = r#"//! atlas catalogue 1
{
  locale: "en",
  messages: [
    { key: "menu.start", text: "Start" },
    { key: "greeting", text: "Hello, {name}!" },
  ],
}
"#;

const EN_RENAMED: &str = r#"//! atlas catalogue 1
{
  locale: "en",
  messages: [
    { key: "menu.start", text: "Begin" },
    { key: "greeting", text: "Hello, {name}!" },
  ],
}
"#;

const ES: &str = r#"//! atlas catalogue 1
{
  locale: "es",
  messages: [
    { key: "menu.start", text: "Empezar" },
    { key: "greeting", text: "Hola, {name}!" },
  ],
}
"#;

fn translator() -> Translator {
    let mut translator = Translator::new();
    translator.load("en.l10n.atl", EN).unwrap();
    translator.load("es.l10n.atl", ES).unwrap();
    translator
}

fn en() -> Locale {
    Locale::parse("en").unwrap()
}

fn es() -> Locale {
    Locale::parse("es").unwrap()
}

#[test]
fn label_resolves_with_arguments() {
    let translator = translator();
    let mut english = Label::new("greeting").with_arg("name", "Ana");
    assert_eq!(english.resolve(&translator, &en()), "Hello, Ana!");
    let mut spanish = Label::new("greeting").with_arg("name", "Ana");
    assert_eq!(spanish.resolve(&translator, &es()), "Hola, Ana!");
}

#[test]
fn label_caches_until_version_changes() {
    let mut translator = translator();
    let mut label = Label::new("menu.start");
    assert_eq!(label.resolve(&translator, &en()), "Start");
    assert_eq!(label.resolve(&translator, &en()), "Start");
    assert_eq!(label.resolutions(), 1);
    // A reload moves the version: the label resolves again and shows the new text.
    translator.load("en.l10n.atl", EN_RENAMED).unwrap();
    assert_eq!(label.resolve(&translator, &en()), "Begin");
    assert_eq!(label.resolutions(), 2);
}

#[test]
fn label_reresolves_after_locale_change() {
    let translator = translator();
    let mut label = Label::new("menu.start");
    assert_eq!(label.resolve(&translator, &en()), "Start");
    // The version does not move here: only the locale does, and the cache must follow it.
    assert_eq!(label.resolve(&translator, &es()), "Empezar");
    assert_eq!(label.resolutions(), 2);
    assert_eq!(label.resolve(&translator, &en()), "Start");
    assert_eq!(label.resolutions(), 3);
}

#[test]
fn label_with_missing_key_displays_the_key() {
    let translator = translator();
    let mut label = Label::new("settings.missing.key");
    assert_eq!(label.resolve(&translator, &en()), "settings.missing.key");
}

#[test]
fn label_follows_the_pseudo_option() {
    let mut translator = translator();
    translator.set_pseudo(true);
    let mut label = Label::new("greeting").with_arg("name", "Ana");
    let text = label.resolve(&translator, &en()).to_owned();
    assert!(text.starts_with('[') && text.contains("Ana"));
    assert!(!text.contains("Hello"));
}

proptest! {
    #[test]
    fn label_never_panics_on_arbitrary_keys_and_values(
        key in "\\PC{0,60}",
        value in "\\PC{0,60}",
        pseudo in any::<bool>(),
    ) {
        let mut translator = translator();
        translator.set_pseudo(pseudo);
        let mut label = Label::new(&key).with_arg("name", &value);
        let text = label.resolve(&translator, &en()).to_owned();
        prop_assert_eq!(text, translator.display(&en(), &key, &[("name", value.as_str())]));
    }
}
