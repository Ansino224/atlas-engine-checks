//! `#[derive(Reflect)]` against the hand-written `reflect!`, field attributes, enums and the
//! maths types, through values and the `.atl` text format.

use atlas_core::AtlasError;
use atlas_format::{parse, to_text, Document, Limits};
use atlas_math::{Mat3, Mat4, Quat, Vec2, Vec3, Vec4};
use atlas_reflect::{
    get_path, reflect, set_path, Describe, FieldRange, Reflect, TypeRegistry, Value, ValueSink,
    VariantKind,
};

#[derive(Debug, Default, PartialEq, Reflect)]
struct Inner {
    x: f64,
    label: String,
}

mod hand {
    use atlas_reflect::reflect;

    #[derive(Debug, Default, PartialEq)]
    pub struct Tower {
        pub height: f64,
        pub floors: u8,
        pub open: bool,
        pub inner: super::Inner,
        pub tags: Vec<u32>,
        pub owner: Option<String>,
    }
    reflect!(Tower {
        height: f64,
        floors: u8,
        open: bool,
        inner: super::Inner,
        tags: Vec<u32>,
        owner: Option<String>
    });
}

mod derived {
    use atlas_reflect::Reflect;

    #[derive(Debug, Default, PartialEq, Reflect)]
    pub struct Tower {
        pub height: f64,
        pub floors: u8,
        pub open: bool,
        pub inner: super::Inner,
        pub tags: Vec<u32>,
        pub owner: Option<String>,
    }
}

/// Records what a value streams, to compare the two `visit` implementations.
#[derive(Default)]
struct Trace(Vec<String>);

impl ValueSink for Trace {
    fn null(&mut self) {
        self.0.push("null".into());
    }
    fn bool(&mut self, value: bool) {
        self.0.push(format!("bool {value}"));
    }
    fn int(&mut self, value: i64) {
        self.0.push(format!("int {value}"));
    }
    fn uint(&mut self, value: u64) {
        self.0.push(format!("uint {value}"));
    }
    fn float(&mut self, value: f64) {
        self.0.push(format!("float {:x}", value.to_bits()));
    }
    fn str(&mut self, value: &str) {
        self.0.push(format!("str {value}"));
    }
    fn begin_list(&mut self, len: usize) {
        self.0.push(format!("list {len}"));
    }
    fn begin_struct(&mut self, len: usize) {
        self.0.push(format!("struct {len}"));
    }
    fn field_name(&mut self, name: &str) {
        self.0.push(format!("field {name}"));
    }
}

fn trace(value: &dyn Reflect) -> Vec<String> {
    let mut sink = Trace::default();
    value.visit(&mut sink);
    sink.0
}

fn atl<T: Describe>(object: &T) -> atlas_core::Result<String> {
    to_text(&Document::of("test", 1, object))
}

fn read_back<T: Describe + Default>(text: &str) -> atlas_core::Result<T> {
    let document = parse("t.atl", text, &Limits::default())?;
    let mut object = T::default();
    document.read_into("t.atl", &mut object)?;
    Ok(object)
}

#[test]
fn derive_reflect_matches_hand_written_registration() {
    assert_eq!(derived::Tower::type_info(), hand::Tower::type_info());

    let mut h = hand::Tower {
        height: 12.5,
        floors: 3,
        open: true,
        inner: Inner {
            x: -0.25,
            label: "core".into(),
        },
        tags: vec![1, 2],
        owner: None,
    };
    let mut d = derived::Tower::default();
    d.apply(&h.to_value()).unwrap();
    assert_eq!(d.to_value(), h.to_value());
    assert_eq!(trace(&d), trace(&h));

    // Partial apply, errors and navigation behave the same.
    let patch = Value::Struct(vec![("floors".into(), Value::UInt(9))]);
    h.apply(&patch).unwrap();
    d.apply(&patch).unwrap();
    assert_eq!(d.to_value(), h.to_value());
    let typo = Value::Struct(vec![("flors".into(), Value::UInt(1))]);
    assert_eq!(
        d.apply(&typo).unwrap_err().to_string(),
        h.apply(&typo).unwrap_err().to_string()
    );
    assert!(matches!(
        d.apply(&Value::Int(1)),
        Err(AtlasError::InvalidArgument(_))
    ));
    set_path(&mut d, "inner.x", &Value::Float(4.0)).unwrap();
    set_path(&mut h, "inner.x", &Value::Float(4.0)).unwrap();
    assert_eq!(
        get_path(&d, "inner.x").unwrap(),
        get_path(&h, "inner.x").unwrap()
    );
    assert!(d.field("missing").is_none());
    assert!(d.field_mut("tags").is_some());

    // The registry holds the same description.
    let mut hand_registry = TypeRegistry::new();
    hand_registry.register_component::<hand::Tower>().unwrap();
    let mut derived_registry = TypeRegistry::new();
    derived_registry
        .register_component::<derived::Tower>()
        .unwrap();
    assert_eq!(
        derived_registry.get("Tower").unwrap().info,
        hand_registry.get("Tower").unwrap().info
    );
    assert_eq!(
        derived_registry.create_default("Tower").unwrap().to_value(),
        hand_registry.create_default("Tower").unwrap().to_value()
    );

    // The same `.atl` text, and it reads back into either twin.
    let text = atl(&h).unwrap();
    assert_eq!(atl(&d).unwrap(), text);
    assert_eq!(read_back::<derived::Tower>(&text).unwrap(), d);
    assert_eq!(read_back::<hand::Tower>(&text).unwrap(), h);
}

/// A body that falls.
#[derive(Debug, Default, PartialEq, Reflect)]
struct Body {
    /// Mass of the body.
    /// Never negative.
    #[reflect(default = 1.5, range = 0.0..=100.0, unit = "kg")]
    mass: f64,
    #[reflect(hidden, advanced, range = 1..=64)]
    seed: u32,
    #[reflect(default = String::from("crate"))]
    label: String,
    plain: i32,
}

#[test]
fn derive_field_attributes_set_default_range_unit_doc() {
    let info = Body::type_info();
    assert_eq!(info.name, "Body");
    assert_eq!(info.doc, Some("A body that falls."));
    assert!(info.variants.is_empty());
    let [mass, seed, label, plain] = info.fields.as_slice() else {
        panic!("four fields expected, got {:?}", info.fields);
    };
    assert_eq!(mass.name, "mass");
    assert_eq!(mass.type_name, "f64");
    assert_eq!(mass.doc, Some("Mass of the body.\nNever negative."));
    assert_eq!(mass.default, Some(Value::Float(1.5)));
    assert_eq!(
        mass.range,
        Some(FieldRange {
            min: 0.0,
            max: 100.0
        })
    );
    assert_eq!(mass.unit, Some("kg"));
    assert!(!mass.hidden && !mass.advanced);
    assert!(seed.hidden && seed.advanced);
    assert_eq!(seed.default, None);
    assert_eq!(seed.doc, None);
    assert_eq!(label.default, Some(Value::Str("crate".into())));
    assert_eq!(
        seed.range,
        Some(FieldRange {
            min: 1.0,
            max: 64.0
        })
    );
    assert_eq!(label.range, None);
    assert_eq!(*plain, atlas_reflect::FieldInfo::new("plain", "i32"));
    // The attributes describe the field; they do not change how values round-trip.
    let body = Body {
        mass: 2.0,
        seed: 7,
        label: "box".into(),
        plain: -3,
    };
    assert_eq!(read_back::<Body>(&atl(&body).unwrap()).unwrap(), body);
}

#[derive(Debug, Default, PartialEq, Reflect)]
enum Shape {
    #[default]
    Empty,
    /// A circle.
    Circle {
        #[reflect(unit = "m")]
        radius: f64,
        filled: bool,
    },
    Rect(f64, f64),
    Named(String),
}

#[derive(Debug, Default, PartialEq, Reflect)]
enum Mode {
    #[default]
    Off,
    On,
}

#[derive(Debug, Default, PartialEq, Reflect)]
struct Holder {
    shape: Shape,
    mode: Mode,
    shapes: Vec<Shape>,
}

#[test]
fn reflect_enum_unit_and_data_variants_round_trip() {
    assert_eq!(Shape::Empty.to_value(), Value::Str("Empty".into()));
    assert_eq!(
        Shape::Circle {
            radius: 2.0,
            filled: true
        }
        .to_value(),
        Value::Struct(vec![(
            "Circle".into(),
            Value::Struct(vec![
                ("radius".into(), Value::Float(2.0)),
                ("filled".into(), Value::Bool(true)),
            ])
        )])
    );
    assert_eq!(
        Shape::Rect(1.0, 2.0).to_value(),
        Value::Struct(vec![(
            "Rect".into(),
            Value::List(vec![Value::Float(1.0), Value::Float(2.0)])
        )])
    );

    // Switching variants starts from the defaults of the new fields; the same variant is
    // patched in place.
    let mut s = Shape::Empty;
    s.apply(&Value::Struct(vec![(
        "Circle".into(),
        Value::Struct(vec![("radius".into(), Value::Float(3.0))]),
    )]))
    .unwrap();
    assert_eq!(
        s,
        Shape::Circle {
            radius: 3.0,
            filled: false
        }
    );
    s.apply(&Value::Struct(vec![(
        "Circle".into(),
        Value::Struct(vec![("filled".into(), Value::Bool(true))]),
    )]))
    .unwrap();
    assert_eq!(
        s,
        Shape::Circle {
            radius: 3.0,
            filled: true
        }
    );
    assert_eq!(get_path(&s, "radius").unwrap(), Value::Float(3.0));
    s.apply(&Value::Str("Empty".into())).unwrap();
    assert_eq!(s, Shape::Empty);
    let mut m = Mode::Off;
    m.apply(&Value::Str("On".into())).unwrap();
    assert_eq!(m, Mode::On);

    // Bad input is refused without a change.
    let mut r = Shape::Rect(1.0, 2.0);
    for bad in [
        Value::Str("Hexagon".into()),
        Value::Str("Rect".into()),
        Value::Struct(vec![("Rect".into(), Value::List(vec![Value::Float(1.0)]))]),
        Value::Struct(vec![(
            "Rect".into(),
            Value::List(vec![
                Value::Float(1.0),
                Value::Float(2.0),
                Value::Float(3.0),
            ]),
        )]),
        Value::Struct(vec![("Empty".into(), Value::Null)]),
        Value::Int(3),
    ] {
        assert!(r.apply(&bad).is_err(), "{bad:?}");
        assert_eq!(r, Shape::Rect(1.0, 2.0), "{bad:?}");
    }
    assert!(matches!(
        r.apply(&Value::Str("Hexagon".into())),
        Err(AtlasError::NotFound(_))
    ));
    assert_eq!(r.index(1).map(Reflect::to_value), Some(Value::Float(2.0)));

    // The description lists the variants.
    let info = Shape::type_info();
    assert!(info.fields.is_empty());
    let kinds: Vec<(&str, VariantKind, usize)> = info
        .variants
        .iter()
        .map(|v| (v.name, v.kind, v.fields.len()))
        .collect();
    assert_eq!(
        kinds,
        vec![
            ("Empty", VariantKind::Unit, 0),
            ("Circle", VariantKind::Struct, 2),
            ("Rect", VariantKind::Tuple, 2),
            ("Named", VariantKind::Tuple, 1),
        ]
    );
    assert_eq!(info.variants[1].doc, Some("A circle."));
    assert_eq!(info.variants[1].fields[0].unit, Some("m"));
    assert_eq!(info.variants[2].fields[1].name, "1");
}

#[test]
fn reflect_enum_variants_survive_the_text_format() {
    let holder = Holder {
        shape: Shape::Named("hex".into()),
        mode: Mode::On,
        shapes: vec![
            Shape::Empty,
            Shape::Circle {
                radius: 0.5,
                filled: true,
            },
            Shape::Rect(-1.0, 1e-300),
        ],
    };
    let text = atl(&holder).unwrap();
    assert_eq!(read_back::<Holder>(&text).unwrap(), holder);
}

#[derive(Debug, Default, PartialEq, Reflect)]
struct Pose {
    position: Vec3,
    rotation: Quat,
    size: Vec2,
    color: Vec4,
    basis: Mat3,
    world: Mat4,
}

#[derive(Debug, Default, PartialEq)]
struct HandPose {
    position: Vec3,
    rotation: Quat,
    size: Vec2,
    color: Vec4,
    basis: Mat3,
    world: Mat4,
}
reflect!(HandPose {
    position: Vec3,
    rotation: Quat,
    size: Vec2,
    color: Vec4,
    basis: Mat3,
    world: Mat4
});

#[test]
fn reflect_math_types_round_trip_in_real() {
    let third = 1.0 / 3.0;
    let pose = Pose {
        position: Vec3::new(0.1 + 0.2, -2.5e17, 1e-300),
        rotation: Quat::from_xyzw(third, -third, 0.5, 0.7),
        size: Vec2::new(f64::MAX, f64::MIN_POSITIVE),
        color: Vec4::new(0.0, 0.25, third * 2.0, 1.0),
        basis: Mat3::from_cols_array(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, third]),
        world: Mat4::from_cols_array(&[
            1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.1, 0.2, 0.3, 1.0,
        ]),
    };
    // Shape of the values: named components, columns of a matrix.
    assert_eq!(
        pose.position.to_value(),
        Value::Struct(vec![
            ("x".into(), Value::Float(0.1 + 0.2)),
            ("y".into(), Value::Float(-2.5e17)),
            ("z".into(), Value::Float(1e-300)),
        ])
    );
    assert_eq!(
        get_path(&pose, "world.w_axis.x").unwrap(),
        Value::Float(0.1)
    );
    assert_eq!(get_path(&pose, "rotation.w").unwrap(), Value::Float(0.7));
    assert_eq!(Vec3::type_info().fields[0].type_name, "Real");

    // Exact through values and through text, bit for bit.
    let mut back = Pose::default();
    back.apply(&pose.to_value()).unwrap();
    assert_eq!(back, pose);
    let text = atl(&pose).unwrap();
    let read = read_back::<Pose>(&text).unwrap();
    assert_eq!(
        read.basis.to_cols_array().map(f64::to_bits),
        pose.basis.to_cols_array().map(f64::to_bits)
    );
    assert_eq!(read, pose);

    // The derived type writes exactly what its hand-written twin writes.
    let mut hand = HandPose::default();
    hand.apply(&pose.to_value()).unwrap();
    let plain = |value: Value| to_text(&Document::new("test", 1, value)).unwrap();
    assert_eq!(plain(hand.to_value()), plain(pose.to_value()));
    assert_eq!(HandPose::type_info().fields, Pose::type_info().fields);

    // Integers are accepted where a `Real` is expected, other values are refused.
    let mut v = Vec3::ZERO;
    v.apply(&Value::Struct(vec![("y".into(), Value::Int(4))]))
        .unwrap();
    assert_eq!(v, Vec3::new(0.0, 4.0, 0.0));
    assert!(v
        .apply(&Value::Struct(vec![("w".into(), Value::Float(1.0))]))
        .is_err());
}

mod numbers {
    use atlas_math::Vec3;
    use atlas_reflect::{reflect, Reflect};

    #[derive(Clone, Copy, Debug, Default, PartialEq, Reflect)]
    pub enum Mode {
        #[default]
        Off,
        On,
    }

    #[derive(Clone, Debug, Default, PartialEq, Reflect)]
    pub struct Spot {
        pub place: Vec3,
        pub level: u8,
    }

    #[derive(Clone, Debug, Default, PartialEq, Reflect)]
    pub struct Derived {
        pub speed: f64,
        pub label: String,
        pub spot: Spot,
        pub kind: i32,
        pub mode: Mode,
        pub flag: bool,
    }

    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct Hand {
        pub speed: f64,
        pub label: String,
        pub spot: Spot,
        pub kind: i32,
        pub mode: Mode,
        pub flag: bool,
    }
    reflect!(Hand {
        speed: f64,
        label: String,
        spot: Spot,
        kind: i32,
        mode: Mode,
        flag: bool
    });
}

#[test]
fn a_derived_component_reads_and_writes_like_the_path() {
    use numbers::{Derived, Hand};
    let bits = |v: f64| v.to_bits();
    let cases: [(&[&str], &[usize], u64, Value); 6] = [
        (&["speed"], &[0], bits(-2.5), Value::Float(-2.5)),
        (
            &["spot", "place", "x"],
            &[2, 0, 0],
            bits(1.0),
            Value::Float(1.0),
        ),
        (
            &["spot", "place", "z"],
            &[2, 0, 2],
            bits(3.0),
            Value::Float(3.0),
        ),
        (&["spot", "level"], &[2, 1], 200, Value::UInt(200)),
        (&["kind"], &[3], 0xffff_fffe, Value::Int(-2)),
        (&["flag"], &[5], 1, Value::Bool(true)),
    ];
    let mut registry = TypeRegistry::new();
    registry.register_component::<Derived>().unwrap();
    let handle = registry.get("Derived").unwrap();
    let (mut derived, mut hand) = (Derived::default(), Hand::default());
    for (steps, path, bits, value) in &cases {
        assert_eq!(handle.bits_path(steps).unwrap().0, *path, "{steps:?}");
        assert!(derived.set_bits(path, *bits) && hand.set_bits(path, *bits));
        let read = get_path(&derived, &steps.join(".")).unwrap();
        assert_eq!(&read, value, "{steps:?}");
        assert_eq!(get_path(&hand, &steps.join(".")).unwrap(), read);
    }
    for (steps, path, bits, value) in &cases {
        assert_eq!(
            derived.bits(path),
            Some(*bits),
            "no write reached {steps:?}"
        );
        let mut by_path = Derived::default();
        set_path(&mut by_path, &steps.join("."), value).unwrap();
        assert_eq!(by_path.bits(path), Some(*bits));
    }
    // What leads to no number has no bits, and a write there changes nothing.
    let before = derived.clone();
    for path in [
        &[][..],
        &[1],
        &[2],
        &[2, 0],
        &[2, 0, 3],
        &[2, 2],
        &[4],
        &[6],
        &[0, 0],
    ] {
        assert_eq!(derived.bits(path), None, "{path:?}");
        assert_eq!(hand.bits(path), None, "{path:?}");
        assert!(!derived.set_bits(path, 1), "{path:?}");
    }
    assert_eq!(derived, before);
    for steps in [
        &["label"][..],
        &["mode"],
        &["mode", "On"],
        &["none"],
        &["spot"],
    ] {
        assert!(handle.bits_path(steps).is_none(), "{steps:?}");
    }
    assert_eq!(derived.place("kind"), Some(3));
    assert_eq!(derived.place("none"), None);
}

/// The loops over a column of a derived type and of its hand-written twin find each number where
/// `bits` of a row does.
#[test]
fn a_column_of_a_derived_type_has_the_bits_of_each_row() {
    use atlas_reflect::{ComponentRows, RowSet};
    use numbers::{Derived, Hand};
    fn check<T: Reflect + Default>() {
        let paths: [&[usize]; 7] = [
            &[0],
            &[2, 0, 0],
            &[2, 0, 1],
            &[2, 0, 2],
            &[2, 1],
            &[3],
            &[5],
        ];
        let mut rows: Vec<T> = (0..40).map(|_| T::default()).collect();
        for (row, value) in rows.iter_mut().enumerate() {
            for (at, path) in paths.iter().enumerate() {
                let bits = if at == 6 { row % 2 } else { row * 5 + at };
                assert!(value.set_bits(path, bits as u64));
            }
        }
        let list = [39, 2, 5];
        for path in paths {
            for set in [RowSet::Range(1..39), RowSet::List(&list)] {
                let one = |rows: &[T]| -> Vec<u64> {
                    set.iter().map(|r| rows[r].bits(path).unwrap()).collect()
                };
                let mut bits = vec![0; set.len()];
                assert!(rows.fill_bits(&set, path, &mut bits));
                assert_eq!(bits, one(&rows), "{path:?}");
                assert_eq!(rows.store_bits(&set, path, &bits), Some(false));
                bits.rotate_left(1);
                assert_eq!(rows.store_bits(&set, path, &bits), Some(true));
                assert_eq!(bits, one(&rows), "{path:?}");
            }
        }
        for path in [
            &[][..],
            &[1],
            &[2],
            &[2, 0],
            &[2, 0, 3],
            &[4],
            &[6],
            &[0, 0],
        ] {
            let set = RowSet::Range(0..1);
            assert!(!rows.fill_bits(&set, path, &mut [0]), "{path:?}");
            assert_eq!(rows.store_bits(&set, path, &[1]), None, "{path:?}");
        }
    }
    check::<Derived>();
    check::<Hand>();
}

/// Components with the names the generated code itself needs (a game may call its card `Copy`).
mod shadows {
    use atlas_reflect::{reflect, Reflect};

    macro_rules! by_macro {
        ($($name:ident),+) => { $(
            #[derive(Debug, Default, PartialEq)]
            pub struct $name { pub height: f64 }
            reflect!($name { height: f64 });
        )+ };
    }
    by_macro!(Copy, Option, Fn, Some, None, Ok, Err, Result, String, Vec);

    #[derive(Debug, Default, PartialEq, Reflect)]
    pub struct Derived {
        pub height: f64,
    }

    #[derive(Debug, Default, PartialEq, Reflect)]
    pub enum Chosen {
        #[default]
        Empty,
        Pair(u8, u8),
        Named {
            height: f64,
        },
    }
}

#[test]
fn a_component_may_have_a_name_of_the_standard_library() {
    fn twice<T: Reflect + Default + PartialEq + std::fmt::Debug>(from: &T) {
        let mut copy = T::default();
        copy.apply(&from.to_value()).unwrap();
        assert_eq!(copy, *from);
    }
    twice(&shadows::Copy { height: 2.0 });
    twice(&shadows::Option { height: 3.0 });
    twice(&shadows::Derived { height: 4.0 });
    twice(&shadows::Chosen::Pair(1, 2));
    twice(&shadows::Chosen::Named { height: 5.0 });
    twice(&shadows::Some { height: 1.0 });
    twice(&shadows::None { height: 1.0 });
    twice(&shadows::Ok { height: 1.0 });
    twice(&shadows::Err { height: 1.0 });
    twice(&shadows::Result { height: 1.0 });
    twice(&shadows::String { height: 1.0 });
    twice(&shadows::Vec { height: 1.0 });
    assert_eq!(
        shadows::Fn { height: 1.0 }.bits(&[0]),
        Some(1.0_f64.to_bits())
    );
}
