//! Tests of systems that register their own parameters and of presets.

use crate::{Apply, Config, Configurable, Layer, Preset, Scope, Spec, Value};

/// A tiny system with three parameters, the way a real one (collision) declares its own.
#[derive(Debug, PartialEq)]
struct Gravity {
    strength: f64,
    sleeping: bool,
    mode: String,
}

impl Configurable for Gravity {
    const PREFIX: &'static str = "gravity";

    fn specs() -> Vec<Spec> {
        vec![
            Spec::new("gravity.strength", 9.8)
                .range(0.0, 100.0)
                .scope(Scope::Simulation)
                .apply(Apply::NextTick),
            Spec::new("gravity.sleeping", true),
            Spec::new("gravity.mode", "uniform").choices(&["uniform", "radial"]),
        ]
    }

    fn read(config: &Config) -> Self {
        Self {
            strength: config.get_float("gravity.strength").unwrap_or(9.8),
            sleeping: config.get_bool("gravity.sleeping").unwrap_or(true),
            mode: config
                .get_text("gravity.mode")
                .unwrap_or("uniform")
                .to_owned(),
        }
    }
}

fn empty() -> Config {
    Config::new(Vec::new()).unwrap()
}

fn code(error: &atlas_core::AtlasError) -> String {
    error.code().to_string()
}

#[test]
fn a_system_registers_its_parameters_and_reads_its_settings() {
    let mut config = empty();
    let settings = config.register_system::<Gravity>().unwrap();
    assert_eq!(
        settings,
        Gravity {
            strength: 9.8,
            sleeping: true,
            mode: "uniform".into()
        }
    );
    config
        .set(Layer::Project, "gravity.strength", 1.6.into())
        .unwrap();
    assert!((config.read::<Gravity>().strength - 1.6).abs() < f64::EPSILON);
    assert!(config.spec("gravity.mode").is_some());
    assert!(config.specs().all(|s| s.key().starts_with(Gravity::PREFIX)));
}

#[test]
fn registering_is_all_or_nothing() {
    let mut config = Config::new(vec![Spec::new("gravity.sleeping", false)]).unwrap();
    // One key already exists: no key of the system is added.
    let error = config.register(Gravity::specs()).unwrap_err();
    assert_eq!(code(&error), "ATL-CFG-0005");
    assert!(config.spec("gravity.strength").is_none());
    assert_eq!(config.get_bool("gravity.sleeping"), Some(false));
    // A key repeated inside the list.
    let twice = vec![Spec::new("a.x", 1_i64), Spec::new("a.x", 2_i64)];
    assert_eq!(code(&config.register(twice).unwrap_err()), "ATL-CFG-0005");
    assert!(config.spec("a.x").is_none());
    // A default that breaks its own range.
    let bad = vec![
        Spec::new("b.ok", 1_i64),
        Spec::new("b.bad", 50.0).range(0.0, 1.0),
    ];
    assert_eq!(code(&config.register(bad).unwrap_err()), "ATL-CFG-0008");
    assert!(config.spec("b.ok").is_none());
}

#[test]
fn a_preset_sits_between_the_project_and_the_user() {
    let mut config = empty();
    config.register_system::<Gravity>().unwrap();
    let moon = Preset::new("moon")
        .with("gravity.strength", 1.6)
        .with("gravity.sleeping", false);
    config
        .set(Layer::Project, "gravity.strength", 5.0.into())
        .unwrap();
    config.apply_preset(&moon).unwrap();
    assert_eq!(
        config.get_float("gravity.strength"),
        Some(1.6),
        "above the project"
    );
    assert_eq!(
        config.provenance("gravity.strength"),
        Some(Some(Layer::Quality))
    );
    config
        .set(Layer::User, "gravity.strength", 3.0.into())
        .unwrap();
    assert_eq!(
        config.get_float("gravity.strength"),
        Some(3.0),
        "below the user"
    );
    config.unset(Layer::User, "gravity.strength");
    assert_eq!(config.get_bool("gravity.sleeping"), Some(false));
}

#[test]
fn switching_presets_removes_what_the_old_one_set() {
    let mut config = empty();
    config.register_system::<Gravity>().unwrap();
    let moon = Preset::new("moon")
        .with("gravity.strength", 1.6)
        .with("gravity.mode", "radial");
    let mars = Preset::new("mars").with("gravity.strength", 3.7);
    config.apply_preset(&moon).unwrap();
    assert_eq!(config.get_text("gravity.mode"), Some("radial"));
    config.apply_preset(&mars).unwrap();
    assert_eq!(config.get_float("gravity.strength"), Some(3.7));
    assert_eq!(
        config.get_text("gravity.mode"),
        Some("uniform"),
        "the mode set by the old preset is gone"
    );
    config.clear_preset();
    assert_eq!(config.get_float("gravity.strength"), Some(9.8));
    assert_eq!(config.provenance("gravity.strength"), Some(None));
}

#[test]
fn an_invalid_preset_changes_nothing_and_keeps_the_previous_one() {
    let mut config = empty();
    config.register_system::<Gravity>().unwrap();
    let moon = Preset::new("moon").with("gravity.strength", 1.6);
    config.apply_preset(&moon).unwrap();
    let _ = config.take_changed();

    for (bad, expected) in [
        (
            Preset::new("a").with("gravity.strength", 500.0),
            "ATL-CFG-0003",
        ),
        (
            Preset::new("b").with("gravity.mode", "sideways"),
            "ATL-CFG-0004",
        ),
        (Preset::new("c").with("gravity.nope", 1_i64), "ATL-CFG-0001"),
        (
            Preset::new("d").with("gravity.sleeping", "yes"),
            "ATL-CFG-0002",
        ),
        // The first value is fine, the second is not: neither is applied.
        (
            Preset::new("e")
                .with("gravity.sleeping", false)
                .with("gravity.strength", -1.0),
            "ATL-CFG-0003",
        ),
    ] {
        let error = config.apply_preset(&bad).unwrap_err();
        assert_eq!(code(&error), expected, "{}", bad.name());
        assert_eq!(
            config.get_float("gravity.strength"),
            Some(1.6),
            "{}",
            bad.name()
        );
        assert_eq!(
            config.get_bool("gravity.sleeping"),
            Some(true),
            "{}",
            bad.name()
        );
        assert!(config.take_changed().is_empty(), "{}", bad.name());
    }
}

#[test]
fn applying_a_preset_reports_only_what_really_changed() {
    let mut config = empty();
    config.register_system::<Gravity>().unwrap();
    let same = Preset::new("same")
        .with("gravity.strength", 9.8)
        .with("gravity.sleeping", false);
    config.apply_preset(&same).unwrap();
    assert_eq!(
        config.take_changed(),
        ["gravity.sleeping"],
        "9.8 is the default already"
    );
    config.clear_preset();
    assert_eq!(config.take_changed(), ["gravity.sleeping"]);
}

#[test]
fn a_preset_keeps_the_last_value_for_a_repeated_key_and_its_order() {
    let preset = Preset::new("p")
        .with("a", 1_i64)
        .with("b", true)
        .with("a", 2_i64);
    assert_eq!(preset.name(), "p");
    assert_eq!(
        preset.values(),
        [
            ("a".to_owned(), Value::Int(2)),
            ("b".to_owned(), Value::Bool(true))
        ]
    );
}

#[test]
fn presets_change_the_configuration_hash_only_through_simulation_values() {
    let mut a = empty();
    a.register_system::<Gravity>().unwrap();
    let mut b = empty();
    b.register_system::<Gravity>().unwrap();
    assert_eq!(a.config_hash(), b.config_hash());
    // A value that is not a simulation parameter does not change the hash...
    a.apply_preset(&Preset::new("p").with("gravity.sleeping", false))
        .unwrap();
    assert_eq!(a.config_hash(), b.config_hash());
    // ...a simulation value does.
    b.apply_preset(&Preset::new("p").with("gravity.strength", 1.6))
        .unwrap();
    assert_ne!(a.config_hash(), b.config_hash());
}
