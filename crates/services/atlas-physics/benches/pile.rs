//! Physics step cost: a pile of 1 000 cubes on the Rapier backend, in a world whose own pool
//! has 1, 2, 4 and 8 threads (PH-9b: `RapierBackend::with_threads`). With `--features rapier-parallel`
//! Rapier's parallel parts run on that pool; without it the step is one thread whatever the
//! count.

use atlas_math::{Real, Vec3};
use atlas_physics::rapier::RapierBackend;
use atlas_physics::{
    BodyDesc, BodyKind, OneWay, PhysicsBackend, PhysicsSettings, PhysicsState, Shape,
};

fn main() {
    divan::main();
}

/// A ground and 10 x 10 x 10 cubes stacked in touching columns, each layer shifted a little so
/// the block slumps, run for 30 ticks: the bench starts from an awake pile in full contact (by
/// 120 ticks the pile is asleep and a step costs a tenth). Returns the world and its state.
fn pile() -> Option<(RapierBackend, PhysicsState)> {
    pile_of(false, 30, None)
}

/// The pile with every cube asking for contact events (`flagged`, so each step also gives
/// its contact samples) and a ground held from above only when `one_way`, run for `ticks` ticks.
fn pile_of(
    flagged: bool,
    ticks: u32,
    one_way: Option<OneWay>,
) -> Option<(RapierBackend, PhysicsState)> {
    let mut world = RapierBackend::new(PhysicsSettings::default()).ok()?;
    let mut ground = BodyDesc::new(
        BodyKind::Static,
        Shape::Box {
            half_extents: Vec3::new(50.0, 0.5, 50.0),
        },
        Vec3::new(0.0, -0.5, 0.0),
    );
    ground.colliders[0].one_way = one_way;
    world.add_body(&ground).ok()?;
    let cube = Shape::Box {
        half_extents: Vec3::splat(0.5),
    };
    for i in 0..1000_u16 {
        let (x, z, layer) = (i % 10, (i / 10) % 10, i / 100);
        let shift = Real::from(layer % 3) * 0.2;
        let position = Vec3::new(
            Real::from(x) * 1.01 + shift,
            0.505 + Real::from(layer) * 1.01,
            Real::from(z) * 1.01 + shift * 0.5,
        );
        let mut desc = BodyDesc::new(BodyKind::Dynamic, cube.clone(), position);
        desc.contact_events = flagged;
        world.add_body(&desc).ok()?;
    }
    for _ in 0..ticks {
        world.step().ok()?;
    }
    let saved = world.save_state().ok()?;
    Some((world, saved))
}

#[divan::bench(args = [1, 2, 4, 8])]
fn step_pile_1000(bencher: divan::Bencher<'_, '_>, threads: usize) {
    step_from(bencher, threads, pile());
}

/// The awake pile at tick 30 with every cube flagged (GS-3a: the cost of the samples).
#[divan::bench(args = [1, 4])]
fn step_flagged_pile_1000(bencher: divan::Bencher<'_, '_>, threads: usize) {
    step_from(bencher, threads, pile_of(true, 30, None));
}

/// The awake pile at tick 30 on a one-way ground (PH-14: the cost of the surfaces over
/// `step_pile_1000`, which asks no contact anything).
#[divan::bench(args = [1, 4])]
fn step_one_way_pile_1000(bencher: divan::Bencher<'_, '_>, threads: usize) {
    step_from(
        bencher,
        threads,
        pile_of(false, 30, Some(OneWay::default())),
    );
}

/// The flagged pile at rest (asleep) at tick 240: the samples are most of what a step does.
#[divan::bench]
fn step_flagged_resting_1000(bencher: divan::Bencher<'_, '_>) {
    step_from(bencher, 1, pile_of(true, 240, None));
}

/// Steps a copy of `pile`'s saved state in a world with a pool of `threads`.
fn step_from(
    bencher: divan::Bencher<'_, '_>,
    threads: usize,
    pile: Option<(RapierBackend, PhysicsState)>,
) {
    let Some((_, saved)) = pile else {
        return;
    };
    // Each sample steps its own copy of the pile at tick 30; making the copy is not timed.
    bencher
        .with_inputs(|| {
            let mut copy = RapierBackend::with_threads(PhysicsSettings::default(), threads).ok()?;
            copy.restore_state(&saved).ok()?;
            Some(copy)
        })
        .bench_local_refs(|copy| {
            let world = copy.as_mut()?;
            world.step().ok().map(|r| r.contact_pairs)
        });
}

#[divan::bench]
fn restore_pile_1000(bencher: divan::Bencher<'_, '_>) {
    let Some((mut world, saved)) = pile() else {
        return;
    };
    bencher.bench_local(|| world.restore_state(&saved).is_ok());
}
