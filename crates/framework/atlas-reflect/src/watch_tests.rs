//! Tests of `watch`.

use std::any::Any;
use std::sync::atomic::{AtomicU64, Ordering};

use atlas_core::{AtlasError, Result};
use atlas_ecs::{Entity, World};

use crate::{
    reflect, Describe, PropertyChanged, PropertyWatch, Reflect, TypeInfo, TypeRegistry, Value,
    WatchPoll,
};

#[derive(Debug, Default, PartialEq, Clone)]
struct Inner {
    b: f64,
    c: f64,
}
reflect!(Inner { b: f64, c: f64 });

#[derive(Debug, Default, PartialEq, Clone)]
struct Outer {
    a: Inner,
    n: u8,
    tags: Vec<u8>,
}
reflect!(Outer {
    a: Inner,
    n: u8,
    tags: Vec<u8>
});

#[derive(Debug, Default, PartialEq, Clone)]
struct Other {
    x: f64,
}
reflect!(Other { x: f64 });

/// A hand-written enum in the shape `derive(Reflect)` gives: `{ Variant: payload }`, and no
/// `field` for the variant name.
#[derive(Debug, Default, PartialEq, Clone)]
enum Shape {
    #[default]
    Point,
    Circle(f64),
}

impl Reflect for Shape {
    fn to_value(&self) -> Value {
        match self {
            Self::Point => Value::Str("Point".into()),
            Self::Circle(r) => {
                Value::Struct(vec![("Circle".into(), Value::List(vec![Value::Float(*r)]))])
            }
        }
    }

    fn apply(&mut self, _value: &Value) -> Result<()> {
        Err(AtlasError::InvalidArgument("not needed".into()))
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

impl Describe for Shape {
    fn type_info() -> TypeInfo {
        TypeInfo::new("Shape", Vec::new())
    }
}

#[derive(Debug, Default, PartialEq, Clone)]
struct Holder {
    shape: Shape,
    k: u8,
}
reflect!(Holder {
    shape: Shape,
    k: u8
});

fn outer(b: f64) -> Outer {
    Outer {
        a: Inner { b, c: 1.0 },
        n: 2,
        tags: vec![1, 2],
    }
}

fn setup() -> (World, TypeRegistry, Entity) {
    let mut registry = TypeRegistry::new();
    registry.register_component::<Outer>().unwrap();
    registry.register_component::<Other>().unwrap();
    registry.register_component::<Holder>().unwrap();
    let mut world = World::new();
    world.set_tick(10);
    let e = world.spawn((outer(0.5),)).unwrap();
    (world, registry, e)
}

fn changed(path: &str, old: Value, new: Value) -> PropertyChanged {
    PropertyChanged {
        path: path.into(),
        old,
        new,
    }
}

#[test]
fn poll_reports_only_the_changed_leaf_with_old_and_new() {
    let (mut world, registry, e) = setup();
    let mut watch = PropertyWatch::new(&registry, &world, e, "Outer").unwrap();
    assert_eq!((watch.entity(), watch.component()), (e, "Outer"));
    world.advance_tick();
    world.get_mut::<Outer>(e).unwrap().a.b = 4.0;
    assert_eq!(
        watch.poll(&registry, &world),
        WatchPoll::Changed(vec![changed("a.b", Value::Float(0.5), Value::Float(4.0))])
    );
    assert_eq!(
        watch.poll(&registry, &world),
        WatchPoll::Unchanged,
        "seen once"
    );
    // Several leaves come in declaration order; a list is one leaf.
    world.advance_tick();
    {
        let o = world.get_mut::<Outer>(e).unwrap();
        o.tags.push(3);
        o.a.c = 2.0;
        o.n = 7;
    }
    world.advance_tick();
    assert_eq!(
        watch.poll(&registry, &world),
        WatchPoll::Changed(vec![
            changed("a.c", Value::Float(1.0), Value::Float(2.0)),
            changed("n", Value::UInt(2), Value::UInt(7)),
            changed(
                "tags",
                Value::List(vec![Value::UInt(1), Value::UInt(2)]),
                Value::List(vec![Value::UInt(1), Value::UInt(2), Value::UInt(3)])
            ),
        ])
    );
    // The path goes back through `set_component_path`.
    registry
        .set_component_path(&mut world, e, "Outer", "a.b", &Value::Float(9.0))
        .unwrap();
    assert_eq!(world.get::<Outer>(e).unwrap().a, Inner { b: 9.0, c: 2.0 });
}

#[test]
fn an_enum_payload_and_a_list_are_one_leaf_each() {
    let (mut world, registry, _) = setup();
    let e = world.spawn((Holder::default(),)).unwrap();
    let mut watch = PropertyWatch::new(&registry, &world, e, "Holder").unwrap();
    world.get_mut::<Holder>(e).unwrap().shape = Shape::Circle(2.0);
    assert_eq!(
        watch.poll(&registry, &world),
        WatchPoll::Changed(vec![changed(
            "shape",
            Value::Str("Point".into()),
            Value::Struct(vec![(
                "Circle".into(),
                Value::List(vec![Value::Float(2.0)])
            )])
        )])
    );
    world.get_mut::<Holder>(e).unwrap().shape = Shape::Circle(3.0);
    assert_eq!(
        watch.poll(&registry, &world),
        WatchPoll::Changed(vec![changed(
            "shape",
            Value::Struct(vec![(
                "Circle".into(),
                Value::List(vec![Value::Float(2.0)])
            )]),
            Value::Struct(vec![(
                "Circle".into(),
                Value::List(vec![Value::Float(3.0)])
            )])
        )]),
        "the payload is not split into `shape.Circle`"
    );
}

#[test]
fn writing_the_same_value_reports_nothing() {
    let (mut world, registry, e) = setup();
    let mut watch = PropertyWatch::new(&registry, &world, e, "Outer").unwrap();
    world.advance_tick();
    *world.get_mut::<Outer>(e).unwrap() = outer(0.5);
    assert_eq!(watch.poll(&registry, &world), WatchPoll::Unchanged);
}

#[test]
fn a_write_to_another_row_of_the_chunk_is_unchanged() {
    let (mut world, registry, e) = setup();
    let neighbour = world.spawn((outer(0.5),)).unwrap();
    let mut watch = PropertyWatch::new(&registry, &world, e, "Outer").unwrap();
    world.advance_tick();
    world.get_mut::<Outer>(neighbour).unwrap().a.b = 8.0;
    assert_eq!(
        world.changed_tick_id(e, std::any::TypeId::of::<Outer>()),
        Some(world.tick()),
        "the chunk moved"
    );
    assert_eq!(watch.poll(&registry, &world), WatchPoll::Unchanged);
}

#[test]
fn a_write_in_the_tick_of_the_last_read_is_seen() {
    let (mut world, registry, e) = setup();
    // Written in the tick of the read, after it.
    let mut watch = PropertyWatch::new(&registry, &world, e, "Outer").unwrap();
    world.get_mut::<Outer>(e).unwrap().n = 3;
    assert_eq!(
        watch.poll(&registry, &world),
        WatchPoll::Changed(vec![changed("n", Value::UInt(2), Value::UInt(3))])
    );
    // Written in a later tick, then read in that tick and written again after the read.
    world.advance_tick();
    world.get_mut::<Outer>(e).unwrap().n = 4;
    assert_eq!(
        watch.poll(&registry, &world),
        WatchPoll::Changed(vec![changed("n", Value::UInt(3), Value::UInt(4))])
    );
    world.get_mut::<Outer>(e).unwrap().n = 5;
    assert_eq!(
        watch.poll(&registry, &world),
        WatchPoll::Changed(vec![changed("n", Value::UInt(4), Value::UInt(5))])
    );
    world.advance_tick();
    assert_eq!(watch.poll(&registry, &world), WatchPoll::Unchanged);
}

/// A component that changes through a shared reference, so without a change tick: it shows
/// whether a poll read the value.
#[derive(Debug, Default)]
struct Gauge(AtomicU64);

impl Reflect for Gauge {
    fn to_value(&self) -> Value {
        Value::UInt(self.0.load(Ordering::Relaxed))
    }

    fn apply(&mut self, value: &Value) -> Result<()> {
        self.0.get_mut().apply(value)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

impl Describe for Gauge {
    fn type_info() -> TypeInfo {
        TypeInfo::new("Gauge", Vec::new())
    }
}

#[test]
fn a_column_older_than_the_last_read_is_not_read() {
    let mut registry = TypeRegistry::new();
    registry.register_component::<Gauge>().unwrap();
    let mut world = World::new();
    world.set_tick(10);
    let e = world.spawn((Gauge::default(),)).unwrap();
    let mut watch = PropertyWatch::new(&registry, &world, e, "Gauge").unwrap();
    let store = |world: &World, n| world.get::<Gauge>(e).unwrap().0.store(n, Ordering::Relaxed);
    // The stamp at the tick of the last read is read again; one tick later it is not.
    store(&world, 1);
    assert!(matches!(
        watch.poll(&registry, &world),
        WatchPoll::Changed(_)
    ));
    world.advance_tick();
    assert_eq!(watch.poll(&registry, &world), WatchPoll::Unchanged);
    store(&world, 2);
    assert_eq!(watch.poll(&registry, &world), WatchPoll::Unchanged);
}

#[test]
fn a_rewound_world_or_one_assigned_over_it_is_read_again() {
    let (mut world, registry, e) = setup();
    let mut watch = PropertyWatch::new(&registry, &world, e, "Outer").unwrap();
    // A write at an old tick, with the clock back where it was.
    world.set_tick(3);
    world.get_mut::<Outer>(e).unwrap().n = 9;
    world.set_tick(10);
    assert_eq!(
        watch.poll(&registry, &world),
        WatchPoll::Changed(vec![changed("n", Value::UInt(2), Value::UInt(9))])
    );
    // Another world in its place, with the same entity and generation and an older stamp.
    let mut other = World::new();
    assert_eq!(other.spawn((outer(0.5),)).unwrap(), e);
    other.set_tick(10);
    assert_eq!(other.generation(), world.generation());
    world = other;
    assert_eq!(
        watch.poll(&registry, &world),
        WatchPoll::Changed(vec![changed("n", Value::UInt(9), Value::UInt(2))])
    );
}

#[test]
fn a_despawned_entity_is_gone_and_a_replaced_world_is_compared() {
    let (mut world, registry, e) = setup();
    let mut watch = PropertyWatch::new(&registry, &world, e, "Outer").unwrap();
    // A component removed is gone; back again, it is compared with the last values.
    world.advance_tick();
    assert!(world.remove::<Outer>(e));
    assert!(world.insert(e, Other { x: 1.0 }));
    assert_eq!(watch.poll(&registry, &world), WatchPoll::Gone);
    assert_eq!(
        watch.poll(&registry, &world),
        WatchPoll::Gone,
        "the watch stays"
    );
    world.advance_tick();
    assert!(world.insert(e, outer(6.0)));
    assert_eq!(
        watch.poll(&registry, &world),
        WatchPoll::Changed(vec![changed("a.b", Value::Float(0.5), Value::Float(6.0))])
    );
    // A swapped world with the same entity and old ticks is compared, never trusted.
    world.advance_tick();
    let mut fresh = World::new();
    let same = fresh.spawn((outer(7.0),)).unwrap();
    assert_eq!(same, e);
    let _ = world.replace(fresh);
    assert_eq!(
        world.changed_tick_id(e, std::any::TypeId::of::<Outer>()),
        Some(0)
    );
    assert_eq!(
        watch.poll(&registry, &world),
        WatchPoll::Changed(vec![changed("a.b", Value::Float(6.0), Value::Float(7.0))])
    );
    assert!(world.despawn(e));
    assert_eq!(watch.poll(&registry, &world), WatchPoll::Gone);
}

#[test]
fn a_watch_of_an_unknown_component_is_not_found() {
    let (world, registry, e) = setup();
    for name in ["Nope", "Other"] {
        assert!(matches!(
            PropertyWatch::new(&registry, &world, e, name),
            Err(AtlasError::NotFound(_))
        ));
    }
}

#[test]
fn nan_equals_nan_and_negative_zero_is_a_change() {
    let (mut world, registry, e) = setup();
    world.get_mut::<Outer>(e).unwrap().a.b = f64::NAN;
    let mut watch = PropertyWatch::new(&registry, &world, e, "Outer").unwrap();
    world.advance_tick();
    // Another NaN (other payload bits) is the same value.
    world.get_mut::<Outer>(e).unwrap().a.b = f64::from_bits(f64::NAN.to_bits() ^ 1);
    assert_eq!(watch.poll(&registry, &world), WatchPoll::Unchanged);
    world.get_mut::<Outer>(e).unwrap().a.b = 0.0;
    world.advance_tick();
    let WatchPoll::Changed(list) = watch.poll(&registry, &world) else {
        panic!("NaN to 0 is a change");
    };
    assert_eq!(list.len(), 1);
    assert!(matches!(list[0].old, Value::Float(v) if v.is_nan()));
    world.get_mut::<Outer>(e).unwrap().a.b = -0.0;
    world.advance_tick();
    assert_eq!(
        watch.poll(&registry, &world),
        WatchPoll::Changed(vec![changed("a.b", Value::Float(0.0), Value::Float(-0.0))])
    );
    // The same float written again is no change.
    world.get_mut::<Outer>(e).unwrap().a.c = 1.0;
    world.advance_tick();
    assert_eq!(watch.poll(&registry, &world), WatchPoll::Unchanged);
}

#[test]
fn floats_inside_an_enum_payload_follow_the_same_rule() {
    let (mut world, registry, _) = setup();
    let e = world
        .spawn((Holder {
            shape: Shape::Circle(f64::NAN),
            k: 0,
        },))
        .unwrap();
    let mut watch = PropertyWatch::new(&registry, &world, e, "Holder").unwrap();
    world.advance_tick();
    world.get_mut::<Holder>(e).unwrap().shape = Shape::Circle(f64::NAN);
    assert_eq!(
        watch.poll(&registry, &world),
        WatchPoll::Unchanged,
        "NaN in a payload"
    );
    world.get_mut::<Holder>(e).unwrap().shape = Shape::Circle(0.0);
    let _ = watch.poll(&registry, &world);
    world.get_mut::<Holder>(e).unwrap().shape = Shape::Circle(-0.0);
    let circle =
        |r: f64| Value::Struct(vec![("Circle".into(), Value::List(vec![Value::Float(r)]))]);
    assert_eq!(
        watch.poll(&registry, &world),
        WatchPoll::Changed(vec![changed("shape", circle(0.0), circle(-0.0))]),
        "negative zero in a payload"
    );
}
