//! Tests of the catalogue documents: canonical text, shape errors, duplicates, fuzz-lite.

use atlas_core::AtlasError;
use proptest::prelude::*;

use crate::{Locale, Message, StringTable};

const CATALOGUE: &str = r#"//! atlas catalogue 1
{
  locale: "es",
  messages: [
    { key: "menu.start", text: "Empezar" },
    { key: "files", one: "{count} fichero", other: "{count} ficheros" },
  ],
}
"#;

fn code(error: &AtlasError) -> String {
    error.code().to_string()
}

#[test]
fn table_roundtrip_is_canonical() {
    let table = StringTable::parse("es.l10n.atl", CATALOGUE).unwrap();
    assert_eq!(table.locale().to_string(), "es");
    assert_eq!(table.len(), 2);
    assert_eq!(
        table.get("menu.start"),
        Some(&Message::text("Empezar").unwrap())
    );

    let text = table.to_text().unwrap();
    let again = StringTable::parse("es.l10n.atl", &text).unwrap();
    assert_eq!(again, table);
    assert_eq!(again.to_text().unwrap(), text);

    // The key order of the source does not change the canonical text: keys are written sorted.
    let shuffled = r#"//! atlas catalogue 1
{ locale: "es", messages: [ { key: "files", one: "{count} fichero", other: "{count} ficheros" }, { key: "menu.start", text: "Empezar" } ] }
"#;
    assert_eq!(
        StringTable::parse("es.l10n.atl", shuffled)
            .unwrap()
            .to_text()
            .unwrap(),
        text
    );
}

#[test]
fn duplicate_key_in_table_is_coded_error() {
    let text = r#"//! atlas catalogue 1
{ locale: "es", messages: [ { key: "menu.start", text: "Empezar" }, { key: "menu.start", text: "Iniciar" } ] }
"#;
    let error = StringTable::parse("es.l10n.atl", text).expect_err("a key is defined twice");
    assert_eq!(code(&error), "ATL-L10N-0005");

    let mut table = StringTable::new(Locale::parse("es").unwrap());
    table
        .insert("menu.start", Message::text("Empezar").unwrap())
        .unwrap();
    let error = table
        .insert("menu.start", Message::text("Iniciar").unwrap())
        .expect_err("duplicate");
    assert_eq!(code(&error), "ATL-L10N-0005");
}

#[test]
fn table_shape_errors_are_coded() {
    for text in [
        "//! atlas catalogue 1\n{ messages: [] }\n",
        "//! atlas catalogue 1\n{ locale: \"es\", messages: [], extra: 1 }\n",
        "//! atlas catalogue 1\n{ locale: \"es\", messages: [ { key: \"Menu Start\", text: \"x\" } ] }\n",
        "//! atlas catalogue 1\n{ locale: \"es\", messages: [ { key: \"a\" } ] }\n",
        "//! atlas catalogue 1\n{ locale: \"es\", messages: [ { key: \"a\", text: 3 } ] }\n",
        "//! atlas catalogue 1\n{ locale: \"es\", messages: [ { key: \"a\", other: \"x\", text: \"y\" } ] }\n",
        "//! atlas catalogue 2\n{ locale: \"es\", messages: [] }\n",
        "//! atlas config 1\n{ locale: \"es\", messages: [] }\n",
    ] {
        let error = StringTable::parse("bad.l10n.atl", text).expect_err(text);
        assert_eq!(code(&error), "ATL-L10N-0004", "{text}");
    }
    let error = StringTable::parse(
        "bad.l10n.atl",
        "//! atlas catalogue 1\n{ locale: \"fr\", messages: [] }\n",
    )
    .expect_err("french is not supported");
    assert_eq!(code(&error), "ATL-L10N-0002");
}

proptest! {
    #[test]
    fn arbitrary_text_as_table_never_panics(text in "\\PC*") {
        let _ = StringTable::parse("fuzz.l10n.atl", &text);
    }

    #[test]
    fn damaged_table_never_panics(cut in 0usize..256, inserted in "\\PC{0,4}") {
        let at = cut.min(CATALOGUE.len());
        let mut damaged = CATALOGUE[..at].to_owned();
        damaged.push_str(&inserted);
        damaged.push_str(&CATALOGUE[at..]);
        let _ = StringTable::parse("fuzz.l10n.atl", &damaged);
    }
}
