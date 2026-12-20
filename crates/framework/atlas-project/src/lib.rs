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
mod manifest;
#[cfg(test)]
mod manifest_tests;
mod mcp_grants;
mod native;
#[cfg(test)]
mod native_tests;
mod physics_settings;
#[cfg(test)]
mod physics_settings_tests;
mod render_settings;
#[cfg(test)]
mod render_settings_tests;
mod report_settings;
#[cfg(test)]
mod report_settings_tests;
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
#[cfg(test)]
mod scene_more_tests;
#[cfg(test)]
mod scene_reads_tests;
#[cfg(test)]
mod scene_rig;
#[cfg(test)]
mod scene_save_tests;
mod scripts;
#[cfg(test)]
mod scripts_tests;
mod session;
mod session_scenes;
#[cfg(test)]
mod session_tests;
mod settings;
#[cfg(test)]
mod settings_tests;
mod splice;
#[cfg(test)]
mod splice_tests;
#[cfg(test)]
mod testutil;
#[cfg(test)]
mod undo_refusal_tests;

pub use audio_settings::preload_sounds_of;
pub use changes::{Change, ChangeKind, ChangeListener, RevisionNotice};
pub use claims::ClaimInfo;
pub use commands::{register, ProjectHost};
pub use components::ComponentTypes;
pub use cook_rules::{ProjectRules, SCENE_FILE_FIELDS};
pub use create::{create_project, EXAMPLE_SCENARIO, EXAMPLE_SCENARIO_FILE};
pub use export_identity::{GameIdentity, GameVersion};
pub use export_preset::{
    cache_folder, export_preset, export_presets_of, export_presets_text, glob_matches, included,
    project_cache, BuildProfile, ExportTarget, Preset, DEFAULT_PRESET, EXPORT_FILE, EXPORT_VERSION,
};
pub use feedback_settings::{
    feedback_settings, feedback_settings_of, is_repository, ProjectFeedback, DEFAULT_REPOSITORY,
};
pub use input_map::{
    input_map, input_map_of, named_file as input_map_file_of, with_ui_actions, DEFAULT_INPUT_MAP,
    INPUT_MAP_FILE, INPUT_VERSION, UI_ACTIONS, UI_CONTEXT,
};
pub use manifest::{ApiVersion, EngineApi, Manifest, Trust, MANIFEST_FILE};
pub use mcp_grants::{
    mcp_grants, mcp_grants_of, mcp_grants_text, McpGrants, MCP_GRANTS_FILE, MCP_GRANTS_VERSION,
};
pub use native::{create_native_project, NATIVE_EXAMPLE_SCENARIO, NATIVE_MAIN_RS};
pub use physics_settings::{
    physics_settings, physics_settings_of, PhysicsEngine, ProjectPhysics, ProjectSolver,
};
pub use render_settings::{render_settings, render_settings_of, ProjectRender};
pub use report_settings::{report_settings, report_settings_of, ProjectReports};
pub use scene::{EntityRow, SceneDoc, SCENE_VERSION};
pub use scripts::{lua_files, script_files, script_files_of, SCRIPTS_DIR};
pub use session::{Fs, Session, StdFs};
pub use settings::{
    format_limits, format_limits_of, profile_budgets, profile_budgets_of, SETTINGS_VERSION,
};
