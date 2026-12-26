//! What the window of a project run takes from outside its loop: the mouse pointer its scripts
//! hold ([`Seat`]), and the settings of the person who plays ([`WindowSettings`], runtime
//! robustness RR-2): the mode, the monitor and the size of the window, vertical sync and the
//! frame cap, when it opens and as they change.

use std::sync::Arc;

#[cfg(feature = "project")]
use atlas_platform::WindowConfig;
use atlas_platform::{PlatformEvent, VsyncMode, Window};
use atlas_rhi::PresentMode;

use crate::pointer::{PointerGate, PointerShare};

/// The mouse pointer of a window run: the share its scripts ask through, the gate that decides,
/// the window once it exists, and whether the window holds it.
struct Seat {
    share: Arc<PointerShare>,
    gate: PointerGate,
    window: Option<Window>,
    /// What the gate decided last, and whether the window holds it.
    holding: bool,
    caught: bool,
}

impl Seat {
    /// Holds or lets go of the pointer as the gate decides for this frame (`end`: the run ends).
    fn frame(&mut self, events: &[PlatformEvent], paused: bool, end: bool) {
        let hold = if end {
            self.gate.end(&self.share);
            false
        } else {
            self.gate.frame(events, paused, &self.share)
        };
        if hold != self.holding {
            self.caught = self.window.as_ref().is_some_and(|w| w.hold_pointer(hold));
            self.holding = hold;
        }
        // A system that cannot hold it leaves it free: the scripts are told so.
        self.share.give(self.share.grants(), self.caught);
    }
}

/// What the window of a run takes from outside its loop; nothing for a run of no project.
#[derive(Default)]
pub(crate) struct Outside {
    seat: Option<Seat>,
    #[cfg(feature = "project")]
    settings: Option<WindowSettings>,
}

impl Outside {
    /// The settings of the person of a project run, with `window` as it opens with them.
    #[cfg(feature = "project")]
    pub(crate) fn of(
        settings: crate::PlayerSettings,
        window: WindowConfig,
    ) -> (WindowConfig, Self) {
        let window = Asked::of(&settings).window(window);
        let outside = Self {
            seat: None,
            settings: Some(WindowSettings::new(settings)),
        };
        (window, outside)
    }

    /// Holds the pointer the scripts sharing `pointer` ask for, in a window that is `shown`.
    pub(crate) fn hold(&mut self, pointer: Option<Arc<PointerShare>>, shown: bool) {
        self.seat = pointer.map(|share| Seat {
            share,
            gate: PointerGate::new(true, shown),
            window: None,
            holding: false,
            caught: false,
        });
    }

    /// The window exists; the line of a mode it cannot have now.
    pub(crate) fn ready(&mut self, window: &Window) -> Option<String> {
        if let Some(seat) = self.seat.as_mut() {
            seat.window = Some(window.clone());
        }
        #[cfg(feature = "project")]
        if let Some(settings) = self.settings.as_mut() {
            return settings.ready(window.clone());
        }
        None
    }

    /// After a frame with its events, whether it was paused and whether it `end`s the run: how to
    /// present from now on when that changed; the lines to say go to `say`.
    pub(crate) fn frame(
        &mut self,
        (events, paused, end): (&[PlatformEvent], bool, bool),
        say: &mut dyn FnMut(String),
    ) -> Option<PresentMode> {
        if let Some(seat) = self.seat.as_mut() {
            seat.frame(events, paused, end);
        }
        #[cfg(feature = "project")]
        if let Some(settings) = self.settings.as_mut() {
            return settings.frame(say);
        }
        // Only the settings of a project say something.
        let _ = say;
        None
    }
}

/// How the graphics layer presents for the platform's name of it.
pub(crate) fn present_mode(vsync: VsyncMode) -> PresentMode {
    match vsync {
        VsyncMode::Off => PresentMode::Immediate,
        VsyncMode::On => PresentMode::Vsync,
        VsyncMode::Adaptive => PresentMode::Adaptive,
        VsyncMode::Mailbox => PresentMode::Mailbox,
    }
}

#[cfg(feature = "project")]
use person::{Asked, WindowSettings};

#[cfg(feature = "project")]
mod person {
    use atlas_platform::{Applied, MonitorChoice, VsyncMode, Window, WindowConfig, WindowMode};
    use atlas_rhi::PresentMode;

    use super::present_mode;
    use crate::player_settings::PlayerSettings;

    /// What the settings ask of the window.
    #[derive(Clone, Debug, PartialEq)]
    pub(crate) struct Asked {
        mode: String,
        monitor: String,
        /// Logical pixels.
        size: (u32, u32),
        vsync: VsyncMode,
        fps_cap: f64,
    }

    impl Asked {
        /// What `settings` say now.
        pub(crate) fn of(settings: &PlayerSettings) -> Self {
            // The settings hold them in small ranges above 0.
            let pixels = |key: &str| settings.number(key) as u32;
            Self {
                mode: settings.text("display.mode"),
                monitor: settings.text("display.monitor"),
                size: (pixels("display.width"), pixels("display.height")),
                vsync: VsyncMode::named(&settings.text("display.vsync")),
                fps_cap: settings.number("display.fps_cap"),
            }
        }

        fn mode(&self) -> WindowMode {
            WindowMode::named(&self.mode, MonitorChoice::named(&self.monitor))
        }

        /// The cap as a window takes it.
        fn cap(&self) -> Option<f64> {
            (self.fps_cap > 0.0).then_some(self.fps_cap)
        }

        /// `window` as it opens with these settings; its mode is set when it exists.
        pub(crate) fn window(&self, window: WindowConfig) -> WindowConfig {
            WindowConfig {
                size: self.size,
                vsync: self.vsync,
                target_fps: self.cap(),
                ..window
            }
        }
    }

    /// The window the settings change; a test has a stand-in.
    pub(crate) trait Screen {
        fn mode(&self, mode: WindowMode) -> Applied;
        fn size(&self, size: (u32, u32));
        fn cap(&self, fps: Option<f64>);
    }

    impl Screen for Window {
        fn mode(&self, mode: WindowMode) -> Applied {
            self.set_mode(mode)
        }

        fn size(&self, (width, height): (u32, u32)) {
            self.request_logical_size(width, height);
        }

        fn cap(&self, fps: Option<f64>) {
            self.set_target_fps(fps);
        }
    }

    /// The settings of the person, done to the window `W` of the run.
    pub(crate) struct WindowSettings<W = Window> {
        settings: PlayerSettings,
        window: Option<W>,
        /// The changes seen, and what the window was asked for last.
        seen: u64,
        asked: Asked,
        /// The size the window was given last.
        size: (u32, u32),
    }

    impl<W: Screen> WindowSettings<W> {
        /// The settings of a window that opens with what they say now ([`Asked::window`]).
        pub(crate) fn new(settings: PlayerSettings) -> Self {
            let (seen, asked) = (settings.changes(), Asked::of(&settings));
            Self {
                settings,
                window: None,
                seen,
                size: asked.size,
                asked,
            }
        }

        /// The window exists: puts it in its mode; the line of one it cannot have now.
        pub(crate) fn ready(&mut self, window: W) -> Option<String> {
            let line = place(&window, &self.asked);
            self.window = Some(window);
            line
        }

        /// After a frame: does what changed to the window, and writes the settings when it is
        /// time. How to present from now on when that changed; the lines to say go to `say`.
        pub(crate) fn frame(&mut self, say: &mut dyn FnMut(String)) -> Option<PresentMode> {
            if let Some(line) = self.settings.save_due() {
                say(line);
            }
            let changes = self.settings.changes();
            if changes == self.seen {
                return None;
            }
            self.seen = changes;
            let asked = Asked::of(&self.settings);
            let was = std::mem::replace(&mut self.asked, asked);
            let now = &self.asked;
            if let Some(window) = &self.window {
                if (&now.mode, &now.monitor) != (&was.mode, &was.monitor) {
                    if let Some(line) = place(window, now) {
                        say(line);
                    }
                }
                // The size of a window that covers its monitor waits until it does not.
                if now.size != self.size && now.mode() == WindowMode::Windowed {
                    self.size = now.size;
                    window.size(now.size);
                }
                if now.cap() != was.cap() {
                    window.cap(now.cap());
                }
            }
            (now.vsync != was.vsync).then(|| present_mode(now.vsync))
        }
    }

    /// Puts `window` in the mode `asked`; the line of one it cannot have now, which stays the
    /// person's choice.
    fn place(window: &impl Screen, asked: &Asked) -> Option<String> {
        let applied = window.mode(asked.mode());
        let reason = applied.fallback.as_ref()?.reason()?;
        let mode = match applied.mode {
            WindowMode::Windowed => "windowed",
            WindowMode::Maximized => "maximized",
            WindowMode::Borderless(_) => "borderless",
            WindowMode::Exclusive(..) => "exclusive",
        };
        Some(format!(
            "atlas run: warning: the window is {mode} now, not `{}` on the monitor `{}` ({reason:?}); the setting is kept",
            asked.mode, asked.monitor
        ))
    }
}

#[cfg(test)]
#[cfg(feature = "project")]
#[path = "window_settings_tests.rs"]
mod tests;
