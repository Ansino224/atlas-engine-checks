//! System groups: a named set of systems that can be ordered against other groups, enabled or
//! disabled as a whole, and given one cadence.

use crate::system::Name;

/// A named group of systems (see [`System::in_group`](crate::System::in_group)).
///
/// The members keep the order the schedule gives them. Between groups, every member of a group
/// that comes [`before`](SystemGroup::before) another runs before every member of that other
/// group, whatever the priorities. Disabling a group ([`Simulation::set_group_enabled`]) stops its
/// members from running; their place in the order does not change, so the other systems run as
/// they would without them.
///
/// [`Simulation::set_group_enabled`]: crate::Simulation::set_group_enabled
#[derive(Debug)]
pub struct SystemGroup {
    pub(crate) name: Name,
    pub(crate) before: Vec<Name>,
    pub(crate) after: Vec<Name>,
    pub(crate) every: u32,
    pub(crate) enabled: bool,
}

impl SystemGroup {
    /// Creates an enabled group that runs every tick.
    #[must_use]
    pub fn new(name: impl Into<Name>) -> Self {
        Self {
            name: name.into(),
            before: Vec::new(),
            after: Vec::new(),
            every: 1,
            enabled: true,
        }
    }

    /// The name of the group.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Every member runs before every member of the group called `name`. An unknown name is an
    /// error when the schedule is built.
    #[must_use]
    pub fn before(mut self, name: impl Into<Name>) -> Self {
        self.before.push(name.into());
        self
    }

    /// Every member runs after every member of the group called `name` (see
    /// [`SystemGroup::before`]).
    #[must_use]
    pub fn after(mut self, name: impl Into<Name>) -> Self {
        self.after.push(name.into());
        self
    }

    /// Runs the members every `ticks` ticks (0 is treated as 1). A member's period is its own
    /// [`every`](crate::System::every) times this one, its phase is its own, and its `dt` is
    /// the time since its last run (that period when it runs on time).
    #[must_use]
    pub fn every(mut self, ticks: u32) -> Self {
        self.every = ticks.max(1);
        self
    }
}
