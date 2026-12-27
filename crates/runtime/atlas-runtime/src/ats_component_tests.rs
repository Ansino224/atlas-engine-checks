//! The components of `.ats` files in a project run (ATS-3), as the behaviours of the other
//! languages (IN-3, IN-4): values per entity, prefabs, saves, reloads, removed entities, names.

use atlas_reflect::Value;

use super::{entity, field, game_of, height, play, Game};
use crate::project::{run_project, ProjectRun};

/// Two components in one file, beside a system: every carrier climbs at its own speed and counts
/// its own steps.
const UNITS: &str = "#! atlas script 1

component Climb:
    export var speed = 2.0
    export var calls = 0
    var top = speed * 10.0
    var trail = \"\"

    on start:
        trail = \"s\"

    on tick:
        calls += 1
        trail = \"{trail}{calls}\"
        entity.position.y += speed

component Slide:
    export var speed = 1.0

    on tick:
        entity.position.x += speed

system lower(var t: LocalTransform):
    t.translation.z -= 1
";

const ROWS: [(&str, &str); 3] = [
    ("ent_first1", "Climb: { speed: 1.0 }"),
    ("ent_plain1", ""),
    (
        "ent_third1",
        "Climb: { speed: 3, calls: 10 }, Slide: { speed: 0.5 }",
    ),
];

#[test]
fn an_ats_component_ticks_its_carriers_with_their_own_values() {
    let game = game_of(&ROWS, &[("units.ats", UNITS)]);
    let mut run = game.run();
    play(&mut run, 3, &[]);
    assert!(run.diagnostic_lines().unwrap().is_empty());
    for (id, at) in [
        ("ent_first1", [0.0, 3.0, -3.0]),
        ("ent_plain1", [0.0, 0.0, -3.0]),
        ("ent_third1", [1.5, 9.0, -3.0]),
    ] {
        assert_eq!(super::place(&mut run, id), at, "{id}");
    }
    let of = |id, name| field(&run, id, "Climb", name);
    assert_eq!(of("ent_first1", "calls"), Some(Value::Int(3)));
    assert_eq!(of("ent_third1", "calls"), Some(Value::Int(13)));
    assert_eq!(of("ent_third1", "top"), Some(Value::Float(30.0)));
    let trail = Some(Value::Str("s123".to_owned()));
    assert_eq!(of("ent_first1", "trail"), trail);
    assert_eq!(of("ent_plain1", "speed"), None);
}

#[test]
fn ats_components_give_one_hash_at_1_2_4_8_threads() {
    let fields: Vec<(String, String)> = (0..2500)
        .map(|i| {
            (
                format!("ent_many{i:04}"),
                format!("Climb: {{ speed: {i} }}"),
            )
        })
        .collect();
    let rows: Vec<(&str, &str)> = fields.iter().map(|(i, f)| (&**i, &**f)).collect();
    let shared = UNITS.replace(
        "        calls += 1\n",
        "        calls += 1\n        seen += 1\n",
    ) + "\nshared var seen = 0\n";
    let mut hashes = Vec::new();
    for text in [UNITS, &shared] {
        let game = game_of(&rows, &[("units.ats", text)]);
        for threads in [1, 2, 4, 8] {
            let mut run = run_project(game.path(), |p| {
                p.threads(threads);
            })
            .unwrap();
            play(&mut run, 3, &[]);
            assert_eq!(height(&mut run, "ent_many0003"), 9.0);
            hashes.push(run.report().unwrap().hash);
        }
    }
    assert!(hashes.windows(2).all(|w| w[0] == w[1]), "{hashes:?}");
}

/// The same behaviour in the two compiled languages leaves the same world.
#[test]
fn an_ats_component_is_the_as_behaviour() {
    let a = "[export] double speed = 2.0;\n[export] int64 calls = 0;\n[behaviour]\nvoid tick(LocalTransform& t) { calls += 1; t.translation.y += speed * dt() * calls; }";
    let b = "#! atlas script 1\ncomponent Climb:\n    export var speed = 2.0\n    export var calls = 0\n\n    on tick:\n        calls += 1\n        entity.position.y += speed * dt * calls\n";
    let hash = |file: &str, text: &str| {
        let mut run = game_of(&ROWS[..2], &[(file, text)]).run();
        play(&mut run, 40, &[]);
        assert!(run.diagnostic_lines().unwrap().is_empty());
        run.report().unwrap().hash
    };
    assert_eq!(hash("Climb.as", a), hash("Climb.ats", b));
}

/// A scene gives a private field nothing: it is told, and the field has its first value.
#[test]
fn a_scene_does_not_set_a_private_field() {
    let rows = [(
        "ent_first1",
        "Climb: { speed: 4.0, top: 1.0, Start: true, calls: \"many\" }",
    )];
    let mut run = game_of(&rows, &[("units.ats", UNITS)]).run();
    let lines = run.diagnostic_lines().unwrap();
    assert_eq!(lines.len(), 3, "{lines:?}");
    for (line, name) in lines.iter().zip(["top", "Start", "calls"]) {
        assert!(line.contains("ATL-PROJECT-0060"), "{line}");
        assert!(line.contains(&format!("`Climb.{name}`")), "{line}");
    }
    play(&mut run, 1, &[]);
    let of = |name| field(&run, "ent_first1", "Climb", name);
    assert_eq!(of("top"), Some(Value::Float(40.0)));
    assert_eq!(of("trail"), Some(Value::Str("s1".to_owned())));
}

#[test]
fn uses_refuses_an_entity_without_the_component() {
    let text = "#! atlas script 1\ncomponent Follow:\n    uses c: Camera\n    var steps = 0\n\n    on tick:\n        steps += 1\n        entity.position.y += 1\n";
    let rows = [
        ("ent_alone1", "Follow: {}"),
        ("ent_both01", "Follow: {}, Camera: { priority: 1, fov_y: 60.0, near: 0.1, far: 9.0, ortho_height: 0.0 }"),
    ];
    let mut run = game_of(&rows, &[("follow.ats", text)]).run();
    let lines = run.diagnostic_lines().unwrap();
    assert_eq!(lines.len(), 1, "{lines:?}");
    for says in ["ATL-PROJECT-0061", "`Follow`", "`ent_alone1`", "`Camera`"] {
        assert!(lines[0].contains(says), "{lines:?}");
    }
    play(&mut run, 2, &[]);
    assert_eq!(height(&mut run, "ent_alone1"), 0.0);
    assert_eq!(height(&mut run, "ent_both01"), 2.0);
}

#[test]
fn an_entity_removed_while_its_ats_component_ticks_is_safe() {
    let text = "#! atlas script 1\ncomponent Hunt:\n    export var victim = -1\n    export var calls = 0\n\n    on tick:\n        calls += 1\n        if victim >= 0:\n            despawn(victim)\n";
    let rows = [
        ("ent_itself", "Hunt: { victim: 0 }"),
        ("ent_hunter", "Hunt: { victim: 2 }"),
        ("ent_victim", "Hunt: {}"),
        ("ent_stays1", "Hunt: {}"),
    ];
    let game = game_of(&rows, &[("hunt.ats", text)]);
    std::fs::create_dir_all(game.path().join("prefabs")).unwrap();
    let prefab = "//! atlas prefab 1\n{ entities: [ { id: \"ent_part01\" } ] }\n";
    std::fs::write(game.path().join("prefabs/part.atl"), prefab).unwrap();
    let mut run = game.run();
    for (index, (name, _)) in (0..).zip(rows) {
        let found = atlas_script::entity_id(entity(&run, name));
        assert_eq!(found, index, "{name}");
    }
    play(&mut run, 3, &[]);
    let lines = run.diagnostic_lines().unwrap();
    assert!(lines.is_empty(), "{lines:?}");
    let left: Vec<String> = run.places().unwrap().into_iter().map(|p| p.0).collect();
    assert_eq!(left, ["ent_hunter", "ent_stays1"]);
    let calls = field(&run, "ent_stays1", "Hunt", "calls");
    assert_eq!(calls, Some(Value::Int(3)));
}

/// A prefab with a component, placed by the scene with an override and spawned by a script.
#[test]
fn a_prefab_carries_its_ats_components() {
    let spawner = "#! atlas script 1\nshared var n = 0\n\ncomponent Spawner:\n    on start:\n        spawn(\"lift\", 0.0, 0.0, 0.0)\n";
    let game = Game::new(&[("units.ats", UNITS), ("spawner.ats", spawner)]);
    let write = |path: &str, text: &str| {
        let path = game.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write(
        "prefabs/lift.atl",
        "//! atlas prefab 1\n{ entities: [ { id: \"ent_lift01\", transform: {}, Climb: { speed: 4.0 } } ] }\n",
    );
    write(
        "scenes/main.atl",
        "//! atlas scene 1\n{ entities: [ { id: \"ent_maker1\", transform: {}, Spawner: {} } ], instances: [ { id: \"ins_lift01\", prefab: \"lift\", overrides: [ { target: \"ent_lift01\", op: \"set\", path: \"Climb.speed\", value: 5.0 } ] } ] }\n",
    );
    let mut run = game.run();
    play(&mut run, 1, &[]);
    let heights = |run: &mut ProjectRun| -> Vec<f64> {
        let places = run.places().unwrap();
        places.into_iter().map(|(_, at)| at[1]).collect()
    };
    let first = heights(&mut run);
    assert_eq!(first.len(), 3, "{first:?}");
    play(&mut run, 1, &[]);
    let after = heights(&mut run);
    let mut grew: Vec<f64> = after.iter().zip(&first).map(|(n, t)| n - t).collect();
    grew.sort_by(f64::total_cmp);
    assert_eq!(grew, [0.0, 4.0, 5.0]);
    let lines = run.diagnostic_lines().unwrap();
    assert!(lines.is_empty(), "{lines:?}");
}

#[cfg(feature = "saves")]
#[test]
fn a_save_gives_each_entity_its_ats_values_back() {
    let game = game_of(&ROWS, &[("units.ats", UNITS)]);
    let mut run = game.run();
    // Before the first tick only what the scene sets is known; then every field.
    for ticks in [0, 2] {
        play(&mut run, ticks, &[]);
        run.save_slot("one").unwrap();
        let saved = run.world_hash().unwrap();
        let trail = field(&run, "ent_first1", "Climb", "trail");
        play(&mut run, 3, &[]);
        let later = run.world_hash().unwrap();
        assert_ne!(saved, later);
        run.load_slot("one").unwrap();
        assert_eq!(run.world_hash().unwrap(), saved);
        assert_eq!(field(&run, "ent_first1", "Climb", "trail"), trail);
        play(&mut run, 3, &[]);
        assert_eq!(run.world_hash().unwrap(), later);
    }
}

/// The name of a component is one of the project: no other script, in any language or folder, and
/// no component of the engine has it. It comes from the declaration, not from the file.
#[test]
fn the_name_of_an_ats_component_is_the_project_s() {
    let climb = "#! atlas script 1\ncomponent Climb:\n    var a = 0\n";
    let behaviour = "[behaviour] void tick(LocalTransform& t) {}";
    let refused = |files: &[(&str, &str)], code: &str, says: &[&str]| {
        let error = run_project(Game::new(files).path(), |_| {}).unwrap_err();
        assert_eq!(error.code().to_string(), code, "{error}");
        for part in says {
            assert!(error.to_string().contains(part), "{error}");
        }
    };
    let both = ["`scripts/a.ats`", "`scripts/ai/b.ats`", "`Climb`"];
    refused(
        &[("a.ats", climb), ("ai/b.ats", climb)],
        "ATL-PROJECT-0057",
        &both,
    );
    let both = ["`scripts/a.ats`", "`scripts/ai/Climb.as`"];
    refused(
        &[("a.ats", climb), ("ai/Climb.as", behaviour)],
        "ATL-PROJECT-0057",
        &both,
    );
    refused(
        &[("a.ats", &climb.replace("Climb", "Camera"))],
        "ATL-PROJECT-0058",
        &["`scripts/a.ats`", "`Camera`"],
    );
    // A file may have any name, also one of a component that another file declares.
    let system = "#! atlas script 1\nsystem f(var t: LocalTransform):\n    pass\n";
    let game = Game::new(&[("my-units.ats", climb), ("Climb.ats", system)]);
    assert!(run_project(game.path(), |_| {}).is_ok());
}

#[cfg(feature = "live-reload")]
mod reload {
    use super::{field, height, UNITS};
    use crate::live_tests::{settle, watched, Folder};
    use atlas_reflect::Value;

    const SCENE: &str = "//! atlas scene 1\n{ entities: [ { id: \"ent_first1\", transform: {}, Climb: { speed: 1.0 } } ] }\n";

    #[test]
    fn an_ats_reload_keeps_every_field_by_name_and_was() {
        let folder = Folder::new(SCENE, &[("scripts/units.ats", UNITS.as_bytes())]);
        let mut run = watched(&folder);
        run.step().unwrap();
        run.step().unwrap();
        let text = UNITS
            .replace("    var trail", "    @was(\"trail\")\n    var path")
            .replace("{trail}", "{path}")
            .replace("trail = \"", "path = \"")
            .replace("+= speed\n\ncomponent", "+= speed * 10.0\n\ncomponent");
        folder.write("scripts/units.ats", text.as_bytes());
        assert_eq!(settle(&mut run, 100), 1);
        run.step().unwrap();
        assert_eq!(height(&mut run, "ent_first1"), 1.0 + 1.0 + 10.0);
        let of = |name| field(&run, "ent_first1", "Climb", name);
        assert_eq!(of("path"), Some(Value::Str("s123".to_owned())));
        assert_eq!(of("top"), Some(Value::Float(10.0)));
        assert_eq!(of("trail"), None);
        // A component that goes is refused, and the old version runs on.
        let gone = text.replace("component Slide", "component Glide");
        folder.write("scripts/units.ats", gone.as_bytes());
        settle(&mut run, 300);
        run.step().unwrap();
        assert_eq!(height(&mut run, "ent_first1"), 22.0);
        let lines = run.diagnostic_lines().unwrap();
        let told = lines.iter().any(|l| l.contains("ATL-ASSET-0010"));
        assert!(told, "{lines:?}");
    }
}
