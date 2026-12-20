//! Physics step cost: a pile of 1 000 cubes on the Rapier backend, run inside an engine pool of
//! 1 and 4 threads (Rapier's `parallel` is off, so the step itself is one thread).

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
        world
            .add_body(&BodyDesc::new(BodyKind::Dynamic, cube.clone(), position))
            .ok()?;
    }
    for _ in 0..30 {
        world.step().ok()?;
    }
    let saved = world.save_state().ok()?;
    Some((world, saved))
}

#[divan::bench(args = [1, 4])]
fn step_pile_1000(bencher: divan::Bencher<'_, '_>, threads: usize) {
    let (Ok(jobs), Some((_, saved))) = (JobSystem::new(threads), pile()) else {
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
