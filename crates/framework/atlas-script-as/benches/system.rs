//! Script system cost (target T-53, audit 2026-11-28 O8): one tick of a script over 1 000
//! entities that reads two fields and writes one, so the per-entity overhead (field access,
//! pending writes, the call into the machine) shows. Run with
//! `cargo bench -p atlas-script-as --bench system`.

use atlas_ecs::World;
use atlas_reflect::{reflect, TypeRegistry};
use atlas_script_as::{ActionState, Bindings, Frame, ScriptSystem};

/// Entities the script runs over.
const ENTITIES: usize = 1_000; // fixed: a thousand entities of one script system

fn main() {
    divan::main();
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Mover {
    speed: f64,
    distance: f64,
}
reflect!(Mover {
    speed: f64,
    distance: f64
});

fn at_rest(_: &str) -> ActionState {
    ActionState::default()
}

#[divan::bench(sample_count = 20, sample_size = 5)]
fn tick_1000(bencher: divan::Bencher<'_, '_>) {
    let mut types = TypeRegistry::new();
    if types.register_component::<Mover>().is_err() {
        return;
    }
    let bindings = Bindings::from_registry(&types);
    let script = "void tick(Mover& m) { m.distance += m.speed * dt(); }";
    let mut system = match ScriptSystem::load("bench.as", script, &bindings) {
        Ok(s) => s,
        Err(error) => {
            eprintln!("the bench script does not load: {error}");
            return;
        }
    };
    let mut world = World::new();
    for i in 0..ENTITIES {
        let speed = i as f64;
        if world
            .spawn((Mover {
                speed,
                distance: 0.0,
            },))
            .is_err()
        {
            return;
        }
    }
    let frame = Frame {
        dt: 0.5,
        actions: &at_rest,
        screens: None,
        sounds: None,
        saves: None,
    };
    bencher.bench_local(|| system.run(&mut world, &types, &frame));
}
