//! Sample programs, group export: domain EXPORT (`atlas export` of `atlas-cli`) and the export
//! presets of `atlas-project`. The table is in `samples.rs`.

// Clippy accepts a wildcard of `super` when the crate is built for tests, so the expectation holds only otherwise.
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the programs share the imports and helpers of the table file"
    )
)]
use super::*;

use atlas_cli::export::{allowed_files, cache_base_from, check_out, export_project_with, Engine};
use atlas_cli::export_content::{check_strict, NotShown};
use atlas_cli::icon::read_icon;
use atlas_cli::pe_edit::{edit, Subsystem};
use atlas_cli::shipped::host;
use atlas_cli::sign::{sign_command, sign_executable};
use atlas_project::{BuildProfile, ExportTarget, Preset};

/// An engine whose runner and cache are in a sample folder of the temporary folder.
fn sample_engine(folder: &Path) -> Engine {
    Engine::new(folder.join("atlas-runner.exe"), folder.join("cache"))
}

pub(super) fn project_0031() -> AtlasError {
    // A preset whose target is not one of the three.
    atlas_project::export_presets_of(
        "export.atl",
        "//! atlas export 1\n{ presets: [ { name: \"Phone\", target: \"android\" } ] }\n",
    )
    .err()
    .unwrap_or_else(unexpected)
}

pub(super) fn project_0032() -> AtlasError {
    // `atlas export --preset Web` in a project whose export.atl does not exist: it has the
    // default preset only.
    atlas_project::export_preset(Path::new("no-such-project"), Some("Web"))
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn project_0052() -> AtlasError {
    // A preset from before 32-bit Windows was dropped.
    atlas_project::export_presets_of(
        "export.atl",
        "//! atlas export 2\n{ presets: [ { name: \"Old PCs\", target: \"windows-x86\" } ] }\n",
    )
    .err()
    .unwrap_or_else(unexpected)
}

pub(super) fn export_0001() -> AtlasError {
    // A preset for the web: the engine builds Windows x64 only.
    let preset = Preset {
        target: ExportTarget::Web,
        out: Some("dist".to_owned()),
        ..Preset::default()
    };
    let folder = std::env::temp_dir().join("atlas-sample-export-0001");
    export_project_with(Path::new("game"), &preset, &sample_engine(&folder))
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn export_0003() -> AtlasError {
    // `atlas export` with no --out and a preset without out.
    let folder = std::env::temp_dir().join("atlas-sample-export-0003");
    export_project_with(
        Path::new("game"),
        &Preset::default(),
        &sample_engine(&folder),
    )
    .err()
    .unwrap_or_else(unexpected)
}

pub(super) fn export_0004() -> AtlasError {
    // An output folder that holds the person's own notes.
    let out = std::env::temp_dir().join("atlas-sample-export-0004");
    let _ = std::fs::create_dir_all(&out);
    let _ = std::fs::write(out.join("notes.txt"), "mine");
    check_out(&out, &allowed_files("fall", false))
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn export_0007() -> AtlasError {
    // A project whose scene does not parse.
    let folder = std::env::temp_dir().join("atlas-sample-export-0007");
    let _ = std::fs::remove_dir_all(&folder);
    let game = folder.join("game");
    let _ = std::fs::create_dir_all(game.join("scenes"));
    let _ = std::fs::write(
        game.join("project.atl"),
        "//! atlas project 1\n{ name: \"fall\", id: \"fall-1\", engine_api: \"0.1..0.2\", trust: \"full\", entry_scene: \"scenes/main.atl\", settings: \"settings.atl\" }\n",
    );
    let _ = std::fs::write(game.join("settings.atl"), "//! atlas settings 1\n{}\n");
    let _ = std::fs::write(
        game.join("scenes/main.atl"),
        "//! atlas scene 1\n{ entities: [ }\n",
    );
    let preset = Preset {
        profile: BuildProfile::Release,
        out: Some("dist".to_owned()),
        ..Preset::default()
    };
    let error = export_project_with(&game, &preset, &sample_engine(&folder)).err();
    let _ = std::fs::remove_dir_all(&folder);
    error.unwrap_or_else(unexpected)
}

/// The export of a project made before a game had an id; the id it proposes is a new one each time.
pub(super) fn project_0055() -> AtlasError {
    atlas_project::no_game_id("fall", "fall-0123456789abcdef")
}

pub(super) fn project_0056() -> AtlasError {
    let files = ["scripts/door.as", "scripts/door.ats"].map(str::to_owned);
    atlas_project::one_file_each_module(&files)
        .err()
        .unwrap_or_else(unexpected)
}

/// What the names of behaviour scripts are refused for.
fn behaviour_name_refused(behaviour: &str, scripts: &[&str], components: &[&str]) -> AtlasError {
    atlas_project::check_behaviour_names(
        &[(behaviour, atlas_project::behaviour_name(behaviour))],
        scripts,
        components,
    )
    .err()
    .unwrap_or_else(unexpected)
}

pub(super) fn project_0057() -> AtlasError {
    let scripts = ["scripts/Door.as", "scripts/castle/Door.lua"];
    behaviour_name_refused(scripts[0], &scripts, &[])
}

pub(super) fn project_0058() -> AtlasError {
    behaviour_name_refused("scripts/Camera.as", &[], &["Camera"])
}

pub(super) fn project_0059() -> AtlasError {
    behaviour_name_refused("scripts/open-door.as", &[], &[])
}

pub(super) fn project_0060() -> AtlasError {
    atlas_core::err!(
        atlas_project::errors::SCRIPT_VALUE_UNUSED,
        component = "Door",
        field = "angle",
        entity = "ent_door01",
        reason = "a text is no f64"
    )
}

pub(super) fn project_0061() -> AtlasError {
    atlas_core::err!(
        atlas_project::errors::SCRIPT_NEEDS_COMPONENT,
        component = "Runner",
        entity = "ent_box001",
        missing = "RigidBody"
    )
}

pub(super) fn project_0064() -> AtlasError {
    atlas_core::err!(
        atlas_project::errors::NO_SCENE,
        scene = "scenes/level_12.atl"
    )
}

pub(super) fn project_0065() -> AtlasError {
    atlas_core::err!(
        atlas_project::errors::SCENE_NOT_LOADED,
        scene = "scenes/level.atl",
        current = "scenes/menu.atl",
        reason = "ATL-FORMAT-0001: Unexpected character `}` in scenes/level.atl line 3"
    )
}

pub(super) fn export_0009() -> AtlasError {
    // A machine whose environment names no user folder.
    cache_base_from(|_| None).err().unwrap_or_else(unexpected)
}

/// An animation the entry scene of the export names.
fn sample_animation() -> NotShown {
    NotShown {
        path: "models/hero.glb".to_owned(),
        what: "animation",
        place: "scenes/main.atl entities[2].Animator.skeleton".to_owned(),
        reason: "ATL-ANIM-0007: No skeleton to animate: the model `models/hero.glb` has no skin"
            .to_owned(),
    }
}

pub(super) fn export_0010() -> AtlasError {
    // A scene of the export animates a model without a skin, which stays as it is.
    sample_animation().warning()
}

pub(super) fn export_0011() -> AtlasError {
    // The same export with --strict.
    check_strict(&[sample_animation()])
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn export_0013() -> AtlasError {
    // A runner that is no Windows x64 executable.
    edit(b"MZ", Subsystem::Window, &[])
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn export_0014() -> AtlasError {
    // The icon of the preset is a text.
    read_icon("art/icon.png", b"a text")
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn export_0015() -> AtlasError {
    // A preset that signs, on a machine without ATLAS_SIGN_COMMAND.
    let preset = Preset {
        sign: true,
        ..Preset::default()
    };
    sign_command(&preset, None).err().unwrap_or_else(unexpected)
}

pub(super) fn export_0016() -> AtlasError {
    // A signing command that does not say where the executable goes.
    sign_executable(
        "signtool sign /a",
        b"MZ",
        "fall.exe",
        Path::new("cache"),
        host(),
    )
    .err()
    .unwrap_or_else(unexpected)
}
