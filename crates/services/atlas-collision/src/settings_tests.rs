//! Tests of the collision parameters: declaration, reading, and that tuning only changes cost.

use crate::test_real::real;
use atlas_config::{Config, Configurable, Layer, Preset};
use atlas_jobs::JobSystem;
use atlas_math::Real;

use crate::{Broadphase, Collider, CollisionSettings, CollisionWorld, Shape};

fn config() -> Config {
    let mut config = Config::new(Vec::new()).unwrap();
    config.register_system::<CollisionSettings>().unwrap();
    config
}

fn jobs() -> JobSystem {
    JobSystem::new(3).unwrap()
}

/// A few hundred balls on a loose lattice that touch their neighbours.
fn crowd(world: &mut CollisionWorld<2>) {
    for i in 0..300_u32 {
        let (x, y) = (real(i % 20) * 1.5, real(i / 20) * 1.5);
        world
            .add(Collider::new(i, Shape::ball(0.9), [x, y]))
            .unwrap();
    }
}

/// Runs `steps` steps in which every ball drifts a little; returns the contacts of each step.
fn run(settings: &CollisionSettings, steps: u32) -> (Vec<Vec<(u32, u32)>>, u64) {
    let mut world = CollisionWorld::<2>::with_settings(settings);
    crowd(&mut world);
    let jobs = jobs();
    let mut all = Vec::new();
    for step in 0..steps {
        for i in 0..300_u32 {
            let c = *world.get(i).unwrap();
            let drift = 0.01 * real(step % 3);
            world.set_position(i, [c.position[0] + drift, c.position[1] - drift]);
        }
        world.step(&jobs).unwrap();
        all.push(world.contacts().iter().map(|p| (p.a, p.b)).collect());
    }
    (all, world.broadphase_rebuilds())
}

#[test]
fn the_defaults_are_what_a_fresh_configuration_reads() {
    assert_eq!(
        config().read::<CollisionSettings>(),
        CollisionSettings::default()
    );
}

#[test]
fn every_parameter_is_prefixed_documented_and_valid() {
    let specs = CollisionSettings::specs();
    assert!(specs.len() >= 7);
    for spec in &specs {
        assert!(
            spec.key().starts_with("collision."),
            "{} is not under the prefix",
            spec.key()
        );
        assert!(!spec.description().is_empty(), "{} has no doc", spec.key());
    }
    // `Config::new` also checks that every default meets its own range and choices.
    assert!(Config::new(specs).is_ok());
}

#[test]
fn the_values_of_the_configuration_become_the_settings() {
    let mut c = config();
    c.set(Layer::Project, "collision.broadphase", "grid".into())
        .unwrap();
    assert_eq!(
        c.read::<CollisionSettings>().broadphase,
        Broadphase::Grid { cell_size: None },
        "a cell size of 0 means automatic"
    );
    c.set(Layer::Project, "collision.grid_cell_size", 2.5.into())
        .unwrap();
    c.set(Layer::Project, "collision.pair_reuse", false.into())
        .unwrap();
    c.set(Layer::Project, "collision.margin_steps", 4.0.into())
        .unwrap();
    c.set(Layer::Project, "collision.max_margin", 0.5.into())
        .unwrap();
    c.set(Layer::Project, "collision.max_refits", 9_i64.into())
        .unwrap();
    c.set(Layer::Project, "collision.history_capacity", 12_i64.into())
        .unwrap();
    assert_eq!(
        c.read::<CollisionSettings>(),
        CollisionSettings {
            broadphase: Broadphase::Grid {
                cell_size: Some(2.5)
            },
            pair_reuse: false,
            margin_steps: 4.0,
            max_margin: 0.5,
            max_refits: 9,
            history_capacity: 12,
            response: crate::ResponseMatrix::new(),
        }
    );
}

#[test]
fn out_of_range_values_are_refused_before_they_reach_the_world() {
    let mut c = config();
    for (key, value) in [
        ("collision.margin_steps", 0.0),
        ("collision.max_margin", 9.0),
        ("collision.grid_cell_size", -1.0),
    ] {
        let error = c.set(Layer::User, key, value.into()).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-CFG-0003", "{key}");
    }
    let error = c
        .set(Layer::User, "collision.broadphase", "octree".into())
        .unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-CFG-0004");
    assert_eq!(c.read::<CollisionSettings>(), CollisionSettings::default());
}

#[test]
fn a_preset_can_switch_the_collision_profile() {
    let mut c = config();
    let crowded = Preset::new("crowded-arena")
        .with("collision.broadphase", "grid")
        .with("collision.grid_cell_size", 2.0)
        .with("collision.history_capacity", 32_i64);
    c.apply_preset(&crowded).unwrap();
    let settings = c.read::<CollisionSettings>();
    assert_eq!(
        settings.broadphase,
        Broadphase::Grid {
            cell_size: Some(2.0)
        }
    );
    assert_eq!(settings.history_capacity, 32);
    c.clear_preset();
    assert_eq!(c.read::<CollisionSettings>(), CollisionSettings::default());
}

#[test]
fn tuning_changes_the_cost_never_the_contacts() {
    let (reference, _) = run(&CollisionSettings::default(), 8);
    assert!(
        reference.iter().all(|step| !step.is_empty()),
        "the crowd really touches"
    );
    let variants = [
        CollisionSettings {
            broadphase: Broadphase::Grid { cell_size: None },
            ..CollisionSettings::default()
        },
        CollisionSettings {
            broadphase: Broadphase::Grid {
                cell_size: Some(2.0),
            },
            ..CollisionSettings::default()
        },
        CollisionSettings {
            pair_reuse: false,
            ..CollisionSettings::default()
        },
        CollisionSettings {
            margin_steps: 1.0,
            ..CollisionSettings::default()
        },
        CollisionSettings {
            max_margin: 0.0,
            ..CollisionSettings::default()
        },
        CollisionSettings {
            max_margin: 4.0,
            margin_steps: 64.0,
            ..CollisionSettings::default()
        },
        CollisionSettings {
            max_refits: 1,
            ..CollisionSettings::default()
        },
    ];
    for variant in variants {
        assert_eq!(run(&variant, 8).0, reference, "{variant:?}");
    }
}

#[test]
fn turning_pair_reuse_off_rebuilds_on_every_step() {
    let off = CollisionSettings {
        pair_reuse: false,
        ..CollisionSettings::default()
    };
    assert_eq!(run(&off, 8).1, 8);
    let (_, rebuilds_on) = run(&CollisionSettings::default(), 8);
    assert!(rebuilds_on < 8, "{rebuilds_on}");
}

#[test]
fn a_wider_margin_lasts_longer_than_a_zero_one() {
    let with_margin = |max_margin: Real, margin_steps: Real| CollisionSettings {
        margin_steps,
        max_margin,
        ..CollisionSettings::default()
    };
    let none = run(&with_margin(0.0, 8.0), 12).1;
    let normal = run(&CollisionSettings::default(), 12).1;
    let wide = run(&with_margin(4.0, 64.0), 12).1;
    assert!(none > normal, "{none} {normal}");
    assert!(normal >= wide, "{normal} {wide}");
}

#[test]
fn changing_the_settings_of_a_running_world_takes_effect() {
    let mut world = CollisionWorld::<2>::with_settings(&CollisionSettings::default());
    crowd(&mut world);
    let jobs = jobs();
    world.step(&jobs).unwrap();
    world.step(&jobs).unwrap();
    assert_eq!(
        world.broadphase_rebuilds(),
        1,
        "the second step reused the pairs"
    );
    // The same settings again change nothing.
    world.configure(&CollisionSettings::default());
    world.step(&jobs).unwrap();
    assert_eq!(
        world.broadphase_rebuilds(),
        2,
        "turning reuse back on forgets the list"
    );
    // A different broadphase is used from the next step.
    world.configure(&CollisionSettings {
        broadphase: Broadphase::Grid { cell_size: None },
        ..CollisionSettings::default()
    });
    world.step(&jobs).unwrap();
    assert_eq!(world.broadphase_rebuilds(), 3);
    // History follows the capacity, and shrinking drops the oldest snapshots.
    world.configure(&CollisionSettings {
        history_capacity: 3,
        ..CollisionSettings::default()
    });
    for tick in 1..=5 {
        world.record_history(tick);
    }
    assert_eq!(world.history_ticks(), [3, 4, 5]);
    world.configure(&CollisionSettings {
        history_capacity: 1,
        ..CollisionSettings::default()
    });
    assert_eq!(world.history_ticks(), [5]);
}

#[test]
fn the_refit_limit_decides_when_the_query_structure_is_rebuilt() {
    let settings = CollisionSettings {
        max_refits: 2,
        ..CollisionSettings::default()
    };
    let mut world = CollisionWorld::<2>::with_settings(&settings);
    crowd(&mut world);
    let jobs = jobs();
    world.refresh(&jobs);
    let mut seen = Vec::new();
    for _ in 0..6 {
        world.set_position(0, [100.0, 100.0 + real(seen.len() as u32)]);
        world.refresh(&jobs);
        seen.push(world.refit_count());
    }
    assert_eq!(seen, [1, 2, 0, 1, 2, 0]);
}

#[test]
fn reading_a_configuration_that_never_registered_the_system_gives_the_defaults() {
    let bare = Config::new(Vec::new()).unwrap();
    assert_eq!(
        bare.read::<CollisionSettings>(),
        CollisionSettings::default()
    );
}

#[test]
fn only_what_changes_results_enters_the_configuration_hash() {
    let base = config().config_hash();
    let mut tuned = config();
    for (key, value) in [
        ("collision.broadphase", "grid".into()),
        ("collision.pair_reuse", false.into()),
        ("collision.margin_steps", 2.0.into()),
        ("collision.max_margin", 0.5.into()),
        ("collision.max_refits", 3_i64.into()),
    ] {
        tuned.set(Layer::Project, key, value).unwrap();
    }
    assert_eq!(
        tuned.config_hash(),
        base,
        "cost-only tuning must not split replays"
    );
    tuned
        .set(Layer::Project, "collision.history_capacity", 8_i64.into())
        .unwrap();
    assert_ne!(
        tuned.config_hash(),
        base,
        "the length of the history is simulation data"
    );
}
