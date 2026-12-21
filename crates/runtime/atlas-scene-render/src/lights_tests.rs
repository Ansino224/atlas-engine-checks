//! The `Light` component as a renderer light: placed by its entity's world matrix, with the
//! angles in radians, and every out-of-range value refused with `ATL-DRAW-0004` naming the
//! field.

use atlas_math::{Mat4, Quat, Vec3};
use atlas_reflect::Value;
use atlas_render::LightKind;
use atlas_scene::Light;

use crate::lights::{entity_light, light, LIGHT};

#[test]
fn a_light_component_becomes_a_placed_renderer_light() {
    let world = Mat4::from_rotation_translation(
        Quat::from_rotation_x(-std::f64::consts::FRAC_PI_2),
        Vec3::new(1.0, 4.0, -2.0),
    );
    let spot = Light {
        kind: "spot".to_owned(),
        inner_angle: 15.0,
        outer_angle: 25.0,
        ..Light::default()
    };
    let l = light("ent_spot", &spot, &world).unwrap();
    assert_eq!(l.position, Vec3::new(1.0, 4.0, -2.0));
    assert!(
        (l.direction - Vec3::NEG_Y).length() < 1e-12,
        "tilted down: {:?}",
        l.direction
    );
    assert_eq!(
        l.kind,
        LightKind::Spot {
            inner: 15.0_f32.to_radians(),
            outer: 25.0_f32.to_radians()
        }
    );
    assert_eq!(l.intensity.to_bits(), Light::default().intensity.to_bits());
    // Read from a document row: the fields left out keep their defaults; no component, no light.
    let fields = vec![(
        LIGHT.to_owned(),
        Value::Struct(vec![("intensity".to_owned(), Value::Float(50.0))]),
    )];
    let read = entity_light("ent_lamp", &fields, &Mat4::IDENTITY)
        .unwrap()
        .unwrap();
    assert_eq!(read.kind, LightKind::Point);
    assert_eq!(read.intensity.to_bits(), 50.0_f32.to_bits());
    assert!(entity_light("ent_none", &[], &Mat4::IDENTITY).is_none());
}

#[test]
fn out_of_range_light_values_are_refused_with_the_field() {
    let refused = |l: Light, field: &str| {
        let error = light("ent_lamp", &l, &Mat4::IDENTITY)
            .err()
            .unwrap()
            .to_string();
        assert!(
            error.contains("ATL-DRAW-0004") && error.contains(field) && error.contains("ent_lamp"),
            "{error}"
        );
    };
    let spot = |inner, outer| Light {
        kind: "spot".to_owned(),
        inner_angle: inner,
        outer_angle: outer,
        ..Light::default()
    };
    refused(
        Light {
            kind: "area".to_owned(),
            ..Light::default()
        },
        "kind",
    );
    refused(
        Light {
            color: vec![1.0, 1.0],
            ..Light::default()
        },
        "color",
    );
    refused(
        Light {
            color: vec![1.0, -1.0, 1.0],
            ..Light::default()
        },
        "color",
    );
    refused(
        Light {
            intensity: -1.0,
            ..Light::default()
        },
        "intensity",
    );
    refused(
        Light {
            intensity: f32::NAN,
            ..Light::default()
        },
        "intensity",
    );
    refused(
        Light {
            range: 0.0,
            ..Light::default()
        },
        "range",
    );
    refused(spot(-1.0, 20.0), "inner_angle");
    refused(spot(30.0, 20.0), "outer_angle");
    refused(spot(10.0, 90.0), "outer_angle");
    // A point light ignores its angles; equal angles are a hard-edged spot.
    assert!(light(
        "ent_lamp",
        &Light {
            inner_angle: 99.0,
            ..Light::default()
        },
        &Mat4::IDENTITY
    )
    .is_ok());
    assert!(light("ent_lamp", &spot(20.0, 20.0), &Mat4::IDENTITY).is_ok());
    let wrong = vec![(LIGHT.to_owned(), Value::Str("bright".to_owned()))];
    let error = entity_light("ent_lamp", &wrong, &Mat4::IDENTITY)
        .unwrap()
        .err()
        .unwrap();
    assert!(error.to_string().contains("ATL-DRAW-0004"));
}
