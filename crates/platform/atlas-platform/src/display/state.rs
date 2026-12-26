//! The display state machine: the mode in force, the monitor list, and what the last request
//! became. Pure; a real backend and the fake display both feed it.

use super::ladder::resolve;
use super::select::primary;
use super::types::{
    Applied, DisplaySupport, Fallback, FallbackReason, FallbackStep, Monitor, MonitorChoice,
    MonitorId, WindowMode,
};

/// The display state of one window.
#[derive(Clone, Debug)]
pub struct DisplayState {
    mode: WindowMode,
    monitors: Vec<Monitor>,
    last: Option<Applied>,
    support: DisplaySupport,
    on: Option<MonitorId>,
}

impl DisplayState {
    /// A windowed window on the primary monitor of `monitors`.
    #[must_use]
    pub fn new(monitors: Vec<Monitor>) -> Self {
        let on = primary(&monitors).map(|m| m.id);
        Self {
            mode: WindowMode::Windowed,
            monitors,
            last: None,
            support: DisplaySupport::all(),
            on,
        }
    }

    /// The mode in force.
    #[must_use]
    pub fn mode(&self) -> WindowMode {
        self.mode
    }

    /// The monitors the platform reported last.
    #[must_use]
    pub fn monitors(&self) -> &[Monitor] {
        &self.monitors
    }

    /// The result of the last request or of the last forced change.
    #[must_use]
    pub fn last_applied(&self) -> Option<&Applied> {
        self.last.as_ref()
    }

    /// The monitor the window is on, if there is any monitor.
    #[must_use]
    pub fn current_monitor(&self) -> Option<MonitorId> {
        self.on
    }

    /// Asks for `mode` given what the platform supports. Never fails: the result says what was
    /// applied and, when it differs from the request, every step and reason.
    pub fn request(&mut self, mode: WindowMode, support: &DisplaySupport) -> Applied {
        self.support = support.clone();
        let applied = resolve(mode, &self.monitors, self.on, support);
        self.settle(&applied);
        applied
    }

    /// The monitor list changed (plugged, unplugged, resolution changed). Returns the change
    /// forced on the window, if any: a fullscreen window whose monitor vanished goes to
    /// `Borderless` on the primary monitor; an exclusive mode the monitor no longer offers goes
    /// to `Borderless` on it.
    pub fn monitors_changed(&mut self, monitors: Vec<Monitor>) -> Option<Applied> {
        self.monitors = monitors;
        let old = self.mode;
        let applied = match old {
            WindowMode::Borderless(MonitorChoice::Id(id))
            | WindowMode::Exclusive(MonitorChoice::Id(id), _)
                if !self.monitors.iter().any(|m| m.id == id) =>
            {
                Some(self.leave_vanished(old))
            }
            WindowMode::Exclusive(..) => {
                let again = resolve(old, &self.monitors, self.on, &self.support);
                again.fallback.is_some().then_some(again)
            }
            _ => None,
        };
        match &applied {
            Some(applied) => self.settle(applied),
            None => self.keep_monitor(),
        }
        applied
    }

    fn leave_vanished(&self, old: WindowMode) -> Applied {
        let to = WindowMode::Borderless(MonitorChoice::Primary);
        let onward = resolve(to, &self.monitors, None, &self.support);
        let mut steps = vec![FallbackStep {
            from: old,
            to: onward.mode,
            reason: FallbackReason::MonitorNotFound,
        }];
        // The onward steps start from `to`, which the first step already stands for.
        steps.extend(onward.fallback.into_iter().flat_map(|f| f.steps));
        Applied {
            mode: onward.mode,
            fallback: Some(Fallback {
                requested: old,
                steps,
            }),
        }
    }

    fn settle(&mut self, applied: &Applied) {
        self.mode = applied.mode;
        self.last = Some(applied.clone());
        match applied.mode {
            WindowMode::Borderless(MonitorChoice::Id(id))
            | WindowMode::Exclusive(MonitorChoice::Id(id), _) => self.on = Some(id),
            _ => self.keep_monitor(),
        }
    }

    /// A window that is not fullscreen stays where it was, unless its monitor is gone.
    fn keep_monitor(&mut self) {
        let here = self
            .on
            .filter(|id| self.monitors.iter().any(|m| m.id == *id));
        self.on = here.or_else(|| primary(&self.monitors).map(|m| m.id));
    }
}
