//! Tests of stable identifiers and references.

use atlas_reflect::Value;

use crate::{
    check_references, index_ids, parse, references, rename_file_refs, resolve, to_text,
    ComposeLimits, Document, Limits, MemorySource, Reference, StableId, Target,
};

fn s(name: &str, value: Value) -> (String, Value) {
    (name.to_owned(), value)
}

fn text(t: &str) -> Value {
    Value::Str(t.to_owned())
}

fn entity(id: &str) -> Value {
    Value::Struct(vec![s("id", text(id)), s("name", text("x"))])
}

fn reference(target: &str) -> Value {
    Value::Struct(vec![s("ref", text(target))])
}

fn error(result: atlas_core::Result<impl std::fmt::Debug>) -> String {
    result.unwrap_err().to_string()
}

fn id(t: &str) -> StableId {
    StableId::parse(t).unwrap()
}

#[test]
fn good_identifiers_are_accepted() {
    for ok in [
        "ent_9q2x8",
        "mat_0a1b2c3d",
        "a_abcde",
        "abcdefgh_0123456789abcdef",
    ] {
        assert_eq!(id(ok).as_str(), ok);
    }
    assert_eq!(id("ent_9q2x8").prefix(), "ent");
    assert_eq!(id("abcdefgh_12345").prefix(), "abcdefgh");
}

#[test]
fn bad_identifiers_are_refused_with_the_reason() {
    let cases = [
        ("", "no underscore"),
        ("ent", "no underscore"),
        ("ent_", "5 to 16"),
        ("_9q2x8", "prefix"),
        ("Ent_9q2x8", "prefix"),
        ("ent_9Q2X8", "5 to 16 lowercase"),
        ("ent_abcd", "5 to 16"),
        ("abcdefghi_12345", "prefix"),
        ("ent_0123456789abcdefg", "5 to 16"),
        ("ent-9q2x8", "no underscore"),
        ("ent_9q2x8 ", "5 to 16 lowercase"),
        ("ent_9q_x8", "5 to 16 lowercase"),
        ("ent_9q2\u{e9}8", "5 to 16 lowercase"), // lang-ignore
        ("e1t_9q2x8", "prefix"),
    ];
    for (text, reason) in cases {
        let message = error(StableId::parse(text));
        assert!(message.contains("ATL-FORMAT-0018"), "{text}: {message}");
        assert!(message.contains(reason), "{text}: {message}");
    }
}

const PINNED: &str = "ent_g78p44xj1ftk";

#[test]
fn derived_identifiers_are_deterministic_valid_and_depend_on_both_inputs() {
    let a = StableId::derive("ent", b"scene/sun").unwrap();
    assert_eq!(a, StableId::derive("ent", b"scene/sun").unwrap());
    assert_ne!(a, StableId::derive("ent", b"scene/moon").unwrap());
    assert_ne!(a, StableId::derive("mat", b"scene/sun").unwrap());
    assert_eq!(a.prefix(), "ent");
    assert_eq!(a.as_str().len(), "ent_".len() + 12);
    assert_eq!(StableId::parse(a.as_str()).unwrap(), a);
    // The seed is hashed together with the prefix, not appended to it.
    assert_ne!(
        StableId::derive("ab", b"c").unwrap(),
        StableId::derive("a", b"bc").unwrap()
    );
    // Pinned: a change here renames every derived id in every document.
    assert_eq!(a.as_str(), PINNED);
    assert!(error(StableId::derive("Ent", b"x")).contains("ATL-FORMAT-0018"));
    assert!(error(StableId::derive("", b"x")).contains("ATL-FORMAT-0018"));
    assert!(error(StableId::derive("abcdefghi", b"x")).contains("ATL-FORMAT-0018"));
}

fn scene() -> Value {
    Value::Struct(vec![
        s("title", text("Test planet")),
        s(
            "entities",
            Value::List(vec![
                entity("ent_sun01"),
                Value::Struct(vec![
                    s("id", text("ent_flock")),
                    s("child", entity("ent_boid1")),
                ]),
                entity("rock1"), // a list key, not a stable id: ignored
                Value::Struct(vec![s("id", Value::UInt(7))]),
            ]),
        ),
    ])
}

#[test]
fn identifiers_are_found_anywhere_with_their_paths() {
    let index = index_ids("s.atl", &scene()).unwrap();
    let found: Vec<(&str, &str)> = index
        .0
        .iter()
        .map(|(id, path)| (id.as_str(), path.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            ("ent_boid1", "entities[1].child"),
            ("ent_flock", "entities[1]"),
            ("ent_sun01", "entities[0]"),
        ]
    );
}

#[test]
fn an_identifier_on_the_root_has_a_path_that_says_so() {
    let root = Value::Struct(vec![s("id", text("doc_root1"))]);
    let index = index_ids("s.atl", &root).unwrap();
    assert_eq!(index.0[&id("doc_root1")], "(the document)");
}

#[test]
fn a_repeated_identifier_names_both_places() {
    let value = Value::Struct(vec![
        s("a", entity("ent_sun01")),
        s(
            "b",
            Value::List(vec![entity("ent_other"), entity("ent_sun01")]),
        ),
    ]);
    let message = error(index_ids("s.atl", &value));
    assert!(message.contains("ATL-FORMAT-0019"), "{message}");
    assert!(message.contains("`ent_sun01`"), "{message}");
    assert!(
        message.contains("`a`") && message.contains("`b[1]`"),
        "{message}"
    );
}

#[test]
fn a_very_deep_value_is_walked_without_recursion() {
    let mut value = entity("ent_deep1");
    for _ in 0..3000 {
        value = Value::List(vec![value]);
    }
    let index = index_ids("s.atl", &value).unwrap();
    assert_eq!(index.0.len(), 1);
    assert!(references(&value).unwrap().is_empty());
}

#[test]
fn references_to_elements_and_files_are_listed_in_document_order() {
    let value = Value::Struct(vec![
        s("target", reference("ent_sun01")),
        s(
            "list",
            Value::List(vec![
                reference("assets/rock.material.atl"),
                Value::UInt(1),
                reference("ent_sun01"),
            ]),
        ),
        // Not references: more than one field, a non-text value.
        s(
            "other",
            Value::Struct(vec![s("ref", text("ent_sun01")), s("x", Value::UInt(1))]),
        ),
        s("odd", Value::Struct(vec![s("ref", Value::UInt(1))])),
        s("named", Value::Struct(vec![s("target", text("ent_sun01"))])),
        s("short", reference("rock.atl")),
        s("deep", reference("assets/rock")),
    ]);
    assert_eq!(
        references(&value).unwrap(),
        [
            Reference {
                path: "target".into(),
                target: Target::Id(id("ent_sun01")),
            },
            Reference {
                path: "list[0]".into(),
                target: Target::File("assets/rock.material.atl".into()),
            },
            Reference {
                path: "list[2]".into(),
                target: Target::Id(id("ent_sun01")),
            },
            Reference {
                path: "short".into(),
                target: Target::File("rock.atl".into()),
            },
            Reference {
                path: "deep".into(),
                target: Target::File("assets/rock".into()),
            },
        ]
    );
}

#[test]
fn a_file_reference_cannot_leave_the_project() {
    for bad in [
        "../outside.atl",
        "/abs.atl",
        "a\\b.atl",
        "c:/x.atl",
        "a//b.atl",
    ] {
        let value = Value::Struct(vec![s("m", reference(bad))]);
        let message = error(references(&value));
        assert!(message.contains("ATL-FORMAT-0011"), "{bad}: {message}");
    }
    // Text with no `/` or `.` must be an identifier: a mistyped one is not taken for a file.
    for bad in ["ent_", "Ent_sun01", "sun"] {
        let value = Value::Struct(vec![s("m", reference(bad))]);
        assert!(
            error(references(&value)).contains("ATL-FORMAT-0018"),
            "{bad}"
        );
    }
    // A path that goes through `..` and stays inside is fine and is kept as written.
    let value = Value::Struct(vec![s("m", reference("a/../b.atl"))]);
    assert_eq!(
        references(&value).unwrap()[0].target,
        Target::File("a/../b.atl".into())
    );
}

#[test]
fn references_must_resolve_to_an_identifier_of_the_document() {
    let Value::Struct(mut fields) = scene() else {
        unreachable!()
    };
    fields.push(s("look_at", reference("ent_boid1")));
    fields.push(s("asset", reference("assets/rock.material.atl"))); // files are not checked here
    let index = check_references("s.atl", &Value::Struct(fields.clone())).unwrap();
    assert_eq!(index.0.len(), 3);

    fields.push(s("lost", reference("ent_gone1")));
    let message = error(check_references("s.atl", &Value::Struct(fields)));
    assert!(message.contains("ATL-FORMAT-0020"), "{message}");
    assert!(
        message.contains("`lost`") && message.contains("`ent_gone1`"),
        "{message}"
    );
}

#[test]
fn a_reference_may_point_at_an_element_a_parent_defines() {
    let files = MemorySource(
        [
            (
                "base.scene.atl".to_owned(),
                "//! atlas scene 1\n{ sun: { id: \"ent_sun01\" } }\n".to_owned(),
            ),
            (
                "main.scene.atl".to_owned(),
                "//! atlas scene 1\nextends \"base.scene.atl\"\n{ camera: { id: \"ent_cam01\", look: { ref: \"ent_sun01\" } } }\n"
                    .to_owned(),
            ),
        ]
        .into(),
    );
    let document = resolve(
        &files,
        "main.scene.atl",
        &Limits::default(),
        &ComposeLimits::default(),
    )
    .unwrap();
    let index = check_references("main.scene.atl", &document.value).unwrap();
    assert_eq!(index.0.len(), 2);
}

#[test]
fn references_survive_the_text_round_trip() {
    let value = Value::Struct(vec![
        s("sun", entity("ent_sun01")),
        s("look", reference("ent_sun01")),
    ]);
    let document = Document::new("scene", 1, value);
    let written = to_text(&document).unwrap();
    assert!(written.contains("ref: \"ent_sun01\","), "{written}");
    let back = parse("s.atl", &written, &Limits::default()).unwrap();
    assert_eq!(back, document);
    assert_eq!(to_text(&back).unwrap(), written);
}

#[test]
fn moving_a_file_updates_the_paths_and_never_the_identifiers() {
    let mut value = Value::Struct(vec![
        s("a", reference("assets/rock.material.atl")),
        s("b", reference("assets/rock.material.atl.bak")),
        s("c", reference("ent_sun01")),
        s("d", entity("ent_sun01")),
        s(
            "e",
            Value::List(vec![reference("assets/rock.material.atl")]),
        ),
        s("f", text("assets/rock.material.atl")), // plain text, not a reference
    ]);
    let count = rename_file_refs(
        &mut value,
        "assets/rock.material.atl",
        "stone/rock.material.atl",
    );
    assert_eq!(count, 2);
    assert_eq!(
        value.field("a"),
        Some(&reference("stone/rock.material.atl"))
    );
    assert_eq!(
        value.field("b"),
        Some(&reference("assets/rock.material.atl.bak"))
    );
    assert_eq!(value.field("c"), Some(&reference("ent_sun01")));
    assert_eq!(value.field("d"), Some(&entity("ent_sun01")));
    assert_eq!(value.field("f"), Some(&text("assets/rock.material.atl")));
    assert_eq!(
        value.field("e"),
        Some(&Value::List(vec![reference("stone/rock.material.atl")]))
    );
}

#[test]
fn an_empty_reference_names_nothing() {
    let value = Value::Struct(vec![
        s("sun", entity("ent_sun01")),
        s("lever", reference("")),
        s(
            "all",
            Value::List(vec![reference(""), reference("ent_sun01")]),
        ),
    ]);
    let found = references(&value).unwrap();
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].path, "all[1]");
    let index = check_references("s.atl", &value).unwrap();
    assert_eq!(index.0.len(), 1);
    // Only the empty text: a blank one is a mistake.
    let message = error(references(&reference(" ")));
    assert!(message.contains("ATL-FORMAT-0018"), "{message}");
    let written = to_text(&Document::new("scene", 1, value.clone())).unwrap();
    let back = parse("s.atl", &written, &Limits::default()).unwrap();
    assert_eq!(back.value, value, "the empty link stays in the file");
}
