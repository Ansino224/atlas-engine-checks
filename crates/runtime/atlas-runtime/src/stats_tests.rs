//! `--stats` of a run: tick times, the systems over their budget and the hitch ring.

use std::time::Duration;

use atlas_profile::{Event, EventKind, Trace};

use crate::stats::TickStats;

fn system(name: &'static str, micros: u64) -> Trace {
    Trace::from_parts(
        vec![Event {
            name,
            thread: 1,
            start_ns: 0,
            depth: 0,
            kind: EventKind::Zone {
                duration_ns: micros * 1000,
            },
        }],
        0,
        vec![(1, "main".to_owned())],
    )
}

#[test]
fn runner_stats_reports_over_budget_systems() {
    let budgets = [("drift".to_owned(), 1.0), ("propagate".to_owned(), 5.0)];
    let mut stats = TickStats::new(&budgets, true);
    for (tick, micros) in [(1, 500), (2, 3000), (3, 2000)] {
        stats.record(
            tick,
            Duration::from_micros(micros + 100),
            &system("drift", micros),
        );
    }
    let lines = stats.lines();
    assert!(
        lines[0].starts_with(
            "atlas run: stats 3 ticks, tick ms fastest 0.600 median 2.100 slowest 3.100"
        ),
        "{lines:?}"
    );
    assert!(
        lines.contains(
            &"atlas run: over budget drift in 2 of 3 ticks, worst 3.000 ms, budget 1.000 ms"
                .to_owned()
        ),
        "{lines:?}"
    );
    assert!(
        !lines.iter().any(|l| l.contains("over budget propagate")),
        "{lines:?}"
    );
    assert!(
        lines.iter().any(|l| l.contains("hitch frame 2")),
        "{lines:?}"
    );
    assert!(
        lines.iter().any(|l| l.contains("hitch frame 3")),
        "{lines:?}"
    );
    assert!(
        !lines.iter().any(|l| l.contains("hitch frame 1")),
        "{lines:?}"
    );

    let off = TickStats::new(&budgets, false).lines();
    assert!(
        off.iter().any(|l| l.contains("zones not compiled in")),
        "{off:?}"
    );
}
