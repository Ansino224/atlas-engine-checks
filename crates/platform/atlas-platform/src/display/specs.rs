//! The `display.*` settings (section 6 of the display design), declared as `atlas-config` specs.
//! Nothing registers them yet: the options menu and the Studio will, when a backend applies them.
//!
//! Layers: every key is a project and per-person setting. The project file (`Layer::Project`) holds the
//! default the game ships with; the person's own choice goes in the user layer (`Layer::User`) and
//! wins. They are `Scope::Presentation` and `Apply::Live`: `atlas build` and exports never read
//! them, and no machine-wide value changes what a project builds.

use atlas_config::{Apply, Scope, Spec};

/// Declarations of the `display.*` settings. Values that are "optional" use 0 for "none", like
/// `boot.max_ticks`; the window size is two keys because a parameter holds one scalar.
#[must_use]
pub fn display_specs() -> Vec<Spec> {
    let presentation = |spec: Spec| spec.scope(Scope::Presentation).apply(Apply::Live);
    vec![
        presentation(
            Spec::new("display.mode", "windowed")
                .choices(&["windowed", "maximized", "borderless", "exclusive"])
                .doc("How the window occupies the screen"),
        ),
        presentation(Spec::new("display.monitor", "current").doc(
            "Monitor for fullscreen: current, primary or the name of a monitor (DISPLAY2); primary while that monitor is gone",
        )),
        presentation(
            Spec::new("display.width", 1280_i64)
                .range(1.0, 16384.0)
                .unit("px")
                .doc("Window width, or the width of the exclusive mode"),
        ),
        presentation(
            Spec::new("display.height", 720_i64)
                .range(1.0, 16384.0)
                .unit("px")
                .doc("Window height, or the height of the exclusive mode"),
        ),
        presentation(
            Spec::new("display.refresh", "best")
                .doc("Exclusive mode only: best, desktop or a rate in Hz"),
        ),
        presentation(
            Spec::new("display.vsync", "on")
                .choices(&["off", "on", "mailbox", "adaptive"])
                .doc("Vertical sync, resolved against what the surface supports"),
        ),
        presentation(
            Spec::new("display.fps_cap", 0_i64)
                .range(0.0, 10000.0)
                .unit("fps")
                .doc("Frame rate cap; 0 means none"),
        ),
        presentation(
            Spec::new("display.background_fps_cap", 0_i64)
                .range(0.0, 10000.0)
                .unit("fps")
                .doc("Frame rate cap while the window has no focus; 0 means none"),
        ),
        presentation(
            Spec::new("display.render_scale", 1.0_f64)
                .range(0.25, 2.0)
                .doc("3D resolution against the window; the interface stays sharp"),
        ),
        presentation(
            Spec::new("display.hdr", "off")
                .choices(&["off", "auto"])
                .doc("High dynamic range output; needs a monitor that supports it"),
        ),
        presentation(
            Spec::new("display.pause_on_focus_loss", false)
                .doc("Pause the simulation without focus, only if the game asks"),
        ),
    ]
}
