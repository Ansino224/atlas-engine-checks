//! Choosing a monitor and a video mode from the user's choices. Pure.

use super::types::{
    FallbackReason, Monitor, MonitorChoice, MonitorId, MonitorKey, VideoMode, VideoModeChoice,
};

/// The primary monitor: the flagged one, else the first.
#[must_use]
pub fn primary(monitors: &[Monitor]) -> Option<&Monitor> {
    monitors
        .iter()
        .find(|m| m.is_primary)
        .or_else(|| monitors.first())
}

/// The monitor `key` remembers: that one on its socket, else the only one of its model (another
/// cable gives it another path). Two of that model are a doubt, and none is taken.
fn remembered(monitors: &[Monitor], key: MonitorKey) -> Option<&Monitor> {
    let keyed = |m: &Monitor| MonitorKey::parse(&m.setting);
    let itself = monitors.iter().find(|m| keyed(m) == Some(key));
    itself.or_else(|| {
        let of_model = |m: &&Monitor| keyed(m).is_some_and(|k| k.model == key.model);
        let mut same = monitors.iter().filter(of_model);
        same.next().filter(|_| same.next().is_none())
    })
}

/// Picks a monitor. `current` is the monitor the window is on. A choice that names nothing
/// that exists gives the primary monitor and [`FallbackReason::MonitorNotFound`]; `None` only
/// when there is no monitor at all.
#[must_use]
pub fn select_monitor(
    monitors: &[Monitor],
    choice: MonitorChoice,
    current: Option<MonitorId>,
) -> Option<(&Monitor, Option<FallbackReason>)> {
    let found = match choice {
        MonitorChoice::Primary => return primary(monitors).map(|m| (m, None)),
        MonitorChoice::Current => match current {
            // A window with no monitor yet is on the primary one, and that is not a fallback.
            None => return primary(monitors).map(|m| (m, None)),
            Some(id) => monitors.iter().find(|m| m.id == id),
        },
        MonitorChoice::Index(n) => monitors.get(n),
        MonitorChoice::Id(id) => monitors.iter().find(|m| m.id == id),
        MonitorChoice::Remembered(key) => remembered(monitors, key),
    };
    match found {
        Some(monitor) => Some((monitor, None)),
        None => primary(monitors).map(|m| (m, Some(FallbackReason::MonitorNotFound))),
    }
}

fn area(size: (u32, u32)) -> u64 {
    u64::from(size.0) * u64::from(size.1)
}

fn rank(m: &VideoMode) -> (u64, u32, u8) {
    (area(m.size), m.refresh_millihertz, m.bit_depth)
}

/// The highest resolution, then the highest refresh rate, then the deepest colour.
#[must_use]
pub fn best_mode(modes: &[VideoMode]) -> Option<VideoMode> {
    modes.iter().copied().max_by_key(rank)
}

/// The offered mode nearest to `wanted`: smallest difference in pixel count, then in refresh
/// rate, then in depth; ties go to the higher mode.
#[must_use]
pub fn closest_mode(modes: &[VideoMode], wanted: VideoMode) -> Option<VideoMode> {
    modes.iter().copied().min_by_key(|m| {
        (
            area(m.size).abs_diff(area(wanted.size)),
            m.refresh_millihertz.abs_diff(wanted.refresh_millihertz),
            m.bit_depth.abs_diff(wanted.bit_depth),
            std::cmp::Reverse(rank(m)),
        )
    })
}

/// Picks a video mode of `monitor`.
///
/// # Errors
/// [`FallbackReason::VideoModeUnsupported`] with the closest offered mode, when a specific mode
/// is not offered.
pub fn select_video_mode(
    monitor: &Monitor,
    choice: VideoModeChoice,
) -> Result<VideoMode, FallbackReason> {
    match choice {
        VideoModeChoice::Desktop => Ok(monitor.desktop_mode()),
        VideoModeChoice::Best => {
            Ok(best_mode(&monitor.video_modes).unwrap_or_else(|| monitor.desktop_mode()))
        }
        VideoModeChoice::Specific(mode)
            if monitor.video_modes.contains(&mode) || mode == monitor.desktop_mode() =>
        {
            Ok(mode)
        }
        VideoModeChoice::Specific(mode) => Err(FallbackReason::VideoModeUnsupported {
            closest: closest_mode(&monitor.video_modes, mode),
        }),
    }
}
