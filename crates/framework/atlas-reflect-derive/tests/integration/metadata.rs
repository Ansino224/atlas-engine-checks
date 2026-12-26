//! Editor metadata (range, step and unit) declared the same way through `#[derive(Reflect)]` and
//! through the hand-written `reflect!`, and kept out of the value and the schema hash.

use atlas_format::{parse, schema_hash, to_text, Document, Limits};
use atlas_reflect::{reflect, Describe, FieldInfo, FieldRange, Reflect};

/// A lamp, described by the derive.
#[derive(Debug, Default, PartialEq, Reflect)]
struct Lamp {
    #[reflect(range = 0.0..=1.0e6, step = 1.0, unit = "cd")]
    intensity: f32,
    #[reflect(unit = "deg")]
    angle: f64,
    count: u32,
}

mod hand {
    use atlas_reflect::reflect;

    /// The same lamp, described by `reflect!`.
    #[derive(Debug, Default, PartialEq)]
    pub struct Lamp {
        pub intensity: f32,
        pub angle: f64,
        pub count: u32,
    }
    reflect!(Lamp {
        intensity: f32 [range(0.0, 1.0e6), step(1.0), unit("cd")],
        angle: f64 [unit("deg")],
        count: u32
    });
}

/// A struct with no metadata, to check that the old `reflect!` form is unchanged.
#[derive(Debug, Default, PartialEq)]
struct Plain {
    a: f64,
}
reflect!(Plain { a: f64 });

#[test]
fn reflect_range_and_unit_attributes_round_trip() {
    let derived = Lamp::type_info();
    let written = hand::Lamp::type_info();
    let [intensity, angle, count] = derived.fields.as_slice() else {
        panic!("three fields expected, got {:?}", derived.fields);
    };
    assert_eq!(
        intensity.range,
        Some(FieldRange {
            min: 0.0,
            max: 1.0e6
        })
    );
    assert_eq!(intensity.step, Some(1.0));
    assert_eq!(intensity.unit, Some("cd"));
    assert_eq!(angle.unit, Some("deg"));
    assert_eq!((angle.range, angle.step), (None, None));
    assert_eq!(*count, FieldInfo::new("count", "u32"));
    // Both ways of declaring give the same metadata (the derive alone adds doc text).
    for (d, w) in derived.fields.iter().zip(&written.fields) {
        assert_eq!(
            (d.name, d.type_name, d.range, d.step, d.unit),
            (w.name, w.type_name, w.range, w.step, w.unit)
        );
    }
    // Metadata describes the field; the schema hash and the value do not move with it.
    assert_eq!(schema_hash(&derived), schema_hash(&written));
    assert_eq!(
        Plain::type_info().fields,
        vec![FieldInfo::new("a", "f64")],
        "no metadata, no change"
    );
    let lamp = Lamp {
        intensity: 1500.0,
        angle: 30.0,
        count: 2,
    };
    let text = to_text(&Document::of("test", 1, &lamp)).unwrap();
    let document = parse("t.atl", &text, &Limits::default()).unwrap();
    let mut back = hand::Lamp::default();
    document.read_into("t.atl", &mut back).unwrap();
    assert_eq!(
        (back.intensity, back.angle, back.count),
        (1500.0, 30.0, 2),
        "the value is the same with or without metadata"
    );
}
