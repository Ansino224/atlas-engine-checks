//! The project session: the typed manifest of a project folder, an exclusive lock, a revision
//! and a canonical atomic save, and the first registry commands over them. Design:
//! [mcp-headless-and-editor](../../../../docs/design/studio/mcp-headless-and-editor.md)
//! sections 3 and 5.

mod audio_settings;
#[cfg(test)]
mod audio_settings_tests;
#[cfg(test)]
mod boundary_tests;
mod changes;
#[cfg(test)]
mod changes_tests;
mod claims;
#[cfg(test)]
mod claims_tests;
mod coedit;
#[cfg(test)]
mod coedit_tests;
#[cfg(test)]
mod collab_tests;
mod commands;
#[cfg(test)]
mod commands_tests;
mod components;
#[cfg(test)]
mod components_tests;
mod cook_rules;
#[cfg(test)]
mod cook_tests;
mod create;
#[cfg(test)]
mod create_tests;
mod disk;
mod dry_run;
#[cfg(test)]
mod dry_run_tests;
pub mod errors;
mod export_identity;
#[cfg(test)]
mod export_identity_tests;
mod export_preset;
#[cfg(test)]
mod export_preset_tests;
mod feedback_settings;
#[cfg(test)]
mod feedback_settings_tests;
#[cfg(test)]
mod fuzz_tests;
mod input_map;
#[cfg(test)]
mod input_map_tests;
#[cfg(test)]
mod limits_session_tests;
mod log_settings;
#[cfg(test)]
mod log_settings_tests;
mod manifest;
#[cfg(test)]
mod manifest_tests;
mod mcp_grants;
mod native;
#[cfg(test)]
mod native_tests;
mod pack_settings;
#[cfg(test)]
mod pack_settings_tests;
mod physics_settings;
#[cfg(test)]
mod physics_settings_tests;
mod player_settings;
#[cfg(test)]
mod player_settings_tests;
mod render_settings;
#[cfg(test)]
mod render_settings_tests;
mod report_settings;
#[cfg(test)]
mod report_settings_tests;
mod run_settings;
#[cfg(test)]
mod run_settings_tests;
mod save_kinds;
#[cfg(test)]
mod save_kinds_tests;
mod scene;
#[cfg(test)]
mod scene_bench_tests;
mod scene_clip;
#[cfg(test)]
mod scene_clip_tests;
mod scene_commands;
mod scene_commands_more;
#[cfg(test)]
mod scene_commands_tests;
mod scene_edit;
mod scene_edit_more;
#[cfg(test)]
mod scene_edit_tests;
mod scene_group;
#[cfg(test)]
mod scene_group_tests;
#[cfg(test)]
mod scene_more_tests;
mod scene_organise;
#[cfg(test)]
mod scene_organise_tests;
mod scene_place;
#[cfg(test)]
mod scene_place_tests;
#[cfg(test)]
mod scene_reads_tests;
#[cfg(test)]
mod scene_rig;
#[cfg(test)]
mod scene_save_tests;
mod scratch;
#[cfg(test)]
mod scratch_tests;
mod script_names;
#[cfg(test)]
mod script_names_tests;
mod scripts;
#[cfg(test)]
mod scripts_tests;
mod session;
#[cfg(test)]
mod session_save_tests;
mod session_scenes;
#[cfg(test)]
mod session_tests;
mod settings;
mod settings_commands;
#[cfg(test)]
mod settings_commands_tests;
#[cfg(test)]
mod settings_tests;
mod splice;
#[cfg(test)]
mod splice_tests;
#[cfg(test)]
mod testutil;
#[cfg(test)]
mod undo_refusal_tests;
mod view_settings;
#[cfg(test)]
mod view_settings_tests;

pub use audio_settings::preload_sounds_of;
pub use changes::{Change, ChangeKind, ChangeListener, RevisionNotice};
pub use claims::ClaimInfo;
pub use commands::{register, ProjectHost};
pub use components::{ComponentTypes, Refuse, ScriptComponent};
pub use cook_rules::{ProjectRules, SCENE_FILE_FIELDS, SCENE_LIST_FILE_FIELDS};
pub use create::{
    create_project, create_project_with_id, EXAMPLE_SCENARIO, EXAMPLE_SCENARIO_FILE,
    STUDIO_CONFIG_FILE,
};
pub use export_identity::{GameIdentity, GameVersion};
pub use export_preset::{
    cache_folder, export_preset, export_presets_of, export_presets_text, glob_matches, included,
    project_cache, retired_target, BuildProfile, ExportTarget, Package, Preset, DEFAULT_PRESET,
    EXPORT_FILE, EXPORT_VERSION,
};
pub use feedback_settings::{
    feedback_settings, feedback_settings_of, is_repository, ProjectFeedback, DEFAULT_REPOSITORY,
};
pub use input_map::{
    engine_bindings, input_map, input_map_of, named_file as input_map_file_of, with_engine_actions,
    with_ui_actions, CONSOLE_ACTION, DEBUG_OVERLAY_ACTION, DEFAULT_INPUT_MAP, ENGINE_ACTIONS,
    ENGINE_CONTEXT, FULLSCREEN_ACTION, INPUT_MAP_FILE, INPUT_VERSION, POINTER_RELEASE_ACTION,
    UI_ACTIONS, UI_CONTEXT,
};
pub use log_settings::{log_settings, log_settings_of, LogSettings};
pub use manifest::{no_game_id, ApiVersion, EngineApi, Manifest, Trust, MANIFEST_FILE};
pub use mcp_grants::{
    mcp_grants, mcp_grants_of, mcp_grants_text, McpGrants, MCP_GRANTS_FILE, MCP_GRANTS_VERSION,
};
pub use native::{
    create_native_project, create_native_project_with_id, NATIVE_EXAMPLE_SCENARIO, NATIVE_MAIN_RS,
};
pub use pack_settings::pack_include_of;
pub use physics_settings::{
    physics_settings, physics_settings_of, PhysicsEngine, ProjectPhysics, ProjectSolver,
    WorldBounds, WorldExit,
};
pub use player_settings::{kept_player_settings_of, player_settings_of};
pub use render_settings::{render_settings, render_settings_of, ProjectRender};
pub use report_settings::{report_settings, report_settings_of, ProjectReports};
pub use run_settings::{
    run_values, run_values_of, RunValues, DEFAULT_RATE_HZ, DEFAULT_SEED, MAX_RATE_HZ, MAX_THREADS,
};
pub use save_kinds::{
    bad_save_kinds, save_ceiling_of, save_kinds_file_of, save_kinds_of, KeepRule, SaveKind,
    SaveKinds, Start, StartValue, DEFAULT_SAVE_MIB, MAX_SAVE_MIB, SAVE_KINDS_FILE,
    SAVE_KINDS_VERSION,
};
pub use scene::{EntityRow, SceneDoc, SCENE_VERSION};
pub use scene_organise::section_problems;
pub use scratch::{in_engine_folder, is_scratch_folder};
pub use scripts::{
    ats_files, behaviour_name, check_behaviour_name, check_behaviour_names, lua_files,
    one_file_each_module, script_files, script_files_of, SCRIPTS_DIR,
};
pub use session::{Fs, Session, StdFs};
pub use settings::{
    format_limits, format_limits_of, profile_budgets, profile_budgets_of, retired_settings_of,
    settings_catalogue, settings_markdown, RETIRED_SETTINGS, SETTINGS_VERSION,
};
pub use view_settings::{view_settings_of, ProjectView};
