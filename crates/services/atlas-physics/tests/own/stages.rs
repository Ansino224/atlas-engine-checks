//! The step in named stages, and what may be done between them.

use std::time::{Duration, Instant};

use atlas_math::{Real, Vec3};
use atlas_physics::own::{OwnBackend, Stage, Stages};
use atlas_physics::{BodyId, BodyLoad, PhysicsBackend, StepReport};

use crate::common::{ball, boxed, dynamic, ground, pile, run, tol, weightless, world};

/// One step, stage by stage. `between` is called before, between and after the stages, with how
/// many have run.
fn staged(world: &mut OwnBackend, mut between: impl FnMut(usize, &mut Stages<'_>)) -> StepReport {
    let mut stages = world.stages();
    let mut done = 0;
    between(done, &mut stages);
    while let Some(stage) = stages.run().unwrap() {
        assert_eq!(stage, Stage::ALL[done]);
        done += 1;
        between(done, &mut stages);
    }
    assert_eq!(done, Stage::ALL.len());
    stages.finish().unwrap()
}

/// The report and the state hash after each step of the pile.
fn piled(mut step: impl FnMut(&mut OwnBackend, &[BodyId]) -> StepReport) -> Vec<(StepReport, u64)> {
    let mut world = world();
    let bodies = pile(&mut world);
    (0..120)
        .map(|_| (step(&mut world, &bodies), world.state_hash()))
        .collect()
}

fn whole() -> Vec<(StepReport, u64)> {
    piled(|world, _| world.step().unwrap())
}

fn push(bodies: &[BodyId]) -> Vec<(BodyId, BodyLoad)> {
    let of = |(i, &body): (usize, &BodyId)| {
        let x = Real::from(i as u8);
        let load = BodyLoad::default()
            .with_force(Vec3::new(40.0 * x, 0.0, -900.0))
            .with_drag(3.0 * x, Vec3::Y);
        (body, load)
    };
    bodies.iter().enumerate().map(of).collect()
}

#[test]
fn stage_by_stage_equals_one_step() {
    let whole = whole();
    assert!(whole[119].0.contact_pairs > 20, "{:?}", whole[119]);
    assert_eq!(whole, piled(|world, _| staged(world, |_, _| {})));
}

#[test]
fn an_empty_coupler_changes_nothing() {
    let coupled = piled(|world, bodies| {
        staged(world, |_, stages| {
            for area in stages.world().contacts() {
                assert!(area.points().count() > 0);
            }
            assert!(stages.world().body(bodies[0]).unwrap().mass > 0.0);
            let _ = stages.hash();
            stages.add_loads(&[]).unwrap();
        })
    });
    assert_eq!(whole(), coupled);
}

#[test]
fn a_push_between_stages_is_felt_in_the_same_step() {
    let before = piled(|world, bodies| {
        world.add_loads(&push(bodies)).unwrap();
        world.step().unwrap()
    });
    assert_ne!(before, whole());
    for gap in 0..3 {
        let between = piled(|world, bodies| {
            staged(world, |done, stages| {
                if done == gap {
                    stages.add_loads(&push(bodies)).unwrap();
                }
            })
        });
        assert_eq!(before, between, "after {gap} stages");
    }
}

/// Once the bodies have moved, a push waits for the next step, as one given after the step.
#[test]
fn a_push_after_the_solve_is_felt_in_the_next_step() {
    for gap in 3..5 {
        let mut world = weightless();
        let body = dynamic(&mut world, ball(0.5), Vec3::ZERO);
        let kick = BodyLoad::default().with_acceleration(60.0 * Vec3::X);
        staged(&mut world, |done, stages| {
            if done == gap {
                stages.add_loads(&[(body, kick)]).unwrap();
            }
        });
        for speed in [0.0, 1.0, 1.0] {
            let linear = world.body(body).unwrap().linear_velocity;
            let off = linear.distance(speed * Vec3::X);
            assert!(off < tol(1e-9, 1e-4), "{linear}, not {speed}");
            run(&mut world, 1);
        }
    }
}

/// A load too great to calculate with harms its own body only, whenever it comes.
#[test]
fn a_push_that_overflows_harms_not_what_it_touches() {
    let most = BodyLoad::default().with_force(Real::MAX * Vec3::X);
    for gap in 0..3 {
        let mut world = world();
        ground(&mut world);
        let cube = || boxed(0.5, 0.5, 0.5);
        let wild = dynamic(&mut world, cube(), Vec3::new(0.0, 0.5, 0.0));
        let calm = dynamic(&mut world, cube(), Vec3::new(0.0, 1.5, 0.0));
        run(&mut world, 10);
        staged(&mut world, |done, stages| {
            if done == gap {
                stages.add_loads(&[(wild, most)]).unwrap();
            }
        });
        run(&mut world, 60);
        let state = world.body(calm).unwrap();
        assert!((state.position.y - 0.5).abs() < 0.05, "{gap}: {state:?}");
    }
}

/// The hash of the world before the first stage and after each, with a push given in one gap.
fn stage_hashes(gap: Option<usize>) -> Vec<u64> {
    let mut world = world();
    let bodies = pile(&mut world);
    run(&mut world, 30);
    let mut hashes = Vec::new();
    staged(&mut world, |done, stages| {
        if gap == Some(done) {
            stages.add_loads(&push(&bodies)).unwrap();
        }
        hashes.push(stages.hash());
    });
    hashes
}

#[test]
fn each_stage_has_a_hash_and_a_time() {
    let plain = stage_hashes(None);
    assert_eq!(plain, stage_hashes(None), "a second run");
    // The hashes name the first gap in which two runs differ.
    for gap in 0..5 {
        for (done, (a, b)) in plain.iter().zip(stage_hashes(Some(gap))).enumerate() {
            assert_eq!(*a == b, done < gap, "a push in {gap}, seen in {done}");
        }
    }
    let changed: Vec<_> = plain.windows(2).map(|two| two[0] != two[1]).collect();
    // `Begin` has no kinematic body to aim here.
    assert_eq!(changed, [false, true, true, true]);

    let mut world = world();
    let times = |world: &OwnBackend| Stage::ALL.map(|stage| world.stage_time(stage));
    assert_eq!(times(&world), [Duration::ZERO; 4]);
    pile(&mut world);
    run(&mut world, 60);
    let from = Instant::now();
    world.step().unwrap();
    let whole = from.elapsed();
    let [begin, contacts, solve, end] = times(&world);
    assert!(contacts > Duration::ZERO && solve > Duration::ZERO);
    assert!(begin + contacts + solve + end <= whole);
}

/// What a contact tells others is enough to know what a body stands on and how hard.
#[test]
fn the_contacts_carry_the_weight() {
    let mut world = world();
    let gone = dynamic(&mut world, ball(0.5), 9.0 * Vec3::Y);
    world.remove_body(gone).unwrap();
    // A slot used twice, so the slot alone does not name the body.
    let floor = ground(&mut world);
    let body = dynamic(&mut world, boxed(0.5, 0.5, 0.5), 0.5 * Vec3::Y);
    run(&mut world, 120);
    let areas: Vec<_> = world.contacts().collect();
    assert_eq!(areas.len(), 1);
    let area = &areas[0];
    assert_eq!(area.bodies, [floor, body]);
    assert!(area.normal.distance(Vec3::Y) < tol(1e-9, 1e-5));
    let state = |body| world.body(body).unwrap();
    let mut held = 0.0;
    for point in area.points() {
        held += point.force;
        assert!(point.gap.abs() < 1e-2, "{point:?}");
        let places = [0, 1].map(|i| state(area.bodies[i]).position + point.arms[i]);
        assert!(places[0].distance(places[1]) < 1e-2, "{places:?}");
        assert!((places[1].x.abs() - 0.5).abs() < 1e-2, "{places:?}");
    }
    assert_eq!(area.points().count(), 4);
    let weight = state(body).mass * 9.81;
    assert!((held / weight - 1.0).abs() < 1e-3, "{held} of {weight}");
}

/// A coupler that fails half way leaves a world that is at the end of a step.
#[test]
fn a_step_given_up_half_way_still_ends() {
    let whole = whole();
    for ran in 0..4 {
        let mut world = world();
        pile(&mut world);
        for (_, hash) in whole.iter().take(40) {
            let mut stages = world.stages();
            for _ in 0..ran {
                stages.run().unwrap();
            }
            drop(stages);
            assert_eq!(world.state_hash(), *hash, "dropped after {ran} stages");
        }
    }
}
