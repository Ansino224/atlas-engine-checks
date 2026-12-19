//! Tests of `app`.

use std::cell::RefCell;
use std::rc::Rc;

use super::AppBuilder;
use crate::{AtlasError, Context, Module, Result};

type Log = Rc<RefCell<Vec<String>>>;

#[test]
fn every_app_has_a_diagnostics_hub_modules_can_use() {
    struct Reporter;
    impl Module for Reporter {
        fn name(&self) -> &'static str {
            "reporter"
        }
        fn init(&mut self, ctx: &mut Context) -> Result<()> {
            let hub = ctx
                .resources
                .get::<crate::Diagnostics>()
                .ok_or_else(|| AtlasError::Internal("no hub".into()))?;
            hub.report(AtlasError::NotFound("x".into()).to_diagnostic());
            Ok(())
        }
    }
    let app = AppBuilder::new().add_module(Reporter).build().unwrap();
    let hub = app.context().resources.get::<crate::Diagnostics>().unwrap();
    assert_eq!(hub.recent().len(), 1);
}

struct Probe {
    name: &'static str,
    deps: &'static [&'static str],
    log: Log,
    fail_init: bool,
}

impl Module for Probe {
    fn name(&self) -> &'static str {
        self.name
    }
    fn dependencies(&self) -> &'static [&'static str] {
        self.deps
    }
    fn init(&mut self, _: &mut Context) -> Result<()> {
        self.log.borrow_mut().push(format!("init {}", self.name));
        if self.fail_init {
            return Err(AtlasError::Internal("boom".into()));
        }
        Ok(())
    }
    fn update(&mut self, _: &mut Context) -> Result<()> {
        self.log.borrow_mut().push(format!("update {}", self.name));
        Ok(())
    }
    fn shutdown(&mut self, _: &mut Context) {
        self.log
            .borrow_mut()
            .push(format!("shutdown {}", self.name));
    }
}

fn probe(name: &'static str, deps: &'static [&'static str], log: &Log, fail: bool) -> Probe {
    Probe {
        name,
        deps,
        log: Rc::clone(log),
        fail_init: fail,
    }
}

#[test]
fn lifecycle_follows_dependency_order() {
    let log: Log = Rc::default();
    let mut app = AppBuilder::new()
        .add_module(probe("b", &["a"], &log, false))
        .add_module(probe("a", &[], &log, false))
        .build()
        .unwrap();
    app.tick().unwrap();
    app.shutdown();
    app.shutdown(); // idempotent
    assert_eq!(
        *log.borrow(),
        [
            "init a",
            "init b",
            "update a",
            "update b",
            "shutdown b",
            "shutdown a"
        ]
    );
    assert_eq!(app.context().time.ticks(), 1);
}

#[test]
fn failed_init_shuts_down_started_modules_in_reverse() {
    let log: Log = Rc::default();
    let result = AppBuilder::new()
        .add_module(probe("a", &[], &log, false))
        .add_module(probe("b", &["a"], &log, true))
        .build();
    assert!(matches!(result, Err(AtlasError::Internal(_))));
    assert_eq!(*log.borrow(), ["init a", "init b", "shutdown a"]);
}

#[test]
fn run_frame_ticks_by_accumulated_time() {
    let log: Log = Rc::default();
    let mut app = AppBuilder::new()
        .fixed_rate(64)
        .add_module(probe("a", &[], &log, false))
        .build()
        .unwrap();
    assert_eq!(app.run_frame(2.0 / 64.0).unwrap(), 2);
    assert_eq!(app.context().time.ticks(), 2);
    assert_eq!(app.run_frame(f64::NAN).unwrap(), 0);
}

#[test]
fn build_reports_dependency_errors() {
    let log: Log = Rc::default();
    let result = AppBuilder::new()
        .add_module(probe("a", &["zzz"], &log, false))
        .build();
    assert!(matches!(result, Err(AtlasError::MissingDependency { .. })));
}

#[test]
fn drop_shuts_down() {
    let log: Log = Rc::default();
    drop(
        AppBuilder::new()
            .add_module(probe("a", &[], &log, false))
            .build()
            .unwrap(),
    );
    assert_eq!(log.borrow().last().map(String::as_str), Some("shutdown a"));
}

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use crate::{BootConfig, ClockMode, Diagnostics, ExitReason, Profile};

struct Tagged {
    name: &'static str,
    deps: &'static [&'static str],
    profiles: &'static [Profile],
    log: Log,
}

impl Module for Tagged {
    fn name(&self) -> &'static str {
        self.name
    }
    fn dependencies(&self) -> &'static [&'static str] {
        self.deps
    }
    fn profiles(&self) -> &'static [Profile] {
        self.profiles
    }
    fn init(&mut self, _: &mut Context) -> Result<()> {
        self.log.borrow_mut().push(format!("init:{}", self.name));
        Ok(())
    }
}

fn tagged(
    name: &'static str,
    deps: &'static [&'static str],
    profiles: &'static [Profile],
    log: &Log,
) -> Tagged {
    Tagged {
        name,
        deps,
        profiles,
        log: Rc::clone(log),
    }
}

fn config(args: &[&str]) -> BootConfig {
    BootConfig::from_args(args.iter().map(ToString::to_string)).unwrap()
}

#[test]
fn modules_unsupported_by_the_profile_are_skipped_and_reported() {
    let log: Log = Rc::default();
    let app = AppBuilder::new()
        .config(config(&["--headless"]))
        .add_module(tagged("sim", &[], &Profile::ALL, &log))
        .add_module(tagged(
            "render",
            &[],
            &[Profile::Full, Profile::Editor],
            &log,
        ))
        .build()
        .unwrap();
    assert_eq!(*log.borrow(), ["init:sim"]);
    let report = app.boot_report();
    assert_eq!(report.profile, Profile::Headless);
    assert_eq!(report.started, ["sim"]);
    assert_eq!(report.skipped.len(), 1);
    assert_eq!(report.skipped[0].0, "render");
    let hub = app.context().resources.get::<Diagnostics>().unwrap();
    let recent = hub.recent();
    assert_eq!(recent.len(), 1);
    assert_eq!(recent[0].code.to_string(), "ATL-CORE-0012");
    assert_eq!(recent[0].subject.as_deref(), Some("module:render"));
}

#[test]
fn dependents_of_a_skipped_module_are_skipped_too() {
    let log: Log = Rc::default();
    let app = AppBuilder::new()
        .config(config(&["--headless"]))
        .add_module(tagged("render", &[], &[Profile::Full], &log))
        .add_module(tagged("ui", &["render"], &Profile::ALL, &log))
        .add_module(tagged("sim", &[], &Profile::ALL, &log))
        .build()
        .unwrap();
    assert_eq!(*log.borrow(), ["init:sim"]);
    let skipped = &app.boot_report().skipped;
    assert_eq!(skipped.len(), 2);
    assert!(skipped[1].1.contains("render"), "{}", skipped[1].1);
}

#[test]
fn modules_run_in_every_profile_unless_they_say_otherwise() {
    for profile in Profile::ALL {
        let log: Log = Rc::default();
        let app = AppBuilder::new()
            .profile(profile)
            .add_module(Probe {
                name: "a",
                deps: &[],
                log: Rc::clone(&log),
                fail_init: false,
            })
            .build()
            .unwrap();
        assert_eq!(app.boot_report().started, ["a"], "{profile}");
        assert!(app.boot_report().skipped.is_empty());
    }
}

#[test]
fn the_boot_config_is_a_resource_for_modules() {
    struct Reader(Rc<RefCell<Option<u64>>>);
    impl Module for Reader {
        fn name(&self) -> &'static str {
            "reader"
        }
        fn init(&mut self, ctx: &mut Context) -> Result<()> {
            *self.0.borrow_mut() = ctx.resources.get::<BootConfig>().map(|c| c.seed);
            Ok(())
        }
    }
    let seen = Rc::new(RefCell::new(None));
    let _app = AppBuilder::new()
        .config(config(&["--seed=77"]))
        .add_module(Reader(Rc::clone(&seen)))
        .build()
        .unwrap();
    assert_eq!(*seen.borrow(), Some(77));
}

struct Counter {
    updates: Rc<RefCell<u32>>,
    exit_at: Option<(u32, i32)>,
    stop: Option<(u32, Arc<AtomicBool>)>,
    fail_at: Option<u32>,
}

impl Counter {
    fn new(updates: &Rc<RefCell<u32>>) -> Self {
        Self {
            updates: Rc::clone(updates),
            exit_at: None,
            stop: None,
            fail_at: None,
        }
    }
}

impl Module for Counter {
    fn name(&self) -> &'static str {
        "counter"
    }
    fn update(&mut self, ctx: &mut Context) -> Result<()> {
        *self.updates.borrow_mut() += 1;
        let n = *self.updates.borrow();
        if self.fail_at == Some(n) {
            return Err(AtlasError::Internal("counter failed".into()));
        }
        if let Some((at, code)) = self.exit_at {
            if n == at {
                ctx.request_exit(code);
            }
        }
        if let Some((at, flag)) = &self.stop {
            if n == *at {
                flag.store(true, Ordering::Relaxed);
            }
        }
        Ok(())
    }
}

fn app_with(counter: Counter, args: &[&str]) -> super::App {
    AppBuilder::new()
        .config(config(args))
        .add_module(counter)
        .build()
        .unwrap()
}

#[test]
fn run_ticks_advances_exactly_n_ticks_without_any_clock() {
    let updates = Rc::new(RefCell::new(0));
    let mut app = app_with(Counter::new(&updates), &["--headless"]);
    app.run_ticks(5).unwrap();
    assert_eq!(*updates.borrow(), 5);
    assert_eq!(app.context().time.ticks(), 5);
}

#[test]
fn run_frame_needs_a_real_clock() {
    let updates = Rc::new(RefCell::new(0));
    let mut headless = app_with(Counter::new(&updates), &["--headless"]);
    assert_eq!(
        headless.run_frame(1.0).unwrap_err().code().to_string(),
        "ATL-CORE-0011"
    );
    let mut full = app_with(Counter::new(&updates), &[]);
    assert!(full.run_frame(1.0 / 64.0).is_ok());
    let mut forced = app_with(Counter::new(&updates), &["--headless", "--clock=real"]);
    assert!(forced.run_frame(1.0 / 64.0).is_ok());
}

#[test]
fn run_headless_stops_at_the_tick_limit() {
    let updates = Rc::new(RefCell::new(0));
    let mut app = app_with(Counter::new(&updates), &["--headless", "--ticks=7"]);
    let status = app.run_headless().unwrap();
    assert_eq!(
        (status.code, status.ticks, status.reason),
        (0, 7, ExitReason::MaxTicks)
    );
    assert_eq!(*updates.borrow(), 7);
}

#[test]
fn a_module_can_end_the_run_with_an_exit_code() {
    let updates = Rc::new(RefCell::new(0));
    let mut counter = Counter::new(&updates);
    counter.exit_at = Some((3, 42));
    let mut app = app_with(counter, &["--headless", "--ticks=100"]);
    let status = app.run_headless().unwrap();
    assert_eq!(
        (status.code, status.ticks, status.reason),
        (42, 3, ExitReason::Requested)
    );
}

#[test]
fn a_headless_run_without_a_limit_is_refused() {
    let updates = Rc::new(RefCell::new(0));
    let mut app = app_with(Counter::new(&updates), &["--headless"]);
    assert_eq!(
        app.run_headless().unwrap_err().code().to_string(),
        "ATL-CORE-0013"
    );
    assert_eq!(*updates.borrow(), 0);
}

#[test]
fn a_failing_module_ends_the_headless_run_with_its_error() {
    let updates = Rc::new(RefCell::new(0));
    let mut counter = Counter::new(&updates);
    counter.fail_at = Some(2);
    let mut app = app_with(counter, &["--headless", "--ticks=10"]);
    assert!(app.run_headless().is_err());
    assert_eq!(*updates.borrow(), 2);
}

#[test]
fn the_server_loop_runs_in_real_time_until_stopped() {
    let updates = Rc::new(RefCell::new(0));
    let stop = Arc::new(AtomicBool::new(false));
    let mut counter = Counter::new(&updates);
    counter.stop = Some((3, Arc::clone(&stop)));
    let mut app = app_with(counter, &["--server", "--rate=1000"]);
    let status = app.run_server(&stop).unwrap();
    assert_eq!(status.reason, ExitReason::Stopped);
    assert!(*updates.borrow() >= 3);
    assert_eq!(status.code, 0);
}

#[test]
fn the_server_loop_also_ends_when_a_module_requests_exit() {
    let updates = Rc::new(RefCell::new(0));
    let mut counter = Counter::new(&updates);
    counter.exit_at = Some((2, 9));
    let mut app = app_with(counter, &["--server", "--rate=1000"]);
    let status = app.run_server(&AtomicBool::new(false)).unwrap();
    assert_eq!((status.code, status.reason), (9, ExitReason::Requested));
}

#[test]
fn the_server_loop_refuses_a_simulated_clock() {
    let updates = Rc::new(RefCell::new(0));
    let mut app = app_with(Counter::new(&updates), &["--headless"]);
    assert_eq!(app.config().clock, ClockMode::Simulated);
    let error = app.run_server(&AtomicBool::new(true)).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-CORE-0011");
}
