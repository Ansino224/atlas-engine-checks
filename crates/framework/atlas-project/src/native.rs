//! The native template (`atlas new --template native`): a project with its own Rust crate, the
//! first behaviour path of [ADR 0041](../../../../docs/adr/0041-project-systems-scripts-and-native-crates.md)
//! (amendment of 2026-11-28). Next to the data project it writes `Cargo.toml` (the engine crates
//! by path to the engine source), `src/main.rs` (two components, one system that reads the
//! actions `move` and `jump`, the call into `atlas_runtime::project_main`), the engine's
//! `Cargo.lock`, the default input map (`input.atl`), a scene with an entity that drifts, one
//! that walks with `move`, a camera that follows it and the default look (`Environment`), and an
//! example test (`tests/example.scenario.atl`) that the crate's own test runs.

use std::path::Path;

use atlas_core::{err, Result};

use crate::create::{create_with, Template, EXAMPLE_SCENARIO_FILE};
use crate::errors::PROJECT_IO;
use crate::input_map::{DEFAULT_INPUT_MAP, INPUT_MAP_FILE};

/// The project's `Cargo.toml`, with `{name}` and `{engine}` to fill in.
const CARGO_TOML: &str = include_str!("templates/native_cargo.toml.in");
/// The project's `src/main.rs`.
pub const NATIVE_MAIN_RS: &str = include_str!("templates/native_main.rs.in");
/// The example test of a native project: the walker walks one metre on `move` and lifts on
/// `jump` (its `cargo test` runs it with the project's own setup).
pub const NATIVE_EXAMPLE_SCENARIO: &str = include_str!("templates/native_example.scenario.atl");
/// The entry scene: an entity that drifts, one that walks with `move`, a camera that follows
/// the walker, and the default look (the values of `atlas_scene::Environment::default`).
const SCENE: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_mover1\", transform: { position: [0.0, 0.0, 0.0] }, Drift: { speed: 1.0 } },
    { id: \"ent_player1\", transform: { position: [0.0, 0.0, 0.0] }, Walker: { speed: 2.0, jump: 1.0 } },
    { id: \"ent_camera1\", transform: { position: [0.0, 3.0, 6.0] }, Camera: { priority: 1, fov_y: 60.0, near: 0.1, far: 1000.0, ortho_height: 0.0 },
      CameraFollow: { target: \"ent_player1\", offset: { x: 0.0, y: 3.0, z: 6.0 }, half_life: 0.15 } },
    { id: \"ent_environment1\", name: \"Environment\",
      Environment: { sky_zenith: [0.05, 0.2, 0.65], sky_horizon: [0.4, 0.58, 0.85], sky_ground: [0.16, 0.13, 0.1], ambient: 0.4,
        sun_altitude: 60.0, sun_azimuth: 150.0, sun_color: [1.0, 0.95, 0.88], sun_intensity: 1.6,
        exposure: \"sunlight\", exposure_offset: 0.0, tone_curve: \"agx\", fog_start: 30.0, fog_end: 400.0 } },
  ],
}
"; // fixed: the template's scene

/// A path as TOML basic-string text: forward slashes, quotes escaped.
fn toml_path(path: &Path) -> String {
    path.to_string_lossy()
        .replace('\\', "/")
        .replace('"', "\\\"")
}

/// Creates a native project in `dir` whose crate uses the engine source at `engine` (an absolute
/// path: the project's crate is built from its own folder), and returns its name. The engine's
/// `Cargo.lock` is copied when it has one, so the project builds with the versions the engine
/// was verified with. The manifest is written last.
///
/// # Errors
/// `ATL-PROJECT-0008` if `dir` already holds a manifest, `ATL-PROJECT-0005` on I/O errors.
pub fn create_native_project(dir: &Path, engine: &Path) -> Result<String> {
    create_native_project_with_id(dir, engine, None)
}

/// [`create_native_project`] with the `id` of the project; `None` draws a new one.
///
/// # Errors
/// As [`create_native_project`]; `ATL-PROJECT-0001` for an id the manifest refuses (nothing is
/// written).
pub fn create_native_project_with_id(
    dir: &Path,
    engine: &Path,
    id: Option<&str>,
) -> Result<String> {
    let lock_path = engine.join("Cargo.lock");
    let lock = match std::fs::read_to_string(&lock_path) {
        Ok(text) => Some(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => {
            return Err(err!(
                PROJECT_IO,
                action = "read",
                path = lock_path.display(),
                reason = e
            ))
        }
    };
    create_with(dir, id, |name| {
        let cargo = CARGO_TOML
            .replace("{name}", name)
            .replace("{engine}", &toml_path(engine));
        let mut files = vec![
            ("Cargo.toml".to_owned(), cargo),
            ("src/main.rs".to_owned(), NATIVE_MAIN_RS.to_owned()),
            (INPUT_MAP_FILE.to_owned(), DEFAULT_INPUT_MAP.to_owned()),
            (
                EXAMPLE_SCENARIO_FILE.to_owned(),
                NATIVE_EXAMPLE_SCENARIO.to_owned(),
            ),
        ];
        if let Some(lock) = lock {
            files.push(("Cargo.lock".to_owned(), lock));
        }
        Ok(Template {
            scene: Some(SCENE.to_owned()),
            files,
        })
    })
}
