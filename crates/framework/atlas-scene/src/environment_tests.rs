//! The `Environment` component: the default look's values and its document form.

use atlas_reflect::{Describe, Reflect, Value};

use crate::{Environment, Registry};

fn rgb(c: &[f32]) -> bool {
    c.len() == 3 && c.iter().all(|v| v.is_finite() && *v >= 0.0)
}

#[test]
fn default_preset_has_sky_ambient_sun_exposure_fog() {
    let e = Environment::default();
    assert!(rgb(&e.sky_zenith) && rgb(&e.sky_horizon) && rgb(&e.sky_ground));
    assert!(e.sky_zenith[2] > e.sky_zenith[0], "a blue sky");
    assert!(
        e.sky_ground.iter().sum::<f32>() < e.sky_horizon.iter().sum::<f32>(),
        "the ground is darker than the horizon"
    );
    assert!(e.ambient > 0.0 && e.ambient <= 1.0);
    assert_eq!(e.sun_altitude.to_bits(), 60.0_f32.to_bits());
    assert!(e.sun_azimuth % 90.0 != 0.0, "the sun is off the axes");
    assert!(rgb(&e.sun_color) && e.sun_intensity > 0.0);
    assert_eq!(e.exposure, "sunlight");
    assert_eq!(e.tone_curve, "agx", "the realistic default");
    assert!(e.fog_end > e.fog_start && e.fog_start > 0.0);
    assert_eq!(Environment::stylised().tone_curve, "neutral");
}

#[test]
fn the_environment_round_trips_through_its_value_and_registers() {
    let e = Environment::stylised();
    let mut back = Environment::default();
    back.apply(&e.to_value()).unwrap();
    assert_eq!(back, e);
    assert_eq!(Environment::type_info().name, "Environment");
    let mut registry = Registry::new();
    registry.register::<Environment>().unwrap();
}

#[test]
fn an_environment_of_an_old_scene_loads_the_same_fields() {
    // The component as scenes wrote it before SA-16, with no default value among its numbers.
    let old = [
        "sky_zenith",
        "sky_horizon",
        "sky_ground",
        "ambient",
        "sun_altitude",
        "sun_azimuth",
        "sun_color",
        "sun_intensity",
        "exposure",
        "exposure_offset",
        "tone_curve",
        "fog_start",
        "fog_end",
    ];
    let written = Environment {
        sky_zenith: vec![0.1, 0.2, 0.3],
        sky_horizon: vec![0.4, 0.5, 0.6],
        sky_ground: vec![0.7, 0.8, 0.9],
        ambient: 0.11,
        sun_altitude: 12.0,
        sun_azimuth: 34.0,
        sun_color: vec![0.9, 0.8, 0.7],
        sun_intensity: 2.5,
        exposure: "overcast".into(),
        exposure_offset: 0.25,
        tone_curve: "neutral".into(),
        fog_start: 5.0,
        fog_end: 50.0,
        ..Environment::default()
    };
    let Value::Struct(all) = written.to_value() else {
        panic!("a struct");
    };
    let (kept, new): (Vec<_>, Vec<_>) = all
        .into_iter()
        .partition(|(k, _)| old.contains(&k.as_str()));
    assert_eq!(kept.len(), old.len());
    let mut loaded = Environment::default();
    loaded.apply(&Value::Struct(kept)).unwrap();
    assert_eq!(loaded, written);
    // What is new is data, and declares a default, so a scene without it still loads.
    let mut names: Vec<&str> = new.iter().map(|(k, _)| k.as_str()).collect();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "ambient_shape",
            "ground_bounce",
            "ground_color",
            "horizon_haze",
            "sky_haze",
            "sun_halo",
            "sun_size",
            "white_lift"
        ]
    );
    for (name, _) in &new {
        let info = Environment::type_info();
        let field = info.fields.iter().find(|f| f.name == name.as_str());
        let default = field.and_then(|f| f.default.clone()).expect("a default");
        let mut reset = Environment::default();
        reset
            .apply(&Value::Struct(vec![(name.clone(), default)]))
            .unwrap();
        assert_eq!(reset, Environment::default(), "{name}");
    }
}
