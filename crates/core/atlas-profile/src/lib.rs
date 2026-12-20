//! Zone profiler: `zone!`, `counter!` and `frame_mark!` over a small in-process recorder that
//! exports Chrome trace JSON (which Perfetto and `chrome://tracing` open).
//!
//! Three levels of cost:
//! - **Feature `enabled` off (default):** every macro expands to nothing. No code, no data.
//! - **Feature on, no capture running:** a zone costs one relaxed atomic load.
//! - **Capture running:** a zone takes two clock reads and one push into a buffer of its own
//!   thread, with no lock; the buffer goes to the collector in batches through a channel (see
//!   `recorder`).
//!
//! On top of the events: [`Trace::zone_tree`] nests the zones per thread, [`Budgets`] holds the
//! milliseconds a project allows each zone, and [`HitchRing`] keeps the last frames that went
//! over them with their zone breakdown.
//!
//! Profiling only observes: nothing here feeds back into a simulation, so a simulation's state
//! never depends on whether it was profiled. Timestamps are wall-clock and therefore differ
//! between runs by nature.
//!
//! ```
//! use atlas_profile::{counter, frame_mark, zone};
//!
//! fn tick(entities: usize) {
//!     zone!("tick");
//!     counter!("entities", entities);
//!     frame_mark!();
//! }
//! tick(10); // with the feature off this compiles to nothing; with it on and no capture, almost
//! ```

mod budget;
#[cfg(test)]
mod budget_tests;
pub mod errors;

#[cfg(feature = "enabled")]
mod recorder;
mod trace;

pub use budget::{Budgets, Hitch, HitchRing, OverBudget};
pub use trace::{Event, EventKind, Trace, ZoneNode, ZoneStat};

/// Numbers a counter can be given without a cast at the call site (`counter!("n", len)`).
pub trait CounterValue {
    /// The value as a float; integers beyond 2^53 lose precision, which is fine for a plot.
    fn to_f64(self) -> f64;
}

macro_rules! counter_value_lossless {
    ($($t:ty),+) => {$(
        impl CounterValue for $t {
            fn to_f64(self) -> f64 {
                f64::from(self)
            }
        }
    )+};
}

macro_rules! counter_value_lossy {
    ($($t:ty),+) => {$(
        impl CounterValue for $t {
            fn to_f64(self) -> f64 {
                self as f64
            }
        }
    )+};
}

counter_value_lossless!(u8, u16, u32, i8, i16, i32, f32, f64);
counter_value_lossy!(u64, i64, usize, isize);

use atlas_core::Result;

/// Whether the crate was built with the `enabled` feature (otherwise nothing is recorded).
pub const ENABLED: bool = cfg!(feature = "enabled");

/// A running capture. Dropping it without calling [`Capture::finish`] discards what was
/// recorded.
#[derive(Debug)]
pub struct Capture {
    _private: (),
}

impl Capture {
    /// Starts recording with room for `events_per_thread` events in each thread's buffer
    /// (further events are counted as dropped, never allocated).
    ///
    /// # Errors
    /// `ATL-PROFILE-0001` if the crate was built without the `enabled` feature;
    /// `ATL-PROFILE-0002` if another capture is already running.
    pub fn start(events_per_thread: usize) -> Result<Self> {
        #[cfg(feature = "enabled")]
        {
            recorder::start(events_per_thread)?;
            Ok(Self { _private: () })
        }
        #[cfg(not(feature = "enabled"))]
        {
            let _ = events_per_thread;
            Err(atlas_core::err!(errors::DISABLED))
        }
    }

    /// Everything recorded since the start or the previous drain, sorted by start time; the
    /// capture keeps running and the capacity of each thread counts again from zero. A zone
    /// lands in the drain after it ends on its thread's outermost level.
    #[must_use]
    pub fn drain(&self) -> Trace {
        #[cfg(feature = "enabled")]
        {
            recorder::drain()
        }
        #[cfg(not(feature = "enabled"))]
        {
            Trace::default()
        }
    }

    /// Stops recording and returns everything captured, sorted by start time.
    #[must_use]
    pub fn finish(self) -> Trace {
        #[cfg(feature = "enabled")]
        {
            let trace = recorder::stop();
            std::mem::forget(self);
            trace
        }
        #[cfg(not(feature = "enabled"))]
        {
            Trace::default()
        }
    }
}

#[cfg(feature = "enabled")]
impl Drop for Capture {
    fn drop(&mut self) {
        drop(recorder::stop());
    }
}

/// Guard of a running zone: records its duration when dropped. Use [`zone!`].
#[cfg(feature = "enabled")]
#[must_use = "a zone ends when the guard is dropped"]
pub struct ZoneGuard {
    name: &'static str,
    start_ns: u64,
    depth: u16,
}

/// Starts a zone (used by [`zone!`]).
#[cfg(feature = "enabled")]
#[must_use]
pub fn enter(name: &'static str) -> Option<ZoneGuard> {
    recorder::is_active().then(|| ZoneGuard {
        name,
        depth: recorder::open_zone(),
        start_ns: recorder::now_ns(),
    })
}

#[cfg(feature = "enabled")]
impl Drop for ZoneGuard {
    fn drop(&mut self) {
        let end = recorder::now_ns();
        recorder::close_zone(
            Event {
                name: self.name,
                thread: 0,
                start_ns: self.start_ns,
                depth: self.depth,
                kind: EventKind::Zone {
                    duration_ns: end.saturating_sub(self.start_ns),
                },
            },
            end,
        );
    }
}

/// Records a counter sample (used by [`counter!`]).
#[cfg(feature = "enabled")]
pub fn counter(name: &'static str, value: f64) {
    if recorder::is_active() {
        recorder::record(Event {
            name,
            thread: 0,
            start_ns: recorder::now_ns(),
            depth: 0,
            kind: EventKind::Counter { value },
        });
    }
}

/// Records a frame mark (used by [`frame_mark!`]).
#[cfg(feature = "enabled")]
pub fn frame_mark() {
    if recorder::is_active() {
        recorder::record(Event {
            name: "frame",
            thread: 0,
            start_ns: recorder::now_ns(),
            depth: 0,
            kind: EventKind::Frame,
        });
    }
}

/// `zone!(name)` times the rest of the enclosing block as a named zone; `zone!(name, expr)`
/// times `expr` and gives its value (a `return` or `?` inside it leaves the enclosing function
/// as usual). `name` must be a `&'static str`.
#[cfg(feature = "enabled")]
#[macro_export]
macro_rules! zone {
    ($name:expr) => {
        let _atlas_zone_guard = $crate::enter($name);
    };
    ($name:expr, $body:expr) => {{
        let _atlas_zone_guard = $crate::enter($name);
        $body
    }};
}

/// Times a zone (feature off: `zone!(name)` expands to nothing and `zone!(name, expr)` to
/// `expr`).
#[cfg(not(feature = "enabled"))]
#[macro_export]
macro_rules! zone {
    ($name:expr) => {};
    ($name:expr, $body:expr) => {
        $body
    };
}

/// Records the value of a named counter at this moment.
#[cfg(feature = "enabled")]
#[macro_export]
macro_rules! counter {
    ($name:expr, $value:expr) => {
        $crate::counter($name, $crate::CounterValue::to_f64($value))
    };
}

/// Records a counter (feature off: the value is type-checked but never evaluated).
#[cfg(not(feature = "enabled"))]
#[macro_export]
macro_rules! counter {
    ($name:expr, $value:expr) => {
        if false {
            let _ = $crate::CounterValue::to_f64($value);
        }
    };
}

/// Marks the end of a frame or tick.
#[cfg(feature = "enabled")]
#[macro_export]
macro_rules! frame_mark {
    () => {
        $crate::frame_mark()
    };
}

/// Marks the end of a frame or tick (feature off: expands to nothing).
#[cfg(not(feature = "enabled"))]
#[macro_export]
macro_rules! frame_mark {
    () => {};
}

#[cfg(test)]
mod disabled_tests {
    #[cfg(not(feature = "enabled"))]
    #[test]
    fn nothing_is_recorded_a_counter_value_is_not_evaluated_and_starting_says_why() {
        use std::cell::Cell;

        use crate::{Capture, ENABLED};
        assert!(!std::hint::black_box(ENABLED));
        let evaluated = Cell::new(false);
        zone!("ignored");
        counter!("never evaluated", {
            evaluated.set(true);
            1_u32
        });
        frame_mark!();
        assert!(
            !evaluated.get(),
            "the value must be type-checked but not evaluated"
        );
        let error = Capture::start(16).unwrap_err().to_string();
        assert!(error.contains("PROFILE-0001"), "{error}");
        assert!(Capture::start(16).is_err());
    }

    /// A `const fn` cannot call the recorder, so it compiles only if the zones expand to no code.
    #[cfg(not(feature = "enabled"))]
    const fn zoned(x: u32) -> u32 {
        zone!("compiled out");
        zone!("compiled out too", x + 1)
    }

    #[cfg(not(feature = "enabled"))]
    #[test]
    fn zones_compile_out_when_feature_off() {
        const VALUE: u32 = zoned(1);
        assert_eq!(VALUE, 2, "the expression of a zone is still evaluated");
        assert_eq!(std::hint::black_box(zoned(4)), 5);
        assert!(
            crate::Capture::start(8).is_err(),
            "no capture without the feature"
        );
    }

    #[test]
    fn the_registry_is_valid() {
        atlas_core::validate_registry(crate::errors::REGISTRY).unwrap();
    }
}
