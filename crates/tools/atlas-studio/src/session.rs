//! A host and an app together (the Studio shell, or the demo panel the profile command
//! measures): what the window, the screenshot and the tests run.

use std::time::Duration;

use atlas_platform::PlatformEvent;
use atlas_text::{FontSystem, TextStyle};
use atlas_ui::input::harness::ScriptError;
use atlas_ui::paint::png::encode_rgba;
use atlas_ui::UiNode;
use atlas_ui_host::script::frames;
use atlas_ui_host::{FrameReport, HostConfig, UiApp, UiHost};
use atlas_ui_style::Theme;
use atlas_ui_text::TextBridge;

use crate::demo::{node_at, DemoApp};
use crate::fonts::{bundled_fonts, MONO_FAMILY, UI_FAMILY};
use crate::strings::Lang;

/// Pixel size of every text of the Studio.
pub const TEXT_SIZE_PX: f32 = 14.0; // fixed: the body size of the Studio theme; each node's style gives its own

/// Families of the Studio text: the bundled interface face ([`crate::fonts`]).
pub const FAMILIES: &[&str] = &[UI_FAMILY]; // fixed: the bundled face; the binary adds the machine's faces for other scripts

/// A text system over `fonts` that uses `families` at the Studio size, and the bundled
/// monospace face for monospace nodes.
#[must_use]
pub fn text_bridge(fonts: FontSystem, families: &[&str]) -> TextBridge {
    let bridge = TextBridge::new(fonts, TextStyle::new(families, TEXT_SIZE_PX));
    bridge.set_mono_families(&[MONO_FAMILY]);
    bridge
}

/// The Studio's text system with its bundled faces only: the same letters on every machine.
///
/// # Errors
/// A bundled face does not load (a damaged build).
pub fn studio_text() -> atlas_core::Result<TextBridge> {
    Ok(text_bridge(bundled_fonts()?, FAMILIES))
}

/// The theme a session starts with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeChoice {
    /// The dark theme (the Studio palette of the approved canvas).
    Dark,
    /// The light theme.
    Light,
}

impl ThemeChoice {
    /// The other theme.
    #[must_use]
    pub fn other(self) -> Self {
        match self {
            Self::Dark => Self::Light,
            Self::Light => Self::Dark,
        }
    }

    /// The `atlas-ui-style` theme.
    #[must_use]
    pub fn theme(self) -> Theme {
        match self {
            Self::Dark => Theme::studio(),
            Self::Light => Theme::light().with_type_bump(Theme::studio().type_bump()),
        }
    }
}

/// What a session starts with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SessionOptions {
    /// Drawable size in physical pixels.
    pub size: (u32, u32),
    /// Physical pixels per logical pixel.
    pub scale: f64,
    /// Language.
    pub lang: Lang,
    /// Theme.
    pub theme: ThemeChoice,
}

/// The time of a scripted frame (60 Hz).
const FRAME: Duration = Duration::from_millis(16); // fixed: the step of a scripted frame

/// Sees a frame's window events before the host: returns the events the interface gets, or
/// `None` to give it all of them (the Studio's Game panel takes the input while the game has it).
pub type Intercept<A> =
    fn(&mut A, &atlas_ui::UiTree, &[PlatformEvent]) -> Option<Vec<PlatformEvent>>;

/// A host with an app (the demo panel unless named).
pub struct Session<A: UiApp = DemoApp> {
    host: UiHost,
    app: A,
    scale: f64,
    intercept: Option<Intercept<A>>,
}

impl Session<DemoApp> {
    /// A session of the demo panel over this text system.
    #[must_use]
    pub fn new(text: TextBridge, options: &SessionOptions) -> Self {
        Self::with_app(text, options, DemoApp::new(options.lang, options.theme))
    }
}

impl Session<crate::shell::Studio> {
    /// A session of the Studio shell over this text system.
    #[must_use]
    pub fn studio(text: TextBridge, options: &SessionOptions) -> Self {
        let app = crate::shell::Studio::new(text.clone(), options.lang, options.theme);
        let mut session = Self::with_app(text, options, app);
        session.intercept = Some(crate::shell::Studio::window_events);
        session
    }

    /// Gives the host the thumbnails of the start screen when they changed (call before a
    /// frame).
    pub fn sync_images(&mut self) {
        if let Some(images) = self.app.take_images() {
            self.host.set_images(Box::new(images));
        }
    }
}

impl<A: UiApp> Session<A> {
    /// A session of `app` over this text system.
    #[must_use]
    pub fn with_app(text: TextBridge, options: &SessionOptions, app: A) -> Self {
        let host = UiHost::new(
            text,
            &HostConfig {
                size: options.size,
                scale: options.scale,
                theme: options.theme.theme(),
                pad_text: true,
            },
        );
        Self {
            host,
            app,
            scale: options.scale,
            intercept: None,
        }
    }

    /// The host.
    #[must_use]
    pub fn host(&self) -> &UiHost {
        &self.host
    }

    /// Drops what the caches of text keep only to be fast (a leak check looks at the rest).
    #[cfg(test)]
    pub(crate) fn trim(&mut self) {
        self.host.trim();
    }

    /// Measures where the paint and text time of each frame goes (see the frame report).
    pub fn set_profiling(&mut self, on: bool) {
        self.host.set_profiling(on);
    }

    /// The app.
    #[must_use]
    pub fn app(&self) -> &A {
        &self.app
    }

    /// The app, to change it between frames.
    pub fn app_mut(&mut self) -> &mut A {
        &mut self.app
    }

    /// Runs one frame with these events.
    pub fn frame(&mut self, events: &[PlatformEvent], dt: Duration) -> FrameReport {
        if let Some(intercept) = self.intercept {
            if let Some(kept) = intercept(&mut self.app, self.host.tree(), events) {
                return self.host.frame(&mut self.app, &kept, dt);
            }
        }
        self.host.frame(&mut self.app, events, dt)
    }

    /// Runs two empty frames: the first builds the tree, the second lays out what the first
    /// declared (a virtual list reads its viewport from the previous layout).
    pub fn settle(&mut self) {
        self.frame(&[], FRAME);
        self.frame(&[], FRAME);
    }

    /// Runs an interaction script, one frame per statement.
    ///
    /// # Errors
    /// A statement that is not part of the script format.
    pub fn run_script(&mut self, script: &str) -> Result<(), ScriptError> {
        for f in frames(script, self.scale)? {
            self.frame(&f.events, FRAME + Duration::from_millis(f.wait_ms));
        }
        Ok(())
    }

    /// The node at a path of local key names from the root.
    #[must_use]
    pub fn node(&self, path: &[&str]) -> Option<UiNode> {
        node_at(self.host.tree(), path)
    }

    /// The interface alone as a PNG, with no picture under it: a see-through box (the viewport,
    /// where the 3D layer goes) shows the panel colour under what is drawn over it.
    #[must_use]
    pub fn png(&self) -> Vec<u8> {
        let s = self.host.surface();
        let back = self
            .host
            .tree()
            .style_context()
            .theme()
            .color(atlas_ui_style::ColorRole::BgPanel);
        let mut data = s.data.clone();
        for px in data.chunks_exact_mut(4) {
            let left = 255 - u32::from(px[3]);
            if left == 0 {
                continue;
            }
            // Premultiplied over: the interface, then what it leaves of the panel colour.
            for (c, b) in px.iter_mut().zip([back.r, back.g, back.b]) {
                let sum = u32::from(*c) + (left * u32::from(b) + 127) / 255;
                *c = u8::try_from(sum.min(255)).unwrap_or(u8::MAX);
            }
            px[3] = 255;
        }
        encode_rgba(s.width, s.height, &data)
    }
}
