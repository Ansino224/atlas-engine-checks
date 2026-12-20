//! The profile budget table of the settings (`profile.budgets`).

use crate::testutil::Scratch;
use crate::{profile_budgets, profile_budgets_of, Manifest};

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
