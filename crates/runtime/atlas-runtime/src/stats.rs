//! `--stats` of a run: the tick times, the zones over the budgets of the project's settings
//! (`profile.budgets`) and the last ticks over budget with their zone breakdown. The zones exist
//! only in a build with the `profile` feature; without it the tick times are still measured.

use std::collections::BTreeMap;
use std::time::Duration;

use atlas_profile::{Budgets, HitchRing, Trace};

/// Ticks over budget kept with their zone breakdown.
const HITCHES: usize = 8; // fixed: the last eight are enough to see a pattern

/// The figures of a run, one tick at a time.
#[derive(Debug)]
pub(crate) struct TickStats {
    budgets: Budgets,
    zones: bool,
    ticks: Vec<u64>,
    /// Per zone over budget: ticks over, the worst total and the budget, in nanoseconds.
    over: BTreeMap<String, (u64, u64, u64)>,
    ring: HitchRing,
}

impl TickStats {
    /// Figures against `budgets` (zone, milliseconds); `zones` says whether the build records
    /// profiler zones.
    pub(crate) fn new(budgets: &[(String, f64)], zones: bool) -> Self {
        let mut table = Budgets::default();
        for (name, ms) in budgets {
            let budget = Duration::try_from_secs_f64(ms / 1000.0).unwrap_or(Duration::MAX);
            table.insert(name.clone(), budget);
        }
        Self {
            budgets: table,
            zones,
            ticks: Vec::new(),
            over: BTreeMap::new(),
            ring: HitchRing::new(HITCHES),
        }
    }

    /// One tick: how long it took and the zones it recorded.
    pub(crate) fn record(&mut self, tick: u64, took: Duration, trace: &Trace) {
        self.ticks
            .push(u64::try_from(took.as_nanos()).unwrap_or(u64::MAX));
        for over in self.budgets.over(&trace.zone_stats()) {
            let entry = self.over.entry(over.name).or_insert((0, 0, over.budget_ns));
            entry.0 += 1;
            entry.1 = entry.1.max(over.spent_ns);
        }
        self.ring.push(tick, trace, &self.budgets);
    }

    /// The lines `--stats` prints: the tick times (fastest, median, slowest), then a line per
    /// zone over its budget, then the hitch ring.
    pub(crate) fn lines(&self) -> Vec<String> {
        let ms = |ns: u64| ns as f64 / 1e6;
        let mut sorted = self.ticks.clone();
        sorted.sort_unstable();
        let at = |i: usize| sorted.get(i).copied().unwrap_or(0);
        let mut out = vec![format!(
            "atlas run: stats {} ticks, tick ms fastest {:.3} median {:.3} slowest {:.3}",
            sorted.len(),
            ms(at(0)),
            ms(at(sorted.len() / 2)),
            ms(at(sorted.len().saturating_sub(1)))
        )];
        if !self.zones {
            out.push(
                "atlas run: stats zones not compiled in (build with the `profile` feature)"
                    .to_owned(),
            );
            return out;
        }
        for (name, (count, worst, budget)) in &self.over {
            out.push(format!(
                "atlas run: over budget {name} in {count} of {} ticks, worst {:.3} ms, budget {:.3} ms",
                sorted.len(),
                ms(*worst),
                ms(*budget)
            ));
        }
        out.extend(
            self.ring
                .dump()
                .lines()
                .map(|line| format!("atlas run: {line}")),
        );
        out
    }
}
