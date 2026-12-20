//! The application loop: a variable-rate frame on top of a fixed-rate simulation.

use std::sync::Arc;

use atlas_core::{App, AtlasError, Result};

use crate::pipe::View;
use crate::{Snapshot, SnapshotPipe};

/// Drives an [`App`] with real time and gives back what to draw. The application's modules
/// (including a [`SimModule`](crate::SimModule) that publishes into the same pipe) run once per
/// fixed tick; each frame then draws the two latest snapshots blended by the part of the next
/// tick that has already passed. The picture is therefore up to one tick behind the simulation,
/// which is what makes motion smooth at any frame rate.
pub struct AppLoop {
    app: App,
    pipe: Arc<SnapshotPipe>,
}

impl AppLoop {
    /// A loop over `app`; `pipe` is the one its simulation module publishes into.
    #[must_use]
    pub fn new(app: App, pipe: Arc<SnapshotPipe>) -> Self {
        Self { app, pipe }
    }

    /// The application.
    #[must_use]
    pub fn app(&self) -> &App {
        &self.app
    }

    /// Runs the fixed ticks that `real_dt` seconds make due (at most 8: a long stall does not
    /// make the simulation spiral) and returns the picture for this frame.
    ///
    /// # Errors
    /// The error of a module that failed in a tick, `ATL-CORE-0011` if the application uses a
    /// simulated clock, or `Internal` if no module has published a snapshot.
    pub fn frame(&mut self, real_dt: f64) -> Result<View> {
        let ticks = self.app.run_frame(real_dt)?;
        let alpha = self.app.context().time.alpha().clamp(0.0, 1.0);
        let (earlier, later) = self.pipe.latest().ok_or_else(|| {
            AtlasError::Internal(
                "no snapshot was published: add a SimModule that publishes into the pipe".into(),
            )
        })?;
        Ok(View {
            ticks,
            alpha,
            snapshot: Snapshot::interpolate(&earlier, &later, alpha),
        })
    }
}
