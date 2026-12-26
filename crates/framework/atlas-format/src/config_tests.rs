//! Tests of parameter files.

use std::collections::BTreeMap;

use atlas_config::{boot_config, boot_specs, Config, Layer, Spec, Value as Param};
use atlas_reflect::Value;

use super::{config_document, config_entries, config_text, load_config};
use crate::{parse, Document, Limits};

fn specs() -> Vec<Spec> {
    vec![
        Spec::new("engine.threads", 4_i64).range(1.0, 64.0),
        Spec::new("gfx.quality", "high").choices(&["low", "high"]),
        Spec::new("gfx.vsync", true),
        Spec::new("sim.tick_rate", 60.0).range(1.0, 1000.0),
        Spec::new("sim.gravity.y", -9.8),
        Spec::new("note", "none"),
    ]
}

fn config() -> Config {
    Config::new(specs()).unwrap()
}

fn load(c: &mut Config, layer: Layer, text: &str) -> atlas_core::Result<()> {
    load_config(c, layer, "game.config.atl", text, &Limits::default())
}

fn doc(body: &str) -> String {
    format!("//! atlas config 1\n{body}\n")
}

fn code(error: &atlas_core::AtlasError) -> String {
    error.to_string()
}

#[test]
fn nested_structs_set_dotted_keys_in_the_layer() {
    let mut c = config();
    load(
        &mut c,
        Layer::Project,
        &doc("{ engine: { threads: 6 }, gfx: { quality: \"low\", vsync: false }, sim: { gravity: { y: -3.5 } } }"),
    )
    .unwrap();
    assert_eq!(c.get_int("engine.threads"), Some(6));
    assert_eq!(c.get_text("gfx.quality"), Some("low"));
    assert_eq!(c.get_bool("gfx.vsync"), Some(false));
    assert_eq!(c.get_float("sim.gravity.y"), Some(-3.5));
    assert_eq!(c.provenance("engine.threads"), Some(Some(Layer::Project)));
    assert_eq!(
        c.get_text("note"),
        Some("none"),
        "keys that are absent keep their default"
    );
}

#[test]
fn an_integer_is_accepted_for_a_real_parameter_and_comments_are_ignored() {
    let mut c = config();
    load(
        &mut c,
        Layer::User,
        &doc("// tuned by hand\n{ sim: { tick_rate: 120 } }"),
    )
    .unwrap();
    assert_eq!(c.get_float("sim.tick_rate"), Some(120.0));
}

#[test]
fn a_file_is_applied_entirely_or_not_at_all() {
    let mut c = config();
    let error = load(
        &mut c,
        Layer::User,
        &doc("{ gfx: { vsync: false }, engine: { threads: 9999 } }"),
    )
    .unwrap_err();
    assert!(code(&error).contains("engine.threads"), "{error}");
    assert_eq!(
        c.get_bool("gfx.vsync"),
        Some(true),
        "the valid entry was not applied"
    );
    let error = load(&mut c, Layer::User, &doc("{ gfx: { typo: 1 } }")).unwrap_err();
    assert!(code(&error).contains("ATL-CFG-0001"), "{error}");
}

#[test]
fn files_that_are_not_parameter_files_are_refused_with_a_reason() {
    let mut c = config();
    let refused = |c: &mut Config, text: &str, reason: &str| {
        let error = load(c, Layer::User, text).unwrap_err().to_string();
        assert!(
            error.contains("ATL-FORMAT-0009") && error.contains(reason),
            "{text:?}: {error}"
        );
    };
    refused(&mut c, "//! atlas scene 1\n{}\n", "is a `scene`");
    refused(&mut c, &doc("[1, 2]"), "not a struct");
    refused(&mut c, &doc("5"), "not a struct");
    refused(
        &mut c,
        &doc("{ gfx: { quality: null } }"),
        "`gfx.quality` is null",
    );
    refused(
        &mut c,
        &doc("{ engine: { threads: [1, 2] } }"),
        "`engine.threads` is a list",
    );
    refused(&mut c, &doc("{ gfx: {} }"), "`gfx` is an empty struct");
    refused(
        &mut c,
        &doc("{ engine: { threads: 18446744073709551615 } }"),
        "above the largest",
    );
    // Syntax errors keep their own codes and spans.
    let error = load(&mut c, Layer::User, &doc("{ gfx: { vsync: } }")).unwrap_err();
    assert!(code(&error).contains("ATL-FORMAT-0001"), "{error}");
    assert!(
        load(&mut c, Layer::User, &doc("{}")).is_ok(),
        "an empty file changes nothing"
    );
}

#[test]
fn entries_flatten_in_key_order() {
    let document = parse(
        "t",
        &doc("{ b: { y: 2, x: 1 }, a: true }"),
        &Limits::default(),
    )
    .unwrap();
    let entries = config_entries(&document, "t").unwrap();
    let keys: Vec<&str> = entries.keys().map(String::as_str).collect();
    assert_eq!(keys, ["a", "b.x", "b.y"]);
    assert_eq!(entries["b.y"], Param::Int(2));
}

fn entries(items: &[(&str, Param)]) -> BTreeMap<String, Param> {
    items
        .iter()
        .map(|(k, v)| ((*k).to_owned(), v.clone()))
        .collect()
}

#[test]
fn entries_round_trip_through_text() {
    let original = entries(&[
        ("engine.threads", Param::Int(6)),
        ("gfx.quality", Param::Text("lo\"w".into())),
        ("gfx.vsync", Param::Bool(false)),
        ("sim.tick_rate", Param::Float(120.5)),
        ("sim.gravity.y", Param::Float(-9.81)),
        ("temperature", Param::Int(-40)),
    ]);
    let text = config_text(&original, "t").unwrap();
    assert!(text.starts_with("//! atlas config 1\n{\n"), "{text}");
    let document = parse("t", &text, &Limits::default()).unwrap();
    assert_eq!(config_entries(&document, "t").unwrap(), original);
    // Canonical: writing what was read gives the same text.
    assert_eq!(crate::to_text(&document).unwrap(), text);
}

#[test]
fn keys_that_cannot_be_a_nested_struct_are_refused() {
    let refused = |items: &[(&str, Param)], reason: &str| {
        let error = config_text(&entries(items), "t").unwrap_err().to_string();
        assert!(error.contains(reason), "{items:?}: {error}");
    };
    refused(
        &[("a", Param::Int(1)), ("a.b", Param::Int(2))],
        "goes below a key that holds a value",
    );
    refused(&[("a..b", Param::Int(1))], "empty segment");
    refused(&[("", Param::Int(1))], "empty segment");
    refused(&[("gfx.my-key", Param::Int(1))], "is not an identifier");
    refused(&[("1st", Param::Int(1))], "is not an identifier");
}

#[test]
fn boot_parameters_can_come_from_a_file() {
    let mut c = Config::new(boot_specs()).unwrap();
    load(
        &mut c,
        Layer::Project,
        &doc("{ boot: { rate_hz: 120, seed: 7, profile: \"headless\", clock: \"simulated\" } }"),
    )
    .unwrap();
    let boot = boot_config(&c);
    assert_eq!(boot.rate_hz, 120);
    assert_eq!(boot.seed, 7);
    assert_eq!(boot.profile.to_string(), "headless");
}

#[test]
fn a_document_builds_the_expected_struct() {
    let document = config_document(
        &entries(&[("a.b", Param::Int(3)), ("a.c", Param::Bool(true))]),
        "t",
    )
    .unwrap();
    assert_eq!(
        document,
        Document::new(
            "config",
            1,
            Value::Struct(vec![(
                "a".into(),
                Value::Struct(vec![
                    ("b".into(), Value::UInt(3)),
                    ("c".into(), Value::Bool(true)),
                ])
            )])
        )
    );
}

#[test]
fn a_leaf_cannot_replace_a_struct_even_if_entries_arrive_unsorted() {
    // `config_document` walks a sorted map, so a prefix always comes first; `insert` still
    // refuses the opposite order instead of overwriting.
    let mut level = vec![(
        "a".to_owned(),
        Value::Struct(vec![("b".into(), Value::Bool(true))]),
    )];
    let error = super::insert(&mut level, "a", &["a"], Value::Bool(false), "t")
        .unwrap_err()
        .to_string();
    assert!(error.contains("also the prefix of another key"), "{error}");
}
