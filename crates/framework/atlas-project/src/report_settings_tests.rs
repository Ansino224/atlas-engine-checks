//! The crash and hang report settings of a project (`reports.keep`, `watchdog.seconds`).

#![expect(
    clippy::float_cmp,
    reason = "the numbers are read from text, not computed"
)]

use std::time::Duration;

use crate::testutil::Scratch;
use crate::{report_settings, report_settings_of, Manifest, ProjectReports};

fn of(body: &str) -> atlas_core::Result<ProjectReports> {
    report_settings_of("settings.atl", &format!("//! atlas settings 1\n{body}\n"))
}

fn refused(body: &str, key: &str) {
    let error = of(body).unwrap_err();
    assert_eq!(
        error.code().to_string(),
        "ATL-PROJECT-0027",
        "{body}: {error}"
    );
    let shown = error.to_string();
    assert!(shown.contains(&format!("`{key}`")), "{body}: {shown}");
    assert!(shown.contains("`settings.atl`"), "{body}: {shown}");
}

#[test]
fn report_settings_default_to_twenty_reports_and_five_seconds() {
    let d = ProjectReports::default();
    assert_eq!(d.keep, 20);
    assert_eq!(d.watchdog_seconds, 5.0);
    assert_eq!(d.watchdog(), Some(Duration::from_secs(5)));
    assert_eq!(of("{}").unwrap(), d, "no section: the defaults");
    assert_eq!(of("{ reports: { }, watchdog: { } }").unwrap(), d);
}

#[test]
fn report_settings_read_both_keys() {
    let r = of("{ reports: { keep: 3 }, watchdog: { seconds: 0.25 } }").unwrap();
    assert_eq!(r.keep, 3);
    assert_eq!(r.watchdog_seconds, 0.25);
    assert_eq!(r.watchdog(), Some(Duration::from_millis(250)));
    let r = of("{ watchdog: { seconds: 2 } }").unwrap();
    assert_eq!(r.watchdog_seconds, 2.0);
    assert_eq!(r.keep, 20);
}

#[test]
fn the_crash_watcher_is_on_until_the_project_turns_it_off() {
    assert!(ProjectReports::default().crash_watcher);
    assert!(of("{ runtime: {} }").unwrap().crash_watcher);
    let off = of("{ runtime: { crash_watcher: false } }").unwrap();
    assert!(!off.crash_watcher);
    assert!(
        of("{ runtime: { crash_watcher: true } }")
            .unwrap()
            .crash_watcher
    );
    refused("{ runtime: { crash_watcher: 0 } }", "runtime.crash_watcher");
    refused("{ runtime: 1 }", "runtime");
}

#[test]
fn report_settings_accept_the_edges_and_zero_turns_the_watchdog_off() {
    assert_eq!(of("{ reports: { keep: 1 } }").unwrap().keep, 1);
    assert_eq!(of("{ reports: { keep: 1000 } }").unwrap().keep, 1000);
    let off = of("{ watchdog: { seconds: 0 } }").unwrap();
    assert_eq!(off.watchdog_seconds, 0.0);
    assert_eq!(off.watchdog(), None);
    assert_eq!(
        of("{ watchdog: { seconds: 0.1 } }")
            .unwrap()
            .watchdog_seconds,
        0.1
    );
    assert_eq!(
        of("{ watchdog: { seconds: 3600 } }")
            .unwrap()
            .watchdog_seconds,
        3600.0
    );
}

#[test]
fn report_settings_refuse_what_is_out_of_range_or_of_the_wrong_kind() {
    for body in [
        "{ reports: { keep: 0 } }",
        "{ reports: { keep: 1001 } }",
        "{ reports: { keep: -1 } }",
        "{ reports: { keep: 2.5 } }",
        "{ reports: { keep: \"many\" } }",
    ] {
        refused(body, "reports.keep");
    }
    for body in [
        "{ watchdog: { seconds: 0.09 } }",
        "{ watchdog: { seconds: 3600.5 } }",
        "{ watchdog: { seconds: -1 } }",
        "{ watchdog: { seconds: \"long\" } }",
    ] {
        refused(body, "watchdog.seconds");
    }
    refused("{ reports: 3 }", "reports");
    refused("{ watchdog: true }", "watchdog");
}

#[test]
fn report_settings_of_a_project_folder() {
    let scratch = Scratch::new();
    let manifest = Manifest::new("p").unwrap();
    assert_eq!(
        report_settings(scratch.path(), &manifest).unwrap(),
        ProjectReports::default(),
        "no settings file: the defaults"
    );
    let settings = scratch.path().join(&manifest.settings);
    std::fs::write(
        &settings,
        "//! atlas settings 1\n{ reports: { keep: 7 } }\n",
    )
    .unwrap();
    assert_eq!(report_settings(scratch.path(), &manifest).unwrap().keep, 7);
    std::fs::write(
        &settings,
        "//! atlas settings 1\n{ reports: { keep: 0 } }\n",
    )
    .unwrap();
    let error = report_settings(scratch.path(), &manifest).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-PROJECT-0027");
}

/// RR-26: a game leaves no log of a run that ended well, unless its project asks.
#[test]
fn the_log_of_a_clean_run_is_kept_only_when_the_project_asks() {
    assert!(!ProjectReports::default().log_every_run);
    assert!(!of("{ reports: { keep: 3 } }").unwrap().log_every_run);
    let on = of("{ reports: { log_every_run: true } }").unwrap();
    assert!(on.log_every_run);
    assert_eq!(on.keep, 20);
    refused("{ reports: { log_every_run: 1 } }", "reports.log_every_run");
}
