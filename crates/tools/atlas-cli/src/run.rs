//! `atlas run`: the headless runner of a project. A project with its own crate (a `Cargo.toml`)
//! is built and started by cargo (see [`crate::native`]); a data project runs here, through the
//! one runner library of the engine, `atlas_runtime::run_project`, with no project components
//! or systems: it reads the manifest and the entry scene (never the session lock, never a write:
//! a run works on whatever folder it is given, which is how the Studio runs a copy of the edit
//! state), spawns the entities with their transforms and parent relations, and steps it through
//! `SimHost` with transform propagation as a system. The report ends with a result hash that
//! depends only on the scene and the tick count.

use std::path::Path;
use std::sync::Arc;

use atlas_core::{err, AtlasError, Result};
use atlas_runtime::{run_source, FolderSource, Writes};

pub use atlas_runtime::project::report_line;
pub use atlas_runtime::{
    parse_control, run_controlled, run_loaded, run_loaded_noticed, run_loaded_view, run_with,
    Control, Project, ProjectRun as Runner, RunArgs, RunReport, SceneId, ViewTarget,
};

use crate::errors::{NO_WINDOW, RUN_SCENE, USAGE, VIEW_REFUSED};
use crate::shader_cache::shader_cache;
use crate::sound_cache::sound_cache;

/// Reads `--view <address> --view-token <hex>`.
///
/// # Errors
/// `ATL-CLI-0001` for an address that is not on loopback with a port, or a token that is not 16
/// to 64 bytes of hex.
pub fn view_target(address: &str, token: &str) -> Result<ViewTarget> {
    ViewTarget::parse(address, token).map_err(|e| err!(USAGE, reason = e.to_string()))
}

/// The refusal of the Game view at `address` for `reason`.
#[must_use]
pub fn view_refused(address: std::net::SocketAddr, reason: impl std::fmt::Display) -> AtlasError {
    err!(VIEW_REFUSED, address = address, reason = reason.to_string())
}

/// Connects to the Studio's view `target` and shows its token.
///
/// # Errors
/// `ATL-RUN-0008` when nothing listens there or the view refuses the token.
pub fn connect_view(target: &ViewTarget) -> Result<atlas_runtime::TcpFrameChannel> {
    atlas_runtime::TcpFrameChannel::connect(target).map_err(|e| view_refused(target.addr, e))
}

/// The view of a data run before it loads: none without `target`; else refused with exit code 2
/// when the build has no window (the off-screen drawing uses its graphics), or connected (exit
/// code 1 and `ATL-RUN-0008` when the view refuses).
///
/// # Errors
/// The exit code and the error.
pub fn open_view(
    target: Option<&ViewTarget>,
    built_with_window: bool,
) -> std::result::Result<Option<Box<dyn atlas_runtime::FrameChannel>>, (u8, AtlasError)> {
    let Some(target) = target else {
        return Ok(None);
    };
    if !built_with_window {
        let reason = "`--view` draws with the graphics of the feature `window`, which this `atlas` was built without";
        return Err((2, err!(USAGE, reason = reason)));
    }
    match connect_view(target) {
        Ok(channel) => Ok(Some(Box::new(channel))),
        Err(error) => Err((1, error)),
    }
}

/// The refusal of `--view` for a project with its own crate.
#[must_use]
pub fn native_view() -> AtlasError {
    err!(
        USAGE,
        reason = "`--view` runs data projects; a project with its own crate takes it in a later version (`--window` shows it)"
    )
}

/// Whether this `atlas` opens windows (the feature `window`, on by default).
pub const WINDOW: bool = cfg!(feature = "window"); // fixed: decided by the build

/// Refuses `atlas run --window` when `built_with_window` is false (pass [`WINDOW`]).
///
/// # Errors
/// `ATL-RUN-0007` when the build has no window.
pub fn window_available(built_with_window: bool) -> Result<()> {
    if built_with_window {
        Ok(())
    } else {
        Err(err!(NO_WINDOW))
    }
}

fn cannot_run(dir: &Path, reason: impl std::fmt::Display) -> AtlasError {
    err!(
        RUN_SCENE,
        project = dir.display(),
        reason = reason.to_string()
    )
}

/// Loads the project in `dir` with what `setup` registers (nothing, for a data project).
///
/// # Errors
/// `ATL-RUN-0004` naming the cause (no manifest, an unreadable or invalid scene or settings, an
/// instance of a prefab the runner cannot find).
pub fn load(dir: &Path, setup: impl FnOnce(&mut Project)) -> Result<Runner> {
    atlas_runtime::run_project(dir, setup).map_err(|e| cannot_run(dir, e))
}

/// [`load`] with the project's cooked sounds and composed shaders kept in its cache under
/// `cache_base` (a project whose manifest does not read has none, and is refused by the load).
///
/// # Errors
/// As [`load`].
pub fn load_cached(
    dir: &Path,
    cache_base: &Path,
    setup: impl FnOnce(&mut Project),
) -> Result<Runner> {
    let mut source = FolderSource::new(dir);
    if let Some(sounds) = sound_cache(dir, cache_base) {
        source = source.with_sounds(Arc::new(sounds));
    }
    if let Some(shaders) = shader_cache(dir, cache_base) {
        source = source.with_shaders(Arc::new(shaders));
    }
    run_source(Arc::new(source), &Writes::Project, setup).map_err(|e| cannot_run(dir, e))
}

/// Loads the data project in `dir` and runs `ticks` ticks as fast as it can (the deterministic
/// headless run).
///
/// # Errors
/// `ATL-RUN-0004` when the project cannot run; a failed tick.
pub fn run_project(dir: &Path, ticks: u64) -> Result<RunReport> {
    let mut runner = load(dir, |_| {})?;
    for _ in 0..ticks {
        runner.step()?;
    }
    runner.report()
}
