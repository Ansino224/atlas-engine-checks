//! Budgets per zone and the ring of the last frames that went over them.
//!
//! A project names the milliseconds it allows a zone (`ui.layout = 2`, a system by its name);
//! the tools compare each frame's zone totals with them. A frame with a zone over its budget is
//! a hitch: [`HitchRing`] keeps the last few with their zone tree, so a rare stall can be read
//! after the fact without a capture started by hand.

use std::collections::{BTreeMap, VecDeque};
use std::fmt::Write as _;
use std::time::Duration;

use crate::{Trace, ZoneNode, ZoneStat};

/// The time each named zone may take in one frame.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Budgets {
    entries: BTreeMap<String, u64>,
}

/// A zone whose total in one frame passed its budget.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OverBudget {
    /// Zone name.
    pub name: String,
    /// Its budget in nanoseconds.
    pub budget_ns: u64,
    /// What it took in the frame (all its runs), in nanoseconds.
    pub spent_ns: u64,
}

impl Budgets {
    /// Sets the budget of the zone `name` (replacing an earlier one).
    pub fn insert(&mut self, name: impl Into<String>, budget: Duration) {
        let ns = u64::try_from(budget.as_nanos()).unwrap_or(u64::MAX);
        self.entries.insert(name.into(), ns);
    }

    /// Number of zones with a budget.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether no zone has a budget.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The zones of one frame's statistics that took longer than their budget, by name.
    #[must_use]
    pub fn over(&self, stats: &[ZoneStat]) -> Vec<OverBudget> {
        let mut out: Vec<OverBudget> = stats
            .iter()
            .filter_map(|stat| {
                let budget = *self.entries.get(stat.name)?;
                (stat.total_ns > budget).then(|| OverBudget {
                    name: stat.name.to_owned(),
                    budget_ns: budget,
                    spent_ns: stat.total_ns,
                })
            })
            .collect();
        out.sort_by(|a, b| a.name.cmp(&b.name));
        out
    }
}

/// A frame that went over a budget.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hitch {
    /// The frame (or tick) number the caller gave.
    pub frame: u64,
    /// The zones over their budget.
    pub over: Vec<OverBudget>,
    /// The whole zone tree of the frame.
    pub zones: Vec<ZoneNode>,
}

/// The last frames over budget, oldest first, at most `capacity` of them.
#[derive(Clone, Debug)]
pub struct HitchRing {
    capacity: usize,
    hitches: VecDeque<Hitch>,
}

impl HitchRing {
    /// A ring that keeps the last `capacity` hitches (at least one).
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        let capacity = capacity.max(1);
        Self {
            capacity,
            hitches: VecDeque::with_capacity(capacity),
        }
    }

    /// How many hitches it keeps.
    #[must_use]
    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// Checks one frame (`trace` holds only that frame) against `budgets` and keeps it when a
    /// zone went over, forgetting the oldest hitch when full. Returns whether it was kept.
    pub fn push(&mut self, frame: u64, trace: &Trace, budgets: &Budgets) -> bool {
        let over = budgets.over(&trace.zone_stats());
        if over.is_empty() {
            return false;
        }
        if self.hitches.len() == self.capacity {
            self.hitches.pop_front();
        }
        self.hitches.push_back(Hitch {
            frame,
            over,
            zones: trace.zone_tree(),
        });
        true
    }

    /// The hitches kept, oldest first.
    pub fn hitches(&self) -> impl Iterator<Item = &Hitch> {
        self.hitches.iter()
    }

    /// The hitches as text, oldest first: per hitch a line `hitch frame N: zone X ms over B
    /// ms, ...`, then its zone tree indented by depth with milliseconds (total and self).
    #[must_use]
    pub fn dump(&self) -> String {
        let mut out = String::new();
        for hitch in &self.hitches {
            let _ = write!(out, "hitch frame {}:", hitch.frame);
            for (i, over) in hitch.over.iter().enumerate() {
                let _ = write!(
                    out,
                    "{} {} {:.3} ms over {:.3} ms",
                    if i == 0 { "" } else { "," },
                    over.name,
                    over.spent_ns as f64 / 1e6,
                    over.budget_ns as f64 / 1e6
                );
            }
            out.push('\n');
            for node in &hitch.zones {
                let label = format!(
                    "{:indent$}{}",
                    "",
                    node.name,
                    indent = 2 + 2 * usize::from(node.depth)
                );
                let _ = writeln!(
                    out,
                    "{label:<46}{:>12.3}{:>12.3}",
                    node.total_ns as f64 / 1e6,
                    node.self_ns as f64 / 1e6
                );
            }
        }
        out
    }
}
