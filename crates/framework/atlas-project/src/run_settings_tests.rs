//! The run values of a project (`boot.rate_hz`, `boot.seed`, `boot.threads`).

use crate::run_settings::{run_specs, MAX_RATE_HZ, MAX_THREADS};
use crate::testutil::Scratch;
use crate::{run_values, run_values_of, settings_catalogue, Manifest, RunValues};

fn of(body: &str) -> atlas_core::Result<RunValues> {
    run_values_of("settings.atl", &format!("//! atlas settings 1\n{body}\n"))
}

fn refused(body: &str, key: &str) {
    let error = of(body).unwrap_err();
    assert_eq!(
        error.code().to_string(),
        "ATL-PROJECT-0048",
        "{body}: {error}"
    );
    let shown = error.to_string();
    assert!(shown.contains(&format!("`{key}`")), "{body}: {shown}");
    assert!(shown.contains("`settings.atl`"), "{body}: {shown}");
}

#[test]
fn the_settings_give_the_rate_and_the_seed() {
    let d = RunValues::default();
    assert_eq!((d.rate_hz, d.seed, d.threads), (60, 1, 0));
    assert_eq!(of("{}").unwrap(), d, "no section: the defaults");
    assert_eq!(of("{ boot: {} }").unwrap(), d);
    assert_eq!(
        of("{ boot: { rate_hz: 30, seed: 7, threads: 4 } }").unwrap(),
        RunValues {
            rate_hz: 30,
            seed: 7,
            threads: 4
        }
    );
    // One key leaves the others at their defaults, and the edges are values.
    assert_eq!(
        of("{ boot: { rate_hz: 480 } }").unwrap(),
        RunValues { rate_hz: 480, ..d }
    );
    assert_eq!(of("{ boot: { rate_hz: 1 } }").unwrap().rate_hz, 1);
    assert_eq!(of("{ boot: { threads: 256 } }").unwrap().threads, 256);
    assert_eq!(of("{ boot: { seed: 0 } }").unwrap().seed, 0);
    let most = of("{ boot: { seed: 9223372036854775807 } }").unwrap();
    assert_eq!(most.seed, i64::MAX.unsigned_abs());
    // Bit for bit, as the catalogue says.
    assert_eq!(of("{ boot: { seed: -1 } }").unwrap().seed, u64::MAX);
}

#[test]
fn a_rate_of_zero_is_refused_by_its_key() {
    for value in ["0", "-30", "481", "30.0", "\"60\"", "4294967356"] {
        refused(
            &format!("{{ boot: {{ rate_hz: {value} }} }}"),
            "boot.rate_hz",
        );
    }
    for value in ["1.5", "\"one\"", "9223372036854775808"] {
        refused(&format!("{{ boot: {{ seed: {value} }} }}"), "boot.seed");
    }
    for value in ["-1", "257", "true"] {
        refused(
            &format!("{{ boot: {{ threads: {value} }} }}"),
            "boot.threads",
        );
    }
    refused("{ boot: 60 }", "boot");
    for rate_hz in [0, 481] {
        let values = RunValues {
            rate_hz,
            ..RunValues::default()
        };
        let error = values.check("game.atlaspack").unwrap_err().to_string();
        assert!(error.contains("game.atlaspack"), "{error}");
        assert!(error.contains(&MAX_RATE_HZ.to_string()), "{error}");
    }
}

#[test]
fn jobs_workers_setting_overrides_auto() {
    let values = of("{ boot: { threads: 0 } }").unwrap();
    assert_eq!(values.threads, 0);
    // 0 is the automatic count, which leaves room for the main and render threads.
    let machine = std::thread::available_parallelism().map_or(1, usize::from);
    assert_eq!(values.worker_threads(), atlas_jobs::workers_for(machine));
    assert!(values.worker_threads() < machine.max(2));
    let three = RunValues {
        threads: 3,
        ..values
    };
    assert_eq!(three.worker_threads(), 3);
}

#[test]
fn a_project_that_sets_no_threads_takes_the_automatic_count() {
    for text in ["{}", "{ boot: { rate_hz: 30 } }"] {
        let values = of(text).unwrap();
        assert_eq!(
            values.worker_threads(),
            atlas_jobs::auto_workers(),
            "{text}"
        );
    }
    let one = of("{ boot: { threads: 1 } }").unwrap();
    assert_eq!(one.worker_threads(), 1);
}

#[test]
fn the_run_values_of_a_project_folder() {
    let scratch = Scratch::new();
    let manifest = Manifest::new("p").unwrap();
    let read = || run_values(scratch.path(), &manifest);
    assert_eq!(read().unwrap(), RunValues::default(), "no settings file");
    let settings = scratch.path().join(&manifest.settings);
    std::fs::write(
        &settings,
        "//! atlas settings 1\n{ boot: { rate_hz: 120 } }\n",
    )
    .unwrap();
    assert_eq!(read().unwrap().rate_hz, 120);
}

/// The catalogue shows the project's defaults and refuses what the reader refuses.
#[test]
fn the_catalogue_declares_the_values_the_reader_takes() {
    let catalogue = settings_catalogue().unwrap();
    for declared in run_specs() {
        assert_eq!(
            catalogue.spec(declared.key()).map(|s| format!("{s:?}")),
            Some(format!("{declared:?}"))
        );
    }
    let d = RunValues::default();
    assert_eq!(
        catalogue.get_int("boot.rate_hz"),
        Some(i64::from(d.rate_hz))
    );
    assert_eq!(catalogue.get_int("boot.seed"), i64::try_from(d.seed).ok());
    assert_eq!(catalogue.get_int("boot.threads"), Some(0));
    for (key, most) in [
        ("rate_hz", i64::from(MAX_RATE_HZ)),
        ("threads", i64::try_from(MAX_THREADS).unwrap()),
    ] {
        for (n, taken) in [(most, true), (most + 1, false)] {
            let mut trial = settings_catalogue().unwrap();
            let set = trial.set(
                atlas_config::Layer::Project,
                &format!("boot.{key}"),
                n.into(),
            );
            assert_eq!(set.is_ok(), taken, "{key} {n}");
            assert_eq!(of(&format!("{{ boot: {{ {key}: {n} }} }}")).is_ok(), taken);
        }
    }
}
