//! Tests for layered parameter resolution.

use std::collections::BTreeMap;

use proptest::prelude::*;

use crate::config::{Boundary, Config, Layer};
use crate::spec::{Apply, Scope, Spec};
use crate::value::Value;

fn specs() -> Vec<Spec> {
    vec![
        Spec::new("sim.tick_rate", 60.0)
            .range(1.0, 1000.0)
            .unit("Hz")
            .scope(Scope::Simulation)
            .apply(Apply::Restart)
            .doc("Simulation steps per second"),
        Spec::new("sim.gravity", 9.8)
            .scope(Scope::Simulation)
            .apply(Apply::NextTick),
        Spec::new("gfx.quality", "high")
            .choices(&["low", "medium", "high"])
            .scope(Scope::Presentation),
        Spec::new("gfx.vsync", true).scope(Scope::Presentation),
        Spec::new("engine.threads", 0_i64)
            .range(0.0, 256.0)
            .scope(Scope::Engine),
        Spec::new("net.max_packet", 1400_i64)
            .range(64.0, 65_535.0)
            .scope(Scope::Security),
    ]
}

fn config() -> Config {
    Config::new(specs()).unwrap()
}

fn code(err: &atlas_core::AtlasError) -> String {
    err.to_string()
}

#[test]
fn declared_defaults_are_the_base() {
    let c = config();
    assert_eq!(c.get_float("sim.tick_rate"), Some(60.0));
    assert_eq!(c.get_text("gfx.quality"), Some("high"));
    assert_eq!(c.get_bool("gfx.vsync"), Some(true));
    assert_eq!(c.get_int("engine.threads"), Some(0));
    assert_eq!(c.provenance("gfx.vsync"), Some(None));
    assert_eq!(c.get_float("nope"), None);
}

#[test]
fn higher_layers_win_and_unsetting_falls_back() {
    let mut c = config();
    c.set(Layer::Project, "gfx.quality", "medium".into())
        .unwrap();
    assert_eq!(c.get_text("gfx.quality"), Some("medium"));
    c.set(Layer::User, "gfx.quality", "low".into()).unwrap();
    assert_eq!(c.get_text("gfx.quality"), Some("low"));
    assert_eq!(c.provenance("gfx.quality"), Some(Some(Layer::User)));
    // A lower layer does not win even if it is written later.
    c.set(Layer::Package, "gfx.quality", "high".into()).unwrap();
    assert_eq!(c.get_text("gfx.quality"), Some("low"));
    c.set(Layer::Override, "gfx.quality", "high".into())
        .unwrap();
    assert_eq!(c.provenance("gfx.quality"), Some(Some(Layer::Override)));
    c.unset(Layer::Override, "gfx.quality");
    c.unset(Layer::User, "gfx.quality");
    assert_eq!(c.get_text("gfx.quality"), Some("medium"));
}

#[test]
fn explain_lists_every_layer_from_the_highest_down_to_the_declared_default() {
    let mut c = config();
    c.set(Layer::Project, "engine.threads", 4_i64.into())
        .unwrap();
    c.set(Layer::Command, "engine.threads", 8_i64.into())
        .unwrap();
    let chain = c.explain("engine.threads").unwrap();
    assert_eq!(
        chain,
        [
            (Some(Layer::Command), Value::Int(8)),
            (Some(Layer::Project), Value::Int(4)),
            (None, Value::Int(0)),
        ]
    );
    assert!(c.explain("nope").is_none());
}

#[test]
fn integers_fill_floats_but_not_the_other_way() {
    let mut c = config();
    c.set(Layer::Project, "sim.gravity", 10_i64.into()).unwrap();
    assert_eq!(c.get_float("sim.gravity"), Some(10.0));
    let err = c
        .set(Layer::Project, "engine.threads", 2.5.into())
        .unwrap_err();
    assert!(code(&err).contains("ATL-CFG-0002"), "{err}");
    let err = c
        .set(Layer::Project, "gfx.vsync", "yes".into())
        .unwrap_err();
    assert!(code(&err).contains("ATL-CFG-0002"), "{err}");
}

#[test]
fn ranges_choices_and_unknown_keys_are_rejected_without_changing_anything() {
    let mut c = config();
    let err = c
        .set(Layer::Project, "sim.tick_rate", 5000.0.into())
        .unwrap_err();
    assert!(code(&err).contains("ATL-CFG-0003"), "{err}");
    let err = c
        .set(Layer::Project, "sim.tick_rate", f64::NAN.into())
        .unwrap_err();
    assert!(code(&err).contains("ATL-CFG-0003"), "{err}");
    let err = c
        .set(Layer::Project, "gfx.quality", "ultra".into())
        .unwrap_err();
    assert!(code(&err).contains("ATL-CFG-0004"), "{err}");
    let err = c
        .set(Layer::Project, "gfx.qualty", "low".into())
        .unwrap_err();
    assert!(code(&err).contains("ATL-CFG-0001"), "{err}");
    assert_eq!(c.get_float("sim.tick_rate"), Some(60.0));
    assert_eq!(c.get_text("gfx.quality"), Some("high"));
}

#[test]
fn security_parameters_cannot_be_set_by_packages() {
    let mut c = config();
    let err = c
        .set(Layer::Package, "net.max_packet", 65_000_i64.into())
        .unwrap_err();
    assert!(code(&err).contains("ATL-CFG-0007"), "{err}");
    c.set(Layer::Project, "net.max_packet", 1200_i64.into())
        .unwrap();
    assert_eq!(c.get_int("net.max_packet"), Some(1200));
}

#[test]
fn bad_declarations_are_rejected() {
    let dup = vec![Spec::new("a", 1_i64), Spec::new("a", 2_i64)];
    assert!(code(&Config::new(dup).unwrap_err()).contains("ATL-CFG-0005"));
    let bad_default = vec![Spec::new("a", 500_i64).range(0.0, 10.0)];
    assert!(code(&Config::new(bad_default).unwrap_err()).contains("ATL-CFG-0008"));
    let bad_choice = vec![Spec::new("a", "z").choices(&["x", "y"])];
    assert!(code(&Config::new(bad_choice).unwrap_err()).contains("ATL-CFG-0008"));
}

fn entries<const N: usize>(items: [(&str, Value); N]) -> std::collections::BTreeMap<String, Value> {
    items.into_iter().map(|(k, v)| (k.to_owned(), v)).collect()
}

#[test]
fn a_file_is_applied_all_or_nothing() {
    let mut c = config();
    c.load_entries(
        Layer::Project,
        entries([
            ("gfx.quality", "low".into()),
            ("engine.threads", 6_i64.into()),
        ]),
    )
    .unwrap();
    assert_eq!(c.get_text("gfx.quality"), Some("low"));
    assert_eq!(c.get_int("engine.threads"), Some(6));
    let err = c
        .load_entries(
            Layer::User,
            entries([
                ("gfx.vsync", false.into()),
                ("engine.threads", 9999_i64.into()),
            ]),
        )
        .unwrap_err();
    assert!(code(&err).contains("engine.threads"), "{err}");
    assert_eq!(
        c.get_bool("gfx.vsync"),
        Some(true),
        "the valid entry was not applied"
    );
    let err = c
        .load_entries(Layer::User, entries([("gfx.typo", true.into())]))
        .unwrap_err();
    assert!(code(&err).contains("ATL-CFG-0001"), "{err}");
}

#[test]
fn environment_and_command_line_values_are_read_by_the_declared_type() {
    let mut c = config();
    let env = [
        ("ATLAS_SIM_TICK_RATE".to_owned(), "120".to_owned()),
        ("ATLAS_GFX_VSYNC".to_owned(), "false".to_owned()),
        ("PATH".to_owned(), "ignored".to_owned()),
    ];
    c.load_env(Layer::Environment, "ATLAS_", env).unwrap();
    assert_eq!(c.get_float("sim.tick_rate"), Some(120.0));
    assert_eq!(c.get_bool("gfx.vsync"), Some(false));
    assert_eq!(c.provenance("gfx.vsync"), Some(Some(Layer::Environment)));

    let unknown = [("ATLAS_GFX_TYPO".to_owned(), "1".to_owned())];
    let err = c
        .load_env(Layer::Environment, "ATLAS_", unknown)
        .unwrap_err();
    assert!(code(&err).contains("ATL-CFG-0001"), "{err}");

    c.load_assignments(
        Layer::Command,
        ["engine.threads=3".to_owned(), "gfx.quality=low".to_owned()],
    )
    .unwrap();
    assert_eq!(c.get_int("engine.threads"), Some(3));
    assert_eq!(c.get_text("gfx.quality"), Some("low"));
    let err = c
        .load_assignments(Layer::Command, ["engine.threads=many".to_owned()])
        .unwrap_err();
    assert!(code(&err).contains("ATL-CFG-0006"), "{err}");
    let err = c
        .load_assignments(Layer::Command, ["no_equals".to_owned()])
        .unwrap_err();
    assert!(code(&err).contains("ATL-CFG-0006"), "{err}");
}

#[test]
fn changes_apply_at_their_boundary() {
    let mut c = config();
    // Live: immediate.
    c.request(Layer::Override, "gfx.vsync", false.into())
        .unwrap();
    assert_eq!(c.get_bool("gfx.vsync"), Some(false));
    // Next tick: waits for the boundary.
    c.request(Layer::Override, "sim.gravity", 1.6.into())
        .unwrap();
    assert_eq!(c.get_float("sim.gravity"), Some(9.8));
    c.commit(Boundary::Frame);
    assert_eq!(
        c.get_float("sim.gravity"),
        Some(9.8),
        "a frame boundary does not apply tick changes"
    );
    c.commit(Boundary::Tick);
    assert_eq!(c.get_float("sim.gravity"), Some(1.6));
    // Restart: never applied hot, but it is noted.
    c.request(Layer::Override, "sim.tick_rate", 30.0.into())
        .unwrap();
    c.commit(Boundary::Tick);
    assert_eq!(c.get_float("sim.tick_rate"), Some(60.0));
    assert_eq!(c.restart_required(), ["sim.tick_rate"]);
    // An invalid value is rejected when requested, not when applied.
    assert!(c
        .request(Layer::Override, "sim.gravity", "x".into())
        .is_err());
}

#[test]
fn only_simulation_parameters_change_the_config_hash() {
    let mut c = config();
    let base = c.config_hash();
    c.set(Layer::Project, "gfx.quality", "low".into()).unwrap();
    c.set(Layer::Project, "engine.threads", 8_i64.into())
        .unwrap();
    assert_eq!(
        c.config_hash(),
        base,
        "presentation and engine do not affect determinism"
    );
    c.set(Layer::Project, "sim.gravity", 1.6.into()).unwrap();
    let changed = c.config_hash();
    assert_ne!(changed, base);
    // The same effective configuration from another layer gives the same hash.
    let mut other = Config::new(specs().into_iter().rev().collect()).unwrap();
    other
        .set(Layer::Command, "sim.gravity", 1.6.into())
        .unwrap();
    assert_eq!(
        other.config_hash(),
        changed,
        "order of declaration and layer do not matter"
    );
}

#[test]
fn snapshots_do_not_see_later_changes() {
    let mut c = config();
    let before = c.snapshot();
    c.set(Layer::Project, "gfx.quality", "low".into()).unwrap();
    assert_eq!(
        before.get("gfx.quality"),
        Some(&Value::Text("high".to_owned()))
    );
    assert_eq!(
        c.snapshot().get("gfx.quality"),
        Some(&Value::Text("low".to_owned()))
    );
}

#[test]
fn changed_keys_are_reported_once() {
    let mut c = config();
    c.set(Layer::Project, "gfx.quality", "low".into()).unwrap();
    c.set(Layer::Project, "gfx.quality", "low".into()).unwrap();
    c.set(Layer::Package, "gfx.quality", "medium".into())
        .unwrap();
    c.set(Layer::User, "gfx.vsync", false.into()).unwrap();
    assert_eq!(c.take_changed(), ["gfx.quality", "gfx.vsync"]);
    assert!(c.take_changed().is_empty());
}

fn any_layer() -> impl Strategy<Value = Layer> {
    prop_oneof![
        Just(Layer::Package),
        Just(Layer::Project),
        Just(Layer::Platform),
        Just(Layer::Quality),
        Just(Layer::User),
        Just(Layer::Environment),
        Just(Layer::Command),
        Just(Layer::Override),
    ]
}

proptest! {
    #[test]
    fn effective_value_matches_a_simple_model(
        ops in proptest::collection::vec((any_layer(), proptest::option::of(0_i64..200)), 0..40)
    ) {
        let mut c = config();
        let mut model: BTreeMap<Layer, i64> = BTreeMap::new();
        for (layer, value) in ops {
            if let Some(v) = value {
                c.set(layer, "engine.threads", v.into()).unwrap();
                model.insert(layer, v);
            } else {
                c.unset(layer, "engine.threads");
                model.remove(&layer);
            }
            let expected = model.values().next_back().copied().unwrap_or(0);
            prop_assert_eq!(c.get_int("engine.threads"), Some(expected));
            prop_assert_eq!(c.provenance("engine.threads"), Some(model.keys().next_back().copied()));
        }
    }
}
