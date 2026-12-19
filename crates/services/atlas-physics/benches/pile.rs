//! Physics step cost: a pile of 1 000 cubes on the Rapier backend, run inside an engine pool of
//! 1, 2, 4 and 8 threads. Without `rapier-parallel` the step itself is one thread; with it
//! (PH-9: `cargo bench -p atlas-physics --bench pile --features rapier-parallel`) Rapier's
//! parallel parts run on that pool.

use atlas_jobs::JobSystem;
use atlas_math::{Real, Vec3};
use atlas_physics::rapier::RapierBackend;
use atlas_physics::{BodyDesc, BodyKind, PhysicsBackend, PhysicsSettings, PhysicsState, Shape};

fn main() {
    divan::main();
}

/// A ground and 10 x 10 x 10 cubes stacked in touching columns, each layer shifted a little so
/// the block slumps, run for 30 ticks: the bench starts from an awake pile in full contact (by
/// 120 ticks the pile is asleep and a step costs a tenth). Returns the world and its state.
fn pile() -> Option<(RapierBackend, PhysicsState)> {
    pile_of(false, 30)
}

/// The pile with every cube asking for contact events (`flagged`, so each step also gives
/// its contact samples), run for `ticks` ticks.
fn pile_of(flagged: bool, ticks: u32) -> Option<(RapierBackend, PhysicsState)> {
    let mut world = RapierBackend::new(PhysicsSettings::default()).ok()?;
    let ground = BodyDesc::new(
        BodyKind::Static,
        Shape::Box {
            half_extents: Vec3::new(50.0, 0.5, 50.0),
        },
        Vec3::new(0.0, -0.5, 0.0),
    );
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
    step_from(bencher, threads, pile_of(true, 30));
}

/// The flagged pile at rest (asleep) at tick 240: the samples are most of what a step does.
#[divan::bench]
fn step_flagged_resting_1000(bencher: divan::Bencher<'_, '_>) {
    step_from(bencher, 1, pile_of(true, 240));
}

/// Steps a copy of `pile`'s saved state inside a pool of `threads`.
fn step_from(
    bencher: divan::Bencher<'_, '_>,
    threads: usize,
    pile: Option<(RapierBackend, PhysicsState)>,
) {
    let (Ok(jobs), Some((_, saved))) = (JobSystem::new(threads), pile) else {
        return;
    };
    // Each sample steps its own copy of the pile at tick 30; making the copy is not timed.
    bencher
        .with_inputs(|| {
            let mut copy = RapierBackend::new(PhysicsSettings::default()).ok()?;
            copy.restore_state(&saved).ok()?;
            Some(copy)
        })
        .bench_local_refs(|copy| {
            let world = copy.as_mut()?;
            jobs.run(|| world.step().ok().map(|r| r.contact_pairs))
        });
}

#[divan::bench]
fn restore_pile_1000(bencher: divan::Bencher<'_, '_>) {
    let Some((mut world, saved)) = pile() else {
        return;
    };
    bencher.bench_local(|| world.restore_state(&saved).is_ok());
}
