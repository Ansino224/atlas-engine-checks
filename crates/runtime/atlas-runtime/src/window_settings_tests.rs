//! The settings of the person on a window that is a stand-in: what it opens with, what a change
//! does to it, and a mode it cannot have now. No window is opened.

use std::cell::RefCell;
use std::rc::Rc;

use atlas_platform::{
    fake_monitor, resolve, Applied, DisplaySupport, Monitor, MonitorId, VsyncMode, WindowConfig,
    WindowMode,
};
use atlas_rhi::PresentMode;

use super::person::{Asked, Screen, WindowSettings};
use super::present_mode;
use crate::PlayerSettings;

/// What a window was asked for, on two monitors.
#[derive(Clone, Default)]
struct Fake(Rc<RefCell<Vec<String>>>);

fn monitors() -> Vec<Monitor> {
    ["DISPLAY1", "DISPLAY2"]
        .iter()
        .map(|name| Monitor {
            id: MonitorId::named(name),
            ..fake_monitor(0, (1920, 1080), *name == "DISPLAY1", 1.0)
        })
        .collect()
}

impl Screen for Fake {
    fn mode(&self, mode: WindowMode) -> Applied {
        self.0.borrow_mut().push(format!("mode {mode:?}"));
        let support = DisplaySupport {
            exclusive: false,
            ..DisplaySupport::all()
        };
        resolve(
            mode,
            &monitors(),
            Some(MonitorId::named("DISPLAY1")),
            &support,
        )
    }

    fn size(&self, (width, height): (u32, u32)) {
        self.0.borrow_mut().push(format!("size {width}x{height}"));
    }

    fn cap(&self, fps: Option<f64>) {
        self.0.borrow_mut().push(format!("cap {fps:?}"));
    }
}

impl Fake {
    fn take(&self) -> Vec<String> {
        std::mem::take(&mut self.0.borrow_mut())
    }
}

fn settings(body: &str) -> PlayerSettings {
    let text = format!("//! atlas settings 1\n{body}\n");
    PlayerSettings::of_project("settings.atl", Some(&text)).unwrap()
}

/// A frame: how to present when that changed, and the lines said.
fn frame(of: &mut WindowSettings<Fake>) -> (Option<PresentMode>, Vec<String>) {
    let mut lines = Vec::new();
    let present = of.frame(&mut |line| lines.push(line));
    (present, lines)
}

#[test]
fn a_window_opens_with_the_settings() {
    let asked = Asked::of(&settings(
        "{ display: { width: 800, height: 600, vsync: \"mailbox\", fps_cap: 60 } }",
    ));
    let window = asked.window(WindowConfig {
        title: "keeper".to_owned(),
        ..WindowConfig::default()
    });
    assert_eq!(window.title, "keeper");
    assert_eq!(window.size, (800, 600));
    assert_eq!(window.vsync, VsyncMode::Mailbox);
    assert_eq!(window.target_fps, Some(60.0));
    // A project that sets nothing opens the window it always did.
    let (plain, default) = (
        Asked::of(&settings("{ }")).window(WindowConfig::default()),
        WindowConfig::default(),
    );
    assert_eq!(
        (plain.size, plain.vsync, plain.target_fps),
        (default.size, default.vsync, default.target_fps)
    );
}

#[test]
fn a_change_reaches_the_window_at_the_next_frame_and_only_once() {
    let settings = settings("{ }");
    let window = Fake::default();
    let mut of = WindowSettings::new(settings.clone());
    assert_eq!(of.ready(window.clone()), None);
    assert_eq!(window.take(), ["mode Windowed"]);
    assert_eq!(frame(&mut of), (None, Vec::new()));
    assert!(window.take().is_empty());

    assert!(settings.set("audio.volume.music", 0.5));
    assert_eq!(frame(&mut of).0, None);
    assert!(window.take().is_empty(), "no setting of the window");

    assert!(settings.set("display.width", 1600_i64));
    assert!(settings.set("display.fps_cap", 30.0));
    assert!(settings.set("display.vsync", "off"));
    assert_eq!(frame(&mut of), (Some(PresentMode::Immediate), Vec::new()));
    assert_eq!(window.take(), ["size 1600x720", "cap Some(30.0)"]);
    assert_eq!(frame(&mut of), (None, Vec::new()));
    assert!(window.take().is_empty());

    // The size waits while the window covers the monitor.
    assert!(settings.set("display.mode", "borderless"));
    assert!(settings.set("display.height", 900_i64));
    assert!(settings.set("display.fps_cap", 0.0));
    frame(&mut of);
    assert_eq!(window.take(), ["mode Borderless(Current)", "cap None"]);
    assert!(settings.set("display.mode", "windowed"));
    frame(&mut of);
    assert_eq!(window.take(), ["mode Windowed", "size 1600x900"]);
}

#[test]
fn a_monitor_that_is_gone_falls_back_and_stays_the_choice() {
    let settings = settings("{ display: { mode: \"borderless\", monitor: \"DISPLAY7\" } }");
    let mut of = WindowSettings::new(settings.clone());
    let line = of.ready(Fake::default()).unwrap();
    assert!(
        line.contains("borderless") && line.contains("DISPLAY7") && line.contains("is kept"),
        "{line}"
    );
    assert_eq!(settings.text("display.monitor"), "DISPLAY7");
    assert_eq!((settings.changes(), frame(&mut of).1), (0, Vec::new()));
    // One that is there says nothing.
    assert!(settings.set("display.monitor", "DISPLAY2"));
    assert_eq!(frame(&mut of).1, Vec::<String>::new());
    // The monopoly of a monitor is not built: borderless, and a line.
    assert!(settings.set("display.mode", "exclusive"));
    let (_, lines) = frame(&mut of);
    assert!(
        lines.len() == 1 && lines[0].contains("is borderless now, not `exclusive`"),
        "{lines:?}"
    );
    assert_eq!(settings.text("display.mode"), "exclusive");
}

#[test]
fn every_vertical_sync_is_its_present_mode() {
    for (vsync, present) in [
        (VsyncMode::Off, PresentMode::Immediate),
        (VsyncMode::On, PresentMode::Vsync),
        (VsyncMode::Adaptive, PresentMode::Adaptive),
        (VsyncMode::Mailbox, PresentMode::Mailbox),
    ] {
        assert_eq!(present_mode(vsync), present);
    }
}
