//! Tests of the uninstall plan on the fixture install.

use std::collections::BTreeSet;
use std::fs;

use crate::test_support::{fixture, rel, simulate, INSTALL_ID, UNINSTALL_KEY};
use crate::{
    plan, Action, Group, GroupEntries, Keep, Manifest, RegKind, Sentinel, INSTALLED_FILE,
    MANIFEST_FILE, PROJECT_MANIFEST, SENTINEL_FILE,
};

fn code<T: std::fmt::Debug>(result: atlas_core::Result<T>) -> String {
    match result {
        Ok(value) => format!("ok {value:?}"),
        Err(error) => error.code().to_string(),
    }
}

/// What the plan removes, as text: files, trees, folders and registrations.
fn named(actions: &[Action]) -> BTreeSet<String> {
    actions
        .iter()
        .map(|action| match action {
            Action::RemoveRegistration(r) => {
                format!("reg {} {} {}", r.kind.name(), r.location, r.value)
            }
            Action::RemoveFile { path, .. } => format!("file {}", path.as_str()),
            Action::RemoveTree { path, .. } => format!("tree {}", path.as_str()),
            Action::RemoveEmptyFolder(path) => format!("folder {}", path.as_str()),
            Action::RemoveInstallFile(name) => format!("install {name}"),
            Action::RemoveInstallFolder => "install folder".to_owned(),
        })
        .collect()
}

/// The same set built from a manifest's groups.
fn listed(manifest: &Manifest, groups: &[Group]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for entries in manifest
        .groups()
        .iter()
        .filter(|e| groups.contains(&e.group))
    {
        for r in &entries.registrations {
            out.insert(format!("reg {} {} {}", r.kind.name(), r.location, r.value));
        }
        for f in &entries.files {
            out.insert(format!("file {}", f.path.as_str()));
        }
        for d in &entries.derived {
            out.insert(format!("tree {}", d.as_str()));
        }
        for d in &entries.folders {
            out.insert(format!("folder {}", d.as_str()));
        }
    }
    out
}

fn all_groups(manifest: &Manifest) -> Vec<Group> {
    manifest.groups().iter().map(|e| e.group.clone()).collect()
}

#[test]
fn plan_lists_exactly_the_manifest() {
    let fixture = fixture("plan_lists_exactly_the_manifest");
    let plan = plan(&fixture.root, &fixture.manifest, &Keep::nothing(), &[]).unwrap();
    let mut expected = listed(&fixture.manifest, &all_groups(&fixture.manifest));
    for name in [MANIFEST_FILE, INSTALLED_FILE, SENTINEL_FILE] {
        expected.insert(format!("install {name}"));
    }
    expected.insert("install folder".to_owned());
    assert_eq!(named(&plan.actions), expected);
    assert_eq!(plan.actions.len(), expected.len(), "no step twice");
    assert!(plan.left.is_empty(), "{:?}", plan.left);
    assert!(plan.absent.is_empty(), "{:?}", plan.absent);
    assert!(plan.kept.is_empty());
    assert_eq!(plan.remaining, None);
    // Every file and derived root counted: the files' bytes plus each tree's content.
    let files: u64 = fixture
        .manifest
        .groups()
        .iter()
        .flat_map(|e| e.files.iter().map(|f| f.size))
        .sum();
    let sentinels: u64 = ["cache", "logs", "update"]
        .iter()
        .map(|d| {
            fs::metadata(rel(d).on(&fixture.root).join(SENTINEL_FILE))
                .unwrap()
                .len()
        })
        .sum();
    assert_eq!(plan.bytes, files + sentinels + 6 + 8);
}

#[test]
fn steps_come_in_the_order_of_section_6() {
    let fixture = fixture("steps_come_in_the_order_of_section_6");
    let plan = plan(&fixture.root, &fixture.manifest, &Keep::nothing(), &[]).unwrap();
    let rank = |action: &Action| match action {
        Action::RemoveRegistration(r) if r.kind != RegKind::UninstallKey => 0,
        Action::RemoveFile { .. } => 1,
        Action::RemoveTree { .. } => 2,
        Action::RemoveEmptyFolder(_) => 3,
        Action::RemoveRegistration(_) => 4,
        Action::RemoveInstallFile(_) => 5,
        Action::RemoveInstallFolder => 6,
    };
    let ranks: Vec<_> = plan.actions.iter().map(rank).collect();
    let mut sorted = ranks.clone();
    sorted.sort_unstable();
    assert_eq!(ranks, sorted);
    // Folders deepest first, so a parent comes after its children.
    let folders: Vec<_> = plan
        .actions
        .iter()
        .filter_map(|a| match a {
            Action::RemoveEmptyFolder(p) => Some(p.clone()),
            _ => None,
        })
        .collect();
    for (i, a) in folders.iter().enumerate() {
        for b in &folders[i + 1..] {
            assert!(!b.is_within(a) || a == b, "{a:?} before its child {b:?}");
        }
    }
    // The sentinel goes last of the install's own files.
    let install: Vec<_> = plan
        .actions
        .iter()
        .filter_map(|a| match a {
            Action::RemoveInstallFile(name) => Some(*name),
            _ => None,
        })
        .collect();
    assert_eq!(install, [MANIFEST_FILE, INSTALLED_FILE, SENTINEL_FILE]);
    assert_eq!(plan.actions.last(), Some(&Action::RemoveInstallFolder));
}

#[test]
fn hand_placed_file_is_reported_not_removed() {
    let fixture = fixture("hand_placed_file_is_reported_not_removed");
    fs::write(fixture.root.join("hub").join("notes.txt"), b"mine").unwrap();
    fs::write(fixture.root.join("readme.txt"), b"mine").unwrap();
    fs::create_dir_all(fixture.root.join("engines").join("mine").join("deep")).unwrap();
    let plan = plan(&fixture.root, &fixture.manifest, &Keep::nothing(), &[]).unwrap();
    assert_eq!(plan.left, ["engines/mine", "hub/notes.txt", "readme.txt"]);
    let names = named(&plan.actions);
    assert!(names
        .iter()
        .all(|n| !n.contains("notes") && !n.contains("readme") && !n.contains("mine")));
    // The folders that hold them are still asked to go only if empty.
    assert!(names.contains("folder hub"));
}

#[test]
fn folder_with_a_project_is_refused() {
    let fixture = fixture("folder_with_a_project_is_refused");
    let project = fixture.root.join("cache").join("game");
    fs::create_dir_all(&project).unwrap();
    fs::write(project.join(PROJECT_MANIFEST), b"x").unwrap();
    assert_eq!(
        code(plan(
            &fixture.root,
            &fixture.manifest,
            &Keep::nothing(),
            &[]
        )),
        "ATL-INSTALL-0004"
    );
    // Kept, the cache is not looked into.
    let keep = Keep::nothing().with(Group::Caches);
    assert!(plan(&fixture.root, &fixture.manifest, &keep, &[]).is_ok());
}

#[test]
fn project_in_an_owned_folder_is_left_alone() {
    let fixture = fixture("project_in_an_owned_folder_is_left_alone");
    let project = fixture.root.join("state").join("game");
    fs::create_dir_all(&project).unwrap();
    fs::write(project.join(PROJECT_MANIFEST), b"x").unwrap();
    let plan = plan(&fixture.root, &fixture.manifest, &Keep::nothing(), &[]).unwrap();
    assert_eq!(plan.left, ["state/game"]);
}

#[test]
fn registered_project_inside_what_goes_is_refused() {
    let fixture = fixture("registered_project_inside_what_goes_is_refused");
    let inside = fixture.root.join("logs").join("p");
    assert_eq!(
        code(plan(
            &fixture.root,
            &fixture.manifest,
            &Keep::nothing(),
            &[inside]
        )),
        "ATL-INSTALL-0004"
    );
    let around = fixture.root.join("engines").join("0.1.0-beta.1");
    assert_eq!(
        code(plan(
            &fixture.root,
            &fixture.manifest,
            &Keep::nothing(),
            &[around]
        )),
        "ATL-INSTALL-0004"
    );
    assert_eq!(
        code(plan(
            &fixture.root,
            &fixture.manifest,
            &Keep::nothing(),
            std::slice::from_ref(&fixture.root)
        )),
        "ATL-INSTALL-0004"
    );
    // A project that holds the whole install folder.
    let above = fixture.dir.path().to_path_buf();
    assert_eq!(
        code(plan(
            &fixture.root,
            &fixture.manifest,
            &Keep::nothing(),
            &[above]
        )),
        "ATL-INSTALL-0004"
    );
    // A project elsewhere, or in a kept group, changes nothing.
    let elsewhere = fixture.dir.path().join("Projects").join("p");
    assert!(plan(
        &fixture.root,
        &fixture.manifest,
        &Keep::nothing(),
        &[elsewhere]
    )
    .is_ok());
    let keep = Keep::nothing().with(Group::Caches);
    let in_kept = fixture.root.join("logs").join("p");
    assert!(plan(&fixture.root, &fixture.manifest, &keep, &[in_kept]).is_ok());
    // Names that only start like a removed folder or the install folder are other folders.
    let beside = [
        fixture.root.join("logs-old"),
        fixture.root.join("engines2"),
        fixture.dir.path().join("Atlas2"),
    ];
    assert!(plan(&fixture.root, &fixture.manifest, &Keep::nothing(), &beside).is_ok());
}

#[test]
fn no_recursive_delete_without_a_sentinel() {
    let fixture = fixture("no_recursive_delete_without_a_sentinel");
    fs::remove_file(fixture.root.join("logs").join(SENTINEL_FILE)).unwrap();
    assert_eq!(
        code(plan(
            &fixture.root,
            &fixture.manifest,
            &Keep::nothing(),
            &[]
        )),
        "ATL-INSTALL-0003"
    );
    // A sentinel of another install, or written for another folder, is not this install's.
    let other = Sentinel::new(&"f".repeat(32), &rel("logs").on(&fixture.root)).unwrap();
    fs::write(
        fixture.root.join("logs").join(SENTINEL_FILE),
        other.to_text().unwrap(),
    )
    .unwrap();
    assert_eq!(
        code(plan(
            &fixture.root,
            &fixture.manifest,
            &Keep::nothing(),
            &[]
        )),
        "ATL-INSTALL-0003"
    );
    let moved = Sentinel::new(INSTALL_ID, &rel("cache").on(&fixture.root)).unwrap();
    fs::write(
        fixture.root.join("logs").join(SENTINEL_FILE),
        moved.to_text().unwrap(),
    )
    .unwrap();
    assert_eq!(
        code(plan(
            &fixture.root,
            &fixture.manifest,
            &Keep::nothing(),
            &[]
        )),
        "ATL-INSTALL-0003"
    );
    // And the install folder itself.
    fs::remove_file(fixture.root.join(SENTINEL_FILE)).unwrap();
    assert_eq!(
        code(plan(
            &fixture.root,
            &fixture.manifest,
            &Keep::nothing(),
            &[]
        )),
        "ATL-INSTALL-0003"
    );
}

#[test]
fn kept_group_stays_in_the_manifest() {
    let fixture = fixture("kept_group_stays_in_the_manifest");
    let keep = Keep::parse("settings,release/0.1.0-beta.1").unwrap();
    let plan = plan(&fixture.root, &fixture.manifest, &keep, &[]).unwrap();
    let kept = [Group::Release("0.1.0-beta.1".to_owned()), Group::Settings];
    assert_eq!(plan.kept, kept);
    let remaining = plan.remaining.clone().unwrap();
    let remaining_groups: Vec<_> = remaining.groups().iter().map(|e| e.group.clone()).collect();
    assert_eq!(remaining_groups, kept);
    // Nothing of a kept group is planned; the folder both releases list stays.
    let removed: Vec<_> = all_groups(&fixture.manifest)
        .into_iter()
        .filter(|g| !kept.contains(g))
        .collect();
    let mut expected = listed(&fixture.manifest, &removed);
    expected.remove("folder engines");
    assert_eq!(named(&plan.actions), expected);
    assert!(!plan.actions.iter().any(|a| matches!(
        a,
        Action::RemoveInstallFile(_) | Action::RemoveInstallFolder
    )));
}

#[test]
fn absent_entries_are_listed_not_planned() {
    let fixture = fixture("absent_entries_are_listed_not_planned");
    fs::remove_file(fixture.root.join("hub").join("atlas-hub.exe")).unwrap();
    fs::remove_dir_all(fixture.root.join("update")).unwrap();
    let plan = plan(&fixture.root, &fixture.manifest, &Keep::nothing(), &[]).unwrap();
    assert_eq!(plan.absent, [rel("hub/atlas-hub.exe"), rel("update")]);
    let names = named(&plan.actions);
    assert!(!names.contains("file hub/atlas-hub.exe"));
    assert!(!names.contains("tree update"));
}

#[test]
fn dry_run_names_every_step_and_the_total() {
    let fixture = fixture("dry_run_names_every_step_and_the_total");
    fs::write(fixture.root.join("readme.txt"), b"mine").unwrap();
    let keep = Keep::nothing().with(Group::Settings);
    let plan = plan(&fixture.root, &fixture.manifest, &keep, &[]).unwrap();
    let text = plan.dry_run_text(&fixture.root);
    let lines: Vec<_> = text.lines().collect();
    assert!(
        lines[0].contains(&*fixture.root.to_string_lossy()),
        "{text}"
    );
    assert!(
        text.contains("remove file hub/atlas-hub.exe (19 bytes)"),
        "{text}"
    );
    assert!(
        text.contains("remove folder and its content cache ("),
        "{text}"
    );
    assert!(
        text.contains("remove folder if empty engines/0.1.0-beta.1/bin"),
        "{text}"
    );
    assert!(
        text.contains(&format!("remove uninstall_key {UNINSTALL_KEY}")),
        "{text}"
    );
    assert!(text.contains("keep group settings"), "{text}");
    assert!(
        text.contains("leave readme.txt (not installed by Atlas)"),
        "{text}"
    );
    assert_eq!(
        *lines.last().unwrap(),
        format!("total {} bytes", plan.bytes)
    );
    // One line per step, plus the header, the kept group, the left file and the total.
    assert_eq!(lines.len(), plan.actions.len() + 4, "{text}");
}

#[test]
fn simulated_full_uninstall_leaves_nothing_under_the_folder() {
    let mut fixture = fixture("simulated_full_uninstall_leaves_nothing_under_the_folder");
    let plan = plan(&fixture.root, &fixture.manifest, &Keep::nothing(), &[]).unwrap();
    simulate(&mut fixture, &plan);
    assert!(!fixture.root.exists());
    assert!(!fixture.shortcut.exists());
    assert_eq!(
        crate::Registry::value_names(&fixture.registry, UNINSTALL_KEY).unwrap(),
        None
    );
}

#[test]
fn a_group_with_nothing_on_disk_plans_only_its_registrations() {
    let fixture = fixture("a_group_with_nothing_on_disk_plans_only_its_registrations");
    let mut hub = GroupEntries::new(Group::Hub);
    hub.registrations.push(
        crate::Registration::new(RegKind::RegistryValue, UNINSTALL_KEY, "DisplayName").unwrap(),
    );
    let manifest = Manifest::new(vec![hub]).unwrap();
    let plan = plan(&fixture.root, &manifest, &Keep::nothing(), &[]).unwrap();
    assert_eq!(
        named(&plan.actions[..1]),
        BTreeSet::from([format!("reg registry_value {UNINSTALL_KEY} DisplayName")])
    );
    // What the fixture installed is not in this manifest, so it is left, not planned.
    assert!(plan.left.contains(&"hub".to_owned()), "{:?}", plan.left);
}
