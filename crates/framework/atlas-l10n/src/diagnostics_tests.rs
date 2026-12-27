//! Tests of translated diagnostics: the message and the registry hint by key, the fallback to
//! the English registry text, and the source catalogue of a registry.

use atlas_core::{define_errors, Diagnostic};

use crate::diagnostics::{
    hint_key, message_key, missing_codes, source_table, translate_diagnostic,
};
use crate::{Locale, StringTable, Translator};

define_errors! {
    REGISTRY;
    NOT_READY = "DEMO", 1, Usage, Error, "`{what}` is not ready", "Wait for it.";
    NO_HINT = "DEMO", 2, Content, Warning, "Nothing to say about {thing}", "";
    TWO_ARGS = "DEMO", 3, Usage, Error, "{a} is not {b}", "Check {a}.";
    BRACES = "DEMO", 4, Content, Error, "Bad value in `{key}`", "Write it as `gfx: { vsync: false }` or `}`.";
}

const ES: &str = r#"//! atlas catalogue 1
{
  locale: "es",
  messages: [
    { key: "diag.atl_demo_0001", text: "`{what}` no est\u{e1} listo" },
    { key: "diag.atl_demo_0001.hint", text: "Espera." },
    { key: "diag.atl_demo_0003", text: "{b} no es {a}" },
  ],
}
"#;

fn es() -> Locale {
    Locale::parse("es").unwrap()
}

fn translator() -> Translator {
    let mut translator = Translator::new();
    translator.load("es.l10n.atl", ES).unwrap();
    translator
}

fn not_ready() -> Diagnostic {
    Diagnostic::new(&NOT_READY, &[("what", "the mesh".to_owned())])
}

#[test]
fn the_message_and_the_registry_hint_are_translated_and_the_rest_is_kept() {
    let original = not_ready().with_context("tick", "7");
    let out = translate_diagnostic(&translator(), &es(), &original, REGISTRY);
    assert_eq!(out.message, "`the mesh` no est\u{e1} listo");
    assert_eq!(out.hints, ["Espera."]);
    assert_eq!(out.code, original.code);
    assert_eq!(out.args, original.args);
    assert_eq!(out.context, original.context);
    assert_eq!(out.severity, original.severity);
}

#[test]
fn a_code_without_a_translation_keeps_its_english_text() {
    let diagnostic = Diagnostic::new(&NO_HINT, &[("thing", "x".to_owned())]);
    let out = translate_diagnostic(&translator(), &es(), &diagnostic, REGISTRY);
    assert_eq!(out, diagnostic);
}

#[test]
fn an_empty_translator_changes_nothing() {
    let original = not_ready();
    let out = translate_diagnostic(&Translator::new(), &es(), &original, REGISTRY);
    assert_eq!(out, original);
}

#[test]
fn a_hint_that_was_replaced_by_the_caller_is_not_overwritten() {
    let original = not_ready();
    let custom = Diagnostic {
        hints: vec!["Try the other mesh.".to_owned()],
        ..original
    };
    let out = translate_diagnostic(&translator(), &es(), &custom, REGISTRY);
    assert_eq!(out.hints, ["Try the other mesh."]);
    assert_eq!(out.message, "`the mesh` no est\u{e1} listo");
}

#[test]
fn arguments_are_placed_where_the_translation_puts_them() {
    let diagnostic = Diagnostic::new(
        &TWO_ARGS,
        &[("a", "red".to_owned()), ("b", "blue".to_owned())],
    );
    let out = translate_diagnostic(&translator(), &es(), &diagnostic, REGISTRY);
    assert_eq!(out.message, "blue no es red");
    assert_eq!(
        out.hints,
        ["Check {a}."],
        "no hint key: the registry hint stays as it was"
    );
}

#[test]
fn a_translation_that_needs_an_argument_the_diagnostic_lacks_keeps_the_english_text() {
    let missing = Diagnostic::new(&TWO_ARGS, &[("a", "red".to_owned())]);
    let out = translate_diagnostic(&translator(), &es(), &missing, REGISTRY);
    assert_eq!(out.message, missing.message);
}

#[test]
fn the_source_catalogue_has_a_message_per_code_and_a_hint_where_there_is_one() {
    let table = source_table(REGISTRY).unwrap();
    assert_eq!(
        table.len(),
        4 + 3,
        "four messages and the hints of three codes"
    );
    assert!(table.get(&message_key(&NO_HINT.code)).is_some());
    assert!(table.get(&hint_key(&NO_HINT.code)).is_none());
    assert_eq!(message_key(&NOT_READY.code), "diag.atl_demo_0001");
    assert_eq!(hint_key(&NOT_READY.code), "diag.atl_demo_0001.hint");
    let text = table.to_text().unwrap();
    assert_eq!(StringTable::parse("en.l10n.atl", &text).unwrap(), table);
}

#[test]
fn the_source_catalogue_translates_to_itself() {
    let mut translator = Translator::new();
    translator.insert(source_table(REGISTRY).unwrap());
    let en = Locale::parse("en").unwrap();
    let diagnostic = not_ready();
    assert_eq!(
        translate_diagnostic(&translator, &en, &diagnostic, REGISTRY),
        diagnostic
    );
}

#[test]
fn missing_codes_lists_what_a_table_lacks() {
    let table = StringTable::parse("es.l10n.atl", ES).unwrap();
    let missing = missing_codes(&table, REGISTRY);
    assert_eq!(missing, [NO_HINT.code, BRACES.code]);
    let full = source_table(REGISTRY).unwrap();
    assert!(missing_codes(&full, REGISTRY).is_empty());
}

#[test]
fn braces_that_are_not_placeholders_are_shown_as_they_are() {
    let table = source_table(REGISTRY).unwrap();
    let mut translator = Translator::new();
    translator.insert(table);
    let en = Locale::parse("en").unwrap();
    let diagnostic = Diagnostic::new(&BRACES, &[("key", "gfx".to_owned())]);
    let out = translate_diagnostic(&translator, &en, &diagnostic, REGISTRY);
    assert_eq!(out.hints, ["Write it as `gfx: { vsync: false }` or `}`."]);
    assert_eq!(out.message, "Bad value in `gfx`");
}

#[test]
fn escaping_keeps_placeholders_and_text_without_braces() {
    use crate::diagnostics::as_message_source;
    assert_eq!(as_message_source("plain"), "plain");
    assert_eq!(as_message_source("`{what}` is {a_1}"), "`{what}` is {a_1}");
    assert_eq!(as_message_source("{ x: 1 }"), "{{ x: 1 }}");
    assert_eq!(as_message_source("{}"), "{{}}");
    assert_eq!(
        as_message_source("open { never closed"),
        "open {{ never closed"
    );
    assert_eq!(as_message_source("a } b"), "a }} b");
}
