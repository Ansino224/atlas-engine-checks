//! `create_project`: the template and the project name taken from the folder name.

use atlas_reflect::{Reflect, Value};
use atlas_scene::Environment;

use crate::create::DEFAULT_SCENE;
use crate::testutil::Scratch;
use crate::{
    create_native_project, create_native_project_with_id, create_project, create_project_with_id,
    Manifest, Session, MANIFEST_FILE,
};

/// The fields of the component the templates leave to their defaults (SA-16: the text of a new
/// project, and the hashes of the Gate A chain, stay).
const LEFT_OUT: [&str; 8] = [
    "ground_color",
    "ground_bounce",
    "sky_haze",
    "ambient_shape",
    "horizon_haze",
    "sun_size",
    "sun_halo",
    "white_lift",
];

/// The `Environment` written in the entry scene of the project in `dir`, with every other field of
/// the component present.
fn written_environment(dir: &std::path::Path) -> Environment {
    let text = std::fs::read_to_string(dir.join("scenes/main.atl")).unwrap();
    let doc = atlas_format::parse("main.atl", &text, &atlas_format::Limits::default()).unwrap();
    let Some(Value::List(entities)) = doc.value.field("entities") else {
        panic!("no entities in {text}");
    };
    let value = entities
        .iter()
        .find_map(|e| e.field("Environment"))
        .expect("an entity with the Environment");
    let Value::Struct(fields) = value else {
        panic!("{value:?}")
    };
    let Value::Struct(all) = Environment::default().to_value() else {
        panic!("a struct");
    };
    for (name, _) in &all {
        let written = fields.iter().any(|(k, _)| k == name);
        assert_eq!(written, !LEFT_OUT.contains(&name.as_str()), "{name}");
    }
    let mut environment = Environment {
        tone_curve: String::new(),
        ..Environment::default()
    };
    environment.apply(value).unwrap();
    environment
}

#[test]
fn new_project_scene_starts_with_the_preset() {
    let scratch = Scratch::new();
    let data = scratch.path().join("data");
    create_project(&data).unwrap();
    assert_eq!(written_environment(&data), Environment::default());
    let native = scratch.path().join("native");
    create_native_project(&native, scratch.path()).unwrap();
    assert_eq!(written_environment(&native), Environment::default());
}

#[test]
fn a_new_project_shows_a_ground_a_cube_a_light_and_a_camera() {
    let scratch = Scratch::new();
    create_project(scratch.path()).unwrap();
    let text = std::fs::read_to_string(scratch.path().join("scenes/main.atl")).unwrap();
    let doc = atlas_format::parse("main.atl", &text, &atlas_format::Limits::default()).unwrap();
    let Some(Value::List(entities)) = doc.value.field("entities") else {
        panic!("no entities in {text}");
    };
    let with = |component: &str| {
        entities
            .iter()
            .filter(|e| e.field(component).is_some())
            .count()
    };
    assert_eq!(with("Look"), 2, "the ground and the cube");
    assert_eq!((with("Light"), with("Camera")), (1, 1));
    assert_eq!(with("transform"), 4, "each stands in the world");
}

#[test]
fn new_projects_have_their_example_test() {
    let scratch = Scratch::new();
    let data = scratch.path().join("data");
    create_project(&data).unwrap();
    let read = |dir: &std::path::Path| {
        std::fs::read_to_string(dir.join(crate::EXAMPLE_SCENARIO_FILE)).unwrap()
    };
    assert_eq!(read(&data), crate::EXAMPLE_SCENARIO);
    let native = scratch.path().join("native");
    create_native_project(&native, scratch.path()).unwrap();
    assert_eq!(read(&native), crate::NATIVE_EXAMPLE_SCENARIO);
    assert_ne!(crate::EXAMPLE_SCENARIO, crate::NATIVE_EXAMPLE_SCENARIO);
    assert!(crate::EXAMPLE_SCENARIO.starts_with("//! atlas scenario 1"));
}

fn created(folder: &str) -> String {
    let scratch = Scratch::new();
    let dir = scratch.path().join(folder);
    let name = create_project(&dir).unwrap();
    let text = std::fs::read_to_string(dir.join(MANIFEST_FILE)).unwrap();
    assert_eq!(Manifest::parse("p.atl", &text).unwrap().name, name);
    name
}

#[test]
fn the_name_comes_from_the_folder_name() {
    assert_eq!(created("My Game"), "my-game");
    assert_eq!(created("a  b"), "a-b");
    assert_eq!(created("--a__b--"), "a-b");
    assert_eq!(created("x9"), "x9");
    assert_eq!(created("!!!"), "project");
    let long = format!("{}-{}", "a".repeat(63), "b".repeat(10));
    assert_eq!(created(&long), "a".repeat(63));
}

#[test]
fn the_template_has_a_manifest_scene_and_settings_and_opens() {
    let scratch = Scratch::new();
    let dir = scratch.path().join("game");
    create_project(&dir).unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.join("scenes/main.atl")).unwrap(),
        DEFAULT_SCENE
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("settings.atl")).unwrap(),
        "//! atlas settings 1\n{}\n"
    );
    let session = Session::open(&dir).unwrap();
    assert_eq!(session.manifest().name, "game");
    drop(session);
    assert_eq!(
        create_project(&dir).unwrap_err().code().to_string(),
        "ATL-PROJECT-0008"
    );
}

#[test]
fn a_failed_write_leaves_no_manifest() {
    let scratch = Scratch::new();
    // A file where the scenes folder must go makes the first write fail.
    std::fs::write(scratch.path().join("scenes"), "x").unwrap();
    let error = create_project(scratch.path()).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-PROJECT-0005");
    assert!(!scratch.path().join(MANIFEST_FILE).exists());
}

/// RR-26: two projects of one folder name are two games.
#[test]
fn a_new_project_has_an_id_of_its_own() {
    let made = |folder: &str| {
        let scratch = Scratch::new();
        let dir = scratch.path().join(folder);
        create_project(&dir).unwrap();
        let text = std::fs::read_to_string(dir.join(MANIFEST_FILE)).unwrap();
        Manifest::parse("p.atl", &text).unwrap()
    };
    let (a, b) = (made("My Game"), made("My Game"));
    assert_eq!(a.name, b.name);
    assert_ne!(a.id, b.id);
    assert_ne!(a.data_folder(), a.name);
    let id = a.id.unwrap();
    let random = id.strip_prefix("my-game-").unwrap();
    assert_eq!(random.len(), 16, "{id}");
    assert!(random.bytes().all(|b| b.is_ascii_hexdigit()), "{id}");
    assert_eq!(a.old_name, None, "nobody played it before");
    // The longest name leaves room for the random part.
    let long = made(&"a".repeat(80));
    assert_eq!((long.name.len(), long.id.unwrap().len()), (64, 64));
}

/// The same command makes the same project: a replay of a creation gives its id.
#[test]
fn a_given_id_is_the_id_of_the_new_project() {
    let id = Some("my-game-0123456789abcdef");
    let scratch = Scratch::new();
    let made = |place: &str, native: bool| {
        let dir = scratch.path().join(place).join("game");
        if native {
            create_native_project_with_id(&dir, scratch.path(), id).unwrap();
        } else {
            create_project_with_id(&dir, id).unwrap();
        }
        std::fs::read_to_string(dir.join(MANIFEST_FILE)).unwrap()
    };
    let text = made("a", false);
    assert_eq!(Manifest::parse("p.atl", &text).unwrap().id.as_deref(), id);
    assert_eq!(made("b", false), text);
    assert_eq!(made("c", true), text);
}

/// A given id follows the rule of the manifest, and a refused one writes nothing.
#[test]
fn a_bad_id_is_refused_before_anything_is_written() {
    let scratch = Scratch::new();
    let long = "a".repeat(65);
    for id in ["", "My Game", "../saves", "-x", "con", long.as_str()] {
        let dir = scratch.path().join("game");
        let error = create_project_with_id(&dir, Some(id)).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-PROJECT-0001", "{id}");
        let error = create_native_project_with_id(&dir, scratch.path(), Some(id)).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-PROJECT-0001", "{id}");
        assert!(!dir.exists(), "{id}");
    }
}
