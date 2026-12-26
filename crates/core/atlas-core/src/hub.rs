//! Diagnostics hub: bounded ring, deduplication and sinks.

use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::{Diagnostic, Severity};

/// Destination for diagnostics (log file, Studio panel, crash report, ...).
pub trait DiagnosticSink: Send + Sync {
    /// Receives a diagnostic. Must not block or fail.
    fn report(&self, diagnostic: &Diagnostic);
}

#[derive(Default)]
struct Ring {
    entries: VecDeque<Diagnostic>,
    dropped: u64,
}

/// Diagnostics hub: keeps the latest ones in a bounded ring, merges repeats and notifies
/// sinks without blocking the reporter longer than necessary.
///
/// Sinks hear each new diagnostic and its repeats number 2, 4, 8, 16, ... (so an error per
/// frame does not flood a log file), always deterministically.
pub struct Diagnostics {
    capacity: usize,
    ring: Mutex<Ring>,
    sinks: Mutex<Vec<Box<dyn DiagnosticSink>>>,
}

impl Default for Diagnostics {
    fn default() -> Self {
        Self::new(1024)
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Diagnostics {
    /// Creates a hub that keeps at most `capacity` distinct diagnostics.
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            ring: Mutex::new(Ring::default()),
            sinks: Mutex::new(Vec::new()),
        }
    }

    /// Adds a sink.
    pub fn add_sink(&self, sink: Box<dyn DiagnosticSink>) {
        lock(&self.sinks).push(sink);
    }

    /// Records a diagnostic. If an identical one exists (same code, subject and location),
    /// only its counter is incremented.
    pub fn report(&self, mut diagnostic: Diagnostic) {
        diagnostic.count = 1;
        let notify = {
            let mut ring = lock(&self.ring);
            let existing = ring.entries.iter_mut().find(|e| {
                e.code == diagnostic.code
                    && e.subject == diagnostic.subject
                    && e.location == diagnostic.location
            });
            if let Some(entry) = existing {
                entry.count = entry.count.saturating_add(1);
                entry.count.is_power_of_two().then(|| entry.clone())
            } else {
                if ring.entries.len() >= self.capacity {
                    ring.entries.pop_front();
                    ring.dropped += 1;
                }
                ring.entries.push_back(diagnostic.clone());
                Some(diagnostic)
            }
        };
        if let Some(diagnostic) = notify {
            for sink in lock(&self.sinks).iter() {
                sink.report(&diagnostic);
            }
        }
    }

    /// Returns the stored diagnostics, oldest first.
    #[must_use]
    pub fn recent(&self) -> Vec<Diagnostic> {
        lock(&self.ring).entries.iter().cloned().collect()
    }

    /// Returns how many distinct stored diagnostics have at least the given severity.
    #[must_use]
    pub fn count_at_least(&self, severity: Severity) -> usize {
        lock(&self.ring)
            .entries
            .iter()
            .filter(|e| e.severity >= severity)
            .count()
    }

    /// Returns how many distinct diagnostics were dropped for lack of space.
    #[must_use]
    pub fn dropped(&self) -> u64 {
        lock(&self.ring).dropped
    }

    /// Empties the ring.
    pub fn clear(&self) {
        lock(&self.ring).entries.clear();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use super::{DiagnosticSink, Diagnostics};
    use crate::{define_errors, Diagnostic, Severity};

    define_errors! {
        HUB_REGISTRY;
        SLOW = "TEST", 1, Environment, Warning, "Slow thing `{what}`", "";
        BAD = "TEST", 2, Content, Error, "Bad thing `{what}`", "";
    }

    #[test]
    fn the_test_registry_is_valid() {
        crate::validate_registry(HUB_REGISTRY).unwrap();
    }

    fn slow(what: &str) -> Diagnostic {
        Diagnostic::new(&SLOW, &[("what", what.into())])
    }

    struct Counter(Arc<AtomicUsize>);

    impl DiagnosticSink for Counter {
        fn report(&self, _diagnostic: &Diagnostic) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }

    #[test]
    fn reports_are_kept_oldest_first() {
        let hub = Diagnostics::new(8);
        hub.report(slow("a").with_subject("1"));
        hub.report(Diagnostic::new(&BAD, &[("what", "b".into())]));
        let recent = hub.recent();
        assert_eq!(recent.len(), 2);
        assert_eq!(recent[0].code, SLOW.code);
        assert_eq!(recent[1].code, BAD.code);
    }

    #[test]
    fn identical_reports_are_merged_with_a_counter() {
        let hub = Diagnostics::new(8);
        for _ in 0..5 {
            hub.report(slow("a").with_subject("entity:7"));
        }
        hub.report(slow("a").with_subject("entity:8"));
        let recent = hub.recent();
        assert_eq!(recent.len(), 2, "different subject is a different entry");
        assert_eq!(recent[0].count, 5);
        assert_eq!(recent[1].count, 1);
    }

    #[test]
    fn sinks_hear_the_first_report_and_then_only_powers_of_two() {
        let calls = Arc::new(AtomicUsize::new(0));
        let hub = Diagnostics::new(8);
        hub.add_sink(Box::new(Counter(Arc::clone(&calls))));
        for _ in 0..9 {
            hub.report(slow("a"));
        }
        // counts 1, 2, 4 and 8
        assert_eq!(calls.load(Ordering::Relaxed), 4);
    }

    #[test]
    fn the_ring_is_bounded_and_counts_what_it_dropped() {
        let hub = Diagnostics::new(3);
        for i in 0..5 {
            hub.report(slow("a").with_subject(format!("s{i}")));
        }
        let recent = hub.recent();
        assert_eq!(recent.len(), 3);
        assert_eq!(recent[0].subject.as_deref(), Some("s2"));
        assert_eq!(hub.dropped(), 2);
    }

    #[test]
    fn counts_by_severity_and_clear() {
        let hub = Diagnostics::new(8);
        hub.report(slow("a"));
        hub.report(Diagnostic::new(&BAD, &[("what", "b".into())]));
        assert_eq!(hub.count_at_least(Severity::Warning), 2);
        assert_eq!(hub.count_at_least(Severity::Error), 1);
        assert_eq!(hub.count_at_least(Severity::Fatal), 0);
        hub.clear();
        assert!(hub.recent().is_empty());
        assert_eq!(hub.count_at_least(Severity::Info), 0);
    }

    #[test]
    fn the_hub_can_be_shared_between_threads() {
        let hub = Arc::new(Diagnostics::new(64));
        let handles: Vec<_> = (0..4)
            .map(|t| {
                let hub = Arc::clone(&hub);
                std::thread::spawn(move || {
                    for i in 0..10 {
                        hub.report(slow("a").with_subject(format!("{t}-{i}")));
                    }
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
        assert_eq!(hub.recent().len(), 40);
    }
}
