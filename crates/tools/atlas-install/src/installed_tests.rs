//! Tests of `installed.atl`.

use proptest::prelude::*;

use crate::test_support::rel;
use crate::{InstalledRelease, InstalledState, INSTALLED_FILE};

fn code<T: std::fmt::Debug>(result: atlas_core::Result<T>) -> String {
    match result {
        Ok(value) => format!("ok {value:?}"),
        Err(error) => error.code().to_string(),
    }
}

fn state() -> InstalledState {
    InstalledState {
        releases: vec![InstalledRelease {
            version: "0.1.0-beta.1".to_owned(),
            folder: rel("engines/0.1.0-beta.1"),
            date: "2026-12-06".to_owned(),
        }],
        default_release: Some("0.1.0-beta.1".to_owned()),
        hub: "0.1.0-beta.1".to_owned(),
        sources: vec!["github Ansino224/Atlas-Engine".to_owned()],
    }
}

#[test]
fn installed_round_trips() {
    let state = state();
    let text = state.to_text().unwrap();
    assert!(text.starts_with("//! atlas installed 1"));
    assert_eq!(InstalledState::parse(INSTALLED_FILE, &text).unwrap(), state);
    let empty = InstalledState {
        releases: Vec::new(),
        default_release: None,
        ..state
    };
    let text = empty.to_text().unwrap();
    assert_eq!(InstalledState::parse(INSTALLED_FILE, &text).unwrap(), empty);
}

#[test]
fn installed_state_is_checked() {
    let mut missing_default = state();
    missing_default.default_release = Some("9.9.9".to_owned());
    assert_eq!(code(missing_default.to_text()), "ATL-INSTALL-0001");
    let mut twice = state();
    twice.releases.push(twice.releases[0].clone());
    assert_eq!(code(twice.check()), "ATL-INSTALL-0001");
    let mut bad_version = state();
    bad_version.releases[0].version = "1/2".to_owned();
    bad_version.default_release = Some("1/2".to_owned());
    assert_eq!(code(bad_version.check()), "ATL-INSTALL-0001");
    let mut bad_date = state();
    bad_date.releases[0].date = "06/12/2026".to_owned();
    assert_eq!(code(bad_date.check()), "ATL-INSTALL-0001");
    let mut bad_hub = state();
    bad_hub.hub = String::new();
    assert_eq!(code(bad_hub.check()), "ATL-INSTALL-0001");
    assert_eq!(code(state().check()), "ok ()");
}

#[test]
fn old_installed_fixtures_load() {
    let text = include_str!("../tests/fixtures/formats/installed/v1/installed.atl");
    let state = InstalledState::parse(INSTALLED_FILE, text).unwrap();
    assert_eq!(state.releases.len(), 2);
    assert_eq!(state.default_release.as_deref(), Some("0.1.0-beta.2"));
    assert_eq!(state.sources.len(), 2);
}

fn releases(versions: &[&str], default: Option<&str>) -> InstalledState {
    InstalledState {
        releases: versions
            .iter()
            .map(|version| InstalledRelease {
                version: (*version).to_owned(),
                folder: rel(&format!("engines/{version}")),
                date: "2026-12-11".to_owned(),
            })
            .collect(),
        default_release: default.map(str::to_owned),
        ..state()
    }
}

fn chosen(state: &InstalledState, pin: Option<&str>) -> Option<String> {
    state
        .release_for(pin)
        .map(|release| release.version.clone())
}

/// The Hub opens a project with the release it pins: an exact version is that release, a line
/// `MAJOR.MINOR` is the newest release of the line, and a pin nothing matches is none.
#[test]
fn the_pinned_release_is_chosen() {
    let state = releases(
        &["0.1.0", "0.2.1", "0.2.10", "0.2.9", "1.0.0"],
        Some("1.0.0"),
    );
    assert_eq!(chosen(&state, Some("0.2.9")).as_deref(), Some("0.2.9"));
    assert_eq!(chosen(&state, Some("0.1.0")).as_deref(), Some("0.1.0"));
    assert_eq!(chosen(&state, Some("0.2")).as_deref(), Some("0.2.10"));
    assert_eq!(chosen(&state, Some("0.3")), None);
    assert_eq!(chosen(&state, Some("0.2.2")), None);
    // A line is whole parts: `0.2` is not `0.20`, `1` is not `10`.
    let state = releases(&["0.20.0", "10.0.0"], None);
    assert_eq!(chosen(&state, Some("0.2")), None);
    assert_eq!(chosen(&state, Some("1")), None);
}

/// A project that pins nothing opens with the default release, or the newest one when the
/// install names no default.
#[test]
fn an_unpinned_project_gets_the_default_or_the_newest() {
    let state = releases(&["0.2.0", "0.10.0", "0.9.0"], Some("0.2.0"));
    assert_eq!(chosen(&state, None).as_deref(), Some("0.2.0"));
    let state = releases(&["0.2.0", "0.10.0", "0.9.0"], None);
    assert_eq!(chosen(&state, None).as_deref(), Some("0.10.0"));
    assert_eq!(chosen(&releases(&[], None), None), None);
}

/// Newest follows release order: numbers as numbers, a prerelease before its release, and
/// prerelease parts compared the same way.
#[test]
fn newest_orders_prereleases_before_their_release() {
    let newest = |versions: &[&str]| chosen(&releases(versions, None), None);
    assert_eq!(
        newest(&["0.1.0-beta.9", "0.1.0-beta.10"]).as_deref(),
        Some("0.1.0-beta.10")
    );
    assert_eq!(
        newest(&["0.1.0", "0.1.0-beta.10"]).as_deref(),
        Some("0.1.0")
    );
    assert_eq!(
        newest(&["0.1.0-rc.1", "0.1.0-beta.2"]).as_deref(),
        Some("0.1.0-rc.1")
    );
    assert_eq!(
        newest(&["0.1.0-beta.1", "0.1.0-beta"]).as_deref(),
        Some("0.1.0-beta.1")
    );
    assert_eq!(newest(&["0.1.1", "0.1.0+b7"]).as_deref(), Some("0.1.1"));
    assert_eq!(
        newest(&["0.1.0-beta.3", "0.1.0-beta.2"]).as_deref(),
        Some("0.1.0-beta.3")
    );
}

proptest! {
    /// The newest release is never older than any installed release, whatever the versions.
    #[test]
    fn newest_is_never_older_than_another(parts in proptest::collection::vec((0u8..12, 0u8..12, 0u8..3), 1..6)) {
        let versions: Vec<String> = parts
            .iter()
            .map(|(minor, patch, pre)| match pre {
                0 => format!("0.{minor}.{patch}"),
                n => format!("0.{minor}.{patch}-beta.{n}"),
            })
            .collect();
        let mut unique = versions.clone();
        unique.sort();
        unique.dedup();
        let refs: Vec<&str> = unique.iter().map(String::as_str).collect();
        let state = releases(&refs, None);
        let newest = chosen(&state, None).unwrap();
        let key = |v: &str| {
            let (core, pre) = v.split_once('-').map_or((v, None), |(c, p)| (c, Some(p)));
            let nums: Vec<u32> = core.split('.').map(|n| n.parse().unwrap()).collect();
            let pre = pre.map(|p| p.trim_start_matches("beta.").parse::<u32>().unwrap());
            (nums, pre.is_none(), pre)
        };
        for version in &unique {
            prop_assert!(key(&newest) >= key(version), "{newest} older than {version}");
        }
    }

    /// Fuzz-lite: any text reads as an installed state or fails with a coded error.
    #[test]
    fn random_installed_text_never_panics(text in ".{0,200}") {
        let _ = InstalledState::parse(INSTALLED_FILE, &text);
        let _ = InstalledState::parse(INSTALLED_FILE, &format!("//! atlas installed 1\n{text}"));
    }
}
