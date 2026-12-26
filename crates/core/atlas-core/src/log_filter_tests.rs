//! Tests of the log filter, the levels and the engine's own log macros (LOG-1).

use std::fmt;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use crate::{
    is_category_name, BootConfig, ErrorCode, LogFilter, LogLine, LogSink, Logger, Route, Severity,
};

/// A sink that keeps every line it hears with its route.
#[derive(Clone, Default)]
struct Kept(Arc<Mutex<Vec<(LogLine, Route)>>>);

impl LogSink for Kept {
    fn write(&self, line: &LogLine, route: Route) {
        if let Ok(mut lines) = self.0.lock() {
            lines.push((line.clone(), route));
        }
    }
}

impl Kept {
    fn lines(&self) -> Vec<(LogLine, Route)> {
        self.0.lock().map(|l| l.clone()).unwrap_or_default()
    }
}

/// A value whose `Display` counts how often it is formatted.
struct Counted(Arc<AtomicUsize>);

impl fmt::Display for Counted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fetch_add(1, Ordering::Relaxed);
        f.write_str("counted")
    }
}

fn code(text: &str) -> ErrorCode {
    ErrorCode::parse(text).unwrap()
}

#[test]
fn levels_order_trace_to_fatal() {
    use Severity::{Debug, Error, Fatal, Info, Trace, Warning};
    assert!(Trace < Debug && Debug < Info && Info < Warning && Warning < Error && Error < Fatal);
    assert_eq!(Severity::ALL, [Trace, Debug, Info, Warning, Error, Fatal]);
    assert_eq!(Fatal.filtered(), Error);
    assert_eq!(Error.filtered(), Error);
    assert_eq!(Trace.filtered(), Trace);
}

#[test]
fn level_names_round_trip() {
    let names: Vec<_> = Severity::ALL.iter().map(|l| l.name()).collect();
    assert_eq!(
        names,
        ["trace", "debug", "info", "warning", "error", "fatal"]
    );
    for level in Severity::ALL {
        assert_eq!(Severity::from_name(level.name()), Some(level));
    }
    assert_eq!(Severity::from_name("warn"), None);
    assert_eq!(Severity::from_name("INFO"), None);
    assert_eq!(Severity::from_name(""), None);
    // A filter level stops at `error`; `off` and `fatal` are refused.
    assert_eq!(LogFilter::parse_level("debug").unwrap(), Severity::Debug);
    assert_eq!(LogFilter::parse_level(" error ").unwrap(), Severity::Error);
    assert!(LogFilter::parse_level("off").is_err());
    assert!(LogFilter::parse_level("fatal").is_err());
    assert!(LogFilter::parse_level("loud").is_err());
}

#[test]
fn a_filtered_message_is_never_formatted() {
    let calls = Arc::new(AtomicUsize::new(0));
    let sink = Kept::default();
    let logger = Logger::new(LogFilter::new(Severity::Info), "run", sink.clone());
    crate::debug!(logger, "render", "{}", Counted(Arc::clone(&calls)));
    crate::trace!(logger, "render", "{}", Counted(Arc::clone(&calls)));
    assert_eq!(
        calls.load(Ordering::Relaxed),
        0,
        "a dropped line is formatted"
    );
    assert!(sink.lines().is_empty());
    // A category kept below the floor of the rest is formatted once.
    logger.set_filter(
        LogFilter::new(Severity::Warning)
            .with_category("render", Severity::Debug)
            .unwrap(),
    );
    crate::info!(logger, "physics", "{}", Counted(Arc::clone(&calls)));
    assert_eq!(calls.load(Ordering::Relaxed), 0);
    crate::debug!(logger, "render", "{}", Counted(Arc::clone(&calls)));
    assert_eq!(calls.load(Ordering::Relaxed), 1);
    let lines = sink.lines();
    assert_eq!(lines.len(), 1);
    let (line, route) = &lines[0];
    assert_eq!(*route, Route::Keep);
    assert_eq!(line.level, Severity::Debug);
    assert_eq!(line.category, "render");
    assert_eq!(line.message, "counted");
    assert_eq!(line.source, "run");
}

#[test]
fn the_floor_is_the_lowest_level_any_rule_keeps() {
    let filter = LogFilter::new(Severity::Warning);
    assert_eq!(filter.floor(), Severity::Warning);
    let filter = filter.with_category("game.ai", Severity::Trace).unwrap();
    assert_eq!(filter.floor(), Severity::Trace);
    let filter = LogFilter::new(Severity::Info)
        .with_category("phys", Severity::Error)
        .unwrap();
    assert_eq!(filter.floor(), Severity::Info);
    let logger = Logger::new(filter, "run", Kept::default());
    assert!(!logger.above_floor(Severity::Debug));
    assert!(logger.above_floor(Severity::Info));
    assert!(logger.above_floor(Severity::Fatal));
}

#[test]
fn the_longest_category_prefix_wins() {
    let filter = LogFilter::new(Severity::Info)
        .with_category("game", Severity::Warning)
        .unwrap()
        .with_category("game.ai", Severity::Debug)
        .unwrap();
    assert_eq!(filter.level_for("game.ai.path"), Severity::Debug);
    assert_eq!(filter.level_for("game.ai"), Severity::Debug);
    assert_eq!(filter.level_for("game.aim"), Severity::Warning);
    assert_eq!(filter.level_for("game"), Severity::Warning);
    assert_eq!(filter.level_for("gameplay"), Severity::Info);
    assert_eq!(filter.level_for("level"), Severity::Info);
    assert_eq!(
        filter.route(Severity::Debug, "game.ai.path", None),
        Route::Keep
    );
    assert_eq!(filter.route(Severity::Info, "game.net", None), Route::Drop);
    assert_eq!(
        filter.route(Severity::Warning, "game.net", None),
        Route::Keep
    );
    assert_eq!(filter.route(Severity::Info, "render", None), Route::Keep);
    assert_eq!(filter.route(Severity::Debug, "render", None), Route::Drop);
    // A second rule for the same name replaces the first.
    let filter = filter.with_category("game", Severity::Error).unwrap();
    assert_eq!(filter.categories().len(), 2);
    assert_eq!(filter.level_for("game.net"), Severity::Error);
}

#[test]
fn category_names_are_checked() {
    for good in ["phys", "game.ai", "a_b.c9", "x"] {
        assert!(is_category_name(good), "{good}");
    }
    let long = "a".repeat(33);
    for bad in [
        "",
        "Game",
        "game..ai",
        ".game",
        "game.",
        "ga me",
        long.as_str(),
    ] {
        assert!(!is_category_name(bad), "{bad}");
        assert!(LogFilter::default()
            .with_category(bad, Severity::Info)
            .is_err());
    }
    assert!(is_category_name(&"a".repeat(32)));
}

#[test]
fn a_muted_error_is_kept_hidden_not_dropped() {
    let muted = code("ATL-PROJECT-0036");
    let filter = LogFilter::new(Severity::Info).with_mute(muted);
    assert_eq!(
        filter.route(Severity::Warning, "project", Some(muted)),
        Route::Drop
    );
    assert_eq!(
        filter.route(Severity::Error, "project", Some(muted)),
        Route::KeepHidden
    );
    assert_eq!(
        filter.route(Severity::Fatal, "project", Some(muted)),
        Route::KeepHidden
    );
    let other = code("ATL-PROJECT-0037");
    assert_eq!(
        filter.route(Severity::Warning, "project", Some(other)),
        Route::Keep
    );
    assert_eq!(
        filter.route(Severity::Error, "project", Some(other)),
        Route::Keep
    );
    // An error under its category's level is hidden, never dropped.
    let filter = LogFilter::new(Severity::Error);
    assert_eq!(filter.route(Severity::Error, "phys", None), Route::Keep);
    assert_eq!(filter.route(Severity::Warning, "phys", None), Route::Drop);
    // The logger hands a hidden line to its sink with its route.
    let sink = Kept::default();
    let logger = Logger::new(LogFilter::default().with_mute(muted), "run", sink.clone());
    let info = crate::ErrorInfo {
        code: muted,
        kind: crate::Kind::Content,
        severity: Severity::Error,
        message: "boom `{what}`",
        hint: "",
    };
    logger.report(&crate::Diagnostic::new(&info, &[("what", "x".into())]));
    let lines = sink.lines();
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].1, Route::KeepHidden);
    assert_eq!(lines[0].0.code, "ATL-PROJECT-0036");
    assert_eq!(lines[0].0.category, "project");
    // The mute list stays sorted and free of repeats.
    let filter = LogFilter::default()
        .with_mute(other)
        .with_mute(muted)
        .with_mute(other);
    assert_eq!(filter.mute(), [muted, other]);
}

#[test]
fn a_code_names_its_category() {
    assert_eq!(code("ATL-PHYS-0012").category(), "phys");
    assert_eq!(code("ATL-PROJECT-0036").category(), "project");
    assert_eq!(code("ATL-SCR-0001").category(), "scr");
    assert_eq!(code("ATL-L10N-0003").category(), "l10n");
    assert!(is_category_name(&code("ATL-GPU2-0001").category()));
}

#[test]
fn run_log_is_not_read_from_the_environment() {
    let env = |key: &str| (key == "RUST_LOG").then(|| "trace".to_owned());
    let config = BootConfig::from_env_and_args(env, Vec::<String>::new()).unwrap();
    let filter = LogFilter::from_boot(&config).unwrap();
    assert_eq!(filter.level(), Severity::Info);
    let config = BootConfig::from_args(["--log=debug".to_owned()]).unwrap();
    assert_eq!(
        LogFilter::from_boot(&config).unwrap().level(),
        Severity::Debug
    );
    let config = BootConfig::from_args(["--log=off".to_owned()]).unwrap();
    assert!(LogFilter::from_boot(&config).is_err());
}

#[test]
fn a_swapped_filter_changes_the_next_route() {
    let sink = Kept::default();
    let logger = Logger::new(LogFilter::default(), "run", sink.clone());
    crate::debug!(logger, "run", "one");
    logger.set_filter(LogFilter::new(Severity::Debug));
    crate::debug!(logger, "run", "two");
    crate::warning!(logger, "run", "three {}", 3);
    crate::error!(logger, "run", "four");
    crate::log!(logger, Severity::Info, "run", "five");
    let messages: Vec<_> = sink.lines().into_iter().map(|(l, _)| l.message).collect();
    assert_eq!(messages, ["two", "three 3", "four", "five"]);
    assert_eq!(logger.filter().level(), Severity::Debug);
}

/// The cost of a dropped call, fastest of five runs of ten million calls (the number goes in
/// the module page; a measurement, not a claim, so it is run by hand with `--release`).
#[test]
#[ignore = "a measurement; run by hand with --release --ignored --nocapture"]
fn the_cost_of_a_dropped_call() {
    let logger = Logger::new(LogFilter::default(), "run", Kept::default());
    let calls = 10_000_000_u32;
    let mut best = f64::MAX;
    for _ in 0..5 {
        let start = std::time::Instant::now();
        for i in 0..calls {
            crate::debug!(logger, "render", "{}", std::hint::black_box(i));
        }
        best = best.min(start.elapsed().as_secs_f64());
    }
    println!("dropped call: {:.2} ns", best * 1e9 / f64::from(calls));
}
