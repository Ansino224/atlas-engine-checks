//! What a component of an `.ats` file costs a step beside the same behaviour of an `.as` file, over
//! 10 000 carriers on one thread (T-439 and its body): the fields of an entity, a function of the
//! component, the place of the entity, and an `on start` that everybody has had.
//! Run with `cargo bench -p atlas-script-ats --bench component`.

use atlas_ecs::World;
use atlas_math::{Quat, Vec3};
use atlas_reflect::{reflect, TypeRegistry};
use atlas_script::{register_math, ActionState, Behaviours, Bindings, Frame};

const CARRIERS: usize = 10_000; // fixed: that of T-439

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

#[derive(Clone, Debug, Default, PartialEq)]
struct LocalTransform {
    translation: Vec3,
    rotation: Quat,
    scale: Vec3,
}
reflect!(LocalTransform {
    translation: Vec3,
    rotation: Quat,
    scale: Vec3
});

/// The body of `fields_10k` of `atlas-script-as`: four fields that are read.
const READ: [&str; 2] = [
    "[export] double pace = 1.5, gain = 0.5, bias = 0.25, top = 1e9;
[behaviour] void tick(Mover& m) {
    m.distance = min(m.distance * gain + m.speed * pace * dt() + bias, top);
}",
    "#! atlas script 1
component Bench:
    uses var m: Mover
    export var pace = 1.5
    export var gain = 0.5
    export var bias = 0.25
    export var top = 1e9

    on tick:
        m.distance = min(m.distance * gain + m.speed * pace * dt + bias, top)
",
];

/// Two fields that change, through a function.
const WRITTEN: [&str; 2] = [
    "[export] double rate = 1.5, total = 0.0;
[export] int64 times = 0;
void add(double x) { total += x * rate; times += 1; }
[behaviour] void tick(const Mover& m) { add(m.speed * dt()); }",
    "#! atlas script 1
component Bench:
    uses m: Mover
    export var rate = 1.5
    var total = 0.0
    var times = 0

    on tick:
        add(m.speed * dt)

    func add(x: float):
        total += x * rate
        times += 1
",
];

/// The place of the entity.
const PLACE: [&str; 2] = [
    "[export] double speed = 2.0;
[behaviour] void tick(LocalTransform& t) { t.translation.y += speed * dt(); }",
    "#! atlas script 1
component Bench:
    export var speed = 2.0

    on tick:
        entity.position.y += speed * dt
",
];

/// The same with an `on start` and a first value of the run, which every carrier has had.
const STARTED: [&str; 2] = [
    PLACE[0],
    "#! atlas script 1
component Bench:
    export var speed = 2.0
    var top = speed * 2

    on start:
        entity.position.y = top

    on tick:
        entity.position.y += speed * dt
",
];

fn run(bencher: divan::Bencher<'_, '_>, scripts: [&str; 2], ats: bool) {
    let mut types = TypeRegistry::new();
    if register_math(&mut types).is_err()
        || types.register_component::<Mover>().is_err()
        || types.register_component::<LocalTransform>().is_err()
    {
        return;
    }
    let bindings = Bindings::from_registry(&types);
    let mut world = World::new();
    let rows = (0..CARRIERS).map(|i| {
        let mut carried = Behaviours::default();
        carried.carry("Bench", Vec::new());
        let mover = Mover {
            speed: i as f64,
            distance: 0.0,
        };
        (carried, mover, LocalTransform::default())
    });
    if world.spawn_batch(rows).is_err() {
        return;
    }
    let frame = Frame {
        dt: 0.5,
        actions: &|_| ActionState::default(),
        screens: None,
        sounds: None,
        saves: None,
    };
    let [angel, atlas] = scripts;
    if ats {
        let script = atlas_script_ats::ScriptSystem::load("b.ats", atlas, &bindings);
        match script {
            Ok(mut script) => bencher.bench_local(|| script.run(&mut world, &types, &frame)),
            Err(error) => eprintln!("the bench script does not load: {error}"),
        }
    } else {
        let name = "Bench.as";
        let script = atlas_script_as::ScriptSystem::load(name, angel, &bindings);
        match script {
            Ok(mut script) => bencher.bench_local(|| script.run(&mut world, &types, &frame)),
            Err(error) => eprintln!("the bench script does not load: {error}"),
        }
    }
}

#[divan::bench(sample_count = 100, sample_size = 2, args = [false, true])]
fn read_10k(bencher: divan::Bencher<'_, '_>, ats: bool) {
    run(bencher, READ, ats);
}

#[divan::bench(sample_count = 100, sample_size = 2, args = [false, true])]
fn written_10k(bencher: divan::Bencher<'_, '_>, ats: bool) {
    run(bencher, WRITTEN, ats);
}

#[divan::bench(sample_count = 100, sample_size = 2, args = [false, true])]
fn place_10k(bencher: divan::Bencher<'_, '_>, ats: bool) {
    run(bencher, PLACE, ats);
}

#[divan::bench(sample_count = 100, sample_size = 2, args = [false, true])]
fn started_10k(bencher: divan::Bencher<'_, '_>, ats: bool) {
    run(bencher, STARTED, ats);
}
