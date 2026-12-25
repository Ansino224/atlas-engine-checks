//! The monitors of the machine, and a window that covers one (DSP-1).
//!
//! On Windows both are the engine's own calls (`atlas-platform-glue`): the windowing library ends
//! the program when a monitor goes while its name or its size is read. Elsewhere it is the library
//! that answers.

use super::Window;
use crate::{Monitor, MonitorId};

impl Window {
    /// The monitors of the machine now. One that is unplugged while the list is read is left out.
    #[must_use]
    pub fn monitors(&self) -> Vec<Monitor> {
        #[cfg(windows)]
        return read();
        #[cfg(not(windows))]
        library::read(&self.native)
    }

    /// The monitor the window is on, when there is one.
    pub(super) fn monitor(&self) -> Option<MonitorId> {
        #[cfg(windows)]
        return atlas_platform_glue::monitor_of(self.handle())
            .ok()
            .map(|device| MonitorId::named(&device));
        #[cfg(not(windows))]
        self.native.current_monitor().map(|m| library::identity(&m))
    }

    /// Covers `monitor` with the window, without a border. Gives whether it did: a monitor that
    /// went leaves the window over the one it is on.
    pub(super) fn cover(&self, monitor: &Monitor) -> bool {
        #[cfg(windows)]
        {
            use atlas_platform_glue::Area;
            use winit::window::Fullscreen;

            // The library takes the border away and keeps the place to go back to. It reads only
            // the monitor the window is on, and follows a window that is moved to another one.
            if self.native.fullscreen().is_none() {
                self.native
                    .set_fullscreen(Some(Fullscreen::Borderless(None)));
            }
            let area = Area {
                position: monitor.position,
                size: monitor.size,
            };
            atlas_platform_glue::cover(self.handle(), area).is_ok()
        }
        #[cfg(not(windows))]
        library::cover(&self.native, monitor.id)
    }

    /// The window as Windows names it; 0, which names none, outside the thread of its loop.
    #[cfg(windows)]
    fn handle(&self) -> isize {
        use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
        match self.native.window_handle().map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Win32(win32)) => win32.hwnd.get(),
            _ => 0,
        }
    }
}

/// The monitors Windows tells now.
#[cfg(windows)]
fn read() -> Vec<Monitor> {
    told::describe(&atlas_platform_glue::monitors())
}

/// What the display API knows of the monitors as Windows tells them.
#[cfg(windows)]
mod told {
    use atlas_math::fnv1a64;
    use atlas_platform_glue::MonitorFacts;

    use crate::{HdrSupport, Monitor, MonitorId, MonitorKey, PixelRect};

    /// The dots per inch of a scale of 1.
    const USUAL_DPI: f64 = 96.0; // fixed: a constant of the Windows API

    /// `DISPLAY1` for `\\.\DISPLAY1`.
    fn device(facts: &MonitorFacts) -> &str {
        let device = facts.device.as_str();
        device.strip_prefix(r"\\.\").unwrap_or(device)
    }

    /// The name on the box, or the device when the panel tells none.
    fn name(facts: &MonitorFacts) -> &str {
        let panel = facts.panel.as_ref().map(|p| p.name.as_str());
        panel.filter(|n| !n.is_empty()).unwrap_or(device(facts))
    }

    /// The text a setting remembers it by: its model and the socket it is on, or the device when
    /// it tells no model.
    fn setting(facts: &MonitorFacts) -> String {
        let panel = facts.panel.as_ref();
        let Some((panel, model)) = panel.and_then(|p| Some((p, p.model?))) else {
            return device(facts).to_owned();
        };
        let socket = if panel.path.is_empty() {
            &facts.device
        } else {
            &panel.path
        };
        let path = fnv1a64(socket.to_ascii_uppercase().as_bytes());
        MonitorKey { model, path }.to_string()
    }

    /// The monitors of `all`; those of one name get their device behind it.
    pub(super) fn describe(all: &[MonitorFacts]) -> Vec<Monitor> {
        let label = |facts: &MonitorFacts| {
            let name = name(facts);
            let alike = all.iter().filter(|m| self::name(m) == name).count();
            if alike > 1 {
                format!("{name} ({})", device(facts))
            } else {
                name.to_owned()
            }
        };
        let one = |facts: &MonitorFacts| Monitor {
            id: MonitorId::named(&facts.device),
            name: label(facts),
            setting: setting(facts),
            is_primary: facts.primary,
            position: facts.area.position,
            size: facts.area.size,
            work_area: PixelRect {
                position: facts.work.position,
                size: facts.work.size,
            },
            scale_factor: f64::from(facts.dpi) / USUAL_DPI,
            refresh_millihertz: facts.refresh_millihertz,
            // They belong to exclusive fullscreen.
            video_modes: Vec::new(),
            hdr: HdrSupport::None,
        };
        all.iter().map(one).collect()
    }
}

/// The monitors as the windowing library tells them, on the other systems.
#[cfg(not(windows))]
mod library {
    use winit::monitor::MonitorHandle;
    use winit::window::{Fullscreen, Window};

    use crate::{HdrSupport, Monitor, MonitorId, PixelRect};

    /// The identity of `handle`: its name ([`MonitorId::named`]).
    pub(super) fn identity(handle: &MonitorHandle) -> MonitorId {
        MonitorId::named(&handle.name().unwrap_or_default())
    }

    pub(super) fn read(window: &Window) -> Vec<Monitor> {
        let primary = window.primary_monitor();
        let all = window.available_monitors();
        all.map(|m| describe(&m, primary.as_ref())).collect()
    }

    /// The library tells no work area, and the video modes belong to exclusive fullscreen.
    fn describe(handle: &MonitorHandle, primary: Option<&MonitorHandle>) -> Monitor {
        let (position, size) = (handle.position(), handle.size());
        let (position, size) = ((position.x, position.y), (size.width, size.height));
        Monitor {
            id: identity(handle),
            name: handle.name().unwrap_or_default(),
            setting: handle.name().unwrap_or_default(),
            is_primary: primary == Some(handle),
            position,
            size,
            work_area: PixelRect { position, size },
            scale_factor: handle.scale_factor(),
            refresh_millihertz: handle.refresh_rate_millihertz(),
            video_modes: Vec::new(),
            hdr: HdrSupport::None,
        }
    }

    /// Covers the monitor `id`; `false` when it went.
    pub(super) fn cover(window: &Window, id: MonitorId) -> bool {
        let mut all = window.available_monitors();
        let on = all.find(|m| identity(m) == id);
        let found = on.is_some();
        let full = Some(Fullscreen::Borderless(on));
        if window.fullscreen() != full {
            window.set_fullscreen(full);
        }
        found
    }
}

#[cfg(test)]
#[cfg(windows)]
#[path = "monitors_tests.rs"]
mod tests;
