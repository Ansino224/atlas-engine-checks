//! Tests of the translator: locale choice, fallback, arguments, plurals and missing keys.

use atlas_core::AtlasError;
use proptest::prelude::*;

use crate::{cardinal, Locale, Message, PluralCategory, StringTable, Translator};

const EN: &str = r#"//! atlas catalogue 1
{
  locale: "en",
  messages: [
    { key: "menu.start", text: "Start" },
    { key: "only.en", text: "Only in English" },
    { key: "greeting", text: "Hello, {name}!" },
    { key: "files", one: "{count} file", other: "{count} files" },
    { key: "items", other: "{count} items" },
  ],
}
"#;

const ES: &str = r#"//! atlas catalogue 1
{
  locale: "es",
  messages: [
    { key: "menu.start", text: "Empezar" },
    { key: "greeting", text: "Hola, {name}!" },
    { key: "files", one: "{count} fichero", other: "{count} ficheros" },
  ],
}
"#;

const ES_MX: &str = r#"//! atlas catalogue 1
{
  locale: "es-MX",
  messages: [
    { key: "greeting", text: "Hola, {name}, amigo!" },
  ],
}
"#;

fn code(error: &AtlasError) -> String {
    error.code().to_string()
}

fn loc(text: &str) -> Locale {
    Locale::parse(text).unwrap()
}

fn translator() -> Translator {
    let mut translator = Translator::new();
    for text in [EN, ES, ES_MX] {
        translator.insert(StringTable::parse("catalogue.l10n.atl", text).unwrap());
    }
    translator
}

#[test]
fn translator_uses_requested_locale() {
    let translator = translator();
    let name = [("name", "Ana")];
    assert_eq!(
        translator.translate(&loc("en"), "greeting", &name).unwrap(),
        "Hello, Ana!"
    );
    assert_eq!(
        translator.translate(&loc("es"), "greeting", &name).unwrap(),
        "Hola, Ana!"
    );
    assert_eq!(
        translator
            .translate(&loc("es-MX"), "greeting", &name)
            .unwrap(),
        "Hola, Ana, amigo!"
    );
}

#[test]
fn translator_falls_back_language_then_en() {
    let translator = translator();
    // es-MX has no menu.start: its language table es has it.
    assert_eq!(
        translator
            .translate(&loc("es-MX"), "menu.start", &[])
            .unwrap(),
        "Empezar"
    );
    // only.en exists only in en: es and es-MX reach it.
    assert_eq!(
        translator.translate(&loc("es-MX"), "only.en", &[]).unwrap(),
        "Only in English"
    );
    assert_eq!(
        translator.translate(&loc("es"), "only.en", &[]).unwrap(),
        "Only in English"
    );

    // A locale without a table of its own, and no table for its language, uses en.
    let mut english_only = Translator::new();
    english_only.insert(StringTable::parse("en.l10n.atl", EN).unwrap());
    assert_eq!(
        english_only
            .translate(&loc("es-MX"), "menu.start", &[])
            .unwrap(),
        "Start"
    );
}

#[test]
fn missing_key_is_coded_error_and_displays_key() {
    let translator = translator();
    let error = translator
        .translate(&loc("es"), "no.such.key", &[])
        .expect_err("a missing key is an error");
    assert_eq!(code(&error), "ATL-L10N-0003");
    assert_eq!(
        translator.display(&loc("es"), "no.such.key", &[]),
        "no.such.key"
    );
    assert_eq!(translator.display(&loc("es"), "menu.start", &[]), "Empezar");
}

#[test]
fn named_arguments_are_substituted() {
    let translator = translator();
    assert_eq!(
        translator
            .translate(&loc("en"), "greeting", &[("name", "Ana")])
            .unwrap(),
        "Hello, Ana!"
    );
    // A name may start with an underscore and carry digits.
    assert!(Message::text("{_first} {first_2}").is_ok());

    // The order of the arguments does not matter; a name may repeat in one message.
    let mut table = StringTable::new(loc("en"));
    table
        .insert("pair", Message::text("{a} and {b} and {a}").unwrap())
        .unwrap();
    let mut pair = Translator::new();
    pair.insert(table);
    assert_eq!(
        pair.translate(&loc("en"), "pair", &[("b", "2"), ("a", "1")])
            .unwrap(),
        "1 and 2 and 1"
    );
}

#[test]
fn unknown_or_unclosed_placeholder_is_coded_error() {
    for bad in [
        "Hola {name",
        "Hola }",
        "Hola {}",
        "Hola {na me}",
        "Hola {1st}",
        "Hola {name}}",
    ] {
        let error = Message::text(bad).expect_err(bad);
        assert_eq!(code(&error), "ATL-L10N-0006", "{bad}");
    }
    // A placeholder whose argument is not given is a coded error at lookup.
    let error = translator()
        .translate(&loc("es"), "greeting", &[])
        .expect_err("no argument name");
    assert_eq!(code(&error), "ATL-L10N-0007");
    // Doubled braces are literal braces, not placeholders.
    let mut table = StringTable::new(loc("en"));
    table
        .insert("literal", Message::text("{{name}} {{ok}}").unwrap())
        .unwrap();
    let mut literal = Translator::new();
    literal.insert(table);
    assert_eq!(
        literal
            .translate(&loc("en"), "literal", &[("name", "x")])
            .unwrap(),
        "{name} {ok}"
    );
}

#[test]
fn plural_en_one_and_other() {
    let en = loc("en");
    assert_eq!(cardinal(&en, 1), PluralCategory::One);
    assert_eq!(cardinal(&en, -1), PluralCategory::One);
    assert_eq!(cardinal(&en, 0), PluralCategory::Other);
    assert_eq!(cardinal(&en, 2), PluralCategory::Other);

    let translator = translator();
    assert_eq!(
        translator.translate_plural(&en, "files", 1, &[]).unwrap(),
        "1 file"
    );
    assert_eq!(
        translator.translate_plural(&en, "files", 0, &[]).unwrap(),
        "0 files"
    );
    assert_eq!(
        translator.translate_plural(&en, "files", 12, &[]).unwrap(),
        "12 files"
    );
    // A plural message without `one` uses `other` for every count.
    assert_eq!(
        translator.translate_plural(&en, "items", 1, &[]).unwrap(),
        "1 items"
    );
}

#[test]
fn plural_es_one_and_other() {
    let es = loc("es");
    assert_eq!(cardinal(&es, 1), PluralCategory::One);
    assert_eq!(cardinal(&es, 0), PluralCategory::Other);
    assert_eq!(cardinal(&es, 5), PluralCategory::Other);

    let translator = translator();
    assert_eq!(
        translator.translate_plural(&es, "files", 1, &[]).unwrap(),
        "1 fichero"
    );
    assert_eq!(
        translator.translate_plural(&es, "files", 0, &[]).unwrap(),
        "0 ficheros"
    );
    assert_eq!(
        translator.translate_plural(&es, "files", 5, &[]).unwrap(),
        "5 ficheros"
    );
}

proptest! {
    #[test]
    fn braces_in_arguments_never_change_other_placeholders(first in "\\PC*", second in "\\PC*") {
        let mut table = StringTable::new(loc("en"));
        table.insert("two", Message::text("<{first}|{second}>").unwrap()).unwrap();
        let mut translator = Translator::new();
        translator.insert(table);
        let out = translator
            .translate(&loc("en"), "two", &[("first", &first), ("second", &second)])
            .unwrap();
        prop_assert_eq!(out, format!("<{first}|{second}>"));
    }
}
