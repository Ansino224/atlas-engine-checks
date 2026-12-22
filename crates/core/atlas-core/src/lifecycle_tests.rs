//! Tests of module services (`provides`, `requires`, `incompatible`) and of the start-up
//! lifecycle (`init`, `ready`, `finish`, `cleanup`).

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use crate::{AppBuilder, Context, Module, Profile, Result};

type Log = Rc<RefCell<Vec<String>>>;

/// A module that writes what happens to it in a shared log.
struct Probe {
    name: &'static str,
    log: Log,
    provides: &'static [&'static str],
    requires: &'static [&'static str],
    incompatible: &'static [&'static str],
    profiles: &'static [Profile],
    not_ready_for: Cell<u32>,
    finish_fails: bool,
}

impl Probe {
    fn new(name: &'static str, log: &Log) -> Self {
        Self {
            name,
            log: Rc::clone(log),
            provides: &[],
            requires: &[],
            incompatible: &[],
            profiles: &Profile::ALL,
            not_ready_for: Cell::new(0),
            finish_fails: false,
        }
    }
    fn provides(mut self, services: &'static [&'static str]) -> Self {
        self.provides = services;
        self
    }
    fn requires(mut self, services: &'static [&'static str]) -> Self {
        self.requires = services;
        self
    }
    fn incompatible(mut self, services: &'static [&'static str]) -> Self {
        self.incompatible = services;
        self
    }
    fn only(mut self, profiles: &'static [Profile]) -> Self {
        self.profiles = profiles;
        self
    }
    fn not_ready_for(self, polls: u32) -> Self {
        self.not_ready_for.set(polls);
        self
    }
    fn failing_finish(mut self) -> Self {
        self.finish_fails = true;
        self
    }
    fn note(&self, what: &str) {
        self.log.borrow_mut().push(format!("{}:{what}", self.name));
    }
}

impl Module for Probe {
    fn name(&self) -> &'static str {
        self.name
    }
    fn provides(&self) -> &'static [&'static str] {
        self.provides
    }
    fn requires(&self) -> &'static [&'static str] {
        self.requires
    }
    fn incompatible(&self) -> &'static [&'static str] {
        self.incompatible
    }
    fn profiles(&self) -> &'static [Profile] {
        self.profiles
    }
    fn init(&mut self, _: &mut Context) -> Result<()> {
        self.note("init");
        Ok(())
    }
    fn ready(&mut self, _: &mut Context) -> Result<bool> {
        let left = self.not_ready_for.get();
        if left > 0 {
            self.not_ready_for.set(left - 1);
            self.note("waiting");
            return Ok(false);
        }
        self.note("ready");
        Ok(true)
    }
    fn finish(&mut self, _: &mut Context) -> Result<()> {
        self.note("finish");
        if self.finish_fails {
            return Err(crate::AtlasError::InvalidArgument("finish failed".into()));
        }
        Ok(())
    }
    fn cleanup(&mut self, _: &mut Context) {
        self.note("cleanup");
    }
    fn shutdown(&mut self, _: &mut Context) {
        self.note("shutdown");
    }
}

fn log() -> Log {
    Rc::new(RefCell::new(Vec::new()))
}

fn started(app: &crate::App) -> Vec<&'static str> {
    app.boot_report().started.clone()
}

fn failure(builder: AppBuilder) -> String {
    builder
        .build()
        .err()
        .expect("the build must fail")
        .to_string()
}

#[test]
fn a_module_starts_after_every_provider_of_a_service_it_requires() {
    let log = log();
    let app = AppBuilder::new()
        .add_module(Probe::new("render", &log).requires(&["window"]))
        .add_module(Probe::new("sdl", &log).provides(&["window"]))
        .add_module(Probe::new("headless", &log).provides(&["window"]))
        .add_module(Probe::new("audio", &log))
        .build()
        .unwrap();
    assert_eq!(started(&app), ["sdl", "headless", "render", "audio"]);
}

#[test]
fn a_service_nobody_provides_is_a_coded_error_naming_both() {
    let log = log();
    let message =
        failure(AppBuilder::new().add_module(Probe::new("render", &log).requires(&["window"])));
    assert!(
        message.contains("ATL-CORE-0016")
            && message.contains("render")
            && message.contains("window"),
        "{message}"
    );
}

#[test]
fn a_module_whose_only_provider_is_skipped_is_skipped_too() {
    let log = log();
    let app = AppBuilder::new()
        .profile(Profile::Headless)
        .add_module(
            Probe::new("sdl", &log)
                .provides(&["window"])
                .only(&[Profile::Full]),
        )
        .add_module(Probe::new("render", &log).requires(&["window"]))
        .add_module(Probe::new("sim", &log))
        .build()
        .unwrap();
    assert_eq!(started(&app), ["sim"]);
    let reasons = &app.boot_report().skipped;
    assert_eq!(reasons.len(), 2);
    assert!(reasons[1].1.contains("window"), "{reasons:?}");
    assert!(!log.borrow().iter().any(|line| line.starts_with("render")));
}

#[test]
fn another_provider_keeps_the_requirer_running_when_one_is_skipped() {
    let log = log();
    let app = AppBuilder::new()
        .profile(Profile::Headless)
        .add_module(
            Probe::new("sdl", &log)
                .provides(&["window"])
                .only(&[Profile::Full]),
        )
        .add_module(Probe::new("offscreen", &log).provides(&["window"]))
        .add_module(Probe::new("render", &log).requires(&["window"]))
        .build()
        .unwrap();
    assert_eq!(started(&app), ["offscreen", "render"]);
}

#[test]
fn two_active_modules_that_exclude_each_other_are_refused() {
    let log = log();
    let message = failure(
        AppBuilder::new()
            .add_module(
                Probe::new("vulkan", &log)
                    .provides(&["backend"])
                    .incompatible(&["backend"]),
            )
            .add_module(Probe::new("dx12", &log).provides(&["backend"])),
    );
    assert!(
        message.contains("ATL-CORE-0017")
            && message.contains("vulkan")
            && message.contains("dx12")
            && message.contains("backend"),
        "{message}"
    );
}

#[test]
fn a_module_is_not_incompatible_with_the_services_it_provides_itself() {
    let log = log();
    AppBuilder::new()
        .add_module(
            Probe::new("solo", &log)
                .provides(&["backend"])
                .incompatible(&["backend"]),
        )
        .build()
        .unwrap();
}

#[test]
fn an_incompatible_module_that_is_skipped_for_the_profile_does_not_conflict() {
    let log = log();
    let app = AppBuilder::new()
        .profile(Profile::Headless)
        .add_module(
            Probe::new("vulkan", &log)
                .provides(&["backend"])
                .only(&[Profile::Full]),
        )
        .add_module(
            Probe::new("null", &log)
                .provides(&["backend"])
                .incompatible(&["backend"]),
        )
        .build()
        .unwrap();
    assert_eq!(started(&app), ["null"]);
}

#[test]
fn a_cycle_through_services_is_a_dependency_cycle() {
    let log = log();
    let message = failure(
        AppBuilder::new()
            .add_module(Probe::new("a", &log).provides(&["sa"]).requires(&["sb"]))
            .add_module(Probe::new("b", &log).provides(&["sb"]).requires(&["sa"])),
    );
    assert!(message.contains("cycle"), "{message}");
}

#[test]
fn the_lifecycle_runs_init_then_ready_then_finish_then_cleanup_in_start_order() {
    let log = log();
    let mut app = AppBuilder::new()
        .add_module(Probe::new("a", &log))
        .add_module(Probe::new("b", &log).requires(&["a_service"]))
        .add_module(Probe::new("c", &log).provides(&["a_service"]))
        .build()
        .unwrap();
    assert_eq!(
        *log.borrow(),
        [
            "a:init",
            "c:init",
            "b:init",
            "a:ready",
            "c:ready",
            "b:ready",
            "a:finish",
            "c:finish",
            "b:finish",
            "a:cleanup",
            "c:cleanup",
            "b:cleanup"
        ]
    );
    app.shutdown();
    assert_eq!(
        &log.borrow()[12..],
        ["b:shutdown", "c:shutdown", "a:shutdown"],
        "shutdown is in reverse"
    );
}

#[test]
fn a_module_that_is_not_ready_is_polled_until_it_is_and_nothing_finishes_before() {
    let log = log();
    let _app = AppBuilder::new()
        .add_module(Probe::new("gpu", &log).not_ready_for(3))
        .add_module(Probe::new("sim", &log))
        .build()
        .unwrap();
    let lines = log.borrow().clone();
    let waiting = lines.iter().filter(|l| *l == "gpu:waiting").count();
    assert_eq!(waiting, 3);
    let first_finish = lines.iter().position(|l| l.ends_with(":finish")).unwrap();
    let last_ready = lines.iter().rposition(|l| l == "gpu:ready").unwrap();
    assert!(
        last_ready < first_finish,
        "finish waits for every module: {lines:?}"
    );
    assert_eq!(
        lines.iter().filter(|l| *l == "sim:ready").count(),
        1,
        "a module that is ready is not polled again"
    );
}

#[test]
fn a_module_that_never_gets_ready_is_a_coded_error_and_everything_is_shut_down() {
    let log = log();
    let message = failure(
        AppBuilder::new()
            .ready_timeout(Duration::from_millis(30))
            .add_module(Probe::new("sim", &log))
            .add_module(Probe::new("gpu", &log).not_ready_for(u32::MAX)),
    );
    assert!(
        message.contains("ATL-CORE-0018") && message.contains("gpu"),
        "{message}"
    );
    assert!(
        !message.contains("sim"),
        "only the modules that are not ready are named: {message}"
    );
    let lines = log.borrow();
    assert!(
        lines.contains(&"gpu:shutdown".to_owned()) && lines.contains(&"sim:shutdown".to_owned())
    );
    assert!(!lines.iter().any(|l| l.ends_with(":finish")));
}

#[test]
fn a_finish_that_fails_shuts_the_started_modules_down_in_reverse() {
    let log = log();
    let message = failure(
        AppBuilder::new()
            .add_module(Probe::new("a", &log))
            .add_module(Probe::new("b", &log).failing_finish()),
    );
    assert!(message.contains("finish failed"), "{message}");
    let lines = log.borrow();
    let tail: Vec<&String> = lines.iter().filter(|l| l.ends_with(":shutdown")).collect();
    assert_eq!(tail, ["b:shutdown", "a:shutdown"]);
    assert!(
        !lines.iter().any(|l| l.ends_with(":cleanup")),
        "cleanup comes after every finish"
    );
}

#[test]
fn a_module_may_provide_and_require_the_same_service() {
    let log = log();
    let app = AppBuilder::new()
        .add_module(
            Probe::new("mixer", &log)
                .provides(&["audio"])
                .requires(&["audio"]),
        )
        .build()
        .unwrap();
    assert_eq!(started(&app), ["mixer"]);
}

#[test]
fn a_requirer_with_only_itself_as_provider_is_not_skipped_with_others() {
    let log = log();
    let app = AppBuilder::new()
        .profile(Profile::Headless)
        .add_module(
            Probe::new("sdl", &log)
                .provides(&["window"])
                .only(&[Profile::Full]),
        )
        .add_module(
            Probe::new("fallback", &log)
                .provides(&["window"])
                .requires(&["window"]),
        )
        .build()
        .unwrap();
    assert_eq!(
        started(&app),
        ["fallback"],
        "its own provision satisfies it"
    );
}

#[test]
fn a_module_that_excludes_a_service_is_checked_against_every_other_active_module() {
    let log = log();
    let message = failure(
        AppBuilder::new()
            .add_module(Probe::new("one", &log).provides(&["backend"]))
            .add_module(Probe::new("two", &log).provides(&["other"]))
            .add_module(Probe::new("three", &log).incompatible(&["backend"])),
    );
    assert!(
        message.contains("`three`") && message.contains("`one`"),
        "{message}"
    );
}

#[test]
fn a_ready_that_fails_aborts_the_start_with_its_error() {
    struct Broken;
    impl Module for Broken {
        fn name(&self) -> &'static str {
            "broken"
        }
        fn ready(&mut self, _: &mut Context) -> Result<bool> {
            Err(crate::AtlasError::InvalidArgument("device lost".into()))
        }
    }
    let message = failure(AppBuilder::new().add_module(Broken));
    assert!(message.contains("device lost"), "{message}");
}
