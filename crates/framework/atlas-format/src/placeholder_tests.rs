//! Tests of placeholders: elements of a type nobody knows keep their data.

use atlas_core::Severity;
use atlas_reflect::Value;

use crate::{
    find_placeholders, parse, placeholder_diagnostics, resolve, to_text, ComposeLimits, Limits,
    MemorySource, Placeholder,
};

const SCENE: &str = "//! atlas scene 1
{
  parts: [
    { id: \"p1\", type: \"Mystery\", power: 5, nested: { type: \"Deeper\", x: 1 } },
    { id: \"p2\", type: \"Light\", lux: 100 },
    { id: \"p3\", type: 7 },
    { id: \"p4\" },
  ],
  extra: { type: \"Ghost\" },
}
";

fn doc(text: &str) -> crate::Document {
    parse("s.atl", text, &Limits::default()).unwrap()
}

fn placeholder(path: &str, type_name: &str) -> Placeholder {
    Placeholder {
        path: path.into(),
        type_name: type_name.into(),
    }
}

#[test]
fn unknown_types_are_found_with_their_paths_in_document_order() {
    let value = doc(SCENE).value;
    assert_eq!(
        find_placeholders(&value, &["Light"]),
        [
            placeholder("parts[0]", "Mystery"),
            placeholder("parts[0].nested", "Deeper"),
            placeholder("extra", "Ghost"),
        ]
    );
    assert_eq!(
        find_placeholders(&value, &["Light", "Mystery", "Deeper", "Ghost"]),
        []
    );
    // Nothing is known: every typed element is a placeholder, but not a number or a missing type.
    assert_eq!(find_placeholders(&value, &[]).len(), 4);
}

#[test]
fn a_type_is_matched_whole_and_a_root_can_be_one() {
    let value = Value::Struct(vec![("type".into(), Value::Str("Light".into()))]);
    assert_eq!(
        find_placeholders(&value, &["Ligh", "Lights"]),
        [placeholder("(the document)", "Light")]
    );
    assert!(find_placeholders(&value, &["Light"]).is_empty());
}

#[test]
fn the_data_of_a_placeholder_survives_a_round_trip_unchanged() {
    let document = doc(SCENE);
    let written = to_text(&document).unwrap();
    assert_eq!(doc(&written), document);
    assert_eq!(to_text(&doc(&written)).unwrap(), written);
    assert!(written.contains("power: 5") && written.contains("type: \"Deeper\""));
}

#[test]
fn layers_can_still_edit_the_fields_of_a_placeholder() {
    let source = MemorySource(
        [
            ("base.atl".to_owned(), SCENE.to_owned()),
            (
                "main.atl".to_owned(),
                "//! atlas scene 1\nextends \"base.atl\"\n{ parts[p1].power: 9, parts[p1].added: true }\n"
                    .to_owned(),
            ),
        ]
        .into(),
    );
    let document = resolve(
        &source,
        "main.atl",
        &Limits::default(),
        &ComposeLimits::default(),
    )
    .unwrap();
    let Some(Value::List(parts)) = document.value.field("parts") else {
        panic!("a list of parts");
    };
    assert_eq!(parts[0].field("power"), Some(&Value::UInt(9)));
    assert_eq!(parts[0].field("added"), Some(&Value::Bool(true)));
    assert_eq!(parts[0].field("type"), Some(&Value::Str("Mystery".into())));
    assert_eq!(
        parts[0].field("nested").and_then(|n| n.field("x")),
        Some(&Value::UInt(1))
    );
    assert_eq!(find_placeholders(&document.value, &["Light"]).len(), 3);
}

#[test]
fn each_placeholder_is_a_warning_that_says_the_data_is_kept() {
    let found = find_placeholders(&doc(SCENE).value, &["Light"]);
    let diagnostics = placeholder_diagnostics("s.atl", &found);
    assert_eq!(diagnostics.len(), 3);
    for (diagnostic, expected) in diagnostics.iter().zip(&found) {
        assert_eq!(diagnostic.severity, Severity::Warning);
        let message = diagnostic.to_string();
        assert!(message.contains("ATL-FORMAT-0022"), "{message}");
        assert!(
            message.contains(&format!("`{}`", expected.path)),
            "{message}"
        );
        assert!(
            message.contains(&format!("`{}`", expected.type_name)),
            "{message}"
        );
        assert!(
            message.contains("`s.atl`") && message.contains("kept"),
            "{message}"
        );
    }
    assert!(placeholder_diagnostics("s.atl", &[]).is_empty());
}

#[test]
fn a_very_deep_value_is_searched_without_recursion() {
    let mut value = Value::Struct(vec![("type".into(), Value::Str("Deep".into()))]);
    for _ in 0..3000 {
        value = Value::List(vec![value]);
    }
    assert_eq!(find_placeholders(&value, &[]).len(), 1);
}
