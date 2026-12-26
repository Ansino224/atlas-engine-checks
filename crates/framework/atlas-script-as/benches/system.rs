//! Script system cost (targets T-53, T-225 and T-226, audit 2026-11-28 O8): one tick of a script over
//! 1 000 entities that reads two fields and writes one, so the per-entity overhead (field access,
//! pending writes, the call into the machine) shows; and the parts of that cost, one body each.
//! `many_100k` is the same script over 100 000 entities on 1 to 12 threads.
//! Run with `cargo bench -p atlas-script-as --bench system`.

use atlas_ecs::{Component, JobSystem, World};
use atlas_math::Vec3;
use atlas_reflect::{reflect, Describe, TypeRegistry};
use atlas_script::{register_math, ActionState, Behaviours, Bindings, EntitySinks, Frame};
use atlas_script_as::ScriptSystem;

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

/// A component with values of several numbers, as the engine's transform has them.
#[derive(Clone, Debug, Default, PartialEq)]
struct Spot {
    translation: Vec3,
    velocity: Vec3,
}
reflect!(Spot {
    translation: Vec3,
    velocity: Vec3
});

fn at_rest(_: &str) -> ActionState {
    ActionState::default()
}

#[divan::bench(sample_count = 20, sample_size = 5)]
fn tick_1000(bencher: divan::Bencher<'_, '_>) {
    tick(bencher, "m.distance += m.speed * dt();");
}

/// What a maths call costs (ASL-4): the script of [`tick_1000`] with a root of a number, with the
/// exponent `**` lowers to an instruction for, and with the same number of products in its place.
#[divan::bench(sample_count = 20, sample_size = 5, args = [
    "m.distance += m.speed * dt();",
    "m.distance += (m.speed * m.speed) * dt();",
    "m.distance += sqrt(m.speed) * dt();",
    "m.distance += (m.speed ** 2) * dt();",
    "m.distance += min(m.speed, 500.0) * dt();",
])]
fn maths_1000(bencher: divan::Bencher<'_, '_>, body: &str) {
    tick(bencher, body);
}

/// The parts of [`tick_1000`]: the call alone, then with one host call, one and two field reads
/// and one field write.
#[divan::bench(sample_count = 20, sample_size = 5, args = [
    "",
    "double a = dt();",
    "double a = m.speed;",
    "double a = m.speed; double b = m.distance;",
    "m.distance = 1.0;",
])]
fn parts_1000(bencher: divan::Bencher<'_, '_>, body: &str) {
    tick(bencher, body);
}

/// Whole values beside the same work written number by number (ASL-6).
#[divan::bench(sample_count = 20, sample_size = 5, args = [
    "Vec3 v = m.translation; m.translation = v;",
    "double x = m.translation.x; double y = m.translation.y; double z = m.translation.z; \
     m.translation.x = x; m.translation.y = y; m.translation.z = z;",
    "m.translation += m.velocity * dt();",
    "m.translation.x += m.velocity.x * dt(); m.translation.y += m.velocity.y * dt(); \
     m.translation.z += m.velocity.z * dt();",
    "double d = dt(); m.translation.x += m.velocity.x * d; m.translation.y += m.velocity.y * d; \
     m.translation.z += m.velocity.z * d;",
])]
fn whole_1000(bencher: divan::Bencher<'_, '_>, body: &str) {
    let spots = (0..ENTITIES).map(|i| Spot {
        translation: Vec3::ZERO,
        velocity: Vec3::splat(i as f64),
    });
    if let Some((mut system, mut world, types)) = script_over("Spot", body, spots) {
        bencher.bench_local(|| system.run(&mut world, &types, &frame()));
    }
}

/// What the own values of an entity cost (T-439): a behaviour with four exported fields over
/// 10 000 carriers, and the same script as a system, whose four variables are one for all.
#[divan::bench(sample_count = 100, sample_size = 2, args = [true, false])]
fn fields_10k(bencher: divan::Bencher<'_, '_>, own: bool) {
    let (export, behaviour) = if own {
        ("[export] ", "[behaviour] ")
    } else {
        ("", "")
    };
    let script = format!(
        "{export}double pace = 1.5, gain = 0.5, bias = 0.25, top = 1e9;\n \
         {behaviour}void tick(Mover& m) {{ \
         m.distance = min(m.distance * gain + m.speed * pace * dt() + bias, top); }}"
    );
    let movers = (0..10_000).map(|i| Mover {
        speed: f64::from(i),
        distance: 0.0,
    });
    if let Some((mut system, mut world, types)) = script_of(&script, movers) {
        let entities: Vec<_> = world.iter_entities().filter(|_| own).collect();
        for entity in entities {
            let mut carried = Behaviours::default();
            carried.carry("bench", Vec::new());
            world.insert(entity, carried);
        }
        bencher.bench_local(|| system.run(&mut world, &types, &frame()));
    }
}

/// One tick of the script of [`tick_1000`] over 100 000 entities on these many threads.
#[divan::bench(sample_count = 40, sample_size = 5, args = [1, 2, 6, 12])]
fn many_100k(bencher: divan::Bencher<'_, '_>, threads: usize) {
    let (Some((mut system, mut world, types)), Ok(jobs)) = (
        crowd("m.distance += m.speed * dt();", 100_000),
        JobSystem::new(threads),
    ) else {
        return;
    };
    bencher.bench_local(|| {
        let sinks = EntitySinks::default();
        system.run_on(&jobs, &mut world, &types, &frame(), sinks)
    });
}

fn frame() -> Frame<'static> {
    Frame {
        dt: 0.5,
        actions: &at_rest,
        screens: None,
        sounds: None,
        saves: None,
    }
}

/// One tick of a script with this body over [`ENTITIES`] entities.
fn tick(bencher: divan::Bencher<'_, '_>, body: &str) {
    if let Some((mut system, mut world, types)) = crowd(body, ENTITIES) {
        bencher.bench_local(|| system.run(&mut world, &types, &frame()));
    }
}

/// The script with this body, `count` entities for it and their types.
fn crowd(body: &str, count: usize) -> Option<(ScriptSystem, World, TypeRegistry)> {
    let movers = (0..count).map(|i| Mover {
        speed: i as f64,
        distance: 0.0,
    });
    script_over("Mover", body, movers)
}

/// The script with this body for the component `name`, an entity for each of `rows` and their
/// types.
fn script_over<T: Component + Describe + Default>(
    name: &str,
    body: &str,
    rows: impl Iterator<Item = T>,
) -> Option<(ScriptSystem, World, TypeRegistry)> {
    script_of(&format!("void tick({name}& m) {{ {body} }}"), rows)
}

/// The script, an entity for each of `rows` and their types.
fn script_of<T: Component + Describe + Default>(
    script: &str,
    rows: impl Iterator<Item = T>,
) -> Option<(ScriptSystem, World, TypeRegistry)> {
    let mut types = TypeRegistry::new();
    register_math(&mut types).ok()?;
    types.register_component::<T>().ok()?;
    let bindings = Bindings::from_registry(&types);
    let system = ScriptSystem::load("bench.as", script, &bindings)
        .map_err(|error| eprintln!("the bench script does not load: {error}"))
        .ok()?;
    let mut world = World::new();
    world.spawn_batch(rows.map(|row| (row,))).ok()?;
    Some((system, world, types))
}
