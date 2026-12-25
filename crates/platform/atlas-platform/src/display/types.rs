//! Plain data of the display API: window modes, monitors and video modes. No operating-system
//! call and no windowing-library type (ADR 0019).

/// Stable identity of a monitor for as long as it stays plugged in (not its list index).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct MonitorId(pub u64);

impl MonitorId {
    /// The identity of the monitor the system calls `name`: `\\.\DISPLAY2` of Windows and the
    /// `DISPLAY2` (or `display2`) a setting gives it are the same one.
    #[must_use]
    pub fn named(name: &str) -> Self {
        let plain = name.strip_prefix(r"\\.\").unwrap_or(name);
        Self(atlas_math::fnv1a64(plain.to_ascii_uppercase().as_bytes()))
    }
}

/// What a setting remembers of a monitor: its model and the socket it was on. Its text is
/// `10AC4098-1F2E3D4C5B6A7988`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MonitorKey {
    /// Its maker (the upper half) and its product number.
    pub model: u32,
    /// A hash of the path of its device, which another socket or cable changes.
    pub path: u64,
}

impl MonitorKey {
    /// Reads the text of a key; `None` for any other text (the name of a device).
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let (model, path) = text.split_once('-')?;
        let digits =
            |part: &str, count| part.len() == count && part.bytes().all(|b| b.is_ascii_hexdigit());
        if !digits(model, 8) || !digits(path, 16) {
            return None;
        }
        Some(Self {
            model: u32::from_str_radix(model, 16).ok()?,
            path: u64::from_str_radix(path, 16).ok()?,
        })
    }
}

impl std::fmt::Display for MonitorKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:08X}-{:016X}", self.model, self.path)
    }
}

/// A resolution, refresh rate and colour depth a monitor can be driven at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct VideoMode {
    /// Width and height in physical pixels.
    pub size: (u32, u32),
    /// Refresh rate in millihertz (60 Hz is 60000).
    pub refresh_millihertz: u32,
    /// Bits per pixel.
    pub bit_depth: u8,
}

/// What the monitor can show of high dynamic range.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HdrSupport {
    /// No colour management information.
    #[default]
    None,
    /// Standard dynamic range only.
    Sdr,
    /// HDR10 output.
    Hdr10,
}

/// A rectangle of the virtual desktop in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PixelRect {
    /// Top-left corner.
    pub position: (i32, i32),
    /// Width and height.
    pub size: (u32, u32),
}

/// One monitor as the platform reports it.
#[derive(Clone, Debug, PartialEq)]
pub struct Monitor {
    /// Stable identity.
    pub id: MonitorId,
    /// The name to show a person, different for each monitor of a list.
    pub name: String,
    /// The text `display.monitor` keeps to find it again ([`MonitorChoice::named`] reads it): a
    /// [`MonitorKey`], or the name of its device when it tells no model.
    pub setting: String,
    /// Whether this is the primary monitor.
    pub is_primary: bool,
    /// Top-left corner in the virtual desktop, physical pixels.
    pub position: (i32, i32),
    /// Current resolution, physical pixels.
    pub size: (u32, u32),
    /// The part not covered by taskbars and docks.
    pub work_area: PixelRect,
    /// Operating-system scale of this monitor.
    pub scale_factor: f64,
    /// Current refresh rate, when known.
    pub refresh_millihertz: Option<u32>,
    /// Every mode the monitor accepts in exclusive fullscreen.
    pub video_modes: Vec<VideoMode>,
    /// High dynamic range support.
    pub hdr: HdrSupport,
}

/// Refresh rate assumed for a monitor that does not report one.
const DEFAULT_REFRESH_MILLIHERTZ: u32 = 60_000; // fixed: 60 Hz, the common desktop rate
/// Depth assumed for a desktop mode that is not listed.
const DEFAULT_BIT_DEPTH: u8 = 32; // fixed: 8 bits per channel with alpha

impl Monitor {
    /// The mode the monitor is in now: its size and refresh rate, with the depth of the listed
    /// mode of that size when there is one.
    #[must_use]
    pub fn desktop_mode(&self) -> VideoMode {
        let refresh = self.refresh_millihertz;
        let listed = self
            .video_modes
            .iter()
            .find(|m| m.size == self.size && refresh.is_none_or(|r| r == m.refresh_millihertz));
        listed.copied().unwrap_or(VideoMode {
            size: self.size,
            refresh_millihertz: refresh.unwrap_or(DEFAULT_REFRESH_MILLIHERTZ),
            bit_depth: DEFAULT_BIT_DEPTH,
        })
    }
}

/// Which monitor a fullscreen request means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MonitorChoice {
    /// The monitor the window is on now.
    Current,
    /// The primary monitor.
    Primary,
    /// The n-th monitor of the current list.
    Index(usize),
    /// A monitor by identity.
    Id(MonitorId),
    /// The monitor a setting remembers: that one, or the only one of its model.
    Remembered(MonitorKey),
}

impl MonitorChoice {
    /// The choice `display.monitor` names: `current`, `primary`, the text a monitor is
    /// remembered by ([`Monitor::setting`]) or the name of its device.
    #[must_use]
    pub fn named(name: &str) -> Self {
        match name {
            "current" => Self::Current,
            "primary" => Self::Primary,
            name => MonitorKey::parse(name)
                .map_or_else(|| Self::Id(MonitorId::named(name)), Self::Remembered),
        }
    }
}

/// Which video mode an exclusive request means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VideoModeChoice {
    /// The mode the monitor is already in.
    Desktop,
    /// The highest resolution, then the highest refresh rate.
    Best,
    /// This exact mode.
    Specific(VideoMode),
}

/// How the window occupies the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowMode {
    /// A normal window with a border.
    Windowed,
    /// A normal window filling the work area of its monitor.
    Maximized,
    /// A borderless window covering a whole monitor at the desktop resolution.
    Borderless(MonitorChoice),
    /// The game owns the monitor and may change its resolution and refresh rate.
    Exclusive(MonitorChoice, VideoModeChoice),
}

/// The kind of a mode without its choices.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ModeKind {
    /// A normal window.
    Windowed,
    /// [`WindowMode::Maximized`].
    Maximized,
    /// [`WindowMode::Borderless`].
    Borderless,
    /// [`WindowMode::Exclusive`].
    Exclusive,
}

impl WindowMode {
    /// The mode `display.mode` names (`windowed`, `maximized`, `borderless`, `exclusive`) on the
    /// monitor `monitor`; [`WindowMode::Windowed`] for any other name.
    #[must_use]
    pub fn named(name: &str, monitor: MonitorChoice) -> Self {
        match name {
            "maximized" => Self::Maximized,
            "borderless" => Self::Borderless(monitor),
            "exclusive" => Self::Exclusive(monitor, VideoModeChoice::Desktop),
            _ => Self::Windowed,
        }
    }

    /// The kind of this mode. Kinds are ordered from the least to the most demanding, which is
    /// the reverse of the fallback ladder.
    #[must_use]
    pub fn kind(&self) -> ModeKind {
        match self {
            Self::Windowed => ModeKind::Windowed,
            Self::Maximized => ModeKind::Maximized,
            Self::Borderless(_) => ModeKind::Borderless,
            Self::Exclusive(..) => ModeKind::Exclusive,
        }
    }
}

/// What the platform can do, answered once and passed to the state machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DisplaySupport {
    /// Exclusive fullscreen exists (false on Wayland).
    pub exclusive: bool,
    /// Borderless fullscreen exists.
    pub borderless: bool,
    /// Maximising exists.
    pub maximized: bool,
    /// Kinds the platform has but refuses when asked.
    pub refused: Vec<ModeKind>,
}

impl DisplaySupport {
    /// Everything supported and nothing refused.
    #[must_use]
    pub fn all() -> Self {
        Self {
            exclusive: true,
            borderless: true,
            maximized: true,
            refused: Vec::new(),
        }
    }

    /// Whether the platform has this kind of mode at all.
    #[must_use]
    pub fn supports(&self, kind: ModeKind) -> bool {
        match kind {
            ModeKind::Exclusive => self.exclusive,
            ModeKind::Borderless => self.borderless,
            ModeKind::Maximized => self.maximized,
            ModeKind::Windowed => true,
        }
    }
}

impl Default for DisplaySupport {
    fn default() -> Self {
        Self::all()
    }
}

/// Why a request was not applied as asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FallbackReason {
    /// The platform has no such mode.
    ModeUnavailable,
    /// The monitor is gone or never existed (including an index out of range).
    MonitorNotFound,
    /// The monitor does not offer the video mode; `closest` is the nearest one it offers.
    VideoModeUnsupported {
        /// The nearest offered mode, if the monitor lists any.
        closest: Option<VideoMode>,
    },
    /// The system refused the request.
    Refused,
}

/// One step of the fallback ladder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FallbackStep {
    /// The mode before the step.
    pub from: WindowMode,
    /// The mode after the step.
    pub to: WindowMode,
    /// Why the step was taken.
    pub reason: FallbackReason,
}

/// Every step taken from the request to the applied mode, in order. Never empty.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fallback {
    /// What was asked.
    pub requested: WindowMode,
    /// The steps.
    pub steps: Vec<FallbackStep>,
}

impl Fallback {
    /// The reason of the first step: why the request could not be honoured as asked.
    #[must_use]
    pub fn reason(&self) -> Option<FallbackReason> {
        self.steps.first().map(|s| s.reason)
    }
}

/// The result of a request: the mode now in force (choices resolved to a monitor id and a
/// specific video mode) and, when it differs from the request, how it got there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Applied {
    /// The mode now in force.
    pub mode: WindowMode,
    /// The steps taken, if any.
    pub fallback: Option<Fallback>,
}
