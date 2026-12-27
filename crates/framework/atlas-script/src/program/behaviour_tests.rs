//! What an entity keeps of the behaviours it carries, and how a value goes from one version of a
//! script to the next.

use std::any::TypeId;
use std::sync::Arc;

use atlas_ecs::World;
use atlas_lang::{Type, Value as Number};
use atlas_reflect::{FieldSchema, Reflect, Value, WordDigest};
use atlas_vm::GlobalCarry;

use super::{fit, Behaviours, Exports, Field, OwnField};

impl Behaviours {
    /// The bits of what it has of `exports`, and whether they were bound just now.
    fn numbers<'a>(&'a mut self, exports: &'a Arc<Exports>) -> Option<(&'a mut [u64], bool)> {
        let own = self.own(exports)?;
        Some((own.bits.all_mut(), own.bound))
    }
}

fn exports(fields: &[(&str, Number, &[&str])]) -> Arc<Exports> {
    let fields = fields.iter().map(|(name, first, was)| {
        let was = was.iter().map(|w| (*w).to_owned()).collect();
        Field {
            schema: FieldSchema {
                was,
                ..FieldSchema::new(name, "")
            },
            ty: first.ty(),
            first: first.to_bits(),
            shown: true,
            range: None,
        }
    });
    Arc::new(Exports {
        component: "Mover".to_owned(),
        uses: Vec::new(),
        fields: fields.collect(),
    })
}

fn carrying(fields: &[(&str, Value)]) -> Behaviours {
    let mut all = Behaviours::default();
    let fields = fields.iter().map(|(n, v)| ((*n).to_owned(), v.clone()));
    all.carry("Mover", fields.collect());
    all
}

#[test]
fn a_value_fits_a_type_when_nothing_of_it_is_lost() {
    let float = |x: f64| Some(x.to_bits());
    let cases = [
        (Value::Float(2.5), Type::F64, float(2.5)),
        (Value::Int(-3), Type::F64, float(-3.0)),
        (Value::UInt(3), Type::F64, float(3.0)),
        (Value::Int((1 << 53) + 1), Type::F64, None),
        // A document has only 64-bit numbers: 0.1 is the nearest of an `f32`.
        (
            Value::Float(0.1),
            Type::F32,
            Some(u64::from(0.1_f32.to_bits())),
        ),
        (Value::Float(1e300), Type::F32, None),
        (
            Value::Float(f64::INFINITY),
            Type::F32,
            Some(u64::from(f32::INFINITY.to_bits())),
        ),
        (Value::Float(4.0), Type::I32, Some(4)),
        (Value::Float(4.5), Type::I32, None),
        (Value::Float(f64::NAN), Type::I32, None),
        (Value::Float(f64::INFINITY), Type::U64, None),
        (Value::Int(1 << 31), Type::I32, None),
        (Value::Int(1 << 31), Type::U32, Some(1 << 31)),
        (Value::Int(-1), Type::U64, None),
        (Value::UInt(u64::MAX), Type::U64, Some(u64::MAX)),
        (Value::UInt(u64::MAX), Type::I64, None),
        (Value::Bool(true), Type::Bool, Some(1)),
        (Value::Bool(true), Type::I32, None),
        (Value::Int(1), Type::Bool, None),
        (Value::Str("1".to_owned()), Type::I32, None),
    ];
    for (value, ty, bits) in cases {
        assert_eq!(fit(&value, ty), bits, "{value:?} as {ty:?}");
    }
    let odd = f64::from_bits(0xFFF8_0000_0000_1234);
    let one = atlas_math::one_nan_bits(odd);
    assert_eq!(fit(&Value::Float(odd), Type::F64), Some(one));
    let narrow = fit(&Value::Float(odd), Type::F32);
    let one = u64::from(atlas_math::one_nan_bits_f32(f32::NAN));
    assert_eq!(narrow, Some(one));
}

#[test]
fn what_an_entity_keeps_takes_the_order_and_the_types_of_the_script() {
    let first = exports(&[
        ("speed", Number::F64(2.0), &[]),
        ("jumps", Number::I32(1), &[]),
        ("on", Number::Bool(true), &[]),
    ]);
    let mut all = carrying(&[
        ("jumps", Value::Float(4.0)),
        ("speed", Value::Str("x".into())),
    ]);
    assert_eq!(all.value("Mover", "jumps"), Some(Value::Float(4.0)));
    assert_eq!(all.value("Mover", "on"), None);
    let (bits, bound) = all.numbers(&first).unwrap();
    assert!(bound, "its first call");
    assert_eq!(bits, [2.0_f64.to_bits(), 4, 1]);
    bits[1] = 5;
    let (bits, bound) = all.numbers(&first).unwrap();
    assert!(!bound);
    assert_eq!(bits[1], 5);
    // The next version: another order, a new name for `speed`, `jumps` with another type.
    let second = exports(&[
        ("jumps", Number::F32(0.0), &[]),
        ("pace", Number::F64(9.0), &["rate", "speed"]),
        ("on", Number::I32(3), &[]),
    ]);
    let (bits, bound) = all.numbers(&second).unwrap();
    assert!(bound);
    let five = u64::from(5.0_f32.to_bits());
    assert_eq!(bits, [five, 2.0_f64.to_bits(), 3]);
    assert_eq!(all.value("Mover", "speed"), None);
    assert_eq!(all.value("Mover", "pace"), Some(Value::Float(2.0)));
    // Another behaviour is not carried.
    let other = Exports {
        uses: Vec::new(),
        component: "Other".to_owned(),
        fields: Vec::new(),
    };
    assert!(all.numbers(&Arc::new(other)).is_none());
}

#[test]
fn its_own_name_goes_before_an_earlier_one() {
    let version = exports(&[("pace", Number::F64(9.0), &["speed"])]);
    let mut all = carrying(&[("speed", Value::Float(1.0)), ("pace", Value::Float(2.0))]);
    let (bits, _) = all.numbers(&version).unwrap();
    assert_eq!(bits, [2.0_f64.to_bits()]);
}

#[test]
fn the_written_form_comes_back_whole() {
    let first = exports(&[
        ("speed", Number::F32(0.5), &[]),
        ("id", Number::U64(u64::MAX), &[]),
    ]);
    let mut all = carrying(&[]);
    all.carry("Alpha", vec![("on".to_owned(), Value::Bool(true))]);
    let _ = all.numbers(&first).unwrap();
    let value = all.to_value();
    let mut back = Behaviours::default();
    back.apply(&value).unwrap();
    assert_eq!(back.to_value(), value);
    let digest = |b: &Behaviours| {
        let mut digest = WordDigest::new(7);
        b.visit(&mut digest);
        digest.finish()
    };
    let mut plain = WordDigest::new(7);
    value.visit(&mut plain);
    assert_eq!(digest(&all), plain.finish(), "`visit` is `to_value`");
    assert_eq!(digest(&back), digest(&all), "bound or not");
    let names = value.to_string_of_names();
    assert_eq!(names, ["Alpha", "Mover"], "by name, not by arrival");
    for bad in [
        Value::Int(1),
        Value::List(vec![Value::Int(1)]),
        Value::List(vec![Value::Struct(vec![("script".into(), Value::Int(1))])]),
    ] {
        assert!(back.apply(&bad).is_err(), "{bad:?}");
    }
    assert_eq!(back.to_value(), value, "a refused value changes nothing");
}

/// The scripts of a written form, in its order.
trait Names {
    fn to_string_of_names(&self) -> Vec<String>;
}

impl Names for Value {
    fn to_string_of_names(&self) -> Vec<String> {
        let Value::List(items) = self else {
            return Vec::new();
        };
        let script = |item: &Value| match item.field("script") {
            Some(Value::Str(name)) => name.clone(),
            other => format!("{other:?}"),
        };
        items.iter().map(script).collect()
    }
}

#[test]
fn what_does_not_fit_is_told() {
    let version = exports(&[
        ("speed", Number::F64(1.0), &[]),
        ("jumps", Number::I32(1), &["hops"]),
    ]);
    let given = |fields: &[(&str, Value)]| {
        let fields: Vec<_> = fields
            .iter()
            .map(|(n, v)| ((*n).to_owned(), v.clone()))
            .collect();
        let refused = version.refused(&fields);
        refused
            .into_iter()
            .map(|(name, _)| name)
            .collect::<Vec<_>>()
    };
    assert!(given(&[("speed", Value::Int(1)), ("hops", Value::Int(2))]).is_empty());
    assert_eq!(given(&[("speed", Value::Bool(true))]), ["speed"]);
    assert_eq!(given(&[("hops", Value::Float(0.5))]), ["hops"]);
    assert_eq!(given(&[("sped", Value::Int(1))]), ["sped"]);
    // The value under the earlier name is not used beside the new one.
    let both = [("hops", Value::Int(2)), ("jumps", Value::Int(3))];
    assert_eq!(given(&both), ["hops"]);
}

#[test]
fn a_reload_tells_what_became_of_each_field() {
    let old = exports(&[
        ("speed", Number::F64(1.0), &[]),
        ("jumps", Number::I32(1), &[]),
        ("on", Number::Bool(true), &[]),
        ("gone", Number::I32(1), &[]),
        ("wide", Number::I32(1), &[]),
    ]);
    let new = exports(&[
        ("pace", Number::F64(1.0), &["speed"]),
        ("jumps", Number::U32(1), &[]),
        ("on", Number::I32(1), &[]),
        ("fresh", Number::I32(1), &[]),
        ("wide", Number::I64(1), &[]),
    ]);
    let mut carry = GlobalCarry::default();
    new.tell(&old, "", &mut carry);
    assert_eq!(carry.kept, ["pace", "wide"]);
    assert_eq!(carry.reset, ["jumps (where it does not fit)", "on"]);
    assert_eq!(carry.added, ["fresh"]);
    assert_eq!(carry.dropped, ["gone"]);
}

/// The values stay in the row of the component up to a number of them and go to a list past it; so
/// do the behaviours of an entity past the first.
#[test]
fn any_number_of_fields_and_behaviours_is_kept() {
    let names = ["a", "b", "c", "d", "e", "f"];
    for count in 0..=names.len() {
        let fields: Vec<_> = names[..count]
            .iter()
            .map(|name| (*name, Number::I32(1), &[][..]))
            .collect();
        let version = exports(&fields);
        let mut all = carrying(&[]);
        for other in ["Zed", "Alpha", "Nail"] {
            let (bits, _) = all.numbers(&version).unwrap();
            assert_eq!(bits.len(), count);
            for bits in bits {
                *bits += 1;
            }
            all.carry(other, Vec::new());
        }
        assert!(all.carried().eq(["Alpha", "Mover", "Nail", "Zed"]));
        let (bits, bound) = all.numbers(&version).unwrap();
        assert!(!bound && bits.iter().all(|bits| *bits == 4), "{bits:?}");
        // Carried again, it starts again.
        all.carry("Mover", vec![("a".to_owned(), Value::Int(9))]);
        assert_eq!(all.carried().count(), 4);
        let (bits, bound) = all.numbers(&version).unwrap();
        assert!(
            bound && bits.iter().skip(1).all(|bits| *bits == 1),
            "{bits:?}"
        );
        assert_eq!(bits.first(), names[..count].first().map(|_| &9));
    }
}

/// A behaviour with texts among its numbers, made as a language makes one.
#[test]
fn texts_are_values_like_the_numbers() {
    let text = |t: &str| Number::Str(t.into());
    let make = |file: &str, fields: &[(&str, Number, &str)]| {
        let fields = fields.iter().map(|(name, first, was)| {
            let was = vec![(*was).to_owned()];
            let schema = FieldSchema::new(name, "");
            (FieldSchema { was, ..schema }, first.clone())
        });
        Arc::new(Exports::new(file, fields))
    };
    let first = make(
        "scripts/ai/Mover.lua",
        &[
            ("name", text("none"), ""),
            ("speed", Number::F64(2.0), ""),
            ("note", text("n"), ""),
        ],
    );
    assert_eq!(first.component(), "Mover");
    let refused = first.refused(&[("name".to_owned(), Value::Int(3))]);
    assert_eq!(refused[0].1, "3 does not fit in str");
    let given = [("name".to_owned(), Value::Str("door".to_owned()))];
    assert!(first.refused(&given).is_empty());

    let mut all = carrying(&[("name", Value::Str("door".into())), ("note", Value::Int(3))]);
    let mut own = all.own(&first).unwrap();
    assert!(own.bound());
    let values: Vec<_> = own.all().collect();
    assert_eq!(values, [text("door"), Number::F64(2.0), text("n")]);
    assert!(!own.set(2, &text("n")), "the same text");
    assert!(own.set(2, &text("other")));
    assert!(own.set(1, &Number::F64(3.0)));
    assert!(!own.set(1, &Number::F64(3.0)));
    // Of another type, or past the last: nothing.
    assert!(!own.set(1, &text("x")) && !own.set(0, &Number::F64(1.0)));
    assert!(!own.set(3, &text("x")));
    let odd = f64::from_bits(0xFFF8_0000_0000_1234);
    let mut other = all.clone();
    assert!(other.own(&first).unwrap().set(1, &Number::F64(odd)));
    let (bits, bound) = other.numbers(&first).unwrap();
    assert_eq!((bits[1], bound), (atlas_math::one_nan_bits(odd), false));

    // The written form comes back whole, and its digest is that of its value.
    let value = all.to_value();
    let mut back = Behaviours::default();
    back.apply(&value).unwrap();
    assert_eq!(back.to_value(), value);
    let digest = |b: &Behaviours| {
        let mut digest = WordDigest::new(7);
        b.visit(&mut digest);
        digest.finish()
    };
    let mut plain = WordDigest::new(7);
    value.visit(&mut plain);
    let plain = plain.finish();
    assert_eq!((digest(&all), digest(&back)), (plain, plain));

    // The next version: a text keeps its text by an earlier name, and no number takes one.
    let second = make(
        "Mover.lua",
        &[
            ("note", Number::I64(4), ""),
            ("title", text("t"), "name"),
            ("speed", text("fast"), ""),
        ],
    );
    let values: Vec<_> = all.own(&second).unwrap().all().collect();
    assert_eq!(values, [Number::I64(4), text("door"), text("fast")]);
    let carry = Exports::follow("Mover.lua", &[&second], &[&first]).unwrap();
    assert_eq!(carry.kept, ["title"]);
    assert_eq!(carry.reset, ["note", "speed"]);
    assert!(!carry.afresh);
    assert!(Exports::follow("Mover.lua", &[], &[]).is_ok());
    let error = Exports::follow("Mover.lua", &[], &[&first]).unwrap_err();
    assert!(
        error.to_string().contains("no longer a behaviour"),
        "{error}"
    );
}

#[test]
fn a_row_of_numbers_stays_one_cache_line() {
    assert!(size_of::<Behaviours>() <= 64);
}

#[test]
fn a_visit_marks_the_component_only_when_a_value_or_its_order_changed() {
    let version = exports(&[("speed", Number::F64(2.0), &[])]);
    let mut world = World::new();
    let entity = world.spawn((carrying(&[]),)).unwrap();
    let other = world.spawn((7_u32,)).unwrap();
    let id = TypeId::of::<Behaviours>();
    // Whether a visit that sets `speed` (none: only looks) leaves a mark.
    let mut marks = |new: Option<f64>| {
        world.advance_tick();
        let carries = Behaviours::visit_own(&mut world, entity, &version, |own| {
            new.is_some_and(|new| own.set(0, &Number::F64(new)))
        });
        assert!(carries);
        world.changed_tick_id(entity, id) == Some(world.tick())
    };
    assert!(marks(None), "bound: the default is a value now");
    assert!(!marks(None));
    assert!(marks(Some(3.0)));
    assert!(!marks(Some(3.0)));
    assert!(!Behaviours::visit_own(&mut world, other, &version, |_| {
        true
    }));
}

/// Private fields are kept and written as the others, no scene sets them, and a number past the
/// range of its short type does not fit.
#[test]
fn private_fields_and_short_numbers() {
    let field = |name: &str, first: Number, shown, range| {
        let field = OwnField {
            schema: FieldSchema::new(name, "i8"),
            variable: format!("Lamp {name}"),
            shown,
            range,
        };
        (field, first)
    };
    let lamp = Arc::new(Exports::of(
        "Lamp",
        vec!["Camera".to_owned()],
        [
            field("power", Number::I32(3), true, Some((-128, 255))),
            field("left", Number::U32(9), false, Some((0, 255))),
        ],
    ));
    assert_eq!(lamp.uses().collect::<Vec<_>>(), ["Camera"]);
    assert_eq!(lamp.fields().count(), 1);
    let given = |power: i64, left: i64| {
        vec![
            ("power".to_owned(), Value::Int(power)),
            ("left".to_owned(), Value::Int(left)),
        ]
    };
    let refused = |power| {
        let all = lamp.refused(&given(power, 1)).into_iter();
        all.map(|(name, why)| format!("{name}: {why}"))
            .collect::<Vec<_>>()
    };
    let private = "left: the script exports no field that takes it";
    assert_eq!(refused(127), [private]);
    assert_eq!(refused(-129), ["power: -129 does not fit in i8", private]);
    // From a save, which writes them, both come back; what does not fit is the first value.
    for (given, kept) in [(given(-128, 255), [-128, 255]), (given(128, 256), [3, 9])] {
        let mut all = Behaviours::default();
        all.carry("Lamp", given);
        assert!(all.own(&lamp).is_some());
        let of = |name| all.value("Lamp", name).unwrap();
        assert_eq!(of("power"), Value::Int(kept[0]));
        assert_eq!(of("left"), Value::UInt(kept[1].unsigned_abs()));
    }
}
