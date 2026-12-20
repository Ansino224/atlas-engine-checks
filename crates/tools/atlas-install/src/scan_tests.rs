//! Tests of the leftover scan on the fixture install and the in-memory registry.

use std::fs;

use crate::test_support::{fixture, simulate, MUI_CACHE, UNINSTALL_KEY};
use crate::{plan, scan, Finding, Group, Keep, MemoryRegistry, Registry};

#[test]
fn memory_registry_keeps_keys_and_values() {
    let mut registry = MemoryRegistry::new();
    assert!(registry.is_empty());
    assert_eq!(registry.value_names(r"HKCU\A").unwrap(), None);
    registry.create_key(r"HKCU\A");
    assert_eq!(registry.value_names(r"HKCU\A").unwrap(), Some(Vec::new()));
    registry.set(r"HKCU\A", "Two", "2");
    registry.set(r"HKCU\A", "One", "1");
    registry.set(r"HKCU\A\Sub", "X", "x");
    assert_eq!(
        registry.value_names(r"HKCU\A").unwrap(),
        Some(vec!["One".to_owned(), "Two".to_owned()])
    );
    registry.remove_value(r"HKCU\A", "One");
    assert_eq!(
        registry.value_names(r"HKCU\A").unwrap(),
        Some(vec!["Two".to_owned()])
    );
    registry.set(r"HKCU\AB", "Y", "y");
    registry.remove_key(r"HKCU\A");
    assert_eq!(registry.value_names(r"HKCU\A").unwrap(), None);
    assert_eq!(registry.value_names(r"HKCU\A\Sub").unwrap(), None);
    assert_eq!(
        registry.value_names(r"HKCU\AB").unwrap(),
        Some(vec!["Y".to_owned()])
    );
}

#[test]
fn scan_of_a_fresh_install_is_empty() {
    let fixture = fixture("scan_of_a_fresh_install_is_empty");
    let findings = scan(
        &fixture.root,
        Some(&fixture.manifest),
        &fixture.registry,
        &fixture.watch,
    )
    .unwrap();
    assert_eq!(findings, []);
}

#[test]
fn scan_after_full_removal_is_empty() {
    let mut fixture = fixture("scan_after_full_removal_is_empty");
    let plan = plan(&fixture.root, &fixture.manifest, &Keep::nothing(), &[]).unwrap();
    simulate(&mut fixture, &plan);
    let findings = scan(&fixture.root, None, &fixture.registry, &fixture.watch).unwrap();
    assert_eq!(findings, []);
    // The other program's value in the shared cache was never touched.
    assert_eq!(
        fixture
            .registry
            .value_names(MUI_CACHE)
            .unwrap()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn scan_after_a_kept_settings_uninstall_is_empty() {
    let mut fixture = fixture("scan_after_a_kept_settings_uninstall_is_empty");
    let keep = Keep::nothing().with(Group::Settings);
    let plan = plan(&fixture.root, &fixture.manifest, &keep, &[]).unwrap();
    simulate(&mut fixture, &plan);
    let manifest = fixture.manifest.clone();
    let findings = scan(
        &fixture.root,
        Some(&manifest),
        &fixture.registry,
        &fixture.watch,
    )
    .unwrap();
    assert_eq!(findings, []);
    assert!(fixture
        .root
        .join("config")
        .join("preferences.atl")
        .is_file());
}

#[test]
fn scan_finds_a_stray_registry_value() {
    let mut fixture = fixture("scan_finds_a_stray_registry_value");
    let root_text = fixture.root.to_string_lossy().into_owned();
    let ours = format!(r"{root_text}\hub\atlas-hub.exe.FriendlyAppName");
    fixture.registry.set(MUI_CACHE, &ours, "Atlas Hub");
    let findings = scan(
        &fixture.root,
        Some(&fixture.manifest),
        &fixture.registry,
        &fixture.watch,
    )
    .unwrap();
    assert_eq!(
        findings,
        [Finding::RegistryStray {
            key: MUI_CACHE.to_owned(),
            value: Some(ours.clone()),
        }]
    );
    // After a full uninstall that left the uninstall key and the cache value behind.
    let plan = plan(&fixture.root, &fixture.manifest, &Keep::nothing(), &[]).unwrap();
    simulate(&mut fixture, &plan);
    fixture
        .registry
        .set(UNINSTALL_KEY, "DisplayName", "Atlas Engine");
    let findings = scan(&fixture.root, None, &fixture.registry, &fixture.watch).unwrap();
    assert_eq!(
        findings,
        [
            Finding::RegistryStray {
                key: MUI_CACHE.to_owned(),
                value: Some(ours),
            },
            Finding::RegistryStray {
                key: UNINSTALL_KEY.to_owned(),
                value: Some("DisplayName".to_owned()),
            },
        ]
    );
    fixture.registry.remove_value(UNINSTALL_KEY, "DisplayName");
    let findings = scan(&fixture.root, None, &fixture.registry, &fixture.watch).unwrap();
    assert!(findings.contains(&Finding::RegistryStray {
        key: UNINSTALL_KEY.to_owned(),
        value: None,
    }));
}

#[test]
fn scan_finds_changed_missing_and_stray_files() {
    let fixture = fixture("scan_finds_changed_missing_and_stray_files");
    let root = &fixture.root;
    fs::write(
        root.join("hub").join("atlas-hub.exe"),
        b"MZ the hub of atlaz",
    )
    .unwrap();
    fs::write(root.join("config").join("preferences.atl"), b"longer prefs").unwrap();
    fs::remove_file(root.join("state").join("recent.atl")).unwrap();
    fs::remove_dir_all(root.join("logs")).unwrap();
    fs::write(root.join("engines").join("left.txt"), b"x").unwrap();
    fs::remove_file(&fixture.shortcut).unwrap();
    let mut registry = fixture.registry.clone();
    registry.remove_key(UNINSTALL_KEY);
    let findings = scan(root, Some(&fixture.manifest), &registry, &fixture.watch).unwrap();
    let mut expected = vec![
        Finding::Changed("config/preferences.atl".to_owned()),
        Finding::Missing("logs".to_owned()),
        Finding::Missing("state/recent.atl".to_owned()),
        Finding::Stray("engines/left.txt".to_owned()),
        Finding::ShortcutMissing(fixture.shortcut.clone()),
        Finding::RegistryMissing {
            key: UNINSTALL_KEY.to_owned(),
            value: None,
        },
    ];
    if cfg!(feature = "verify") {
        expected.push(Finding::Changed("hub/atlas-hub.exe".to_owned()));
    }
    expected.sort();
    assert_eq!(findings, expected);
}

#[test]
fn scan_with_no_manifest_reports_what_is_left() {
    let mut fixture = fixture("scan_with_no_manifest_reports_what_is_left");
    let plan = plan(&fixture.root, &fixture.manifest, &Keep::nothing(), &[]).unwrap();
    simulate(&mut fixture, &plan);
    fs::create_dir_all(&fixture.root).unwrap();
    let findings = scan(&fixture.root, None, &fixture.registry, &fixture.watch).unwrap();
    assert_eq!(findings, [Finding::Stray(".".to_owned())]);
    fs::write(fixture.root.join("a.txt"), b"x").unwrap();
    fs::write(&fixture.shortcut, b"L").unwrap();
    let findings = scan(&fixture.root, None, &fixture.registry, &fixture.watch).unwrap();
    assert_eq!(
        findings,
        [
            Finding::Stray("a.txt".to_owned()),
            Finding::ShortcutStray(fixture.shortcut.clone()),
        ]
    );
    // With no manifest, the install's own files are leftovers too.
    fs::remove_file(fixture.root.join("a.txt")).unwrap();
    fs::write(fixture.root.join(crate::SENTINEL_FILE), b"x").unwrap();
    let findings = scan(&fixture.root, None, &fixture.registry, &fixture.watch).unwrap();
    assert!(findings.contains(&Finding::Stray(crate::SENTINEL_FILE.to_owned())));
}
