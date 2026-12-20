//! The fallback ladder: `Exclusive` to `Borderless` on the same monitor, `Borderless` to
//! `Maximized`, `Maximized` to `Windowed`. Every step is reported; the end is always valid.

use super::select::{select_monitor, select_video_mode};
use super::types::{
    Applied, DisplaySupport, Fallback, FallbackReason, FallbackStep, Monitor, MonitorChoice,
    MonitorId, VideoModeChoice, WindowMode,
};

/// Resolves `requested` against the monitors the platform has now. `current` is the monitor the
/// window is on. The returned mode names its monitor by id and its video mode explicitly.
#[must_use]
pub fn resolve(
    requested: WindowMode,
    monitors: &[Monitor],
    current: Option<MonitorId>,
    support: &DisplaySupport,
) -> Applied {
    let mut steps: Vec<FallbackStep> = Vec::new();
    let mut mode = requested;
    let mut step = |from: WindowMode, to: WindowMode, reason: FallbackReason| {
        steps.push(FallbackStep { from, to, reason });
        to
    };

    let named = |choice| select_monitor(monitors, choice, current);

    // Exclusive: the monitor, then the platform, then the video mode.
    if let WindowMode::Exclusive(choice, video) = mode {
        match named(choice) {
            None => mode = step(mode, WindowMode::Windowed, FallbackReason::MonitorNotFound),
            Some((monitor, missing)) => {
                let on = MonitorChoice::Id(monitor.id);
                if let Some(reason) = missing {
                    mode = step(mode, WindowMode::Exclusive(on, video), reason);
                }
                if let Some(reason) = blocked(support, mode) {
                    mode = step(mode, WindowMode::Borderless(on), reason);
                } else {
                    match select_video_mode(monitor, video) {
                        Ok(found) => {
                            mode = WindowMode::Exclusive(on, VideoModeChoice::Specific(found));
                        }
                        Err(reason) => mode = step(mode, WindowMode::Borderless(on), reason),
                    }
                }
            }
        }
    }

    // Borderless: the monitor, then the platform.
    if let WindowMode::Borderless(choice) = mode {
        match named(choice) {
            None => mode = step(mode, WindowMode::Windowed, FallbackReason::MonitorNotFound),
            Some((monitor, missing)) => {
                let on = MonitorChoice::Id(monitor.id);
                if let Some(reason) = missing {
                    mode = step(mode, WindowMode::Borderless(on), reason);
                }
                if let Some(reason) = blocked(support, mode) {
                    mode = step(mode, WindowMode::Maximized, reason);
                } else {
                    mode = WindowMode::Borderless(on);
                }
            }
        }
    }

    // Maximized needs a monitor to fill and the platform to allow it.
    if mode == WindowMode::Maximized {
        if monitors.is_empty() {
            mode = step(mode, WindowMode::Windowed, FallbackReason::MonitorNotFound);
        } else if let Some(reason) = blocked(support, mode) {
            mode = step(mode, WindowMode::Windowed, reason);
        }
    }

    let fallback = (!steps.is_empty()).then_some(Fallback { requested, steps });
    Applied { mode, fallback }
}

fn blocked(support: &DisplaySupport, mode: WindowMode) -> Option<FallbackReason> {
    let kind = mode.kind();
    if !support.supports(kind) {
        Some(FallbackReason::ModeUnavailable)
    } else if support.refused.contains(&kind) {
        Some(FallbackReason::Refused)
    } else {
        None
    }
}
