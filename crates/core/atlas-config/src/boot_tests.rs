//! Tests of the engine boot parameters.

use atlas_core::{BootConfig, ClockMode, Profile};
use proptest::prelude::*;

use crate::boot::{apply_boot, boot_config, boot_specs};
use crate::{Config, Layer, Value};

fn config() -> Config {
    Config::new(boot_specs()).unwrap()
}

#[test]
fn the_declared_defaults_are_the_boot_defaults() {
    assert_eq!(boot_config(&config()), BootConfig::default());
}

#[test]
fn parameters_become_a_boot_configuration() {
    let mut c = config();
    c.set(Layer::Project, "boot.profile", "server".into())
        .unwrap();
    c.set(Layer::Project, "boot.clock", "simulated".into())
        .unwrap();
    c.set(Layer::Project, "boot.rate_hz", 120_i64.into())
        .unwrap();
    c.set(Layer::Project, "boot.seed", 99_i64.into()).unwrap();
    c.set(Layer::Project, "boot.max_ticks", 1000_i64.into())
        .unwrap();
    c.set(Layer::Project, "boot.threads", 4_i64.into()).unwrap();
    c.set(Layer::Project, "boot.log_filter", "debug".into())
        .unwrap();
    let boot = boot_config(&c);
    assert_eq!(boot.profile, Profile::Server);
    assert_eq!(boot.clock, ClockMode::Simulated);
    assert_eq!((boot.rate_hz, boot.seed), (120, 99));
    assert_eq!((boot.max_ticks, boot.threads), (Some(1000), Some(4)));
    assert_eq!(boot.log_filter, "debug");
    assert!(
        boot.rest.is_empty(),
        "unrecognised arguments are not parameters"
    );
}

#[test]
fn zero_means_unlimited_ticks_and_automatic_threads() {
    let mut c = config();
    c.set(Layer::Project, "boot.max_ticks", 0_i64.into())
        .unwrap();
    c.set(Layer::Project, "boot.threads", 0_i64.into()).unwrap();
    let boot = boot_config(&c);
    assert_eq!((boot.max_ticks, boot.threads), (None, None));
}

#[test]
fn invalid_boot_values_are_refused_when_set() {
    let mut c = config();
    assert!(c
        .set(Layer::Project, "boot.profile", "arcade".into())
        .is_err());
    assert!(c.set(Layer::Project, "boot.rate_hz", 0_i64.into()).is_err());
    assert!(c
        .set(Layer::Project, "boot.threads", (-1_i64).into())
        .is_err());
}

#[test]
fn only_the_simulation_parameters_change_the_config_hash() {
    let mut c = config();
    let base = c.config_hash();
    c.set(Layer::Project, "boot.threads", 8_i64.into()).unwrap();
    c.set(Layer::Project, "boot.log_filter", "trace".into())
        .unwrap();
    assert_eq!(
        c.config_hash(),
        base,
        "threads and logging never affect the simulation"
    );
    c.set(Layer::Project, "boot.seed", 5_i64.into()).unwrap();
    let with_seed = c.config_hash();
    assert_ne!(with_seed, base);
    c.set(Layer::Project, "boot.rate_hz", 30_i64.into())
        .unwrap();
    assert_ne!(c.config_hash(), with_seed);
}

#[test]
fn the_command_line_layer_wins_over_the_project() {
    let mut c = config();
    c.set(Layer::Project, "boot.rate_hz", 30_i64.into())
        .unwrap();
    apply_boot(
        &BootConfig {
            rate_hz: 144,
            ..BootConfig::default()
        },
        &mut c,
        Layer::Command,
    )
    .unwrap();
    assert_eq!(boot_config(&c).rate_hz, 144);
    assert_eq!(c.provenance("boot.rate_hz"), Some(Some(Layer::Command)));
    assert_eq!(c.get("boot.seed"), Some(&Value::Int(0)));
}

fn any_boot() -> impl Strategy<Value = BootConfig> {
    (
        prop::sample::select(Profile::ALL.to_vec()),
        prop_oneof![Just(ClockMode::Real), Just(ClockMode::Simulated)],
        1_u32..=100_000,
        any::<u64>(),
        proptest::option::of(1_u64..=1_000_000_000),
        proptest::option::of(1_usize..=256),
        "[a-z=,]{1,12}",
    )
        .prop_map(
            |(profile, clock, rate_hz, seed, max_ticks, threads, log_filter)| BootConfig {
                profile,
                clock,
                rate_hz,
                seed,
                max_ticks,
                threads,
                log_filter,
                rest: Vec::new(),
            },
        )
}

proptest! {
    #[test]
    fn applying_a_boot_configuration_and_reading_it_back_is_the_identity(boot in any_boot()) {
        let mut c = config();
        apply_boot(&boot, &mut c, Layer::Command).unwrap();
        prop_assert_eq!(boot_config(&c), boot);
    }
}
