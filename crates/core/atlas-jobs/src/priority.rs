//! Priorities of queued tasks.

/// How soon a queued task should start. Among tasks that are queued and not yet started, a
/// higher priority starts first; equal priorities start in submission order.
///
/// A priority only changes the order of starting. A waiter still promotes the task it waits
/// for whatever its priority, and a result never depends on it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Priority {
    /// Starts before every queued `Normal` and `Low` task.
    High,
    /// The default: what `submit` and `add` use.
    #[default]
    Normal,
    /// Starts after every queued `High` and `Normal` task.
    Low,
}

/// How many priorities there are: the queues of a lane.
pub(crate) const RANKS: usize = 3; // fixed: one queue per Priority variant

impl Priority {
    /// The position of this priority in start order: 0 starts first. Equal ranks keep the order
    /// they were queued in.
    #[must_use]
    pub(crate) fn rank(self) -> usize {
        match self {
            Self::High => 0,
            Self::Normal => 1,
            Self::Low => 2,
        }
    }
}
