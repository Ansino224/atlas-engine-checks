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
//!   ([`camera`]); [`ProjectSource`] runs it in a window on the window's thread.
//! - [`run_source`] runs the same project read through a [`ContentSource`]: a folder or a cooked
//!   pack ([`content`]); [`runner_main`] is the `main` of the prebuilt runner of an exported game
//!   (build-system design section 6.2), and a native project's binary given a pack follows it.
//! - [`physics`] (feature `physics`): scene bodies, colliders and characters stepped through the
//!   `atlas-physics` backend inside the tick, before transform propagation.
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
#[cfg(feature = "audio")]
mod audio;
#[cfg(feature = "project")]
pub mod camera;
#[cfg(feature = "capture")]
pub mod capture;
#[cfg(feature = "project")]
pub mod content;
mod error_pause;
#[cfg(feature = "ecs-extract")]
mod extract;
#[cfg(any(feature = "window", feature = "capture"))]
mod frames;
#[cfg(feature = "game-ui")]
mod game_ui;
#[cfg(all(test, feature = "game-ui"))]
mod game_ui_tests;
#[cfg(all(feature = "window", feature = "game-ui"))]
mod game_ui_window;
#[cfg(feature = "sim-host")]
mod host;
#[cfg(feature = "live-reload")]
mod live;
mod looping;
#[cfg(feature = "lua")]
mod lua;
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
mod physics_world;
mod pipe;
#[cfg(feature = "project")]
pub mod project;
#[cfg(feature = "project")]
mod project_input;
#[cfg(feature = "project")]
mod project_main;
#[cfg(feature = "project")]
mod project_source;
#[cfg(feature = "project")]
mod report;
#[cfg(feature = "project")]
mod runner_main;
#[cfg(feature = "saves")]
pub mod saves;
#[cfg(feature = "project")]
pub mod scene_draw;
#[cfg(feature = "project")]
mod scene_lights;
#[cfg(all(feature = "audio", any(feature = "scripts", feature = "lua")))]
mod script_sounds;
#[cfg(feature = "scripts")]
mod scripts;
#[cfg(feature = "project")]
mod shown_failure;
mod sim;
mod snapshot;
#[cfg(feature = "audio")]
mod sound_files;
#[cfg(all(feature = "audio", feature = "saves"))]
mod sound_state;
#[cfg(feature = "project")]
mod stats;
pub mod view_channel;
#[cfg(test)]
mod view_channel_tests;
pub mod view_input;
#[cfg(test)]
mod view_input_tests;
pub mod view_run;
#[cfg(feature = "project")]
mod watchdog;
#[cfg(feature = "window")]
mod window;
mod window_loop;
#[cfg(all(test, feature = "window"))]
mod window_tests;

#[cfg(all(test, feature = "anim", feature = "scripts", feature = "lua"))]
mod anim_graph_tests;
#[cfg(all(test, feature = "anim"))]
mod anim_pack_tests;
#[cfg(all(test, feature = "anim", feature = "saves"))]
mod anim_tests;
#[cfg(all(test, feature = "audio", feature = "lua"))]
mod audio_code_tests;
#[cfg(all(test, feature = "audio"))]
mod audio_tests;
#[cfg(all(test, feature = "project"))]
mod camera_tests;
#[cfg(all(test, feature = "capture", feature = "anim"))]
mod capture_tests;
#[cfg(all(test, feature = "project"))]
mod error_pause_tests;
#[cfg(all(test, feature = "ecs-extract"))]
mod extract_tests;
#[cfg(all(test, feature = "project"))]
mod game_tests;
#[cfg(all(test, feature = "sim-host"))]
mod host_tests;
#[cfg(all(test, feature = "project", not(feature = "live-reload")))]
mod live_off_tests;
#[cfg(all(test, feature = "live-reload"))]
mod live_tests;
#[cfg(test)]
mod loop_tests;
#[cfg(all(test, feature = "lua"))]
mod lua_tests;
#[cfg(all(test, feature = "project", not(feature = "debug-overlay")))]
mod overlay_off_tests;
#[cfg(all(test, feature = "debug-overlay"))]
mod overlay_tests;
#[cfg(all(test, feature = "project"))]
mod pace_tests;
#[cfg(all(test, feature = "physics"))]
mod physics_contacts_tests;
#[cfg(all(test, feature = "physics"))]
mod physics_nan_tests;
#[cfg(all(test, feature = "physics"))]
mod physics_push_tests;
#[cfg(all(test, feature = "physics"))]
mod physics_sync_tests;
#[cfg(all(test, feature = "physics"))]
mod physics_teleport_tests;
#[cfg(all(test, feature = "physics"))]
mod physics_tests;
#[cfg(all(test, feature = "project"))]
mod play_start_tests;
#[cfg(all(test, feature = "project"))]
mod report_tests;
#[cfg(all(test, feature = "saves", feature = "physics", feature = "lua"))]
mod saves_tests;
#[cfg(all(test, feature = "project"))]
mod scene_draw_tests;
#[cfg(all(test, feature = "project"))]
mod scene_lights_tests;
#[cfg(all(test, feature = "scripts"))]
mod scripts_tests;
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
#[cfg(test)]
mod window_error_tests;
#[cfg(test)]
mod window_loop_tests;

#[cfg(feature = "anim")]
pub use anim::{Animations, Animator, ParamCall, ANIM_SYSTEM};
/// The sounds a project plays from code (feature `audio`): systems write the `SoundCommands`
/// resource of the run and ask its `SoundBook` whether a sound has ended (see the module page, *Sound from code*).
#[cfg(feature = "audio")]
pub use atlas_audio::{Bus, SoundBook, SoundCommand, SoundCommands, SoundHandle, SoundPlay};
#[cfg(feature = "window")]
pub use atlas_platform::WindowConfig;
#[cfg(feature = "project")]
pub use content::{
    user_base_folder, ContentSource, FolderSource, PackSource, ReadSeek, Writes, RUN_FEATURES,
};
pub use error_pause::{ErrorHit, ErrorPause, PAUSED_ON_ERROR};
#[cfg(feature = "ecs-extract")]
pub use extract::{entity_key, Drawable, Extract, InterpolationCut, Renderable, WorldExtract};
#[cfg(feature = "sim-host")]
pub use host::{render_camera, ActiveCamera, SimHost};
pub use looping::AppLoop;
#[cfg(feature = "project")]
pub use pace::{tick_pacer, tick_wait};
#[cfg(feature = "physics")]
pub use physics::{
    CharacterController, Collider, ColliderBox, ColliderPart, Colliders, CollisionLayers,
    EntityContact, Physics, PhysicsSave, RigidBody, CHARACTER_SYSTEM, PHYSICS_SYSTEM,
};
pub use pipe::{SnapshotPipe, View};
#[cfg(feature = "project")]
pub use project::{
    engine_component_names, project_contact_shadow, project_sun_shadow, run_project, run_source,
    Project, ProjectRun, RunReport, SceneId,
};
#[cfg(feature = "project")]
pub use project_main::{
    parse_run_args, project_main, run_controlled, run_loaded, run_loaded_noticed, run_loaded_view,
    run_main, run_with, RunArgs, DEFAULT_FRAMES,
};
#[cfg(feature = "project")]
pub use project_source::ProjectSource;
#[cfg(feature = "project")]
pub use report::REPORTS_FOLDER;
#[cfg(feature = "project")]
pub use runner_main::{
    pack_path, parse_runner_args, run_runner, runner_main, RunnerArgs, RunnerEnv, PACK_EXTENSION,
};
#[cfg(feature = "saves")]
pub use saves::{SaveRequest, SaveRequests, SAVES_FOLDER};

/// Whether this runtime was built with the in-game debug overlay (feature `debug-overlay`).
pub const DEBUG_OVERLAY: bool = cfg!(feature = "debug-overlay"); // fixed: decided by the build
/// Whether this runtime was built with live reload (feature `live-reload`).
pub const LIVE_RELOAD: bool = cfg!(feature = "live-reload"); // fixed: decided by the build
pub use sim::{SimModule, SimThread, Simulation};
pub use snapshot::{Snapshot, SnapshotItem};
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
    WindowLoop, SCALE_MAX, SCALE_MIN, SCALE_NORMAL,
};
