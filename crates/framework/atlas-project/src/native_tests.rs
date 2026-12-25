//! The native template (`atlas new --template native`) and the format limit of the settings.

use atlas_format::Limits;

use crate::testutil::Scratch;
use crate::{
    create_native_project, format_limits, input_map, Manifest, Session, DEFAULT_INPUT_MAP,
    INPUT_MAP_FILE, MANIFEST_FILE,
};

#[test]
fn native_template_has_cargo_toml_and_main_that_registers_a_system() {
    let scratch = Scratch::new();
    let dir = scratch.path().join("Mover Demo");
    let engine = scratch.path().join("engine root");
    std::fs::create_dir_all(&engine).unwrap();
    std::fs::write(engine.join("Cargo.lock"), "# lock\n").unwrap();
    let name = create_native_project(&dir, &engine).unwrap();
    assert_eq!(name, "mover-demo");
    let cargo = std::fs::read_to_string(dir.join("Cargo.toml")).unwrap();
    assert!(cargo.contains("name = \"mover-demo\""), "{cargo}");
    assert!(cargo.contains("[workspace]"), "its own workspace: {cargo}");
    let engine_path = engine.to_string_lossy().replace('\\', "/");
    assert!(
        cargo.contains(&format!(
            "atlas-runtime = {{ path = \"{engine_path}/crates/runtime/atlas-runtime\", default-features = false, features = [\"project\", \"window\"] }}"
        )),
        "{cargo}"
    );
    assert!(!cargo.contains('\\'), "forward slashes only: {cargo}");
    let main = std::fs::read_to_string(dir.join("src/main.rs")).unwrap();
    assert!(
        main.contains(".register::<Drift>().register::<Walker>()"),
        "{main}"
    );
    assert!(main.contains("System::new(\"gameplay\""), "{main}");
    assert!(main.contains("input.vector(\"move\")"), "{main}");
    assert!(main.contains("input.down(\"jump\")"), "{main}");
    assert!(
        main.contains("atlas_runtime::project_main(setup)"),
        "{main}"
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("Cargo.lock")).unwrap(),
        "# lock\n",
        "the engine's verified versions"
    );
    let scene = std::fs::read_to_string(dir.join("scenes/main.atl")).unwrap();
    assert!(scene.contains("Drift: { speed: 1.0 }"), "{scene}");
    assert!(
        scene.contains("CameraFollow: { target: \"ent_player1\""),
        "{scene}"
    );
    assert_eq!(
        std::fs::read_to_string(dir.join(INPUT_MAP_FILE)).unwrap(),
        DEFAULT_INPUT_MAP
    );
    let manifest = Manifest::parse(
        "p.atl",
        &std::fs::read_to_string(dir.join(MANIFEST_FILE)).unwrap(),
    )
    .unwrap();
    assert_eq!(
        input_map(&dir, &manifest).unwrap(),
        crate::with_engine_actions(
            crate::with_ui_actions(atlas_input::InputMap::defaults()).unwrap()
        )
        .unwrap(),
        "the template's map is the default map (with the interface's and engine's actions)"
    );
    let manifest = std::fs::read_to_string(dir.join(MANIFEST_FILE)).unwrap();
    assert_eq!(Manifest::parse("p.atl", &manifest).unwrap().name, name);
    drop(Session::open(&dir).unwrap());
    assert_eq!(
        create_native_project(&dir, &engine)
            .unwrap_err()
            .code()
            .to_string(),
        "ATL-PROJECT-0008"
    );
}

#[test]
fn a_native_project_without_an_engine_lock_still_gets_its_crate() {
    let scratch = Scratch::new();
    let dir = scratch.path().join("p");
    create_native_project(&dir, scratch.path()).unwrap();
    assert!(dir.join("Cargo.toml").exists());
    assert!(!dir.join("Cargo.lock").exists());
}

/// The features of the `atlas-runtime` line of a project's `Cargo.toml`, in order.
fn runtime_features(line: &str) -> Vec<String> {
    let Some((_, rest)) = line.split_once("features = [") else {
        return Vec::new();
    };
    let list = rest.split(']').next().unwrap_or_default();
    list.split(',')
        .map(|f| f.trim().trim_matches('"').to_owned())
        .filter(|f| !f.is_empty())
        .collect()
}

#[test]
fn native_template_selects_runtime_features() {
    // A new project builds only the modules it selects (vision 1a2, audit 2026-11-28 O15): the
    // runtime's default features are off and the template names each one it uses.
    let scratch = Scratch::new();
    let dir = scratch.path().join("p");
    create_native_project(&dir, scratch.path()).unwrap();
    let cargo = std::fs::read_to_string(dir.join("Cargo.toml")).unwrap();
    let line = cargo
        .lines()
        .find(|l| l.starts_with("atlas-runtime = "))
        .unwrap_or_default();
    assert!(
        line.contains(", default-features = false, "),
        "the runtime's defaults are off: {line}"
    );
    assert_eq!(
        runtime_features(line),
        ["project", "window"],
        "the project run and --window, nothing the template does not use: {line}"
    );
    for module in ["physics", "ats", "scripts", "lua", "audio", "game-ui"] {
        assert!(
            cargo.contains(&format!("\"{module}\"")),
            "the optional module {module} is named where a project adds it: {cargo}"
        );
    }
}

fn limits_of(settings: &str) -> atlas_core::Result<Limits> {
    let scratch = Scratch::new();
    std::fs::write(scratch.path().join("settings.atl"), settings).unwrap();
    let manifest = Manifest::new("p").unwrap();
    format_limits(scratch.path(), &manifest)
}

#[test]
fn the_format_limit_comes_from_the_settings_or_the_default() {
    // The default of a project scene is sized for one million entities, not the strict
    // default kept for untrusted text (audit 2026-11-16 AP-22).
    let default = Limits::project();
    assert!(default.max_items > Limits::default().max_items);
    let none = limits_of("//! atlas settings 1\n{}\n").unwrap();
    assert_eq!(none.max_items, default.max_items);
    let other = limits_of("//! atlas settings 1\n{ format: { } }\n").unwrap();
    assert_eq!(other.max_items, default.max_items);
    let set = limits_of("//! atlas settings 1\n{ format: { max_values: 1 } }\n").unwrap();
    assert_eq!(set.max_items, 1);
    assert_eq!(set.max_depth, default.max_depth, "only the one limit");
    let scratch = Scratch::new();
    let missing = format_limits(scratch.path(), &Manifest::new("p").unwrap()).unwrap();
    assert_eq!(missing.max_items, default.max_items, "no settings file");
}

#[test]
fn a_bad_format_limit_is_a_coded_error_naming_the_key() {
    for bad in [
        "{ format: { max_values: 0 } }",
        "{ format: { max_values: -3 } }",
        "{ format: { max_values: \"many\" } }",
        "{ format: { max_values: 1.5 } }",
        "{ format: 3 }",
    ] {
        let error = limits_of(&format!("//! atlas settings 1\n{bad}\n")).unwrap_err();
        assert_eq!(
            error.code().to_string(),
            "ATL-PROJECT-0022",
            "{bad}: {error}"
        );
        assert!(error.to_string().contains("format.max_values"), "{error}");
    }
    let broken = limits_of("//! atlas settings 1\n{ format: \n").unwrap_err();
    assert!(broken.to_string().contains("ATL-FORMAT-"), "{broken}");
}

#[test]
fn an_unreadable_settings_or_engine_lock_is_an_io_error() {
    let scratch = Scratch::new();
    std::fs::create_dir_all(scratch.path().join("settings.atl")).unwrap();
    let error = format_limits(scratch.path(), &Manifest::new("p").unwrap()).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-PROJECT-0005", "{error}");
    let engine = scratch.path().join("engine");
    std::fs::create_dir_all(engine.join("Cargo.lock")).unwrap();
    let dir = scratch.path().join("p");
    let error = create_native_project(&dir, &engine).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-PROJECT-0005", "{error}");
    assert!(!dir.join(MANIFEST_FILE).exists(), "nothing written");
}
