//! The kept list of entities of [`Targets`](super::Targets).

use atlas_ecs::World;
use atlas_reflect::{reflect, TypeRegistry};

use atlas_core::Result;
use atlas_lang::ir::{
    Block, Function, Global, GlobalId, Import, ImportId, Inst, Local, LocalInfo, Module, Terminator,
};
use atlas_lang::{BinOp, Type, Value};

use crate::program::{CheckedScript, ProgramLanguage, ProgramSystem, Unit, View};
use crate::{load_as, ActionState, Bindings, Budgets, Frame, Language};

/// A language with one program: `tick` puts 1 in the module variable `n`, which keeps it on
/// the road that has the list, and adds it to `Counter::count`.
#[derive(Debug)]
struct Counting;

const COUNTING: Language = Language {
    name: "Counting",
    extension: "count",
    version: "1",
    sandboxed: true,
    deterministic: true,
    load: load_as::<ProgramSystem<Counting>>,
};

impl ProgramLanguage for Counting {
    fn language() -> &'static Language {
        &COUNTING
    }

    fn check(_: &str, _: &str, _: &Bindings) -> Result<CheckedScript> {
        let import = |name: &str, params, ret| Import {
            name: name.to_owned(),
            params,
            ret,
        };
        let int = Type::I32;
        let (one, count, sum) = (Local(0), Local(1), Local(2));
        let tick = Function {
            name: "tick".to_owned(),
            params: 0,
            ret: None,
            locals: vec![LocalInfo::temp(int); 3],
            blocks: vec![Block {
                insts: vec![
                    Inst::Const {
                        dst: one,
                        value: Value::I32(1),
                    },
                    Inst::Store {
                        global: GlobalId(0),
                        src: one,
                    },
                    Inst::Host {
                        import: ImportId(0),
                        args: vec![],
                        dst: Some(count),
                    },
                    Inst::Binary {
                        op: BinOp::Add,
                        ty: int,
                        dst: sum,
                        a: count,
                        b: one,
                    },
                    Inst::Host {
                        import: ImportId(1),
                        args: vec![sum],
                        dst: None,
                    },
                ],
                marks: vec![],
                term: Terminator::Return(None),
            }],
        };
        Ok(CheckedScript {
            module: Module {
                globals: vec![Global {
                    name: "n".to_owned(),
                    ty: int,
                }],
                imports: vec![
                    import("get:Counter.count", vec![], Some(int)),
                    import("set:Counter.count", vec![int], None),
                ],
                functions: vec![tick],
                init: None,
            },
            units: vec![Unit {
                entry: "tick".to_owned(),
                views: vec![View {
                    name: "c".to_owned(),
                    component: "Counter".to_owned(),
                    write: true,
                }],
                ..Unit::default()
            }],
            constants: std::collections::BTreeSet::new(),
            exported: vec![],
            behaviour: false,
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Counter {
    count: i32,
}
reflect!(Counter { count: i32 });

#[derive(Clone, Debug, Default, PartialEq)]
struct Other {
    count: i32,
}
reflect!(Other { count: i32 });

/// The list is emptied by hand after each run: a run that counts nothing used the kept
/// list, and one that counts gathered it again.
#[test]
fn the_target_list_is_kept_until_an_entity_changes() {
    let mut types = TypeRegistry::new();
    types.register_component::<Counter>().unwrap();
    types.register_component::<Other>().unwrap();
    let bindings = Bindings::from_registry(&types);
    let budgets = Budgets::default();
    let mut system =
        <ProgramSystem<Counting> as crate::ScriptHost>::load("a.count", "", &bindings, &budgets)
            .unwrap();
    let mut world = World::new();
    let e = world.spawn((Counter { count: 0 },)).unwrap();
    let mut gathers = |world: &mut World| {
        let count = |world: &World| world.get::<Counter>(e).unwrap().count;
        let before = count(world);
        let frame = Frame {
            dt: 0.5,
            actions: &|_| ActionState::default(),
            screens: None,
            sounds: None,
            saves: None,
        };
        assert!(system.run(world, &types, &frame).is_empty());
        system.parts[0].targets.entities.clear();
        count(world) != before
    };
    assert!(gathers(&mut world), "the first run");
    assert!(!gathers(&mut world), "nothing changed");
    world.get_mut::<Counter>(e).unwrap().count = 5;
    world.advance_tick();
    assert!(!gathers(&mut world), "only a value and the tick changed");
    let other = world.spawn((Other { count: 0 },)).unwrap();
    assert!(gathers(&mut world), "an entity appeared");
    assert!(!gathers(&mut world));
    assert!(world.insert(e, Other { count: 0 }));
    assert!(gathers(&mut world), "a component was added");
    assert!(world.remove::<Other>(e));
    assert!(gathers(&mut world), "a component was removed");
    assert!(world.despawn(other));
    assert!(gathers(&mut world), "an entity left");
    assert!(!gathers(&mut world));
    world.set_tick(0);
    assert!(gathers(&mut world), "the tick went back: a load");
}
