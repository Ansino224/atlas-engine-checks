//! What a presenter does when its graphics device or window surface is lost (L-rhi-08, runtime
//! robustness RR-4 and RR-16), one path for the game window ([`crate::GpuPresenter`]) and the
//! Studio's Game view (`GpuFrames`): the frame is skipped, the run's source hands the meshes,
//! textures and materials of its loaded scene again ([`Reload`]), the presenter makes the device,
//! the surface and the renderer again and uploads them, and the run goes on with one warning
//! line. Only a device that cannot be made again after `atlas_rhi::RECREATE_TRIES` tries, or one
//! lost `atlas_rhi::LOSSES_IN_A_MINUTE` times within a minute, ends the run with
//! `ATL-RHI-0010`.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use atlas_core::{err, AtlasError, Result};
use atlas_rhi::errors::{DEVICE_LOST, SURFACE_FAILED};
use atlas_rhi::{DeviceRecovery, Gpu};
/// The meshes, textures and materials of a run by their ids: what a fresh renderer uploads.
pub(crate) use atlas_scene_render::Uploads;

#[derive(Debug, Default)]
struct Shared {
    /// The presenter lost its device and waits for the uploads.
    wanted: bool,
    uploads: Option<Uploads>,
    /// Warning lines for the run's output.
    lines: Vec<String>,
}

/// The exchange between a presenter that lost its device and the source of the run: the
/// presenter asks, the source (which holds the loaded scene) hands the uploads on its next frame
/// and takes the presenter's warning lines.
#[derive(Clone, Debug, Default)]
pub(crate) struct Reload(Arc<Mutex<Shared>>);

impl Reload {
    fn with<T>(&self, f: impl FnOnce(&mut Shared) -> T) -> T {
        f(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// The presenter needs the uploads again.
    pub(crate) fn ask(&self) {
        self.with(|s| s.wanted = true);
    }

    /// The uploads the source handed, once.
    pub(crate) fn take(&self) -> Option<Uploads> {
        self.with(|s| s.uploads.take())
    }

    /// A warning line for the run's output.
    pub(crate) fn warn(&self, line: String) {
        self.with(|s| s.lines.push(line));
    }

    /// The lines of the GPU errors worth saying now; one atomic read while there is none.
    #[cfg(feature = "window")]
    pub(crate) fn say(&self, errors: &atlas_rhi::GpuErrors) {
        for error in errors.due() {
            self.warn(crate::gpu_lines::gpu_line(&error));
        }
    }

    /// The lines no source took: the run ended.
    #[cfg(all(feature = "project", feature = "window"))]
    pub(crate) fn take_lines(&self) -> Vec<String> {
        self.with(|s| std::mem::take(&mut s.lines))
    }

    /// The source's side, once a frame: hands `uploads()` when the presenter asked, and returns
    /// the warning lines to print.
    pub(crate) fn serve(&self, uploads: impl FnOnce() -> Uploads) -> Vec<String> {
        let wanted = self.with(|s| std::mem::take(&mut s.wanted));
        let made = wanted.then(uploads);
        self.with(|s| {
            if made.is_some() {
                s.uploads = made;
            }
            std::mem::take(&mut s.lines)
        })
    }

    /// [`Reload::serve`] for a project run: what its scene draws now (what a reload removed is
    /// not uploaded again), and the lines go to the run's output.
    #[cfg(feature = "project")]
    pub(crate) fn serve_run(&self, run: &mut crate::ProjectRun) {
        let lines = self.serve(|| run.meshes.all());
        run.pending.extend(lines);
    }
}

/// The lost-device state of one presenter.
#[derive(Debug, Default)]
pub(crate) struct Guard {
    budget: DeviceRecovery,
    reload: Reload,
    /// Why the device was lost, while it is being made again.
    lost: Option<String>,
    /// Uploads kept across failed tries.
    uploads: Option<Uploads>,
    /// Devices made again so far.
    recoveries: u64,
}

impl Guard {
    /// A guard that gets the uploads through `reload`.
    #[cfg(all(feature = "project", any(test, feature = "window")))]
    pub(crate) fn new(reload: Reload) -> Self {
        Self {
            reload,
            ..Self::default()
        }
    }

    /// The exchange with the source.
    pub(crate) fn reload(&self) -> &Reload {
        &self.reload
    }

    /// Whether the device is lost and waits to be made again.
    pub(crate) fn waiting(&self) -> bool {
        self.lost.is_some()
    }

    /// How many times the device was made again.
    #[cfg_attr(not(test), expect(dead_code, reason = "read by the recovery tests"))]
    pub(crate) fn recoveries(&self) -> u64 {
        self.recoveries
    }

    /// Whether `error`, raised while drawing on `gpu`, is a lost device or surface; the reason
    /// when it is.
    pub(crate) fn loss_of(gpu: &Gpu, error: &AtlasError) -> Option<String> {
        if let Some(reason) = gpu.lost() {
            return Some(reason);
        }
        let code = error.code();
        (code == DEVICE_LOST.code || code == SURFACE_FAILED.code).then(|| error.to_string())
    }

    /// The device was lost at `now`: the frame is skipped and the source asked for the uploads.
    ///
    /// # Errors
    /// `ATL-RHI-0010` when it was lost too often (the run ends).
    pub(crate) fn lost(&mut self, now: Instant, reason: String) -> Result<()> {
        self.budget.lost(now, &reason)?;
        self.lost = Some(reason);
        self.uploads = None;
        self.reload.ask();
        Ok(())
    }

    /// The uploads for a try due at `now`, or `None` (not due yet, or the source has not handed
    /// them yet).
    pub(crate) fn due(&mut self, now: Instant) -> Option<Uploads> {
        if self.lost.is_none() || !self.budget.may_try(now) {
            return None;
        }
        if self.uploads.is_none() {
            self.uploads = self.reload.take();
        }
        self.uploads.clone()
    }

    /// The try at `now` failed with `error`.
    ///
    /// # Errors
    /// `ATL-RHI-0010` after the last try (the run ends).
    pub(crate) fn failed(&mut self, now: Instant, error: &AtlasError) -> Result<()> {
        self.budget.failed(now, error)
    }

    /// The device was made again: one warning line, and the next loss starts afresh.
    pub(crate) fn recovered(&mut self) {
        self.budget.recovered();
        self.uploads = None;
        self.recoveries += 1;
        if let Some(reason) = self.lost.take() {
            let error = err!(DEVICE_LOST, reason = reason);
            self.reload.warn(format!(
                "atlas run: warning: {error}; the device was made again and the run goes on"
            ));
        }
    }
}
