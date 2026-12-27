//! The one list of engine components: unique names, defaults that give every field, field
//! meanings that agree with the defaults, and reflected defaults that Reset writes.

use atlas_math::Vec3;
use atlas_reflect::Value;

use crate::{engine_components, field_meaning, ComponentDefaults, ComponentNames, FieldMeaning};

#[test]
fn the_engine_list_names_each_component_once() {
    let mut names = ComponentNames::default();
    engine_components(&mut names);
    let mut sorted = names.0.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(sorted.len(), names.0.len(), "{:?}", names.0);
    for name in [
        "Look",
        "Mesh",
        "Light",
        "Environment",
        "Camera",
        "CameraFollow",
        "CameraShake",
        "CameraLayer",
        "RenderLayers",
        "RigidBody",
        "Collider",
        "Colliders",
        "CollisionLayers",
        "Joint",
        "CharacterController",
        "AudioSource",
        "AudioListener",
        "UiScreen",
        "Animator",
        "RootMotion",
        "NavArea",
        "PathFollower",
        "Folder",
        "Group",
    ] {
        assert!(names.0.contains(&name), "{name} is missing");
    }
    assert_eq!(
        field_meaning("Group", "primary"),
        Some(FieldMeaning::Entity)
    );
    assert_eq!(field_meaning("Joint", "other"), Some(FieldMeaning::Entity));
    assert_eq!(
        field_meaning("Joint", "kind"),
        Some(FieldMeaning::OneOf(crate::JOINT_KINDS))
    );
    assert_eq!(
        field_meaning("Joint", "motor"),
        Some(FieldMeaning::OneOf(crate::JOINT_MOTORS))
    );
}

#[test]
fn every_default_gives_every_field_and_fits_its_meaning() {
    let mut defaults = ComponentDefaults::default();
    engine_components(&mut defaults);
    let mut advanced = 0;
    for (name, value) in &defaults.0 {
        let Value::Struct(fields) = value else {
            panic!("{name} is not a struct");
        };
        // A Folder is a marker: the one component without a field.
        assert_eq!(fields.is_empty(), *name == "Folder", "{name}");
        for (field, v) in fields {
            match field_meaning(name, field) {
                Some(FieldMeaning::OneOf(names)) => {
                    let Value::Str(s) = v else {
                        panic!("{name}.{field} is not text")
                    };
                    assert!(names.contains(&s.as_str()), "{name}.{field} = {s}");
                }
                Some(FieldMeaning::Color) => {
                    assert!(matches!(v, Value::List(_)), "{name}.{field}");
                }
                Some(FieldMeaning::Entity) => {
                    assert!(matches!(v, Value::Str(_)), "{name}.{field}");
                }
                None => {}
            }
            advanced += usize::from(crate::is_advanced(name, field));
        }
    }
    assert_eq!(advanced, 34, "every advanced field is a field");
    // The body's mass and gravity scale are simple (design section 5.3), its damping, sleep
    // and locks complete.
    for (field, complete) in [
        ("kind", false),
        ("mass", false),
        ("gravity_scale", false),
        ("ccd", true),
        ("linear_damping", true),
        ("angular_damping", true),
        ("can_sleep", true),
        ("lock_position", true),
        ("lock_rotation", true),
    ] {
        assert_eq!(crate::is_advanced("RigidBody", field), complete, "{field}");
    }
    assert_eq!(field_meaning("Look", "r"), None);
    assert_eq!(field_meaning("Unknown", "kind"), None);
}

/// The save classification of every component a sink is given, by name.
#[derive(Default)]
struct Classes(Vec<(&'static str, atlas_reflect::Persistence)>);

impl crate::ComponentSink for Classes {
    fn component<T: atlas_reflect::Describe + Default + atlas_reflect::Reflect>(&mut self) {
        self.0.push((T::type_info().name, T::PERSISTENCE));
    }
}

#[test]
fn every_engine_component_is_persisted_or_derived() {
    use atlas_reflect::{Describe, Persistence};
    let mut classes = Classes::default();
    engine_components(&mut classes);
    classes
        .0
        .push(("LocalTransform", crate::LocalTransform::PERSISTENCE));
    assert!(classes.0.len() > 14, "{:?}", classes.0);
    for (name, class) in &classes.0 {
        assert_ne!(
            *class,
            Persistence::Unclassified,
            "{name} must say whether a save keeps it (`: Persisted`) or rebuilds it (`: Derived`)"
        );
    }
    // Authoring data and the transform are saved; nothing the engine registers is a cache.
    assert!(classes.0.iter().all(|(_, c)| *c == Persistence::Persisted));
}

/// The description and the default value of every component a sink is given.
#[derive(Default)]
struct Described(Vec<(atlas_reflect::TypeInfo, Value)>);

impl crate::ComponentSink for Described {
    fn component<T: atlas_reflect::Describe + Default + atlas_reflect::Reflect>(&mut self) {
        self.0.push((T::type_info(), T::default().to_value()));
    }
}

/// Equal values, floats within a relative 1e-6 (an `f32` field holds its literal rounded).
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Float(x), Value::Float(y)) => (x - y).abs() <= 1e-6 * x.abs().max(1.0),
        (Value::List(x), Value::List(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| same(p, q))
        }
        (Value::Struct(x), Value::Struct(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|((n, p), (m, q))| n == m && same(p, q))
        }
        _ => a == b,
    }
}

fn finite(v: &Value) -> bool {
    match v {
        Value::Float(x) => x.is_finite(),
        Value::List(items) => items.iter().all(finite),
        Value::Struct(fields) => fields.iter().all(|(_, v)| finite(v)),
        _ => true,
    }
}

fn number(v: &Value) -> Option<f64> {
    #[expect(
        clippy::cast_precision_loss,
        reason = "test defaults are small whole numbers"
    )]
    match v {
        Value::Float(x) => Some(*x),
        Value::Int(n) => Some(*n as f64),
        Value::UInt(n) => Some(*n as f64),
        _ => None,
    }
}

#[test]
fn every_engine_component_field_has_a_sensible_default() {
    use atlas_reflect::{Describe, Reflect};
    let mut all = Described::default();
    engine_components(&mut all);
    // The item types of the lists, which a list editor adds (L-studio-38).
    all.0.push((
        crate::ColliderPart::type_info(),
        crate::ColliderPart::default().to_value(),
    ));
    all.0.push((
        crate::ColliderBox::type_info(),
        crate::ColliderBox::default().to_value(),
    ));
    let mut resets = std::collections::BTreeMap::new();
    for (info, made) in &all.0 {
        for f in &info.fields {
            let at = format!("{}.{}", info.name, f.name);
            // Reset writes what a new component holds: the declared default when the zero of
            // the type is not it, and every field that is not a scalar declares one.
            let reset = f
                .reset_value()
                .unwrap_or_else(|| panic!("{at} has no reset value"));
            // A Folder's empty `place` is not written (HO-1): a new folder is `Folder: {}`.
            if at == "Folder.place" {
                assert_eq!(reset, Value::List(Vec::new()));
                assert_eq!(made.field(f.name), None, "{at} is left out when empty");
                continue;
            }
            let given = made
                .field(f.name)
                .unwrap_or_else(|| panic!("{at} is not in the default"));
            assert!(
                same(&reset, given),
                "{at}: Reset writes {reset:?}, a new component holds {given:?}"
            );
            assert!(finite(&reset), "{at}: {reset:?}");
            if let (Some(range), Some(x)) = (f.range, number(&reset)) {
                assert!(
                    range.min <= x && x <= range.max,
                    "{at} = {x} outside its range"
                );
            }
            resets.insert(at, reset);
        }
    }
    // No zero scale, no dark light, no deaf source, a camera that sees.
    for at in [
        "Look.sx",
        "Look.sy",
        "Look.sz",
        "Light.intensity",
        "Light.range",
        "Environment.sun_intensity",
        "Environment.exposure",
        "AudioSource.volume",
        "AudioListener.volume",
        "Camera.fov_y",
        "Camera.near",
        "Camera.far",
        "Animator.speed",
        "Collider.density",
        "CharacterController.gravity",
    ] {
        let v = resets.get(at).unwrap_or_else(|| panic!("no field {at}"));
        let zero = number(v).is_some_and(|x| x == 0.0) || *v == Value::Str(String::new());
        assert!(!zero, "{at} resets to {v:?}");
    }
    // A colour resets to white, a scale to one.
    assert_eq!(
        resets["Light.color"],
        Value::List(vec![Value::Float(1.0); 3])
    );
    assert_eq!(resets["Collider.half_extents"], Vec3::splat(0.5).to_value());
}
