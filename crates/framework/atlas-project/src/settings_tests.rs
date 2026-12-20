//! The profile budget table of the settings (`profile.budgets`), and the retired settings.

use crate::testutil::Scratch;
use crate::{
    profile_budgets, profile_budgets_of, retired_settings_of, settings_catalogue, Manifest,
    RETIRED_SETTINGS,
};

/// A retired key a file still sets is one warning naming it and what to use, in the order of
/// the list, whatever the order of the file; a key next to it, or one level up, is no warning.
#[test]
fn a_retired_key_is_one_warning_naming_it_and_what_to_use() {
    let text = "//! atlas settings 1\n{ collision: { pair_reuse: false, response: \"\" }, boot: { max_ticks: 9, rate_hz: 30 }, render: { scale: 1.0 } }\n";
    let warnings = retired_settings_of("settings.atl", text).unwrap();
    let said: Vec<String> = warnings.iter().map(ToString::to_string).collect();
    assert_eq!(said.len(), 2, "{said:?}");
    assert!(said[0].starts_with("ATL-PROJECT-0047: `boot.max_ticks` is no setting of a project, so it changes nothing: give the ticks of one run with `atlas run --frames <n>`"), "{}", said[0]);
    assert!(said[1].contains("`collision.pair_reuse`"), "{}", said[1]);
    assert!(said[1].contains("physics.backend"), "{}", said[1]);
    for warning in &warnings {
        assert_eq!(
            warning.to_diagnostic().severity,
            atlas_core::Severity::Warning
        );
    }
    for none in [
        "{}",
        "{ boot: { rate_hz: 30 } }",
        "{ boot: 3 }",
        "{ max_ticks: 9, pair_reuse: true }",
    ] {
        let text = format!("//! atlas settings 1\n{none}\n");
        assert!(
            retired_settings_of("settings.atl", &text)
                .unwrap()
                .is_empty(),
            "{none}"
        );
    }
    // Every retired key is found where a file would hold it, and none is in the catalogue.
    let catalogue = settings_catalogue().unwrap();
    for (key, instead) in RETIRED_SETTINGS {
        assert!(catalogue.spec(key).is_none(), "{key}");
        let (section, name) = key.split_once('.').unwrap();
        let text = format!("//! atlas settings 1\n{{ {section}: {{ {name}: 1 }} }}\n");
        let found = retired_settings_of("settings.atl", &text).unwrap();
        assert_eq!(found.len(), 1, "{key}");
        let said = found[0].to_string();
        assert!(
            said.contains(&format!("`{key}`")) && said.ends_with(instead),
            "{said}"
        );
    }
    let newer = "//! atlas settings 2\n{ boot: { max_ticks: 9 } }\n";
    assert!(retired_settings_of("settings.atl", newer).is_err());
}

#[test]
fn budget_table_reads_from_settings() {
    let text = "//! atlas settings 1\n{ format: { max_values: 10 }, profile: { budgets: { ui: { frame: 16.5, layout: 2 }, physics: 1.25 } } }\n";
    let budgets = profile_budgets_of("settings.atl", text).unwrap();
    assert_eq!(
        budgets,
        [
            ("ui.frame".to_owned(), 16.5),
            ("ui.layout".to_owned(), 2.0),
            ("physics".to_owned(), 1.25),
        ]
    );
    let none = profile_budgets_of("settings.atl", "//! atlas settings 1\n{}\n").unwrap();
    assert!(none.is_empty());
    let empty = profile_budgets_of(
        "settings.atl",
        "//! atlas settings 1\n{ profile: { budgets: { } } }\n",
    )
    .unwrap();
    assert!(empty.is_empty());

    let scratch = Scratch::new();
    let manifest = Manifest::new("p").unwrap();
    assert!(
        profile_budgets(scratch.path(), &manifest)
            .unwrap()
            .is_empty(),
        "no file"
    );
    std::fs::write(scratch.path().join(&manifest.settings), text).unwrap();
    assert_eq!(profile_budgets(scratch.path(), &manifest).unwrap().len(), 3);
}

#[test]
fn a_bad_budget_is_a_coded_error_naming_the_key() {
    for (bad, key) in [
        ("{ profile: { budgets: { ui: 0 } } }", "profile.budgets.ui"),
        (
            "{ profile: { budgets: { ui: -1.5 } } }",
            "profile.budgets.ui",
        ),
        (
            "{ profile: { budgets: { ui: { layout: \"fast\" } } } }",
            "profile.budgets.ui.layout",
        ),
        ("{ profile: { budgets: 3 } }", "profile.budgets"),
        ("{ profile: { budgets: { ui: -2 } } }", "profile.budgets.ui"),
        ("{ profile: { budgets: \"fast\" } }", "profile.budgets"),
        ("{ profile: 3 }", "profile"),
    ] {
        let error = profile_budgets_of("settings.atl", &format!("//! atlas settings 1\n{bad}\n"))
            .unwrap_err();
        assert_eq!(
            error.code().to_string(),
            "ATL-PROJECT-0023",
            "{bad}: {error}"
        );
        assert!(
            error.to_string().contains(&format!("`{key}`")),
            "{bad}: {error}"
        );
    }
}
