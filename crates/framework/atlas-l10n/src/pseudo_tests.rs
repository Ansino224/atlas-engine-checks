//! Tests of the pseudo-locale: placeholders, escaped braces, expansion, and the laws of the
//! transform (determinism, no panic on any text, the same placeholders in the same order).

use proptest::prelude::*;

use crate::pattern::Pattern;
use crate::pseudo::pseudo_source;
use crate::{Locale, StringTable, Translator};

const EN: &str = r#"//! atlas catalogue 1
{
  locale: "en",
  messages: [
    { key: "greeting", text: "Hello, {name}!" },
  ],
}
"#;

fn argument_names(source: &str) -> Vec<String> {
    Pattern::parse(source).unwrap().argument_names()
}

#[test]
fn pseudo_locale_keeps_placeholders_untouched() {
    let input = "Hello, {name}! You have {count} new files.";
    let out = pseudo_source(input);
    assert_eq!(argument_names(&out), ["name", "count"]);
    assert!(out.contains("{name}") && out.contains("{count}"));
    // The words around them are changed.
    assert!(!out.contains("Hello"));
}

#[test]
fn pseudo_locale_keeps_escaped_braces() {
    let out = pseudo_source("Use {{name}} as a literal.");
    let pattern = Pattern::parse(&out).unwrap();
    // The pair stays escaped: no placeholder appears, and the rendered text has braces.
    assert!(pattern.argument_names().is_empty());
    let rendered = pattern.format("key", &[]).unwrap();
    assert!(rendered.contains('{') && rendered.contains('}'));
    // The letters inside the braces are accented like the rest of the text.
    assert!(!rendered.contains("name"));
}

#[test]
fn pseudo_locale_lengthens_text_by_about_thirty_percent() {
    let source = "The quick brown fox jumps over the lazy dog, again and again.";
    let out = pseudo_source(source);
    let length = source.chars().count();
    // The output is the text, lengthened, between one bracket on each side.
    let body = out.chars().count() - 2;
    assert!(
        (125..=140).contains(&(body * 100 / length)),
        "body {body} of {length} is not about 130 percent"
    );
}

#[test]
fn pseudo_locale_is_deterministic_and_idempotent_on_ascii_only_input_once_applied() {
    let source = "Save {name} as {{draft}}: {count} files";
    let once = pseudo_source(source);
    assert_eq!(once, pseudo_source(source));
    // Applying the transform to its own output does not panic and keeps the placeholders.
    let twice = pseudo_source(&once);
    assert_eq!(argument_names(&twice), ["name", "count"]);
    assert!(Pattern::parse(&twice).is_ok());
}

#[test]
fn pseudo_locale_renders_the_english_text_pseudo_localised() {
    let mut translator = Translator::new();
    translator.insert(StringTable::parse("en.l10n.atl", EN).unwrap());
    let name = [("name", "Ana")];
    let text = translator
        .translate(&Locale::pseudo(), "greeting", &name)
        .unwrap();
    assert!(text.starts_with('[') && text.ends_with(']'));
    // The argument value is data: it is inserted as it is.
    assert!(text.contains("Ana"));
    assert!(!text.contains("Hello"));
}

#[test]
fn pseudo_option_renders_every_locale_through_the_transform() {
    let mut translator = Translator::new();
    translator.insert(StringTable::parse("en.l10n.atl", EN).unwrap());
    translator.set_pseudo(true);
    let name = [("name", "Ana")];
    let text = translator
        .translate(&Locale::parse("en").unwrap(), "greeting", &name)
        .unwrap();
    assert!(text.starts_with('[') && text.contains("Ana"));
    assert!(!text.contains("Hello"));
}

#[derive(Debug, Clone)]
enum Piece {
    Text(String),
    Arg(String),
}

fn piece() -> impl Strategy<Value = Piece> {
    prop_oneof![
        "[A-Za-z ,.!?0-9]{0,12}".prop_map(Piece::Text),
        "[a-z][a-z_0-9]{0,6}".prop_map(Piece::Arg),
    ]
}

proptest! {
    #[test]
    fn pseudo_keeps_the_same_placeholders_in_the_same_order(
        pieces in prop::collection::vec(piece(), 0..10)
    ) {
        let mut source = String::new();
        let mut expected = Vec::new();
        for piece in &pieces {
            match piece {
                Piece::Text(text) => source.push_str(text),
                Piece::Arg(name) => {
                    source.push('{');
                    source.push_str(name);
                    source.push('}');
                    expected.push(name.clone());
                }
            }
        }
        let out = pseudo_source(&source);
        prop_assert_eq!(argument_names(&out), expected);
    }

    #[test]
    fn pseudo_source_never_panics_on_arbitrary_text(text in "\\PC{0,200}") {
        let _ = pseudo_source(&text);
    }

    #[test]
    fn pseudo_of_any_parsed_pattern_never_panics(text in "\\PC{0,120}") {
        if let Ok(pattern) = Pattern::parse(&text) {
            if let Ok(pseudo) = pattern.pseudo() {
                let _ = pseudo.format("key", &[]);
            }
        }
    }
}
