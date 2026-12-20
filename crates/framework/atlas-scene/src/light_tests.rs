//! The `Light` component: its defaults and its document form.

use atlas_reflect::{Describe, Reflect};

use crate::{Light, Registry};

#[test]
fn the_light_defaults_to_a_white_point_light_with_a_range() {
    let l = Light::default();
    assert_eq!(l.kind, "point");
    assert_eq!(l.color, vec![1.0, 1.0, 1.0]);
    assert!(l.intensity > 0.0 && l.range > 0.0);
    assert!(0.0 <= l.inner_angle && l.inner_angle <= l.outer_angle && l.outer_angle < 90.0);
}

#[test]
fn the_light_round_trips_through_its_value_and_registers() {
    let l = Light {
        kind: "spot".to_owned(),
        color: vec![1.0, 0.5, 0.25],
        intensity: 250.0,
        range: 4.0,
        inner_angle: 10.0,
        outer_angle: 20.0,
    };
    let mut back = Light::default();
    back.apply(&l.to_value()).unwrap();
    assert_eq!(back, l);
    assert_eq!(Light::type_info().name, "Light");
    let mut registry = Registry::new();
    registry.register::<Light>().unwrap();
}
