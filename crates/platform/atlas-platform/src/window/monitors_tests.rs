//! What the display API knows of the monitors Windows tells, and the ones of this machine beside
//! what the windowing library says of them. No window is made.

use atlas_platform_glue::{Area, MonitorFacts, Panel};
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::platform::windows::EventLoopBuilderExtWindows;
use winit::window::WindowId;

use super::{read, told::describe};
use crate::{primary, Monitor, MonitorChoice, MonitorId, MonitorKey};

/// The monitor `n` of a pretend machine, with a panel of the model `model` when there is one.
fn facts(n: u8, name: &str, model: Option<u32>) -> MonitorFacts {
    let area = |height| Area {
        position: (i32::from(n) * 1920, 0),
        size: (1920, height),
    };
    MonitorFacts {
        device: format!(r"\\.\DISPLAY{n}"),
        area: area(1080),
        work: area(1040),
        primary: n == 1,
        dpi: 120,
        refresh_millihertz: Some(59_940),
        panel: Some(Panel {
            name: name.to_owned(),
            model,
            path: format!(r"\\?\DISPLAY#{n}"),
        }),
    }
}

#[test]
fn a_monitor_has_the_name_on_its_box_its_work_area_and_its_rate() {
    let monitors = describe(&[facts(2, "DELL U2720Q", Some(7))]);
    let monitor = &monitors[0];
    assert_eq!(monitor.id, MonitorId::named("DISPLAY2"));
    assert_eq!(monitor.name, "DELL U2720Q");
    assert_eq!(monitor.position, (3840, 0));
    assert_eq!(monitor.size, (1920, 1080));
    assert_eq!(monitor.work_area.size, (1920, 1040));
    assert!((monitor.scale_factor - 1.25).abs() < 1e-9);
    assert_eq!(monitor.refresh_millihertz, Some(59_940));
    let key = MonitorKey::parse(&monitor.setting).unwrap();
    assert_eq!(key.model, 7);
    assert_eq!(
        MonitorChoice::named(&monitor.setting),
        MonitorChoice::Remembered(key)
    );
}

#[test]
fn without_the_second_reading_the_name_is_the_device() {
    let mut remote = facts(1, "", None);
    (remote.panel, remote.refresh_millihertz) = (None, None);
    // A panel of a laptop often has no name and no model.
    let monitors = describe(&[remote, facts(2, "", None)]);
    for (monitor, device) in monitors.iter().zip(["DISPLAY1", "DISPLAY2"]) {
        assert_eq!(monitor.name, device);
        assert_eq!(monitor.setting, device);
        assert_eq!(
            MonitorChoice::named(&monitor.setting),
            MonitorChoice::Id(monitor.id)
        );
    }
    assert_eq!(monitors[0].refresh_millihertz, None);
}

#[test]
fn two_monitors_of_one_name_are_told_apart() {
    let monitors = describe(&[
        facts(1, "DELL U2720Q", Some(7)),
        facts(2, "Other", Some(8)),
        facts(3, "DELL U2720Q", Some(7)),
    ]);
    let names: Vec<_> = monitors.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(
        names,
        ["DELL U2720Q (DISPLAY1)", "Other", "DELL U2720Q (DISPLAY3)"]
    );
    assert_ne!(monitors[0].setting, monitors[2].setting);
}

#[test]
fn panels_with_no_path_are_remembered_apart() {
    let mut pair = vec![facts(1, "A", Some(7)), facts(2, "B", Some(7))];
    for panel in pair.iter_mut().filter_map(|f| f.panel.as_mut()) {
        panel.path.clear();
    }
    let monitors = describe(&pair);
    assert_ne!(monitors[0].setting, monitors[1].setting);
}

/// What the windowing library says of the primary monitor: its name, corner, size and scale.
type Primary = (String, (i32, i32), (u32, u32), f64);

/// Reads the primary monitor both ways as soon as the loop runs, and ends it.
#[derive(Default)]
struct Reader {
    theirs: Option<Primary>,
    ours: Vec<Monitor>,
}

impl ApplicationHandler for Reader {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        self.ours = read();
        // The library answers for a primary that does not exist and then cannot name it.
        if !self.ours.is_empty() {
            self.theirs = event_loop.primary_monitor().map(|m| {
                let (at, size) = (m.position(), m.size());
                let name = m.name().unwrap_or_default();
                (
                    name,
                    (at.x, at.y),
                    (size.width, size.height),
                    m.scale_factor(),
                )
            });
        }
        event_loop.exit();
    }

    fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: WindowEvent) {}
}

/// The only event loop of this crate's tests: the library makes one for each process.
#[test]
fn the_primary_agrees_with_the_window_library() {
    let event_loop = EventLoop::builder().with_any_thread(true).build().unwrap();
    let mut reader = Reader::default();
    event_loop.run_app(&mut reader).unwrap();
    let ours = primary(&reader.ours);
    assert_eq!(ours.is_some(), reader.theirs.is_some());
    if let (Some(ours), Some((name, position, size, scale))) = (ours, reader.theirs) {
        assert!(ours.is_primary);
        assert_eq!(ours.id, MonitorId::named(&name));
        assert_eq!(ours.position, position);
        assert_eq!(ours.size, size);
        assert!((ours.scale_factor - scale).abs() < 1e-9, "{scale}");
    }
}
