//! Choosing a backend by name.

use atlas_physics::{backends, new_backend, PhysicsSettings};

#[test]
fn a_project_that_asks_for_a_backend_not_compiled_in_gets_its_coded_error() {
    let built = backends();
    for name in ["rapier", "own", "jolt", "Own", ""] {
        let made = new_backend(name, PhysicsSettings::default());
        if built.contains(&name) {
            assert_eq!(made.unwrap().name(), name);
            continue;
        }
        let Err(error) = made else {
            panic!("`{name}` is not in this build")
        };
        assert_eq!(error.code().to_string(), "ATL-PHYS-0006");
        let shown = error.to_string();
        assert!(shown.contains(&format!("`{name}`")), "{shown}");
        for known in &built {
            assert!(shown.contains(known), "{shown}");
        }
    }
    let compiled = |name| built.contains(&name);
    assert_eq!(compiled("own"), cfg!(feature = "own"));
    assert_eq!(
        compiled("rapier"),
        cfg!(any(feature = "rapier", feature = "rapier-f32"))
    );
}

#[test]
fn bad_settings_are_refused_whatever_the_backend() {
    let settings = PhysicsSettings {
        dt: 0.0,
        ..PhysicsSettings::default()
    };
    for name in backends() {
        let Err(error) = new_backend(name, settings) else {
            panic!("a step of no time")
        };
        assert_eq!(error.code().to_string(), "ATL-PHYS-0002");
    }
}
