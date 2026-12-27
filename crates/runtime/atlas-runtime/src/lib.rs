//! The application loop of Atlas: a simulation at a fixed rate, frames at the rate of the
//! display, and the extract step between them.
//!
//! ```text
//!   simulation (fixed rate)                       renderer (any rate)
//!   ┌──────────────────────┐   Snapshot after    ┌───────────────────────────┐
//!   │ world, systems, ...  │ ── each tick ─────▶ │ SnapshotPipe: the latest  │
//!   └──────────────────────┘                     │ two; blend by alpha; draw │
//!        (same thread: AppLoop,                  └───────────────────────────┘
//!         or its own thread: SimThread)
//! ```
//!
//! - [`Simulation`] is a world that can step and be **extracted** into a [`Snapshot`].
//! - [`SimModule`] runs one as a module of an `atlas_core::App`; [`AppLoop`] feeds that app real
//!   time frame by frame and returns the picture to draw ([`View`]).
//! - [`SimThread`] runs one on its own thread at a fixed rate (the pipelined mode); the renderer
//!   asks the [`SnapshotPipe`] for a view whenever it wants a frame.
//!
//! What the simulation computes never depends on the frame rate or on which of the two modes is
//! used.
//!
//! - [`run_project`] opens a project folder with the project's own components and systems and
//!   runs it through a [`SimHost`]; [`project_main`] is the `main` of a project's own binary
//!   (feature `project`). Its systems read the input of each tick as a `TickInput` resource, a
//!   run can be recorded and replayed, and it draws through the live scene camera
//!   ([`camera`]); [`ProjectSource`] runs it frame by frame, in a window on a thread of its own
//!   ([`Pipelined`]).
//! - [`run_source`] runs the same project read through a [`ContentSource`]: a folder or a cooked
//!   pack ([`content`]); [`runner_main`] is the `main` of the prebuilt runner of an exported game
//!   (build-system design section 6.2), and a native project's binary given a pack follows it.
//! - [`physics`] (feature `physics`): scene bodies, colliders and characters stepped through the
//!   `atlas-physics` backend inside the tick, before transform propagation.
//! - [`nav`] (feature `nav`): the static bodies of a run as what the grid bake of `atlas-nav`
//!   reads, and the bake settings of a character.
//! - [`anim`] (feature `anim`): each `Animator` plays a clip of its model's skin at the fixed
//!   tick through `atlas-anim`, after the scripts and before physics, and writes its pose hash.
//! - Crash and hang reports (feature `project`): a run that panics, ends on an error or stops
//!   beating writes `<project>/.atlas/reports/<UTC time>-<pid>/` ([`REPORTS_FOLDER`]).
//! - Live reload (feature `live-reload`, off by default and in an exported game): a window run
//!   swaps in the files that changed on disk at a tick boundary, keeping the old version of a
//!   file that does not load; see [`ProjectRun::watch`].
//! - The in-game debug overlay (feature `debug-overlay`, off by default): a console and stats
//!   over the window, shown and hidden by the project's input map action `debug_overlay` (F3
//!   when the map has none); see [`overlay`].

#[cfg(feature = "anim")]
pub mod anim;
#[cfg(feature = "anim")]
mod anim_root;
#[cfg(all(feature = "anim", feature = "saves"))]
mod anim_state;
#[cfg(feature = "audio")]
mod audio;
mod bars;
#[cfg(test)]
mod bars_tests;
#[cfg(feature = "project")]
pub mod camera;
#[cfg(feature = "project")]
mod camera_stack;
#[cfg(feature = "project")]
mod camera_turn;
#[cfg(feature = "capture")]
pub mod capture;
#[cfg(feature = "saves")]
mod chosen_state;
#[cfg(feature = "saves")]
mod clock_state;
#[cfg(feature = "project")]
pub mod content;
mod error_pause;
#[cfg(feature = "ecs-extract")]
mod extract;
#[cfg(any(feature = "window", feature = "capture"))]
mod frames;
#[cfg(any(feature = "ats", feature = "lua"))]
pub mod game_state;
#[cfg(feature = "game-ui")]
mod game_ui;
#[cfg(all(feature = "game-ui", any(feature = "window", feature = "capture")))]
mod game_ui_share;
#[cfg(all(test, feature = "game-ui"))]
mod game_ui_tests;
#[cfg(all(test, feature = "window", feature = "game-ui"))]
mod game_ui_view_tests;
#[cfg(all(feature = "window", feature = "game-ui"))]
mod game_ui_window;
#[cfg(all(test, feature = "window", feature = "project"))]
mod gpu_errors_tests;
#[cfg(any(feature = "window", feature = "capture"))]
mod gpu_lines;
#[cfg(feature = "sim-host")]
mod host;
mod kept_keys;
#[cfg(feature = "live-reload")]
mod live;
#[cfg(feature = "project")]
pub mod log_route;
mod looping;
#[cfg(feature = "lua")]
mod lua;
#[cfg(feature = "nav")]
pub mod nav;
#[cfg(feature = "nav")]
mod nav_follow;
#[cfg(feature = "nav")]
mod nav_grids;
#[cfg(feature = "debug-overlay")]
pub mod overlay;
#[cfg(feature = "debug-overlay")]
mod overlay_font;
#[cfg(all(feature = "window", feature = "debug-overlay"))]
mod overlay_window;
#[cfg(feature = "project")]
mod pace;
#[cfg(feature = "physics")]
pub mod physics;
#[cfg(feature = "physics")]
mod physics_bounds;
#[cfg(feature = "physics")]
mod physics_desc;
#[cfg(feature = "physics")]
mod physics_frame;
#[cfg(feature = "physics")]
mod physics_joints;
#[cfg(feature = "physics")]
mod physics_requests;
#[cfg(feature = "physics")]
mod physics_scale;
#[cfg(all(feature = "physics", feature = "saves"))]
mod physics_state;
#[cfg(feature = "physics")]
mod physics_world;
mod pipe;
mod pipelined;
#[cfg(all(test, feature = "project"))]
mod pipelined_tests;
#[cfg(any(feature = "project", feature = "window", feature = "capture"))]
mod pipelines;
#[cfg(all(test, feature = "project", feature = "window"))]
mod pipelines_tests;
#[cfg(feature = "project")]
mod player_settings;
pub mod pointer;
#[cfg(test)]
mod pointer_tests;
#[cfg(feature = "project")]
pub mod project;
#[cfg(feature = "project")]
mod project_input;
#[cfg(feature = "project")]
mod project_main;
#[cfg(feature = "project")]
mod project_source;
#[cfg(feature = "saves")]
mod replay_slots;
#[cfg(feature = "project")]
mod report;
#[cfg(feature = "project")]
mod resource_state;
#[cfg(all(feature = "saves", any(feature = "ats", feature = "lua")))]
mod restart;
#[cfg(any(feature = "ats", feature = "lua"))]
mod rotations;
#[cfg(feature = "saves")]
pub mod run_state;
#[cfg(feature = "project")]
mod runner_main;
#[cfg(feature = "saves")]
pub mod saves;
#[cfg(feature = "project")]
mod scene_change;
#[cfg(feature = "project")]
pub mod scene_draw;
#[cfg(feature = "project")]
mod scene_follow;
#[cfg(feature = "project")]
mod scene_found;
#[cfg(feature = "project")]
mod scene_kept;
#[cfg(feature = "project")]
mod scene_lights;
#[cfg(feature = "project")]
mod scene_waiting;
#[cfg(all(feature = "physics", any(feature = "ats", feature = "lua")))]
mod script_bodies;
#[cfg(any(feature = "ats", feature = "lua"))]
mod script_components;
#[cfg(feature = "physics")]
mod script_contacts;
#[cfg(any(feature = "ats", feature = "lua"))]
mod script_entities;
#[cfg(any(feature = "ats", feature = "lua"))]
mod script_info;
#[cfg(test)]
#[cfg(feature = "scripts")]
mod script_info_tests;
#[cfg(any(feature = "ats", feature = "lua"))]
mod script_log;
#[cfg(any(feature = "ats", feature = "lua"))]
mod script_sinks;
#[cfg(all(feature = "audio", any(feature = "ats", feature = "lua")))]
mod script_sounds;
#[cfg(any(feature = "ats", feature = "lua"))]
mod script_spawns;
#[cfg(any(feature = "ats", feature = "lua", feature = "live-reload"))]
mod script_state;
#[cfg(all(feature = "saves", any(feature = "ats", feature = "lua")))]
mod script_text;
#[cfg(feature = "ats")]
mod scripts;
#[cfg(any(feature = "window", feature = "capture"))]
mod seen;
#[cfg(feature = "project")]
mod shown_failure;
mod sim;
#[cfg(feature = "ecs-extract")]
mod slow_pose;
#[cfg(all(test, feature = "ecs-extract"))]
mod slow_pose_tests;
mod snapshot;
mod snapshot_list;
#[cfg(feature = "audio")]
mod sound_files;
#[cfg(all(feature = "audio", feature = "saves"))]
mod sound_state;
#[cfg(feature = "saves")]
mod spawn_state;
#[cfg(feature = "project")]
pub mod spawns;
#[cfg(feature = "project")]
mod stats;
pub mod view_channel;
#[cfg(test)]
mod view_channel_tests;
pub mod view_input;
#[cfg(test)]
mod view_input_tests;
#[cfg(all(test, feature = "window", feature = "game-ui"))]
mod view_parity_tests;
pub mod view_run;
#[cfg(all(test, feature = "project"))]
mod view_texture_tests;
#[cfg(feature = "project")]
mod view_textures;
#[cfg(feature = "project")]
mod warm_up;
#[cfg(all(test, feature = "project"))]
mod warm_up_tests;
#[cfg(feature = "project")]
mod watchdog;
#[cfg(feature = "project")]
mod watcher;
#[cfg(feature = "window")]
mod window;
#[cfg(feature = "window")]
mod window_behind;
#[cfg(all(test, feature = "window", feature = "project"))]
mod window_behind_tests;
mod window_loop;
#[cfg(all(test, feature = "window", feature = "project"))]
mod window_loss_tests;
#[cfg(any(feature = "window", feature = "capture"))]
mod window_recovery;
#[cfg(all(
    test,
    feature = "project",
    any(feature = "window", feature = "capture")
))]
mod window_recovery_tests;
#[cfg(feature = "window")]
mod window_settings;
#[cfg(all(feature = "window", feature = "project"))]
mod window_source;
#[cfg(all(test, feature = "window"))]
mod window_tests;

#[cfg(all(test, feature = "anim", feature = "scripts", feature = "lua"))]
mod anim_graph_tests;
#[cfg(all(test, feature = "anim"))]
mod anim_pack_tests;
#[cfg(all(test, feature = "anim", feature = "physics"))]
mod anim_root_tests;
#[cfg(all(
    test,
    feature = "saves",
    feature = "physics",
    feature = "nav",
    feature = "scripts",
    feature = "lua",
    feature = "audio",
    feature = "anim",
    feature = "game-ui"
))]
mod anim_state_tests;
#[cfg(all(test, feature = "anim", feature = "saves"))]
mod anim_tests;
#[cfg(all(test, feature = "audio", feature = "lua"))]
mod audio_code_tests;
#[cfg(all(test, feature = "audio"))]
mod audio_tests;
#[cfg(all(test, feature = "project"))]
mod camera_stack_tests;
#[cfg(all(test, feature = "project"))]
mod camera_tests;
#[cfg(all(test, feature = "capture", feature = "anim"))]
mod capture_tests;
#[cfg(all(
    test,
    feature = "saves",
    feature = "physics",
    feature = "nav",
    feature = "scripts",
    feature = "lua",
    feature = "audio",
    feature = "anim",
    feature = "game-ui"
))]
mod chosen_state_tests;
#[cfg(all(test, feature = "project"))]
mod entry_load_tests;
#[cfg(all(test, feature = "project"))]
mod error_pause_tests;
#[cfg(all(test, feature = "ecs-extract"))]
mod extract_tests;
#[cfg(all(test, feature = "saves", feature = "scripts", feature = "physics"))]
mod game_pause_tests;
#[cfg(all(test, feature = "project"))]
mod game_tests;
#[cfg(all(test, feature = "saves", feature = "scripts", feature = "lua"))]
mod game_values_tests;
#[cfg(all(test, feature = "sim-host"))]
mod host_tests;
#[cfg(all(test, feature = "live-reload", feature = "nav", feature = "scripts"))]
mod leak_service_tests;
#[cfg(all(
    test,
    feature = "live-reload",
    feature = "physics",
    feature = "scripts",
    feature = "lua",
    feature = "audio",
    feature = "anim",
    feature = "game-ui",
    feature = "saves"
))]
mod leak_tests;
#[cfg(all(test, feature = "window", feature = "project"))]
mod leak_window_tests;
#[cfg(all(test, feature = "project", not(feature = "live-reload")))]
mod live_off_tests;
#[cfg(all(test, feature = "live-reload"))]
mod live_tests;
#[cfg(all(test, feature = "project"))]
mod log_route_tests;
#[cfg(test)]
mod loop_tests;
#[cfg(all(test, feature = "lua"))]
mod lua_tests;
#[cfg(all(
    test,
    feature = "nav",
    feature = "saves",
    feature = "scripts",
    feature = "lua"
))]
mod nav_follow_tests;
#[cfg(all(test, feature = "nav"))]
mod nav_tests;
#[cfg(all(test, feature = "project", not(feature = "debug-overlay")))]
mod overlay_off_tests;
#[cfg(all(test, feature = "debug-overlay"))]
mod overlay_tests;
#[cfg(all(test, feature = "project"))]
mod pace_tests;
#[cfg(all(test, feature = "project"))]
mod panic_hook_tests;
#[cfg(all(test, feature = "physics"))]
mod physics_body_tests;
#[cfg(all(test, feature = "physics"))]
mod physics_bounds_tests;
#[cfg(all(test, feature = "physics"))]
mod physics_child_tests;
#[cfg(all(test, feature = "physics"))]
mod physics_contacts_tests;
#[cfg(all(test, feature = "physics"))]
mod physics_frame_tests;
#[cfg(all(test, feature = "physics"))]
mod physics_gravity_tests;
#[cfg(all(
    test,
    feature = "saves",
    feature = "physics",
    feature = "nav",
    feature = "scripts",
    feature = "audio",
    feature = "anim",
    feature = "game-ui"
))]
mod physics_joint_tests;
#[cfg(all(test, feature = "physics"))]
mod physics_material_tests;
#[cfg(all(test, feature = "physics"))]
mod physics_nan_tests;
#[cfg(all(test, feature = "physics"))]
mod physics_push_tests;
#[cfg(all(test, feature = "physics", feature = "saves"))]
mod physics_save_tests;
#[cfg(all(test, feature = "physics"))]
mod physics_scale_tests;
#[cfg(all(
    test,
    feature = "saves",
    feature = "physics",
    feature = "nav",
    feature = "scripts",
    feature = "audio",
    feature = "anim",
    feature = "game-ui"
))]
mod physics_surface_tests;
#[cfg(all(test, feature = "physics"))]
mod physics_sync_tests;
#[cfg(all(test, feature = "physics"))]
mod physics_teleport_tests;
#[cfg(all(test, feature = "physics"))]
mod physics_tests;
#[cfg(all(test, feature = "project"))]
mod play_start_tests;
#[cfg(all(test, feature = "saves", feature = "scripts", feature = "lua"))]
mod quit_tests;
#[cfg(all(test, feature = "project"))]
mod report_tests;
#[cfg(all(
    test,
    feature = "saves",
    feature = "physics",
    feature = "nav",
    feature = "scripts",
    feature = "lua",
    feature = "audio",
    feature = "anim",
    feature = "game-ui"
))]
mod resource_state_tests;
#[cfg(all(
    test,
    feature = "saves",
    feature = "physics",
    feature = "nav",
    feature = "scripts",
    feature = "audio",
    feature = "anim",
    feature = "game-ui"
))]
mod run_state_tests;
#[cfg(all(
    test,
    feature = "saves",
    feature = "nav",
    feature = "scripts",
    feature = "audio",
    feature = "anim"
))]
mod run_values_tests;
#[cfg(all(
    test,
    feature = "saves",
    feature = "physics",
    feature = "nav",
    feature = "scripts",
    feature = "lua",
    feature = "audio",
    feature = "anim",
    feature = "game-ui"
))]
mod samples_replay_tests;
#[cfg(all(test, feature = "saves"))]
mod saved_looks_tests;
#[cfg(all(test, feature = "saves", feature = "physics", feature = "lua"))]
mod saves_tests;
#[cfg(all(
    test,
    feature = "live-reload",
    feature = "window",
    feature = "physics",
    feature = "scripts",
    feature = "lua",
    feature = "audio",
    feature = "game-ui",
    feature = "saves",
    feature = "capture"
))]
mod scene_change_picture_tests;
#[cfg(all(
    test,
    feature = "live-reload",
    feature = "window",
    feature = "physics",
    feature = "scripts",
    feature = "lua",
    feature = "audio",
    feature = "game-ui",
    feature = "saves"
))]
mod scene_change_save_tests;
#[cfg(all(
    test,
    feature = "live-reload",
    feature = "window",
    feature = "physics",
    feature = "scripts",
    feature = "lua",
    feature = "audio",
    feature = "game-ui",
    feature = "saves"
))]
mod scene_change_tests;
#[cfg(all(test, feature = "project"))]
mod scene_draw_tests;
#[cfg(all(test, feature = "project"))]
mod scene_lights_tests;
#[cfg(all(test, feature = "project"))]
mod scene_load_tests;
#[cfg(all(test, feature = "project"))]
mod scene_made_tests;
#[cfg(all(test, feature = "live-reload"))]
mod scene_reload_tests;
#[cfg(all(test, feature = "physics", feature = "scripts", feature = "lua"))]
mod script_contacts_tests;
#[cfg(all(
    test,
    feature = "saves",
    feature = "physics",
    feature = "scripts",
    feature = "lua",
    feature = "anim",
    feature = "game-ui"
))]
mod script_first_calls_tests;
#[cfg(all(test, feature = "physics", feature = "scripts", feature = "lua"))]
mod script_physics_tests;
#[cfg(all(
    test,
    feature = "saves",
    feature = "physics",
    feature = "nav",
    feature = "scripts",
    feature = "lua",
    feature = "audio",
    feature = "anim",
    feature = "game-ui"
))]
mod script_state_tests;
#[cfg(all(test, feature = "physics", feature = "scripts", feature = "lua"))]
mod script_teleport_tests;
#[cfg(all(test, feature = "scripts"))]
mod scripts_tests;
#[cfg(all(
    test,
    feature = "saves",
    feature = "physics",
    feature = "nav",
    feature = "scripts",
    feature = "lua",
    feature = "audio",
    feature = "anim",
    feature = "game-ui"
))]
mod section_size_tests;
#[cfg(all(test, feature = "capture"))]
mod seen_still_tests;
#[cfg(all(test, feature = "capture"))]
mod seen_tests;
#[cfg(test)]
mod snapshot_merge_tests;
#[cfg(test)]
mod snapshot_tests;
#[cfg(all(test, feature = "audio", feature = "lua", feature = "saves"))]
mod sound_asset_tests;
#[cfg(all(test, feature = "audio"))]
mod sound_import_tests;
#[cfg(all(test, feature = "project"))]
mod stats_tests;
#[cfg(all(
    test,
    feature = "saves",
    feature = "physics",
    feature = "nav",
    feature = "scripts",
    feature = "lua",
    feature = "audio",
    feature = "anim",
    feature = "game-ui"
))]
mod whole_state_tests;
#[cfg(test)]
mod window_error_tests;
#[cfg(test)]
mod window_loop_tests;

#[cfg(feature = "anim")]
pub use anim::{Animations, Animator, ParamCall, ANIM_SYSTEM};
#[cfg(feature = "anim")]
pub use anim_root::RootMotion;
/// The sounds a project plays from code (feature `audio`): systems write the `SoundCommands`
/// resource of the run and ask its `SoundBook` whether a sound has ended (see the module page, *Sound from code*).
#[cfg(feature = "audio")]
pub use atlas_audio::{Bus, SoundBook, SoundCommand, SoundCommands, SoundHandle, SoundPlay};
#[cfg(feature = "window")]
pub use atlas_platform::WindowConfig;
#[cfg(feature = "project")]
pub use content::{
    user_base_folder, ContentSource, FolderSource, Imports, PackSource, ReadSeek, Writes,
    RUN_FEATURES,
};
pub use error_pause::{ErrorHit, ErrorPause, PAUSED_ON_ERROR};
#[cfg(feature = "ecs-extract")]
pub use extract::{entity_key, Drawable, Extract, InterpolationCut, Renderable, WorldExtract};
#[cfg(any(feature = "ats", feature = "lua"))]
pub use game_state::GameState;
#[cfg(feature = "sim-host")]
pub use host::{render_camera, ActiveCamera, SimHost};
pub use looping::AppLoop;
#[cfg(feature = "project")]
pub use pace::{tick_pacer, tick_wait, WAITS_HZ};
#[cfg(feature = "physics")]
pub use physics::{
    CharacterController, Collider, ColliderBox, ColliderPart, Colliders, CollisionLayers,
    EntityContact, Joint, JointBroken, OutOfBounds, Physics, PhysicsMaterials, PhysicsSave,
    RigidBody, ScriptContact, ScriptPhase, CHARACTER_SYSTEM, PHYSICS_SYSTEM,
};
pub use pipe::{SnapshotPipe, View};
pub use pipelined::Pipelined;
#[cfg(feature = "project")]
pub use player_settings::PlayerSettings;
#[cfg(feature = "project")]
pub use project::{
    engine_component_names, project_contact_shadow, project_shader_rules, project_sun_shadow,
    run_project, run_source, Project, ProjectRun, RunReport, RunValues, SceneId, WORLD_GROUP,
};
#[cfg(feature = "project")]
pub use project_input::recorded_values;
#[cfg(feature = "project")]
pub use project_main::{
    parse_run_args, project_main, run_controlled, run_loaded, run_loaded_noticed, run_loaded_view,
    run_main, run_with, RunArgs, DEFAULT_FRAMES,
};
#[cfg(feature = "project")]
pub use project_source::ProjectSource;
#[cfg(feature = "saves")]
pub use replay_slots::SlotCopies;
#[cfg(feature = "project")]
pub use report::REPORTS_FOLDER;
#[cfg(feature = "saves")]
pub use run_state::RunState;
#[cfg(feature = "project")]
pub use runner_main::{
    pack_path, parse_runner_args, run_runner, runner_main, RunnerArgs, RunnerEnv, PACK_EXTENSION,
};
#[cfg(feature = "saves")]
pub use saves::{SaveRequest, SaveRequests, SAVES_FOLDER};
#[cfg(feature = "project")]
pub use scene_change::SceneChanges;
#[cfg(feature = "project")]
pub use scene_draw::Preloads;
#[cfg(any(feature = "ats", feature = "lua"))]
pub use script_info::script_info;

/// Counts what is alive for the leak checks.
#[cfg(test)]
#[global_allocator]
static COUNTING: atlas_memtrack_alloc::Counting = atlas_memtrack_alloc::Counting;

/// Whether this runtime was built with the in-game debug overlay (feature `debug-overlay`).
pub const DEBUG_OVERLAY: bool = cfg!(feature = "debug-overlay"); // fixed: decided by the build
/// Whether this runtime was built with live reload (feature `live-reload`).
pub const LIVE_RELOAD: bool = cfg!(feature = "live-reload"); // fixed: decided by the build
pub use sim::{SimModule, SimThread, Simulation};
pub use snapshot::{Snapshot, SnapshotItem, SnapshotStack, SnapshotView};
pub use view_channel::{
    FrameChannel, FrameHeader, TcpFrameChannel, ViewInput, ViewListener, ViewMessage, ViewSender,
    ViewTarget, ViewToken,
};
#[cfg(feature = "project")]
pub use view_run::ViewProject;
pub use view_run::{run_view, FrameRenderer, ViewOptions, ViewPresenter, ViewStats};
#[cfg(all(feature = "window", feature = "project"))]
pub use window::{run_project_view, run_project_window};
#[cfg(feature = "window")]
pub use window::{run_window, GpuPresenter, WindowRun};
pub use window_loop::{
    parse_control, read_controls, Control, Controls, LoopOptions, LoopStats, Presenter, ViewSource,
    WindowLoop, SCALE_MAX, SCALE_MIN, SCALE_NORMAL, STOPPED_AT,
};
