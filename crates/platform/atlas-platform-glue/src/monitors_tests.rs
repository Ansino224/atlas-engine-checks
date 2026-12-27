//! The monitors of the machine: the reading over a pretend system whose monitors go at any moment,
//! and the real calls on this machine.

use std::cell::Cell;

use crate::monitors::read::{read, End, Info, Rect, Route, System, Target, GREW, PRIMARY};
use crate::monitors::{cover, monitor_of, monitors, Area, MonitorError, MonitorFacts};

/// A monitor of the pretend system.
struct Plugged {
    handle: isize,
    info: Info,
    dpi: Option<u32>,
    /// What the second reading tells, and its rate.
    target: Target,
    refresh: (u32, u32),
    /// The questions it still answers before it is unplugged.
    answers: Cell<usize>,
}

impl Plugged {
    fn answers(&self) -> bool {
        let left = self.answers.get();
        self.answers.set(left.saturating_sub(1));
        left > 0
    }
}

/// A system whose monitors stand side by side, each 1000 by 500 with a bar of 40 below.
#[derive(Default)]
struct Fake {
    plugged: Vec<Plugged>,
    /// How often the list of the second reading grows between its two calls.
    grows: Cell<u32>,
    /// The code the second reading is refused with; 0 for none.
    refused: u32,
    /// How often the list of the second reading was asked for.
    asked: Cell<u32>,
}

/// The adapter of every monitor of the pretend system.
const ADAPTER: [u32; 2] = [7, 0];

/// The target of the monitor `n`: a Dell 4098 (the maker's bytes are `0x10AC`) on its own path.
fn target(n: u8) -> Target {
    let mut target = Target::of(End {
        adapter: ADAPTER,
        id: 4000 + u32::from(n),
    });
    target.flags = 0b101;
    (target.maker, target.product) = (0xAC10, 0x4098);
    target.name = wide("DELL U2720Q");
    target.path = wide(&format!(r"\\?\DISPLAY#DEL4098#{n}"));
    target
}

/// A text as the system gives it, ended when there is room.
fn wide<const N: usize>(text: &str) -> [u16; N] {
    let mut out = [0; N];
    for (to, unit) in out.iter_mut().zip(text.encode_utf16()) {
        *to = unit;
    }
    out
}

impl Fake {
    /// `count` monitors that stay.
    fn of(count: u8) -> Self {
        let plugged = (1..=count).map(|n| {
            let left = i32::from(n - 1) * 1000;
            let area = Rect {
                left,
                top: 0,
                right: left + 1000,
                bottom: 500,
            };
            Plugged {
                handle: isize::from(n),
                info: Info {
                    area,
                    work: Rect {
                        bottom: 460,
                        ..area
                    },
                    flags: if n == 1 { PRIMARY } else { 0 },
                    device: wide(&format!(r"\\.\DISPLAY{n}")),
                    ..Info::default()
                },
                dpi: Some(144),
                target: target(n),
                refresh: (60_000, 1001),
                answers: Cell::new(usize::MAX),
            }
        });
        Self {
            plugged: plugged.collect(),
            ..Self::default()
        }
    }

    fn find(&self, monitor: isize) -> Option<&Plugged> {
        let found = self.plugged.iter().find(|p| p.handle == monitor);
        found.filter(|p| p.answers())
    }

    /// The names of the monitors that are read.
    fn devices(&self) -> Vec<String> {
        read(self).into_iter().map(|m| m.device).collect()
    }
}

impl System for Fake {
    /// Screens that show the same picture are one monitor to the first reading.
    fn handles(&self) -> Vec<isize> {
        let mut handles = Vec::new();
        for (n, one) in self.plugged.iter().enumerate() {
            let same = |p: &Plugged| p.info.device == one.info.device;
            if !self.plugged[..n].iter().any(same) {
                handles.push(one.handle);
            }
        }
        handles
    }

    fn info(&self, monitor: isize) -> Option<Info> {
        self.find(monitor).map(|p| p.info)
    }

    fn dpi(&self, monitor: isize) -> Option<u32> {
        self.find(monitor).and_then(|p| p.dpi)
    }

    fn route_sizes(&self) -> Result<(u32, u32), u32> {
        if self.refused != 0 {
            return Err(self.refused);
        }
        let count = self.plugged.len() as u32;
        Ok((count, count * 2))
    }

    fn routes(&self, sizes: (u32, u32)) -> Result<Vec<Route>, u32> {
        assert_eq!(Ok(sizes), self.route_sizes(), "the sizes just given");
        self.asked.set(self.asked.get() + 1);
        if self.grows.get() > 0 {
            self.grows.set(self.grows.get() - 1);
            return Err(GREW);
        }
        let routes = self.plugged.iter().map(|p| Route {
            source: End {
                adapter: ADAPTER,
                id: p.handle as u32,
            },
            target: p.target.end(),
            refresh: p.refresh,
        });
        Ok(routes.collect())
    }

    fn source(&self, end: End) -> Option<[u16; 32]> {
        assert_eq!(end.adapter, ADAPTER);
        let handle = isize::try_from(end.id).ok()?;
        self.find(handle).map(|p| p.info.device)
    }

    fn target(&self, end: End) -> Option<Target> {
        let found = self.plugged.iter().find(|p| p.target.end() == end);
        found.filter(|p| p.answers()).map(|p| p.target)
    }
}

const FIRST: &str = r"\\.\DISPLAY1";
const SECOND: &str = r"\\.\DISPLAY2";
const THIRD: &str = r"\\.\DISPLAY3";

#[test]
fn a_monitor_that_goes_while_it_is_read_is_left_out() {
    // It is asked for its place, then for its scale: gone before either, it is not in the list.
    for answers in [0, 1] {
        let system = Fake::of(3);
        system.plugged[1].answers.set(answers);
        assert_eq!(system.devices(), [FIRST, THIRD], "after {answers} answers");
    }
    let system = Fake::of(3);
    system.plugged[1].answers.set(2);
    assert_eq!(system.devices(), [FIRST, SECOND, THIRD], "it went later");
}

/// Three monitors read, the second unplugged once it answered `answers` questions.
fn after(answers: usize) -> Vec<MonitorFacts> {
    let system = Fake::of(3);
    system.plugged[1].answers.set(answers);
    read(&system)
}

#[test]
fn a_monitor_that_goes_in_the_second_reading_keeps_what_was_read() {
    for (answers, rate) in [(2, None), (3, Some(59_940))] {
        let read = after(answers);
        assert_eq!(read.len(), 3);
        assert_eq!(read[1].device, SECOND);
        assert_eq!(read[1].refresh_millihertz, rate, "after {answers} answers");
        assert_eq!(read[1].panel, None);
        for other in [&read[0], &read[2]] {
            assert!(other.panel.is_some(), "the others are whole");
        }
    }
    assert!(after(4)[1].panel.is_some());
}

#[test]
fn a_list_that_grows_between_two_calls_is_read_again() {
    let system = Fake::of(2);
    system.grows.set(2);
    let all = read(&system);
    assert_eq!(system.asked.get(), 3);
    assert!(all.iter().all(|m| m.panel.is_some()));

    // One that never stops growing is given up, not asked for ever.
    system.grows.set(u32::MAX);
    system.asked.set(0);
    let all = read(&system);
    assert!(system.asked.get() < 100);
    assert_eq!(all.len(), 2);
    assert!(all.iter().all(|m| m.panel.is_none()));
}

#[test]
fn a_remote_session_has_its_monitors_without_the_second_reading() {
    let mut system = Fake::of(2);
    system.refused = 5;
    let all = read(&system);
    assert_eq!(system.asked.get(), 0);
    assert_eq!(all.len(), 2);
    for monitor in all {
        assert_eq!((monitor.panel, monitor.refresh_millihertz), (None, None));
    }
}

#[test]
fn a_panel_is_read_with_its_name_its_model_and_its_path() {
    let read = read(&Fake::of(2));
    let panel = read[1].panel.as_ref().unwrap();
    assert_eq!(panel.name, "DELL U2720Q");
    assert_eq!(
        panel.model,
        Some(0x10AC_4098),
        "the maker, then the product"
    );
    assert_eq!(panel.path, r"\\?\DISPLAY#DEL4098#2");
}

#[test]
fn a_panel_tells_no_model_that_the_system_does_not_vouch_for() {
    let mut system = Fake::of(1);
    system.plugged[0].target.flags = 0b011;
    system.plugged[0].target.name = wide(" A\u{7}B\n ");
    let read = read(&system);
    let panel = read[0].panel.as_ref().unwrap();
    assert_eq!(panel.model, None);
    assert_eq!(
        panel.name, "AB",
        "no control characters and no space around"
    );
}

#[test]
fn a_mirrored_screen_is_one_monitor_named_by_its_first_panel() {
    let mut system = Fake::of(2);
    // Both panels show the picture of the first source.
    system.plugged[1].info.device = system.plugged[0].info.device;
    system.plugged[1].refresh = (30, 1);
    system.plugged[1].target.name = wide("Projector");
    let read = read(&system);
    assert_eq!(read.len(), 1);
    assert_eq!(read[0].refresh_millihertz, Some(59_940));
    assert_eq!(read[0].panel.as_ref().unwrap().name, "DELL U2720Q");
}

#[test]
fn the_rate_is_exact_or_unknown() {
    for (refresh, rate) in [
        ((60_000, 1001), Some(59_940)),
        ((143_981, 1000), Some(143_981)),
        ((2, 3), Some(667)),
        ((60, 1), Some(60_000)),
        ((0, 0), None),
        ((60, 0), None),
        ((0, 1), None),
        ((u32::MAX, 1), None),
        ((u32::MAX, u32::MAX), Some(1000)),
    ] {
        let mut system = Fake::of(1);
        system.plugged[0].refresh = refresh;
        assert_eq!(read(&system)[0].refresh_millihertz, rate, "{refresh:?}");
    }
}

#[test]
fn every_monitor_can_go_and_the_list_is_empty() {
    let system = Fake::of(2);
    for monitor in &system.plugged {
        monitor.answers.set(0);
    }
    assert_eq!(read(&system), []);
    assert_eq!(read(&Fake::default()), []);
}

#[test]
fn a_monitor_is_read_with_its_areas_and_its_scale() {
    let read = read(&Fake::of(2));
    let second = &read[1];
    assert_eq!(second.area.position, (1000, 0));
    assert_eq!(second.area.size, (1000, 500));
    assert_eq!(second.work.position, (1000, 0));
    assert_eq!(second.work.size, (1000, 460));
    assert_eq!(second.dpi, 144);
    assert_eq!([read[0].primary, second.primary], [true, false]);
}

#[test]
fn a_monitor_that_is_there_and_tells_no_scale_has_the_usual_one() {
    let mut system = Fake::of(1);
    system.plugged[0].dpi = None;
    assert_eq!(read(&system)[0].dpi, 96);
}

#[test]
fn a_name_that_is_not_ended_or_not_text_is_read_to_its_end() {
    let mut system = Fake::of(3);
    system.plugged[0].info.device = [u16::from(b'A'); 32];
    // Half of a surrogate pair is no text; what follows the end is not of the name.
    let mut broken: [u16; 32] = wide("AB");
    (broken[1], broken[3]) = (0xD800, u16::from(b'C'));
    system.plugged[1].info.device = broken;
    system.plugged[2].info.device = [0; 32];
    assert_eq!(
        system.devices(),
        ["A".repeat(32), "A\u{FFFD}".to_owned(), String::new()]
    );
}

#[test]
fn an_area_turned_around_has_no_size() {
    let mut system = Fake::of(1);
    system.plugged[0].info.area = Rect {
        left: i32::MAX,
        top: 5,
        right: i32::MIN,
        bottom: 5,
    };
    assert_eq!(read(&system)[0].area.size, (0, 0));
}

const SOMEWHERE: Area = Area {
    position: (0, 0),
    size: (640, 480),
};

#[test]
fn a_null_window_is_refused() {
    assert_eq!(monitor_of(0), Err(MonitorError::NoWindow));
    assert_eq!(cover(0, SOMEWHERE), Err(MonitorError::NoWindow));
}

#[cfg(not(windows))]
#[test]
fn elsewhere_there_is_no_list() {
    assert_eq!(monitors(), []);
    assert_eq!(monitor_of(1), Err(MonitorError::Unsupported));
    assert_eq!(cover(1, SOMEWHERE), Err(MonitorError::Unsupported));
}

#[cfg(windows)]
mod machine {
    use std::ffi::c_void;
    use std::mem::offset_of;

    use super::*;
    use crate::monitors::windows::{Mode, Path, Source, Windows};

    #[test]
    fn the_structures_are_the_systems_size() {
        assert_eq!(size_of::<Rect>(), 16, "RECT");
        assert_eq!(size_of::<Info>(), 104, "MONITORINFOEXW");
        assert_eq!(offset_of!(Info, device), 40, "szDevice");
        assert_eq!(size_of::<Path>(), 72, "DISPLAYCONFIG_PATH_INFO");
        assert_eq!(offset_of!(Path, target), 20, "targetInfo");
        assert_eq!(offset_of!(Path, refresh), 48, "targetInfo.refreshRate");
        assert_eq!(size_of::<Mode>(), 64, "DISPLAYCONFIG_MODE_INFO");
        assert_eq!(align_of::<Mode>(), 8, "DISPLAYCONFIG_MODE_INFO");
        assert_eq!(size_of::<Source>(), 84, "DISPLAYCONFIG_SOURCE_DEVICE_NAME");
        assert_eq!(size_of::<Target>(), 420, "DISPLAYCONFIG_TARGET_DEVICE_NAME");
        assert_eq!(offset_of!(Target, maker), 28, "edidManufactureId");
        assert_eq!(offset_of!(Target, name), 36, "monitorFriendlyDeviceName");
        assert_eq!(offset_of!(Target, path), 164, "monitorDevicePath");
    }

    #[test]
    fn a_value_that_names_no_monitor_tells_nothing() {
        for value in [0, 1, -1, isize::MAX, isize::MIN] {
            assert!(Windows.info(value).is_none(), "{value}");
            assert_eq!(Windows.dpi(value), None, "{value}");
        }
    }

    #[test]
    fn an_end_that_names_no_panel_tells_nothing() {
        for id in [0, u32::MAX] {
            let end = End {
                adapter: [u32::MAX; 2],
                id,
            };
            assert!(Windows.source(end).is_none());
            assert!(Windows.target(end).is_none());
        }
    }

    #[test]
    fn a_list_with_no_room_is_refused() {
        match Windows.route_sizes() {
            Ok((0, _)) | Err(_) => {}
            Ok(_) => assert!(Windows.routes((0, 0)).is_err()),
        }
    }

    #[test]
    fn the_panels_of_this_machine_have_a_path_and_a_likely_rate() {
        for monitor in monitors() {
            if let Some(rate) = monitor.refresh_millihertz {
                assert!((1_000..=2_000_000).contains(&rate), "{monitor:?}");
            }
            if let Some(panel) = &monitor.panel {
                let path = &panel.path;
                assert!(path.is_empty() || path.starts_with(r"\\?\"), "{path}");
            }
        }
    }

    #[test]
    fn the_work_area_is_inside_the_monitor() {
        for monitor in monitors() {
            let (all, work) = (monitor.area, monitor.work);
            let end = |a: Area| {
                (
                    i64::from(a.position.0) + i64::from(a.size.0),
                    i64::from(a.position.1) + i64::from(a.size.1),
                )
            };
            assert!(work.size.0 > 0 && work.size.1 > 0, "{monitor:?}");
            assert!(work.position.0 >= all.position.0, "{monitor:?}");
            assert!(work.position.1 >= all.position.1, "{monitor:?}");
            assert!(end(work).0 <= end(all).0, "{monitor:?}");
            assert!(end(work).1 <= end(all).1, "{monitor:?}");
        }
    }

    #[test]
    fn a_machine_with_monitors_has_one_primary_at_the_corner() {
        let monitors = monitors();
        let primary: Vec<_> = monitors.iter().filter(|m| m.primary).collect();
        assert_eq!(primary.len(), monitors.len().min(1));
        for monitor in primary {
            assert_eq!(monitor.area.position, (0, 0));
        }
    }

    #[link(name = "user32")]
    extern "system" {
        fn CreateWindowExW(
            ex_style: u32,
            class: *const u16,
            title: *const u16,
            style: u32,
            x: i32,
            y: i32,
            width: i32,
            height: i32,
            parent: isize,
            menu: isize,
            instance: isize,
            param: *mut c_void,
        ) -> isize;
        fn DestroyWindow(window: isize) -> i32;
        fn GetWindowRect(window: isize, rect: *mut Rect) -> i32;
        fn SetThreadDpiAwarenessContext(context: isize) -> isize;
    }

    /// A hidden window with no border, of the system's own class for a label.
    struct TestWindow(isize);

    impl TestWindow {
        #[expect(unsafe_code, reason = "the test's own window, user32 (ADR 0040)")]
        fn new() -> Self {
            const POPUP: u32 = 0x8000_0000;
            const PER_MONITOR: isize = -4;
            // SAFETY: the function takes one of its named values and changes this thread only,
            // which then sees every monitor in its own pixels, as a game does.
            unsafe { SetThreadDpiAwarenessContext(PER_MONITOR) };
            let class: [u16; 8] = wide("STATIC");
            // SAFETY: the class is the system's own, both strings are NUL-terminated and alive
            // for the call, and the style has no `WS_VISIBLE`: the window is never shown.
            let handle = unsafe {
                CreateWindowExW(
                    0,
                    class.as_ptr(),
                    class.as_ptr(),
                    POPUP,
                    10,
                    10,
                    100,
                    100,
                    0,
                    0,
                    0,
                    std::ptr::null_mut(),
                )
            };
            assert_ne!(handle, 0, "the test window was not made");
            Self(handle)
        }

        #[expect(unsafe_code, reason = "the test's own window, user32 (ADR 0040)")]
        fn area(&self) -> Area {
            let mut rect = Rect::default();
            // SAFETY: the window is this value's own and `rect` is a whole `RECT`, writable for
            // the call.
            assert_ne!(unsafe { GetWindowRect(self.0, &raw mut rect) }, 0);
            rect.area()
        }
    }

    impl Drop for TestWindow {
        #[expect(unsafe_code, reason = "the test's own window, user32 (ADR 0040)")]
        fn drop(&mut self) {
            // SAFETY: the window was made by this thread and is destroyed once; a second call
            // for one the test destroyed is refused without effect.
            unsafe { DestroyWindow(self.0) };
        }
    }

    #[test]
    fn a_window_covers_each_monitor_and_is_on_it() {
        let window = TestWindow::new();
        for monitor in monitors() {
            assert_eq!(cover(window.0, monitor.area), Ok(()));
            assert_eq!(window.area(), monitor.area);
            assert_eq!(monitor_of(window.0), Ok(monitor.device));
        }
    }

    #[test]
    fn a_window_does_not_go_where_no_monitor_is() {
        let window = TestWindow::new();
        let before = window.area();
        for area in [
            Area {
                position: (1_000_000, 1_000_000),
                size: (640, 480),
            },
            Area {
                position: (0, 0),
                size: (0, 0),
            },
            Area {
                position: (i32::MAX, i32::MAX),
                size: (u32::MAX, u32::MAX),
            },
        ] {
            assert_eq!(cover(window.0, area), Err(MonitorError::Gone), "{area:?}");
        }
        assert_eq!(window.area(), before);
    }

    #[test]
    fn a_closed_window_is_on_no_monitor() {
        let window = TestWindow::new();
        let handle = window.0;
        drop(window);
        assert_eq!(monitor_of(handle), Err(MonitorError::NoWindow));
        assert_eq!(cover(handle, SOMEWHERE), Err(MonitorError::NoWindow));
    }
}
