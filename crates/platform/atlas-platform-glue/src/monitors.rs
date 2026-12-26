//! The monitors of the machine and a window that covers one (DSP-1).
//!
//! `winit` 0.30.13 unwraps the answer of `GetMonitorInfoW` in the name and the size of a monitor,
//! so one that is unplugged while the list is read ends the program. Here a monitor that no longer
//! answers is left out of the list. A second reading gives the name on the monitor's box, its model
//! and its exact rate; a remote session is refused it and has its list without them.
//!
//! Positions and sizes are the real pixels only in a process that says it knows the scale of each
//! monitor, which the windowing library does when its loop is made.

/// Why a window's monitor was not read or not covered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MonitorError {
    /// The window handle is zero or names no window (closed).
    NoWindow,
    /// No monitor is there (any more).
    Gone,
    /// The operating system refused (its error code).
    Os(i32),
    /// Not Windows.
    Unsupported,
}

/// A rectangle of the virtual desktop, in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    /// The corner at the top and the left; negative beside or above the primary monitor.
    pub position: (i32, i32),
    /// Width and height.
    pub size: (u32, u32),
}

/// One monitor as Windows tells it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MonitorFacts {
    /// The name of its device, `\\.\DISPLAY1`.
    pub device: String,
    /// The whole monitor.
    pub area: Area,
    /// The part the taskbar and its like leave free.
    pub work: Area,
    /// Whether it is the primary one.
    pub primary: bool,
    /// Its dots per inch; 96 is a scale of 1.
    pub dpi: u32,
    /// How often it shows a picture, in thousandths of a hertz, when the second reading tells it.
    pub refresh_millihertz: Option<u32>,
    /// The panel behind it, when the second reading tells it. Of screens that show the same
    /// picture it is the first one.
    pub panel: Option<Panel>,
}

/// What a panel says of itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Panel {
    /// The name on its box; empty when it tells none (the panel of many laptops).
    pub name: String,
    /// Its maker (the upper half, as the panel's own bytes spell it) and its product number.
    pub model: Option<u32>,
    /// The path of its device: the same at the next start, another one on another socket.
    pub path: String,
}

/// The monitors of the machine now, in the order of the system; none on another system.
#[must_use]
pub fn monitors() -> Vec<MonitorFacts> {
    #[cfg(windows)]
    return read::read(&windows::Windows);
    #[cfg(not(windows))]
    Vec::new()
}

/// The device name of the monitor `window` (its `HWND`) is on, or of the nearest one.
///
/// # Errors
/// A window that does not exist, or a monitor that went.
pub fn monitor_of(window: isize) -> Result<String, MonitorError> {
    if window == 0 {
        return Err(MonitorError::NoWindow);
    }
    #[cfg(windows)]
    return windows::monitor_of(window);
    #[cfg(not(windows))]
    Err(MonitorError::Unsupported)
}

/// Puts `window` (its `HWND`) exactly on `area`, without taking the focus or changing what is in
/// front. Call it on the thread of the window.
///
/// # Errors
/// A window that does not exist, an area no monitor shows (the window stays where it is), or the
/// refusal of the operating system.
pub fn cover(window: isize, area: Area) -> Result<(), MonitorError> {
    if window == 0 {
        return Err(MonitorError::NoWindow);
    }
    #[cfg(windows)]
    return windows::cover(window, area);
    #[cfg(not(windows))]
    {
        let _ = area;
        Err(MonitorError::Unsupported)
    }
}

/// How the list is made of the system's answers, any of which may be missing.
#[cfg(any(windows, test))]
pub(crate) mod read {
    use super::{Area, MonitorFacts, Panel};

    /// `MONITORINFOF_PRIMARY`.
    pub(crate) const PRIMARY: u32 = 1; // fixed: a flag of the Windows API
    /// The dots per inch of a scale of 1 (`USER_DEFAULT_SCREEN_DPI`).
    const USUAL_DPI: u32 = 96; // fixed: a constant of the Windows API
    /// `ERROR_INSUFFICIENT_BUFFER`: the list grew since its size was asked for.
    pub(crate) const GREW: u32 = 122; // fixed: an error code of the Windows API
    /// How often a list that grew is asked for again.
    const TRIES: u32 = 8; // fixed: a person plugs in one monitor at a time
    /// `edidIdsValid` of the flags of a target: its maker and product are its own.
    const IDS_VALID: u32 = 1 << 2; // fixed: a flag of the Windows API

    /// `RECT` of the Windows API.
    #[repr(C)]
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub(crate) struct Rect {
        pub(crate) left: i32,
        pub(crate) top: i32,
        pub(crate) right: i32,
        pub(crate) bottom: i32,
    }

    impl Rect {
        pub(crate) fn area(self) -> Area {
            let length = |from: i32, to: i32| u32::try_from(to.saturating_sub(from)).unwrap_or(0);
            Area {
                position: (self.left, self.top),
                size: (length(self.left, self.right), length(self.top, self.bottom)),
            }
        }
    }

    /// `MONITORINFOEXW` of the Windows API.
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub(crate) struct Info {
        pub(crate) size: u32,
        pub(crate) area: Rect,
        pub(crate) work: Rect,
        pub(crate) flags: u32,
        pub(crate) device: [u16; 32],
    }

    /// One end of the way from a picture to a panel: `adapterId` and `id` of the Windows API.
    #[repr(C)]
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub(crate) struct End {
        pub(crate) adapter: [u32; 2],
        pub(crate) id: u32,
    }

    /// The way from a picture (a monitor of the first reading) to a panel.
    pub(crate) struct Route {
        pub(crate) source: End,
        pub(crate) target: End,
        /// Pictures a second, as a fraction.
        pub(crate) refresh: (u32, u32),
    }

    /// `DISPLAYCONFIG_TARGET_DEVICE_NAME` of the Windows API, its header written out.
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub(crate) struct Target {
        kind: u32,
        size: u32,
        end: End,
        pub(crate) flags: u32,
        technology: u32,
        pub(crate) maker: u16,
        pub(crate) product: u16,
        connector: u32,
        pub(crate) name: [u16; 64],
        pub(crate) path: [u16; 128],
    }

    impl Target {
        /// `DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME`.
        const KIND: u32 = 2; // fixed: a request of the Windows API

        /// The question for the panel `end`.
        pub(crate) fn of(end: End) -> Self {
            Self {
                kind: Self::KIND,
                size: u32::try_from(size_of::<Self>()).unwrap_or(0),
                end,
                flags: 0,
                technology: 0,
                maker: 0,
                product: 0,
                connector: 0,
                name: [0; 64],
                path: [0; 128],
            }
        }

        #[cfg(test)]
        pub(crate) fn end(&self) -> End {
            self.end
        }

        fn panel(&self) -> Panel {
            let mut name = text(&self.name);
            name.retain(|c| !c.is_control());
            // The two bytes of the maker are in the order of the panel, not of a number.
            let maker = u32::from(self.maker.swap_bytes());
            let model = (maker << 16) | u32::from(self.product);
            Panel {
                name: name.trim().to_owned(),
                model: (self.flags & IDS_VALID != 0).then_some(model),
                path: text(&self.path),
            }
        }
    }

    /// What is asked of the system. Every answer about a monitor is `None` once it went.
    pub(crate) trait System {
        /// The monitors now.
        fn handles(&self) -> Vec<isize>;
        /// The areas and the device of one.
        fn info(&self, monitor: isize) -> Option<Info>;
        /// The dots per inch of one.
        fn dpi(&self, monitor: isize) -> Option<u32>;
        /// The sizes [`Self::routes`] needs now, or the code of a refusal.
        fn route_sizes(&self) -> Result<(u32, u32), u32>;
        /// The ways in use, in lists of `sizes`; [`GREW`] when they no longer fit.
        fn routes(&self, sizes: (u32, u32)) -> Result<Vec<Route>, u32>;
        /// The device name of the monitor a way starts at.
        fn source(&self, end: End) -> Option<[u16; 32]>;
        /// The panel a way ends at.
        fn target(&self, end: End) -> Option<Target>;
    }

    /// The monitors `system` has, without those that went while they were read.
    pub(crate) fn read(system: &impl System) -> Vec<MonitorFacts> {
        let handles = system.handles().into_iter();
        let mut all: Vec<_> = handles.filter_map(|m| facts(system, m)).collect();
        for route in routes(system) {
            let Some(device) = system.source(route.source) else {
                continue;
            };
            let device = text(&device);
            let found = all.iter_mut().find(|m| m.device == device);
            if let Some(monitor) = found.filter(|m| m.panel.is_none()) {
                let rate = millihertz(route.refresh);
                monitor.refresh_millihertz = monitor.refresh_millihertz.or(rate);
                monitor.panel = system.target(route.target).map(|t| t.panel());
            }
        }
        all
    }

    /// The ways in use; none when the system refuses them or they never stop growing.
    fn routes(system: &impl System) -> Vec<Route> {
        for _ in 0..TRIES {
            match system.route_sizes().and_then(|sizes| system.routes(sizes)) {
                Ok(routes) => return routes,
                Err(GREW) => {}
                Err(_) => break,
            }
        }
        Vec::new()
    }

    /// A fraction of a hertz in thousandths, to the nearest; `None` for none.
    fn millihertz((over, under): (u32, u32)) -> Option<u32> {
        let (over, under) = (u64::from(over) * 1000, u64::from(under));
        let rate = (over + under / 2).checked_div(under)?;
        u32::try_from(rate).ok().filter(|rate| *rate > 0)
    }

    fn facts(system: &impl System, monitor: isize) -> Option<MonitorFacts> {
        let info = system.info(monitor)?;
        let dpi = match system.dpi(monitor) {
            Some(dpi) => dpi,
            // Gone since, or there with no scale to tell.
            None => system.info(monitor).map(|_| USUAL_DPI)?,
        };
        Some(MonitorFacts {
            device: text(&info.device),
            area: info.area.area(),
            work: info.work.area(),
            primary: info.flags & PRIMARY != 0,
            dpi,
            refresh_millihertz: None,
            panel: None,
        })
    }

    /// The text of a buffer of the system: up to its end mark, or all of it when it has none. What
    /// is not text becomes U+FFFD.
    pub(crate) fn text(units: &[u16]) -> String {
        let end = units.iter().position(|unit| *unit == 0);
        String::from_utf16_lossy(&units[..end.unwrap_or(units.len())])
    }
}

#[cfg(windows)]
pub(crate) mod windows {
    use std::ffi::c_void;

    use super::read::{text, End, Info, Rect, Route, System, Target};
    use super::{Area, MonitorError};

    /// `MONITOR_DEFAULTTONULL`: no monitor when none is there.
    const OR_NONE: u32 = 0; // fixed: a flag of the Windows API
    /// `MONITOR_DEFAULTTONEAREST`: the nearest monitor when none is there.
    const OR_NEAREST: u32 = 2; // fixed: a flag of the Windows API
    /// `MDT_EFFECTIVE_DPI`: the scale the person chose for a monitor.
    const EFFECTIVE: i32 = 0; // fixed: MONITOR_DPI_TYPE of the Windows API
    /// `SWP_NOZORDER` and `SWP_NOACTIVATE`: only the place and the size change.
    const PLACE_ONLY: u32 = 0x0004 | 0x0010; // fixed: flags of the Windows API
    /// `QDC_ONLY_ACTIVE_PATHS`: the panels that show something.
    const ACTIVE: u32 = 2; // fixed: a flag of the Windows API

    /// `DISPLAYCONFIG_PATH_INFO` of the Windows API, its two ends written out.
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub(crate) struct Path {
        source: End,
        source_mode: u32,
        source_status: u32,
        pub(crate) target: End,
        target_mode: u32,
        technology: u32,
        rotation: u32,
        scaling: u32,
        pub(crate) refresh: [u32; 2],
        scan_lines: u32,
        available: i32,
        target_status: u32,
        flags: u32,
    }

    /// `DISPLAYCONFIG_MODE_INFO` of the Windows API, which is asked for with the paths and not
    /// read: its size and its alignment.
    pub(crate) type Mode = [u64; 8];

    /// `DISPLAYCONFIG_SOURCE_DEVICE_NAME` of the Windows API, its header written out.
    #[repr(C)]
    pub(crate) struct Source {
        kind: u32,
        size: u32,
        end: End,
        device: [u16; 32],
    }

    impl Source {
        /// `DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME`.
        const KIND: u32 = 1; // fixed: a request of the Windows API
    }

    /// `MONITORENUMPROC`: monitor, device context, rectangle and the caller's own value.
    type EachMonitor = unsafe extern "system" fn(isize, isize, *mut Rect, *mut c_void) -> i32;

    #[link(name = "user32")]
    extern "system" {
        fn IsWindow(window: isize) -> i32;
        fn GetWindowRect(window: isize, rect: *mut Rect) -> i32;
        fn SetWindowPos(
            window: isize,
            after: isize,
            x: i32,
            y: i32,
            width: i32,
            height: i32,
            flags: u32,
        ) -> i32;
        fn EnumDisplayMonitors(
            context: isize,
            clip: *const Rect,
            each: EachMonitor,
            data: *mut c_void,
        ) -> i32;
        fn GetMonitorInfoW(monitor: isize, info: *mut Info) -> i32;
        fn MonitorFromWindow(window: isize, flags: u32) -> isize;
        fn MonitorFromRect(rect: *const Rect, flags: u32) -> isize;
        fn GetDisplayConfigBufferSizes(flags: u32, paths: *mut u32, modes: *mut u32) -> u32;
        fn QueryDisplayConfig(
            flags: u32,
            path_count: *mut u32,
            paths: *mut Path,
            mode_count: *mut u32,
            modes: *mut Mode,
            topology: *mut i32,
        ) -> u32;
        fn DisplayConfigGetDeviceInfo(request: *mut c_void) -> i32;
    }

    #[link(name = "shcore")]
    extern "system" {
        fn GetDpiForMonitor(monitor: isize, kind: i32, x: *mut u32, y: *mut u32) -> i32;
    }

    /// The machine this runs on.
    pub(crate) struct Windows;

    /// Puts `monitor` in the `Vec<isize>` that `list` points to; 0 ends the enumeration. It cannot
    /// panic: the room is asked for first, so the push never grows the list.
    #[expect(unsafe_code, reason = "the callback of this FFI shell (ADR 0040)")]
    unsafe extern "system" fn collect(
        monitor: isize,
        _context: isize,
        _area: *mut Rect,
        list: *mut c_void,
    ) -> i32 {
        // SAFETY: `handles` passes a pointer to its own list, which nothing else touches while
        // the enumeration runs, on this same thread. Test: the_work_area_is_inside_the_monitor.
        let list = unsafe { &mut *list.cast::<Vec<isize>>() };
        if list.try_reserve(1).is_err() {
            return 0;
        }
        list.push(monitor);
        1
    }

    impl System for Windows {
        #[expect(unsafe_code, reason = "the user32 call of this FFI shell (ADR 0040)")]
        fn handles(&self) -> Vec<isize> {
            let mut list: Vec<isize> = Vec::new();
            // SAFETY: no context and a null rectangle ask for every monitor; the system calls
            // `collect` only before this returns, with the pointer to `list`, which outlives the
            // call. Test: the_work_area_is_inside_the_monitor.
            unsafe {
                EnumDisplayMonitors(0, std::ptr::null(), collect, (&raw mut list).cast());
            }
            list
        }

        #[expect(unsafe_code, reason = "the user32 call of this FFI shell (ADR 0040)")]
        fn info(&self, monitor: isize) -> Option<Info> {
            let mut info = Info {
                size: u32::try_from(size_of::<Info>()).unwrap_or(0),
                ..Info::default()
            };
            // SAFETY: `info` is a whole `MONITORINFOEXW` that says its size and is writable for
            // the call; a value that names no monitor (any more) is refused with 0. Tests:
            // a_value_that_names_no_monitor_tells_nothing, the_structures_are_the_systems_size.
            let known = unsafe { GetMonitorInfoW(monitor, &raw mut info) };
            (known != 0).then_some(info)
        }

        #[expect(unsafe_code, reason = "the shcore call of this FFI shell (ADR 0040)")]
        fn dpi(&self, monitor: isize) -> Option<u32> {
            let (mut x, mut y) = (0, 0);
            // SAFETY: both numbers are writable for the call; a value that names no monitor (any
            // more) is refused with an error code. Test:
            // a_value_that_names_no_monitor_tells_nothing.
            let code = unsafe { GetDpiForMonitor(monitor, EFFECTIVE, &raw mut x, &raw mut y) };
            (code == 0 && x != 0).then_some(x)
        }

        #[expect(unsafe_code, reason = "the user32 call of this FFI shell (ADR 0040)")]
        fn route_sizes(&self) -> Result<(u32, u32), u32> {
            let (mut paths, mut modes) = (0, 0);
            // SAFETY: both numbers are writable for the call. Test:
            // a_list_with_no_room_is_refused.
            let code =
                unsafe { GetDisplayConfigBufferSizes(ACTIVE, &raw mut paths, &raw mut modes) };
            (code == 0).then_some((paths, modes)).ok_or(code)
        }

        #[expect(unsafe_code, reason = "the user32 call of this FFI shell (ADR 0040)")]
        fn routes(&self, (mut paths, mut modes): (u32, u32)) -> Result<Vec<Route>, u32> {
            let mut list = vec![Path::default(); paths as usize];
            let mut unread = vec![Mode::default(); modes as usize];
            // SAFETY: each list holds as many whole structures as its count says, writable for
            // the call; the system writes no more than that, says how many it wrote, and refuses
            // when they do not fit. The topology is null, as this flag asks. Tests:
            // a_list_with_no_room_is_refused, the_structures_are_the_systems_size.
            let code = unsafe {
                QueryDisplayConfig(
                    ACTIVE,
                    &raw mut paths,
                    list.as_mut_ptr(),
                    &raw mut modes,
                    unread.as_mut_ptr(),
                    std::ptr::null_mut(),
                )
            };
            if code != 0 {
                return Err(code);
            }
            let written = list.into_iter().take(paths as usize);
            let routes = written.map(|path| Route {
                source: path.source,
                target: path.target,
                refresh: path.refresh.into(),
            });
            Ok(routes.collect())
        }

        #[expect(unsafe_code, reason = "the user32 call of this FFI shell (ADR 0040)")]
        fn source(&self, end: End) -> Option<[u16; 32]> {
            let mut source = Source {
                kind: Source::KIND,
                size: u32::try_from(size_of::<Source>()).unwrap_or(0),
                end,
                device: [0; 32],
            };
            // SAFETY: `source` is the whole structure its header names, with its size, writable
            // for the call; an end that names nothing (any more) is refused with a code. Tests:
            // an_end_that_names_no_panel_tells_nothing, the_structures_are_the_systems_size.
            let code = unsafe { DisplayConfigGetDeviceInfo((&raw mut source).cast()) };
            (code == 0).then_some(source.device)
        }

        #[expect(unsafe_code, reason = "the user32 call of this FFI shell (ADR 0040)")]
        fn target(&self, end: End) -> Option<Target> {
            let mut target = Target::of(end);
            // SAFETY: `target` is the whole structure its header names, with its size, writable
            // for the call; an end that names nothing (any more) is refused with a code. Tests:
            // an_end_that_names_no_panel_tells_nothing, the_structures_are_the_systems_size.
            let code = unsafe { DisplayConfigGetDeviceInfo((&raw mut target).cast()) };
            (code == 0).then_some(target)
        }
    }

    #[expect(unsafe_code, reason = "the user32 call of this FFI shell (ADR 0040)")]
    fn alive(window: isize) -> Result<(), MonitorError> {
        // SAFETY: the function takes any value and only says whether it names a window. Test:
        // a_closed_window_is_on_no_monitor.
        if unsafe { IsWindow(window) } == 0 {
            return Err(MonitorError::NoWindow);
        }
        Ok(())
    }

    #[expect(unsafe_code, reason = "the user32 call of this FFI shell (ADR 0040)")]
    pub(super) fn monitor_of(window: isize) -> Result<String, MonitorError> {
        alive(window)?;
        // SAFETY: the function takes any value and gives a monitor or 0. Test:
        // a_closed_window_is_on_no_monitor.
        let monitor = unsafe { MonitorFromWindow(window, OR_NEAREST) };
        let info = Windows.info(monitor).ok_or(MonitorError::Gone)?;
        Ok(text(&info.device))
    }

    #[expect(unsafe_code, reason = "the user32 calls of this FFI shell (ADR 0040)")]
    pub(super) fn cover(window: isize, area: Area) -> Result<(), MonitorError> {
        alive(window)?;
        let ((x, y), (width, height)) = (area.position, area.size);
        let [width, height] = [width, height].map(|n| i32::try_from(n).unwrap_or(i32::MAX));
        let wanted = Rect {
            left: x,
            top: y,
            right: x.saturating_add(width),
            bottom: y.saturating_add(height),
        };
        // SAFETY: `wanted` is a whole `RECT`, readable for the call. Test:
        // a_window_does_not_go_where_no_monitor_is.
        let shown = unsafe { MonitorFromRect(&raw const wanted, OR_NONE) } != 0;
        if width == 0 || height == 0 || !shown {
            return Err(MonitorError::Gone);
        }
        // The first move may take the window to a monitor of another scale, and what it does at
        // that message may give it another size: the second one is on the same monitor.
        for _ in 0..2 {
            let mut now = Rect::default();
            // SAFETY: `now` is a whole `RECT`, writable for the call; a window closed since is
            // refused with 0. Test: a_window_covers_each_monitor_and_is_on_it.
            let read = unsafe { GetWindowRect(window, &raw mut now) };
            if read != 0 && now == wanted {
                return Ok(());
            }
            // SAFETY: only numbers are passed; the flags leave the window behind which this one
            // stands unread. A window closed since is refused with 0. Test:
            // a_window_covers_each_monitor_and_is_on_it.
            let moved = unsafe { SetWindowPos(window, 0, x, y, width, height, PLACE_ONLY) };
            if moved == 0 {
                let code = std::io::Error::last_os_error().raw_os_error();
                return Err(MonitorError::Os(code.unwrap_or(0)));
            }
        }
        Ok(())
    }
}
