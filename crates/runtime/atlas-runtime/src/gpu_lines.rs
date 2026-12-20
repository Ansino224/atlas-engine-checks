//! The GPU errors of a run as lines of its log (GI-15): each one once, and again with its count at
//! 10, 100, 1000 and so on, while the run goes. The presenter of a window and the frames of the
//! Studio's view hand them to the run's source with their other lines ([`Reload::say`]), so they
//! reach the run's output, its log file and the overlay as every diagnostic does; a picture of a
//! headless run that fails says them itself. What the last frame left is said as the run ends
//! ([`RunLog`]).

#[cfg(all(feature = "project", feature = "window"))]
use std::sync::Arc;

use atlas_rhi::GpuError;

/// The line of `error`: `atlas run: error: ATL-RHI-0005: <message> (10 times)`.
pub(crate) fn gpu_line(error: &GpuError) -> String {
    format!("atlas run: error: {}", error.error())
}

/// Where the lines of a run go once its source is gone.
#[cfg(all(feature = "project", feature = "window"))]
pub(crate) struct RunLog {
    tail: Option<Arc<atlas_core::LogTail>>,
    pause: Arc<crate::ErrorPause>,
}

#[cfg(all(feature = "project", feature = "window"))]
impl RunLog {
    pub(crate) fn of(run: &crate::ProjectRun) -> Self {
        Self {
            tail: run.tail.clone(),
            pause: Arc::clone(run.errors()),
        }
    }

    /// The run ended: the lines its presenter handed after the source's last frame and the GPU
    /// errors not said yet go where the run's lines went.
    pub(crate) fn end(
        &self,
        reload: &crate::window_recovery::Reload,
        errors: &atlas_rhi::GpuErrors,
    ) {
        let mut lines = reload.take_lines();
        lines.extend(errors.unsaid().iter().map(gpu_line));
        for line in self.pause.offer(lines) {
            if let Some(tail) = &self.tail {
                tail.push(atlas_core::LogLine::run_line(crate::report::now_s(), &line));
            }
        }
    }
}
