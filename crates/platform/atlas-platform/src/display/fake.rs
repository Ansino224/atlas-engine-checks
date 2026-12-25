//! A display with no screen, for tests and scripted runs: a monitor list that can change, and
//! flags for what the pretend platform supports.

use super::state::DisplayState;
use super::types::{
    Applied, DisplaySupport, HdrSupport, ModeKind, Monitor, MonitorId, MonitorKey, PixelRect,
    VideoMode, WindowMode,
};

/// A monitor of `size`, each `id` a model of its own, with the usual modes: the desktop mode at 60
/// and 144 Hz, and 1280x720.
#[must_use]
pub fn fake_monitor(id: u64, size: (u32, u32), is_primary: bool, scale_factor: f64) -> Monitor {
    let mode = |size, refresh_millihertz| VideoMode {
        size,
        refresh_millihertz,
        bit_depth: 32, // fixed: 8 bits per channel with alpha
    };
    Monitor {
        id: MonitorId(id),
        name: format!("Fake {id}"),
        setting: MonitorKey {
            model: id as u32,
            path: id,
        }
        .to_string(),
        is_primary,
        position: (0, 0),
        size,
        work_area: PixelRect {
            position: (0, 0),
            size,
        },
        scale_factor,
        refresh_millihertz: Some(60_000), // fixed: 60 Hz desktop
        video_modes: vec![
            mode((1280, 720), 60_000), // fixed: a mode every fake monitor offers
            mode(size, 60_000),        // fixed: the desktop mode
            mode(size, 144_000),       // fixed: a fast mode
        ],
        hdr: HdrSupport::Sdr,
    }
}

/// A pretend platform.
#[derive(Clone, Debug)]
pub struct FakeDisplay {
    state: DisplayState,
    support: DisplaySupport,
}

impl FakeDisplay {
    /// A display with these monitors and full support.
    #[must_use]
    pub fn new(monitors: Vec<Monitor>) -> Self {
        Self {
            state: DisplayState::new(monitors),
            support: DisplaySupport::all(),
        }
    }

    /// The named layouts used by tests and apps: one monitor, two, a portrait one, a high-DPI
    /// one and none.
    #[must_use]
    pub fn layouts() -> Vec<(&'static str, Vec<Monitor>)> {
        let mut right = fake_monitor(2, (2560, 1440), false, 1.0);
        right.position = (1920, 0);
        let mut portrait = fake_monitor(1, (1080, 1920), true, 1.0);
        portrait.refresh_millihertz = None;
        vec![
            ("one", vec![fake_monitor(1, (1920, 1080), true, 1.0)]),
            ("two", vec![fake_monitor(1, (1920, 1080), true, 1.0), right]),
            ("portrait", vec![portrait]),
            ("high-dpi", vec![fake_monitor(1, (3840, 2160), true, 2.0)]),
            ("none", Vec::new()),
        ]
    }

    /// Like Wayland: no exclusive fullscreen.
    #[must_use]
    pub fn without_exclusive(mut self) -> Self {
        self.support.exclusive = false;
        self
    }

    /// The platform has these kinds but refuses them when asked.
    #[must_use]
    pub fn refusing(mut self, kind: ModeKind) -> Self {
        self.support.refused.push(kind);
        self
    }

    /// Replaces what the platform supports.
    #[must_use]
    pub fn with_support(mut self, support: DisplaySupport) -> Self {
        self.support = support;
        self
    }

    /// Asks for a mode.
    pub fn request(&mut self, mode: WindowMode) -> Applied {
        self.state.request(mode, &self.support)
    }

    /// Plugs, unplugs or changes monitors; returns the change forced on the window.
    pub fn plug(&mut self, monitors: Vec<Monitor>) -> Option<Applied> {
        self.state.monitors_changed(monitors)
    }

    /// The state machine.
    #[must_use]
    pub fn state(&self) -> &DisplayState {
        &self.state
    }
}
