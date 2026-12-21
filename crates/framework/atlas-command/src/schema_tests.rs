//! Validation of untrusted values.

use atlas_reflect::Value;
use proptest::prelude::*;

use crate::{Field, Schema, MAX_DEPTH};

fn obj(fields: Vec<(&str, Value)>) -> Value {
    Value::Struct(fields.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())
}

fn sample() -> Schema {
    Schema::Object(vec![
        Field::required("name", Schema::Str),
        Field::optional("size", Schema::Float),
        Field::required("tags", Schema::List(Box::new(Schema::Int))),
    ])
}

fn good() -> Value {
    obj(vec![
        ("name", Value::Str("a".into())),
        ("size", Value::Float(1.5)),
        ("tags", Value::List(vec![Value::Int(1), Value::UInt(2)])),
    ])
}

fn err_of(schema: &Schema, v: &Value) -> String {
    schema.validate(v).unwrap_err()
}

fn text(s: &str) -> Value {
    Value::Str(s.into())
}

#[test]
fn accepts_matching_values_and_optional_fields() {
    sample().validate(&good()).unwrap();
    let without = obj(vec![("name", text("a")), ("tags", Value::List(vec![]))]);
    sample().validate(&without).unwrap();
    let null_optional = obj(vec![
        ("name", text("a")),
        ("size", Value::Null),
        ("tags", Value::List(vec![])),
    ]);
    sample().validate(&null_optional).unwrap();
}

#[test]
fn rejects_each_kind_of_mismatch_with_a_path() {
    let s = sample();
    let missing = obj(vec![("name", text("a"))]);
    assert_eq!(err_of(&s, &missing), "the field `tags` is missing");
    let null_required = obj(vec![("name", Value::Null), ("tags", Value::List(vec![]))]);
    assert_eq!(
        err_of(&s, &null_required),
        "name: expected text, found null"
    );
    let unknown = obj(vec![
        ("name", text("a")),
        ("tags", Value::List(vec![])),
        ("zz", Value::Null),
    ]);
    assert_eq!(err_of(&s, &unknown), "unknown field `zz`");
    let twice = obj(vec![
        ("name", text("a")),
        ("name", text("b")),
        ("tags", Value::List(vec![])),
    ]);
    assert_eq!(err_of(&s, &twice), "the field `name` is given twice");
    let item = obj(vec![
        ("name", text("a")),
        ("tags", Value::List(vec![Value::Int(1), text("x")])),
    ]);
    assert_eq!(
        err_of(&s, &item),
        "tags[1]: expected an integer, found text"
    );
    assert_eq!(
        err_of(&s, &Value::Bool(true)),
        "expected an object, found a boolean"
    );
    assert_eq!(
        err_of(&Schema::List(Box::new(Schema::Any)), &Value::Null),
        "expected a list, found null"
    );
    let nested = Schema::Object(vec![Field::required("a", sample())]);
    let inner = obj(vec![(
        "a",
        obj(vec![("name", Value::Int(1)), ("tags", Value::List(vec![]))]),
    )]);
    assert_eq!(
        err_of(&nested, &inner),
        "a.name: expected text, found an integer"
    );
}

#[test]
fn numbers_are_checked_at_the_edges() {
    Schema::Int.validate(&Value::UInt(i64::MAX as u64)).unwrap();
    assert!(Schema::Int
        .validate(&Value::UInt(i64::MAX as u64 + 1))
        .is_err());
    assert!(Schema::Int.validate(&Value::Float(1.0)).is_err());
    Schema::Float.validate(&Value::Int(-3)).unwrap();
    Schema::Float.validate(&Value::UInt(u64::MAX)).unwrap();
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(Schema::Float.validate(&Value::Float(bad)).is_err());
    }
    assert!(Schema::Bool.validate(&Value::Int(1)).is_err());
    assert!(Schema::Str.validate(&Value::Int(1)).is_err());
}

fn nested_list(depth: usize) -> Value {
    (1..depth).fold(Value::Null, |inner, _| Value::List(vec![inner]))
}

#[test]
fn depth_is_limited_in_values_and_schemas() {
    Schema::Any.validate(&nested_list(MAX_DEPTH)).unwrap();
    assert!(Schema::Any.validate(&nested_list(MAX_DEPTH + 1)).is_err());
    let deep_struct = (1..=MAX_DEPTH).fold(Value::Null, |inner, _| obj(vec![("a", inner)]));
    assert!(Schema::Any.validate(&deep_struct).is_err());
    let mut schema = Schema::Int;
    for _ in 1..MAX_DEPTH {
        schema = Schema::List(Box::new(schema));
    }
    schema.check().unwrap();
    assert_eq!(schema.depth(), MAX_DEPTH);
    assert!(Schema::List(Box::new(schema)).check().is_err());
}

#[test]
fn schema_check_refuses_empty_and_repeated_field_names() {
    assert!(Schema::Object(vec![Field::required("", Schema::Int)])
        .check()
        .is_err());
    let fields = vec![
        Field::required("a", Schema::Int),
        Field::optional("a", Schema::Int),
    ];
    let twice = Schema::List(Box::new(Schema::Object(fields)));
    assert!(twice.check().is_err());
}

#[test]
fn schemas_print_compactly() {
    assert_eq!(
        sample().to_string(),
        "{name: text, size?: number, tags: [int]}"
    );
    assert_eq!(Schema::Any.to_string(), "any");
    assert_eq!(Schema::Bool.to_string(), "bool");
}

fn arb_value() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::Bool),
        any::<i64>().prop_map(Value::Int),
        any::<u64>().prop_map(Value::UInt),
        any::<f64>().prop_map(Value::Float),
        "[a-z]{0,4}".prop_map(Value::Str),
    ];
    leaf.prop_recursive(6, 64, 4, |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..4).prop_map(Value::List),
            prop::collection::vec(("[a-c]{1,2}", inner), 0..4).prop_map(Value::Struct),
        ]
    })
}

fn arb_schema() -> impl Strategy<Value = Schema> {
    let leaf = prop_oneof![
        Just(Schema::Any),
        Just(Schema::Bool),
        Just(Schema::Int),
        Just(Schema::Float),
        Just(Schema::Str)
    ];
    leaf.prop_recursive(4, 32, 3, |inner| {
        prop_oneof![
            inner.clone().prop_map(|s| Schema::List(Box::new(s))),
            prop::collection::vec(("[a-c]{1,2}", inner, any::<bool>()), 0..3).prop_map(|fields| {
                Schema::Object(
                    fields
                        .into_iter()
                        .map(|(name, schema, required)| Field {
                            name,
                            schema,
                            required,
                        })
                        .collect(),
                )
            }),
        ]
    })
}

proptest! {
    /// Validation is total: any value against any schema answers, never panics.
    #[test]
    fn validation_never_panics(schema in arb_schema(), value in arb_value()) {
        let _ = schema.validate(&value);
        let _ = schema.check();
        let _ = schema.to_string();
    }

    /// `Any` accepts every value within the depth limit.
    #[test]
    fn any_accepts_everything_in_range(value in arb_value()) {
        prop_assert!(Schema::Any.validate(&value).is_ok());
    }

    /// Every integer is accepted as an int and as a number.
    #[test]
    fn integers_are_numbers(n in any::<i64>()) {
        prop_assert!(Schema::Int.validate(&Value::Int(n)).is_ok());
        prop_assert!(Schema::Float.validate(&Value::Int(n)).is_ok());
    }

    /// Replacing one field of a valid object is accepted exactly when the new value fits that field.
    #[test]
    fn replacing_a_field_is_accepted_only_if_it_fits(index in 0usize..3, other in arb_value()) {
        let Value::Struct(mut fields) = good() else { return Ok(()); };
        fields[index].1 = other.clone();
        let result = sample().validate(&Value::Struct(fields));
        let field_schema = match index {
            0 => Schema::Str,
            1 => Schema::Float,
            _ => Schema::List(Box::new(Schema::Int)),
        };
        let allowed = field_schema.validate(&other).is_ok() || (index == 1 && other == Value::Null);
        prop_assert_eq!(result.is_ok(), allowed);
    }
}

fn lists(depth: usize, leaf: Schema) -> Schema {
    (0..depth).fold(leaf, |inner, _| Schema::List(Box::new(inner)))
}

fn objects(depth: usize, leaf: Schema) -> Schema {
    (0..depth).fold(leaf, |inner, _| {
        Schema::Object(vec![Field::required("a", inner)])
    })
}

#[test]
fn depth_counts_lists_and_objects_exactly() {
    assert_eq!(Schema::Int.depth(), 1);
    assert_eq!(lists(3, Schema::Int).depth(), 4);
    assert_eq!(objects(3, Schema::Int).depth(), 4);
    assert_eq!(Schema::Object(vec![]).depth(), 1);
    let mixed = Schema::Object(vec![
        Field::required("a", lists(2, Schema::Int)),
        Field::required("b", Schema::Int),
    ]);
    assert_eq!(mixed.depth(), 4);
}

#[test]
fn nesting_through_typed_levels_counts_towards_the_value_limit() {
    // 20 typed levels then 20 more inside `any`: 41 levels in all, over the limit of 32.
    let deep_any = nested_list(21);
    let typed_lists = lists(20, Schema::Any);
    let value = (0..20).fold(deep_any.clone(), |inner, _| Value::List(vec![inner]));
    assert!(typed_lists.validate(&value).is_err());
    let typed_objects = objects(20, Schema::Any);
    let value = (0..20).fold(deep_any, |inner, _| obj(vec![("a", inner)]));
    assert!(typed_objects.validate(&value).is_err());
    // The same shapes within the limit are accepted.
    let value = (0..20).fold(nested_list(5), |inner, _| Value::List(vec![inner]));
    typed_lists.validate(&value).unwrap();
    let value = (0..20).fold(nested_list(5), |inner, _| obj(vec![("a", inner)]));
    typed_objects.validate(&value).unwrap();
}
