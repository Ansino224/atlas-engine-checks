//! The physics settings of a project (`physics.backend`, `physics.gravity`).

#![expect(
    clippy::float_cmp,
    reason = "the numbers are read from text, not computed"
)]

use crate::testutil::Scratch;
use crate::{
    physics_settings, physics_settings_of, Manifest, PhysicsEngine, ProjectPhysics, ProjectSolver,
    WorldBounds, WorldExit,
};

fn of(body: &str) -> atlas_core::Result<ProjectPhysics> {
    physics_settings_of("settings.atl", &format!("//! atlas settings 1\n{body}\n"))
}

fn refused(body: &str, key: &str) {
    let error = of(body).unwrap_err();
    assert_eq!(
        error.code().to_string(),
        "ATL-PROJECT-0025",
        "{body}: {error}"
    );
    let shown = error.to_string();
    assert!(shown.contains(&format!("`{key}`")), "{body}: {shown}");
    assert!(shown.contains("`settings.atl`"), "{body}: {shown}");
}

#[test]
fn physics_backend_setting_accepts_rapier_and_refuses_unknown() {
    let defaults = ProjectPhysics::default();
    assert_eq!(defaults.backend, PhysicsEngine::Rapier);
    assert_eq!(defaults.gravity, [0.0, -9.81, 0.0]);
    assert_eq!(of("{}").unwrap(), defaults, "no section: the defaults");
    assert_eq!(of("{ physics: { } }").unwrap(), defaults);
    assert_eq!(
        of("{ physics: { backend: \"rapier\" } }").unwrap(),
        defaults
    );
    assert_eq!(PhysicsEngine::Rapier.name(), "rapier");
    for bad in [
        "{ physics: { backend: \"jolt\" } }",
        "{ physics: { backend: \"Rapier\" } }",
        "{ physics: { backend: \"\" } }",
        "{ physics: { backend: 3 } }",
    ] {
        refused(bad, "physics.backend");
    }
    let error = of("{ physics: { backend: \"jolt\" } }")
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("`jolt`") && error.contains("rapier"),
        "names the value and the known backends: {error}"
    );
    refused("{ physics: 3 }", "physics");
    refused("{ physics: \"rapier\" }", "physics");
}

#[test]
fn physics_gravity_setting_reads_three_numbers() {
    let g = |text: &str| of(&format!("{{ physics: {{ gravity: {text} }} }}")).map(|p| p.gravity);
    assert_eq!(g("[0.0, -1.62, 0.0]").unwrap(), [0.0, -1.62, 0.0]);
    assert_eq!(g("[1, -2, 3]").unwrap(), [1.0, -2.0, 3.0], "whole numbers");
    assert_eq!(g("[0, 0, 0]").unwrap(), [0.0; 3], "no gravity");
    assert_eq!(
        g("[-4.5, 7, 0.25]").unwrap(),
        [-4.5, 7.0, 0.25],
        "every axis is read in order"
    );
    for bad in [
        "[0.0, -9.81]",
        "[0.0, -9.81, 0.0, 1.0]",
        "[]",
        "[0.0, \"down\", 0.0]",
        "-9.81",
        "{ x: 0.0, y: -9.81, z: 0.0 }",
    ] {
        refused(
            &format!("{{ physics: {{ gravity: {bad} }} }}"),
            "physics.gravity",
        );
    }
    let shown = of("{ physics: { gravity: [0.0] } }")
        .unwrap_err()
        .to_string();
    assert!(shown.contains("three numbers"), "{shown}");
}

#[test]
fn physics_settings_come_from_the_project_settings_file() {
    let scratch = Scratch::new();
    let manifest = Manifest::new("p").unwrap();
    assert_eq!(
        physics_settings(scratch.path(), &manifest).unwrap(),
        ProjectPhysics::default(),
        "no settings file"
    );
    std::fs::write(
        scratch.path().join(&manifest.settings),
        "//! atlas settings 1\n{ physics: { gravity: [0.0, -3.0, 0.0] } }\n",
    )
    .unwrap();
    assert_eq!(
        physics_settings(scratch.path(), &manifest).unwrap().gravity,
        [0.0, -3.0, 0.0]
    );
    std::fs::write(
        scratch.path().join(&manifest.settings),
        "//! atlas settings 1\n{ physics: { backend: \"jolt\" } }\n",
    )
    .unwrap();
    let error = physics_settings(scratch.path(), &manifest).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-PROJECT-0025");
    assert!(error.to_string().contains(&manifest.settings), "{error}");
}

#[test]
fn solver_settings_are_read_from_the_project() {
    let defaults = ProjectSolver::default();
    assert_eq!(
        (
            defaults.substeps,
            defaults.contact_hertz,
            defaults.depenetration_speed,
            defaults.deep_contact
        ),
        (10, 150.0, 0.5, 0.02),
        "the defaults of atlas-physics' SolverSettings"
    );
    assert_eq!(
        of("{ physics: { } }").unwrap().solver,
        defaults,
        "absent keys"
    );
    let read = of(
        "{ physics: { substeps: 4, contact_hertz: 60.0, depenetration_speed: 2, \
                  deep_contact: 0.0 } }",
    )
    .unwrap()
    .solver;
    assert_eq!(
        read,
        ProjectSolver {
            substeps: 4,
            contact_hertz: 60.0,
            depenetration_speed: 2.0,
            deep_contact: 0.0
        }
    );
    let one = |key: &str, value: &str| {
        of(&format!("{{ physics: {{ {key}: {value} }} }}")).map(|p| p.solver)
    };
    // The ends of each range are accepted.
    assert_eq!(one("substeps", "1").unwrap().substeps, 1);
    assert_eq!(one("substeps", "64").unwrap().substeps, 64);
    assert_eq!(one("contact_hertz", "1").unwrap().contact_hertz, 1.0);
    assert_eq!(
        one("contact_hertz", "10000").unwrap().contact_hertz,
        10_000.0
    );
    assert_eq!(
        one("depenetration_speed", "0.01")
            .unwrap()
            .depenetration_speed,
        0.01
    );
    assert_eq!(
        one("depenetration_speed", "100")
            .unwrap()
            .depenetration_speed,
        100.0
    );
    assert_eq!(one("deep_contact", "1").unwrap().deep_contact, 1.0);
    // Outside a range, a fraction of a substep, or not a number: a coded error naming the key.
    for (key, bad) in [
        ("substeps", "0"),
        ("substeps", "65"),
        ("substeps", "2.5"),
        ("substeps", "-1"),
        ("substeps", "\"ten\""),
        ("contact_hertz", "0.5"),
        ("contact_hertz", "10001"),
        ("contact_hertz", "\"stiff\""),
        ("depenetration_speed", "0"),
        ("depenetration_speed", "100.5"),
        ("deep_contact", "-0.01"),
        ("deep_contact", "1.5"),
        ("deep_contact", "[0.02]"),
    ] {
        refused(
            &format!("{{ physics: {{ {key}: {bad} }} }}"),
            &format!("physics.{key}"),
        );
    }
    let shown = of("{ physics: { substeps: 0 } }").unwrap_err().to_string();
    assert!(shown.contains("1 to 64"), "names the range: {shown}");
}

#[test]
fn solver_settings_are_in_the_settings_reference() {
    let specs = <ProjectSolver as atlas_config::Configurable>::specs();
    let mut config = atlas_config::Config::new(Vec::new()).unwrap();
    let read = config.register_system::<ProjectSolver>().unwrap();
    assert_eq!(read, ProjectSolver::default(), "the spec defaults");
    assert_eq!(specs.len(), 4);
    // Values set in the configuration are read back, each into its own field.
    let project = atlas_config::Layer::Project;
    for (key, value) in [
        ("physics.substeps", atlas_config::Value::Int(3)),
        ("physics.contact_hertz", atlas_config::Value::Float(45.0)),
        (
            "physics.depenetration_speed",
            atlas_config::Value::Float(1.5),
        ),
        ("physics.deep_contact", atlas_config::Value::Float(0.25)),
    ] {
        config.set(project, key, value).unwrap();
    }
    assert_eq!(
        <ProjectSolver as atlas_config::Configurable>::read(&config),
        ProjectSolver {
            substeps: 3,
            contact_hertz: 45.0,
            depenetration_speed: 1.5,
            deep_contact: 0.25
        }
    );
    let page = config.reference_markdown();
    for key in [
        "physics.substeps",
        "physics.contact_hertz",
        "physics.depenetration_speed",
        "physics.deep_contact",
    ] {
        assert!(page.contains(&format!("`{key}`")), "{key}: {page}");
    }
}

#[test]
fn collision_layer_settings_are_read_as_text() {
    let defaults = ProjectPhysics::default();
    assert_eq!(defaults.layer_names, "");
    assert_eq!(defaults.response, "");
    let read =
        of("{ collision: { layer_names: \"solid, ghost\", response: \"solid:ghost=ignore\" } }")
            .unwrap();
    assert_eq!(read.layer_names, "solid, ghost");
    assert_eq!(read.response, "solid:ghost=ignore");
    assert_eq!(
        read.gravity, defaults.gravity,
        "the physics section keeps its defaults"
    );
    let names_only = of("{ collision: { layer_names: \"a\" } }").unwrap();
    assert_eq!(
        (
            names_only.layer_names.as_str(),
            names_only.response.as_str()
        ),
        ("a", "")
    );
    // Other keys of the section belong to the collision world and are left alone.
    assert_eq!(
        of("{ collision: { broadphase: \"grid\" } }").unwrap(),
        defaults
    );
    refused("{ collision: { layer_names: 3 } }", "collision.layer_names");
    refused(
        "{ collision: { response: [\"a:b=sense\"] } }",
        "collision.response",
    );
    refused("{ collision: 3 }", "collision");
}

#[test]
fn world_bounds_are_read_from_the_project() {
    let defaults = ProjectPhysics::default();
    assert_eq!(defaults.bounds, WorldBounds::default());
    assert_eq!(defaults.bounds.kill_height, None);
    assert_eq!(defaults.bounds.bounds, None);
    assert!(!defaults.bounds.is_set(), "no setting: no limit");
    let low = of("{ physics: { kill_height: -50.5 } }").unwrap();
    assert_eq!(low.bounds.kill_height, Some(-50.5));
    assert_eq!(low.bounds.bounds, None);
    assert!(low.bounds.is_set());
    assert_eq!(low.gravity, defaults.gravity, "the other keys keep theirs");
    let whole = of("{ physics: { kill_height: -20 } }").unwrap();
    assert_eq!(
        whole.bounds.kill_height,
        Some(-20.0),
        "a whole number counts"
    );
    let boxed = of("{ physics: { bounds: [[-100, -10.5, -100], [100.0, 50.0, 100.0]] } }").unwrap();
    assert_eq!(
        boxed.bounds.bounds,
        Some([[-100.0, -10.5, -100.0], [100.0, 50.0, 100.0]])
    );
    assert_eq!(boxed.bounds.kill_height, None);
    assert!(boxed.bounds.is_set());
    let both = of("{ physics: { kill_height: 0.0, bounds: [[-1, -2, -3], [1, 2, 3]] } }").unwrap();
    assert_eq!(
        both.bounds,
        WorldBounds {
            kill_height: Some(0.0),
            bounds: Some([[-1.0, -2.0, -3.0], [1.0, 2.0, 3.0]]),
        }
    );
}

#[test]
fn bad_world_bounds_are_refused() {
    for bad in [
        "{ physics: { kill_height: \"low\" } }",
        "{ physics: { kill_height: [0.0] } }",
        "{ physics: { kill_height: true } }",
        "{ physics: { kill_height: inf } }",
        "{ physics: { kill_height: -inf } }",
    ] {
        refused(bad, "physics.kill_height");
    }
    for bad in [
        "{ physics: { bounds: 3 } }",
        "{ physics: { bounds: [[0, 0, 0]] } }",
        "{ physics: { bounds: [[0, 0, 0], [1, 1, 1], [2, 2, 2]] } }",
        "{ physics: { bounds: [[0, 0], [1, 1, 1]] } }",
        "{ physics: { bounds: [[0, 0, 0], [1, \"a\", 1]] } }",
        "{ physics: { bounds: [[0, 0, 0], [1, 1, inf]] } }",
        "{ physics: { bounds: [[-inf, 0, 0], [1, 1, 1]] } }",
        // Each axis must be a span: the low corner below the high one.
        "{ physics: { bounds: [[1, 0, 0], [0, 1, 1]] } }",
        "{ physics: { bounds: [[0, 1, 0], [1, 0, 1]] } }",
        "{ physics: { bounds: [[0, 0, 1], [1, 1, 0]] } }",
        "{ physics: { bounds: [[0, 0, 0], [1, 1, 0]] } }",
        "{ physics: { bounds: [[0, 0, 0], [0, 1, 1]] } }",
        "{ physics: { bounds: [[0, 0, 0], [1, 0, 1]] } }",
    ] {
        refused(bad, "physics.bounds");
    }
    let shown = of("{ physics: { bounds: [[1, 0, 0], [0, 1, 1]] } }")
        .unwrap_err()
        .to_string();
    assert!(shown.contains("below"), "says what is wrong: {shown}");
}

#[test]
fn a_point_is_outside_past_the_kill_height_or_the_bounds() {
    let none = WorldBounds::default();
    assert_eq!(none.outside([0.0, -1e300, 0.0]), None, "no limit at all");
    let low = WorldBounds {
        kill_height: Some(-10.0),
        bounds: None,
    };
    assert_eq!(
        low.outside([0.0, -10.0, 0.0]),
        None,
        "on the height: inside"
    );
    assert_eq!(low.outside([1e9, -9.5, -1e9]), None);
    assert_eq!(
        low.outside([0.0, -10.000_001, 0.0]),
        Some(WorldExit::BelowKillHeight)
    );
    let boxed = WorldBounds {
        kill_height: None,
        bounds: Some([[-1.0, -2.0, -3.0], [1.0, 2.0, 3.0]]),
    };
    for inside in [
        [0.0, 0.0, 0.0],
        [-1.0, -2.0, -3.0],
        [1.0, 2.0, 3.0],
        [1.0, -2.0, 3.0],
    ] {
        assert_eq!(boxed.outside(inside), None, "{inside:?}");
    }
    for outside in [
        [-1.5, 0.0, 0.0],
        [1.5, 0.0, 0.0],
        [0.0, -2.5, 0.0],
        [0.0, 2.5, 0.0],
        [0.0, 0.0, -3.5],
        [0.0, 0.0, 3.5],
    ] {
        assert_eq!(
            boxed.outside(outside),
            Some(WorldExit::OutsideBounds),
            "{outside:?}"
        );
    }
    let both = WorldBounds {
        kill_height: Some(0.0),
        bounds: Some([[-1.0, -2.0, -3.0], [1.0, 2.0, 3.0]]),
    };
    assert_eq!(
        both.outside([0.0, -0.5, 0.0]),
        Some(WorldExit::BelowKillHeight),
        "the kill height is checked first"
    );
    assert_eq!(
        both.outside([0.0, -5.0, 0.0]),
        Some(WorldExit::BelowKillHeight)
    );
    assert_eq!(
        both.outside([5.0, 1.0, 0.0]),
        Some(WorldExit::OutsideBounds)
    );
    assert_eq!(WorldExit::BelowKillHeight.name(), "below the kill height");
    assert_eq!(WorldExit::OutsideBounds.name(), "outside the world bounds");
}
