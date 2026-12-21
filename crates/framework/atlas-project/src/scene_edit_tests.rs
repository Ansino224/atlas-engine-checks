//! Property paths, lists inside entities and nested values: what `scene.entity.set` and
//! `scene.entity.create` accept and refuse.

use atlas_reflect::Value;

use crate::scene_edit::{parse_path, PathStep};
use crate::scene_rig::{code, obj, text, Rig};

fn list(items: &[Value]) -> Value {
    Value::List(items.to_vec())
}

fn power(n: u64) -> Value {
    obj(&[("power", Value::UInt(n))])
}

/// An entity with `parts: [ { power: 1 }, { power: 2 } ]` and `tags: [ 7, 8, 9 ]`.
fn rig_with_lists() -> (Rig, String) {
    let mut rig = Rig::new();
    let fields = obj(&[
        ("parts", list(&[power(1), power(2)])),
        (
            "tags",
            list(&[Value::UInt(7), Value::UInt(8), Value::UInt(9)]),
        ),
    ]);
    let done = rig
        .run(
            "scene.entity.create",
            &[("name", text("Rack")), ("fields", fields)],
        )
        .unwrap();
    let id = match done.value.field("id") {
        Some(Value::Str(id)) => id.clone(),
        other => panic!("no id: {other:?}"),
    };
    (rig, id)
}

fn field_of(rig: &mut Rig, id: &str, name: &str) -> Value {
    let got = rig.run("scene.get", &[("id", text(id))]).unwrap();
    got.value
        .field("fields")
        .and_then(|f| f.field(name))
        .cloned()
        .unwrap_or_else(|| panic!("no field {name}"))
}

#[test]
fn a_path_reaches_into_lists_and_structs() {
    let (mut rig, id) = rig_with_lists();
    let set = |rig: &mut Rig, path: &str, value: Value| {
        rig.run(
            "scene.entity.set",
            &[("id", text(&id)), ("path", text(path)), ("value", value)],
        )
    };
    assert_eq!(code(&set(&mut rig, "parts[1].power", Value::UInt(5))), "ok");
    assert_eq!(
        code(&set(&mut rig, "parts[0].extra", Value::Bool(true))),
        "ok",
        "a new field of a struct inside a list"
    );
    assert_eq!(
        code(&set(&mut rig, "tags[2]", Value::UInt(1))),
        "ok",
        "the last element"
    );
    assert_eq!(
        code(&set(&mut rig, "tags[0]", Value::UInt(0))),
        "ok",
        "the first element"
    );
    let parts = field_of(&mut rig, &id, "parts");
    assert_eq!(
        parts,
        list(&[
            obj(&[("power", Value::UInt(1)), ("extra", Value::Bool(true))]),
            power(5)
        ])
    );
    assert_eq!(
        field_of(&mut rig, &id, "tags"),
        list(&[Value::UInt(0), Value::UInt(8), Value::UInt(1)])
    );
    // Past the end, through a list that is a struct, through a struct that is a list.
    for path in [
        "tags[3]",
        "tags[99]",
        "parts[2].power",
        "tags.x",
        "parts.power",
        "tags[0].x",
        "tags[0][0]",
    ] {
        assert_eq!(
            code(&set(&mut rig, path, Value::UInt(1))),
            "ATL-PROJECT-0014",
            "{path}"
        );
    }
    assert_eq!(
        code(&set(&mut rig, "name", text("x"))),
        "ATL-PROJECT-0014",
        "the name has its own command"
    );
    assert_eq!(
        code(&set(&mut rig, "id", text("ent_other"))),
        "ATL-PROJECT-0014"
    );
}

#[test]
fn nested_null_is_refused_anywhere_in_a_value() {
    let mut rig = Rig::new();
    for bad in [
        list(&[Value::UInt(1), Value::Null]),
        obj(&[("inner", Value::Null)]),
        list(&[obj(&[("deep", list(&[Value::Null]))])]),
    ] {
        let set = rig.run(
            "scene.entity.set",
            &[
                ("id", text("ent_floor1")),
                ("path", text("bag")),
                ("value", bad.clone()),
            ],
        );
        assert_eq!(code(&set), "ATL-PROJECT-0014", "{bad:?}");
        let create = rig.run(
            "scene.entity.create",
            &[("name", text("X")), ("fields", obj(&[("bag", bad)]))],
        );
        assert_eq!(code(&create), "ATL-PROJECT-0014");
    }
    assert_eq!(rig.revision(), 0, "nothing changed");
}

#[test]
fn property_paths_have_the_documented_shape() {
    assert_eq!(
        parse_path("a.b[2][0].c").unwrap(),
        [
            PathStep::Field("a".into()),
            PathStep::Field("b".into()),
            PathStep::Index(2),
            PathStep::Index(0),
            PathStep::Field("c".into()),
        ]
    );
    let long = |n: usize| {
        // Parts of at most 64 characters joined with dots, `n` characters in all.
        let mut out = String::new();
        while out.len() < n {
            if !out.is_empty() {
                out.push('.');
            }
            out.push_str(&"a".repeat((n - out.len()).min(64)));
        }
        out
    };
    assert!(
        parse_path(&long(256)).is_ok(),
        "256 characters are the limit"
    );
    assert!(parse_path(&long(257)).is_err());
    assert!(parse_path("").is_err());
    for bad in [
        "a.", ".a", "a..b", "a[", "a[x]", "a[1]b", "a[-1]", "[0]", "a b", "a[1",
    ] {
        assert!(parse_path(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn a_name_has_one_to_128_characters() {
    let mut rig = Rig::new();
    let rename = |rig: &mut Rig, name: &str| {
        rig.run(
            "scene.entity.rename",
            &[("id", text("ent_floor1")), ("name", text(name))],
        )
    };
    assert_eq!(code(&rename(&mut rig, "x")), "ok");
    assert_eq!(code(&rename(&mut rig, &"a".repeat(128))), "ok");
    assert_eq!(
        code(&rename(&mut rig, &"\u{e9}".repeat(128))),
        "ok",
        "characters, not bytes"
    );
    assert_eq!(
        code(&rename(&mut rig, &"a".repeat(129))),
        "ATL-PROJECT-0014"
    );
    assert_eq!(code(&rename(&mut rig, "tab\there")), "ATL-PROJECT-0014");
}
