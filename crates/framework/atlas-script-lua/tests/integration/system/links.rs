//! What the host keeps from call to call (LUA-1): the fields found once, the list of the entities,
//! and a budget that each call has whole.

use atlas_ecs::World;
use atlas_math::Vec3;
use atlas_reflect::{reflect, TypeRegistry};
use atlas_script::{register_math, Bindings, Frame};
use atlas_script_lua::{LuaLimits, LuaSystem};
use proptest::prelude::*;

use crate::common::{at_rest, get, load, load_with, mover, run};

/// A field of every kind a script binds, one inside another struct.
#[derive(Clone, Debug, Default, PartialEq)]
struct Kinds {
    flag: bool,
    small: i32,
    long: i64,
    count: u32,
    wide: u64,
    single: f32,
    double: f64,
    at: Vec3,
}
reflect!(Kinds {
    flag: bool,
    small: i32,
    long: i64,
    count: u32,
    wide: u64,
    single: f32,
    double: f64,
    at: Vec3
});

#[derive(Clone, Debug, Default, PartialEq)]
struct Copy {
    flag: bool,
    small: i32,
    long: i64,
    count: u32,
    wide: u64,
    single: f32,
    double: f64,
    at: Vec3,
}
reflect!(Copy {
    flag: bool,
    small: i32,
    long: i64,
    count: u32,
    wide: u64,
    single: f32,
    double: f64,
    at: Vec3
});

const PATHS: [&str; 10] = [
    "flag", "small", "long", "count", "wide", "single", "double", "at.x", "at.y", "at.z",
];

fn kinds() -> impl Strategy<Value = Kinds> {
    let whole = (any::<i32>(), any::<i64>(), any::<u32>());
    let numbers = (any::<f32>(), any::<f64>(), any::<[i16; 3]>());
    (any::<bool>(), whole, 0..=i64::MAX as u64, numbers).prop_map(
        |(flag, (small, long, count), wide, (single, double, at))| Kinds {
            flag,
            small,
            long,
            count,
            wide,
            single,
            double,
            at: Vec3::new(at[0].into(), at[1].into(), at[2].into()),
        },
    )
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn a_linked_field_reads_and_writes_like_the_path(from in kinds(), to in kinds()) {
        let mut types = TypeRegistry::new();
        register_math(&mut types).unwrap();
        types.register_component::<Kinds>().unwrap();
        types.register_component::<Copy>().unwrap();
        let copies = PATHS.map(|p| format!("e.Copy.{p} = e.Kinds.{p}")).join("\n");
        let text = format!(
            "access = {{ reads = {{ 'Kinds' }}, writes = {{ 'Copy' }} }}\nfunction tick(e)\n{copies}\nend"
        );
        let bindings = Bindings::from_registry(&types);
        let mut system = LuaSystem::load("copy.lua", &text, &bindings).unwrap();
        let old = Copy { double: to.double, at: to.at, ..Copy::default() };
        let (mut world, mut wanted) = (World::new(), World::new());
        let entity = world.spawn((from.clone(), old.clone())).unwrap();
        let same = wanted.spawn((from, old)).unwrap();
        for path in PATHS {
            let kinds = types.component(&wanted, same, "Kinds").unwrap();
            let value = atlas_reflect::get_path(kinds, path).unwrap();
            types.set_component_path(&mut wanted, same, "Copy", path, &value).unwrap();
        }
        let frame = Frame { dt: 0.5, actions: &at_rest, screens: None, sounds: None, saves: None };
        prop_assert!(system.run(&mut world, &types, &frame).is_empty());
        let bits = |world: &World, of| format!("{:?}", world.get::<Copy>(of).unwrap());
        prop_assert_eq!(bits(&world, entity), bits(&wanted, same));
    }
}

#[test]
fn each_entity_still_has_its_own_budget() {
    // About 6 000 of 10 000 instructions for each entity but the third, which never ends.
    let text = "access = { writes = { 'Mover' } }
        function tick(e)
            local n = 0
            for i = 1, 3000 do n = n + i end
            while e.Mover.count == 5 do end
            e.Mover.speed = n
        end";
    let limits = LuaLimits {
        instructions: 10_000,
        ..LuaLimits::default()
    };
    let mut system = load_with(text, limits).unwrap();
    let mut world = World::new();
    let all = [0, 0, 5, 0, 0].map(|count| world.spawn((mover(0.0, 0.0, count),)).unwrap());
    for _ in 0..2 {
        let stopped = (Some(all[2]), "ATL-LUA-0005".to_owned());
        assert_eq!(run(&mut system, &mut world), [stopped]);
    }
    let speeds = all.map(|entity| get(&world, entity).speed);
    assert_eq!(speeds.map(|s| s > 0.0), [true, true, false, true, true]);
}

#[test]
fn a_despawned_entity_leaves_the_kept_list() {
    let mut system = load(
        "access = { writes = { 'Mover' } }
        function tick(e) e.Mover.count = e.Mover.count + 1 end",
    );
    let mut world = World::new();
    let first = world.spawn((mover(0.0, 0.0, 0),)).unwrap();
    let second = world.spawn((mover(0.0, 0.0, 10),)).unwrap();
    for _ in 0..2 {
        assert!(run(&mut system, &mut world).is_empty());
    }
    assert_eq!([first, second].map(|e| get(&world, e).count), [2, 12]);
    assert!(world.despawn(first));
    assert!(run(&mut system, &mut world).is_empty());
    assert_eq!(get(&world, second).count, 13);
    let third = world.spawn((mover(0.0, 0.0, 20),)).unwrap();
    assert!(run(&mut system, &mut world).is_empty());
    assert_eq!([second, third].map(|e| get(&world, e).count), [14, 21]);
    // Another world with as many changes behind it is not the one the list is of.
    let mut other = World::new();
    let there = other.spawn((mover(0.0, 0.0, 30),)).unwrap();
    assert!(run(&mut system, &mut other).is_empty());
    assert_eq!(get(&other, there).count, 31);
}

/// Another `Mover`, with its fields elsewhere and one of another type.
mod other {
    use atlas_reflect::reflect;

    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct Mover {
        pub active: bool,
        pub count: i32,
        pub speed: f32,
    }
    reflect!(Mover {
        active: bool,
        count: i32,
        speed: f32
    });
}

#[test]
fn a_component_of_another_registry_is_found_again() {
    let mut types = TypeRegistry::new();
    types.register_component::<other::Mover>().unwrap();
    let mut system = LuaSystem::load(
        "test.lua",
        "access = { writes = { 'Mover' } }
        function tick(e) e.Mover.count = e.Mover.count + 1 e.Mover.speed = 2 end",
        &Bindings::from_registry(&types),
    )
    .unwrap();
    // The registry of the other tests has a component of this name with more fields, and those
    // of this one at other places.
    let mut world = World::new();
    let entity = world.spawn((mover(0.0, 0.0, 5),)).unwrap();
    for turn in 1..3 {
        assert!(run(&mut system, &mut world).is_empty());
        let made = get(&world, entity);
        assert_eq!((made.count, made.speed), (5 + turn, 2.0));
        let mut there = World::new();
        let at = there.spawn((other::Mover::default(),)).unwrap();
        let frame = Frame {
            dt: 0.5,
            actions: &at_rest,
            screens: None,
            sounds: None,
            saves: None,
        };
        assert!(system.run(&mut there, &types, &frame).is_empty());
        let made = there.get::<other::Mover>(at).unwrap();
        let wanted = other::Mover {
            active: false,
            count: 1,
            speed: 2.0,
        };
        assert_eq!(*made, wanted);
    }
}
