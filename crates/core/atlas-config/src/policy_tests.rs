//! Tests of the policy flags of `Spec` and what the configuration does with them.

use crate::{
    Apply, Authority, Config, Layer, Preset, PresetStatus, Scope, Spec, Status, Value, Visibility,
};

fn config() -> Config {
    Config::new(vec![
        Spec::new("gfx.shadows", 2_i64).scope(Scope::Presentation),
        Spec::new("sim.gravity", 9.8_f64).scope(Scope::Simulation),
        Spec::new("net.max_end users", 16_i64)
            .scope(Scope::Security)
            .authority(Authority::ServerOwned),
        Spec::new("debug.god_mode", false).cheat(),
        Spec::new("engine.build", "dev").read_only(),
        Spec::new("gfx.old_quality", 1_i64).status(Status::Deprecated {
            replaced_by: Some("gfx.shadows"),
            note: "use the shadows setting",
        }),
    ])
    .unwrap()
}

#[test]
fn policy_defaults_follow_the_scope() {
    let c = config();
    let editable = |key: &str| c.spec(key).unwrap().is_user_editable();
    assert!(editable("gfx.shadows"), "presentation is the end user's");
    assert!(!editable("sim.gravity"), "simulation changes the result");
    assert!(
        !editable("net.max_end users"),
        "security is never the end user's"
    );
    let plain = c.spec("gfx.shadows").unwrap();
    assert_eq!(plain.authority_of(), Authority::Local);
    assert_eq!(plain.visibility_of(), Visibility::Always);
    assert_eq!(plain.status_of(), Status::Stable);
    assert!(!plain.is_read_only() && !plain.is_cheat());
}

#[test]
fn an_explicit_flag_beats_the_scope_default() {
    let c = Config::new(vec![
        Spec::new("sim.mode", "fast")
            .scope(Scope::Simulation)
            .user_editable(true),
        Spec::new("gfx.debug_view", 0_i64)
            .scope(Scope::Presentation)
            .user_editable(false),
    ])
    .unwrap();
    assert!(c.spec("sim.mode").unwrap().is_user_editable());
    assert!(!c.spec("gfx.debug_view").unwrap().is_user_editable());
}

#[test]
fn an_open_build_lets_every_layer_set_every_key() {
    let mut c = config();
    for layer in [
        Layer::User,
        Layer::Environment,
        Layer::Command,
        Layer::Override,
    ] {
        c.set(layer, "sim.gravity", Value::from(3.0)).unwrap();
        c.set(layer, "debug.god_mode", Value::from(true)).unwrap();
    }
}

#[test]
fn a_protected_build_refuses_player_layers_for_keys_a_player_may_not_set() {
    let mut c = config();
    c.set_protected(true);
    for layer in [
        Layer::User,
        Layer::Environment,
        Layer::Command,
        Layer::Override,
    ] {
        for key in ["sim.gravity", "debug.god_mode", "net.max_end users"] {
            let value = c.spec(key).unwrap().default_value().clone();
            let error = c.set(layer, key, value).unwrap_err().to_string();
            assert!(
                error.contains("CFG-0012") && error.contains(key),
                "{layer:?} {key}: {error}"
            );
        }
        c.set(layer, "gfx.shadows", Value::from(1_i64)).unwrap();
    }
    // The project and the platform still decide the simulation.
    c.set(Layer::Project, "sim.gravity", Value::from(3.0))
        .unwrap();
    c.set(Layer::Platform, "sim.gravity", Value::from(4.0))
        .unwrap();
}

#[test]
fn a_cheat_is_refused_to_users_even_when_the_flag_says_editable() {
    let mut c = Config::new(vec![Spec::new("debug.fly", false)
        .scope(Scope::Presentation)
        .user_editable(true)
        .cheat()])
    .unwrap();
    c.set_protected(true);
    assert!(c.set(Layer::User, "debug.fly", Value::from(true)).is_err());
    c.set_protected(false);
    c.set(Layer::User, "debug.fly", Value::from(true)).unwrap();
}

#[test]
fn a_refused_batch_changes_nothing() {
    let mut c = config();
    c.set_protected(true);
    let entries = [
        ("gfx.shadows".to_owned(), Value::from(0_i64)),
        ("sim.gravity".to_owned(), Value::from(1.0)),
    ]
    .into_iter()
    .collect();
    assert!(c.load_entries(Layer::User, entries).is_err());
    assert_eq!(
        c.get_int("gfx.shadows"),
        Some(2),
        "the first entry was not applied"
    );
}

#[test]
fn a_read_only_key_takes_no_value_from_any_layer() {
    let mut c = config();
    for layer in [Layer::Project, Layer::User, Layer::Override] {
        let error = c
            .set(layer, "engine.build", Value::from("release"))
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("CFG-0011") && error.contains("engine.build"),
            "{error}"
        );
    }
    assert_eq!(c.get_text("engine.build"), Some("dev"));
}

#[test]
fn deprecated_keys_in_use_are_listed_with_the_replacement() {
    let mut c = config();
    assert!(
        c.deprecated_in_use().is_empty(),
        "unused: nothing to report"
    );
    c.set(Layer::User, "gfx.old_quality", Value::from(3_i64))
        .unwrap();
    let used = c.deprecated_in_use();
    assert_eq!(used.len(), 1);
    assert_eq!(used[0].key, "gfx.old_quality");
    assert_eq!(used[0].replaced_by, Some("gfx.shadows"));
    assert_eq!(used[0].layer, Layer::User);
    assert_eq!(used[0].note, "use the shadows setting");
}

#[test]
fn a_preset_is_applied_overridden_or_absent() {
    let mut c = Config::new(vec![
        Spec::new("gfx.shadows", 2_i64),
        Spec::new("gfx.bloom", false),
    ])
    .unwrap();
    let high = Preset::new("high")
        .with("gfx.shadows", 3_i64)
        .with("gfx.bloom", true);
    assert_eq!(c.preset_status(&high), PresetStatus::Absent);
    c.apply_preset(&high).unwrap();
    assert_eq!(c.preset_status(&high), PresetStatus::Applied);
    c.set(Layer::User, "gfx.shadows", Value::from(1_i64))
        .unwrap();
    assert_eq!(
        c.preset_status(&high),
        PresetStatus::Overridden(vec![("gfx.shadows".to_owned(), Layer::User)])
    );
    // A higher layer that says the same thing hides nothing.
    c.set(Layer::Command, "gfx.shadows", Value::from(3_i64))
        .unwrap();
    assert_eq!(c.preset_status(&high), PresetStatus::Applied);
    // Another preset is not "applied" just because it shares values.
    let low = Preset::new("low").with("gfx.shadows", 0_i64);
    assert_eq!(c.preset_status(&low), PresetStatus::Absent);
}

#[test]
fn a_preset_is_absent_when_the_quality_layer_holds_more_than_it() {
    let mut c = Config::new(vec![
        Spec::new("gfx.shadows", 2_i64),
        Spec::new("gfx.bloom", false),
    ])
    .unwrap();
    let high = Preset::new("high").with("gfx.shadows", 3_i64);
    c.apply_preset(&high).unwrap();
    assert_eq!(c.preset_status(&high), PresetStatus::Applied);
    c.set(Layer::Quality, "gfx.bloom", Value::from(true))
        .unwrap();
    assert_eq!(c.preset_status(&high), PresetStatus::Absent);
    // An empty preset is never "applied": there is nothing in it to hold.
    assert_eq!(c.preset_status(&Preset::new("none")), PresetStatus::Absent);
    c.clear_preset();
    assert_eq!(c.preset_status(&Preset::new("none")), PresetStatus::Absent);
}

#[test]
fn a_declaration_reads_back_what_it_allows() {
    let plain = Spec::new("gfx.scale", 1.0_f64);
    assert_eq!(plain.range_of(), None);
    assert!(plain.choices_of().is_empty());
    assert_eq!(plain.range(0.5, 2.0).range_of(), Some((0.5, 2.0)));
    let mode = Spec::new("gfx.mode", "low").choices(&["low", "high"]);
    assert_eq!(mode.choices_of(), ["low", "high"]);
    assert_eq!(mode.apply(Apply::NextFrame).apply_of().name(), "next frame");
}
