//! The source of a project run shown on the desktop (features `window` and `project`), split
//! from `window.rs`: [`WindowSource`], the run wrapped by the game interface's source side in a
//! build that has it, and [`desktop_source`], which the window and the Studio's view both take
//! their source from. While the entry scene of a run that loads in the background still loads
//! (BL-2), a frame draws the run as it is and runs no tick
//! ([`loading_frame`](crate::view_run::loading_frame)).

use atlas_core::Result;
use atlas_platform::InputState;

use crate::view_run::loading_frame;
use crate::window_recovery::Reload;
use crate::{Pipelined, View, ViewSource};

/// The source of a project run in a window: the run, wrapped by the game interface's source
/// side in a build that has one (the scene the run goes to may have an interface).
pub(crate) enum WindowSource {
    #[cfg_attr(
        all(feature = "game-ui", not(test)),
        expect(dead_code, reason = "a build without the interface has it")
    )]
    Plain(crate::ProjectSource),
    #[cfg(feature = "game-ui")]
    Ui(crate::game_ui_window::UiSource),
}

impl WindowSource {
    /// Hands the run's uploads to a presenter that lost its device and takes its warning lines
    /// (L-rhi-08).
    pub(crate) fn serve(&mut self, reload: &Reload) {
        reload.serve_run(self.project().run_mut());
    }

    /// The project source, under the game interface's side when there is one.
    fn project(&mut self) -> &mut crate::ProjectSource {
        match self {
            Self::Plain(source) => source,
            #[cfg(feature = "game-ui")]
            Self::Ui(source) => source.source_mut(),
        }
    }
}

impl ViewSource for WindowSource {
    fn next_view(&mut self, dt: std::time::Duration, input: &InputState) -> Result<Option<View>> {
        if let Some(view) = loading_frame(self.project(), 0, input) {
            return view;
        }
        match self {
            Self::Plain(source) => source.next_view(dt, input),
            #[cfg(feature = "game-ui")]
            Self::Ui(source) => source.next_view(dt, input),
        }
    }

    fn paused_view(
        &mut self,
        dt: std::time::Duration,
        steps: u32,
        input: &InputState,
    ) -> Result<Option<View>> {
        if let Some(view) = loading_frame(self.project(), steps, input) {
            return view;
        }
        match self {
            Self::Plain(source) => source.paused_view(dt, steps, input),
            #[cfg(feature = "game-ui")]
            Self::Ui(source) => source.paused_view(dt, steps, input),
        }
    }

    fn quit_at(&self) -> Option<u64> {
        match self {
            Self::Plain(source) => source.quit_at(),
            #[cfg(feature = "game-ui")]
            Self::Ui(source) => source.quit_at(),
        }
    }

    fn between_frames(&self) {
        match self {
            Self::Plain(source) => source.between_frames(),
            #[cfg(feature = "game-ui")]
            Self::Ui(source) => source.between_frames(),
        }
    }
}

/// The simulation of `source` on a thread of its own, at `rate_hz` ticks a second, handing its
/// scene through `reload` to a presenter that lost its device.
///
/// # Errors
/// As [`Pipelined::spawn`].
pub(crate) fn beside(
    source: WindowSource,
    rate_hz: u32,
    reload: Reload,
) -> Result<Pipelined<WindowSource>> {
    let step = std::time::Duration::from_secs(1) / rate_hz.max(1);
    Pipelined::spawn(source, step, move |source| source.serve(&reload))
}

/// The source of a run shown on the desktop, in a window or in the Studio's view: with the
/// feature `debug-overlay` the overlay copies its console to the system clipboard (into memory
/// only on a machine without a desktop clipboard). Both paths take their source from here.
///
/// # Errors
/// As [`ProjectSource::new`](crate::ProjectSource::new).
pub(crate) fn desktop_source(run: crate::ProjectRun) -> Result<crate::ProjectSource> {
    #[cfg_attr(
        not(feature = "debug-overlay"),
        expect(unused_mut, reason = "the overlay gets the system clipboard")
    )]
    let mut source = crate::ProjectSource::new(run)?;
    #[cfg(feature = "debug-overlay")]
    if let Ok(clipboard) = atlas_platform::SystemClipboard::open() {
        source.set_clipboard(Box::new(clipboard));
    }
    Ok(source)
}
