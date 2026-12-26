//! Tests of the install manifest, its paths, groups and registrations.

use proptest::prelude::*;

use crate::test_support::{fixture, rel};
use crate::{
    FileEntry, Group, GroupEntries, Keep, Manifest, RegKind, Registration, RelPath, INSTALLED_FILE,
    MANIFEST_FILE, SENTINEL_FILE,
};

fn code<T: std::fmt::Debug>(result: atlas_core::Result<T>) -> String {
    match result {
        Ok(value) => format!("ok {value:?}"),
        Err(error) => error.code().to_string(),
    }
}

fn file(path: &str) -> FileEntry {
    FileEntry {
        path: rel(path),
        size: 3,
        sha256: [7; 32],
    }
}

#[test]
fn manifest_round_trips() {
    let fixture = fixture("manifest_round_trips");
    let text = fixture.manifest.to_text().unwrap();
    let back = Manifest::parse(MANIFEST_FILE, &text).unwrap();
    assert_eq!(back, fixture.manifest);
    assert_eq!(back.to_text().unwrap(), text);
    assert!(text.starts_with("//! atlas install_manifest 1"));
    assert_eq!(back.groups().len(), 5);
}

#[test]
fn relative_paths_never_leave_the_folder() {
    for good in [
        "hub",
        "engines/0.1.0/bin/atlas.exe",
        "a b/c.d",
        ".atlas-root2",
    ] {
        assert_eq!(RelPath::new(good).unwrap().as_str(), good);
    }
    for bad in [
        "",
        "/abs",
        "a/",
        "a//b",
        ".",
        "..",
        "a/../b",
        "a/./b",
        "C:/x",
        "C:x",
        r"a\b",
        r"\\server\share",
        "a/b:stream",
        "a\0b",
        "a/b.",
        "a/b ",
        "a/<b>",
        "a/b?",
        "a/b*",
        "a/b|c",
        "a/\"b\"",
    ] {
        assert_eq!(code(RelPath::new(bad)), "ATL-INSTALL-0002", "{bad:?}");
    }
    assert_eq!(code(RelPath::new(&"a".repeat(1025))), "ATL-INSTALL-0002");
}

#[test]
fn relative_path_parts() {
    let path = rel("engines/0.1.0/bin");
    assert_eq!(path.name(), "bin");
    assert_eq!(path.depth(), 3);
    assert!(path.is_within(&rel("engines")));
    assert!(path.is_within(&rel("engines/0.1.0/bin")));
    assert!(!rel("engines2").is_within(&rel("engines")));
    assert!(!rel("engines").is_within(&path));
    assert_eq!(path.child("x").unwrap(), rel("engines/0.1.0/bin/x"));
    assert_eq!(code(path.child("..")), "ATL-INSTALL-0002");
    let root = std::path::Path::new("base");
    assert_eq!(
        path.on(root),
        root.join("engines").join("0.1.0").join("bin")
    );
}

#[test]
fn group_names_round_trip() {
    for group in [
        Group::Release("0.1.0-beta.1+build.7".to_owned()),
        Group::Hub,
        Group::Caches,
        Group::Settings,
    ] {
        assert_eq!(Group::parse(&group.name()).unwrap(), group);
    }
    for bad in [
        "",
        "release",
        "release/",
        "release/../x",
        "Hub",
        "projects",
        "releases",
    ] {
        assert_eq!(code(Group::parse(bad)), "ATL-INSTALL-0006", "{bad:?}");
    }
}

#[test]
fn keep_reads_a_list_of_groups() {
    let keep = Keep::parse("settings, release/0.1.0").unwrap();
    assert!(keep.keeps(&Group::Settings));
    assert!(keep.keeps(&Group::Release("0.1.0".to_owned())));
    assert!(!keep.keeps(&Group::Release("0.2.0".to_owned())));
    assert!(!keep.keeps(&Group::Hub));
    let all = Keep::parse("releases,caches").unwrap();
    assert!(all.keeps(&Group::Release("9".to_owned())));
    assert!(all.keeps(&Group::Caches));
    assert!(!all.keeps(&Group::Settings));
    assert_eq!(Keep::parse("").unwrap(), Keep::nothing());
    assert_eq!(code(Keep::parse("settings,projects")), "ATL-INSTALL-0006");
}

#[test]
fn registration_refuses_a_machine_key_and_bad_shortcuts() {
    let key = r"HKCU\Software\Atlas";
    assert!(Registration::new(RegKind::RegistryKey, key, "").is_ok());
    assert!(Registration::new(RegKind::RegistryValue, key, "").is_ok());
    assert!(Registration::new(RegKind::RegistryValue, key, "Name").is_ok());
    assert!(Registration::new(RegKind::Shortcut, r"C:\Users\a\Atlas Hub.lnk", "").is_ok());
    assert!(Registration::new(RegKind::Shortcut, "/home/a/Atlas Hub.lnk", "").is_ok());
    for (kind, location, value) in [
        (RegKind::RegistryKey, r"HKLM\Software\Atlas", ""),
        (RegKind::UninstallKey, r"HKEY_LOCAL_MACHINE\Software", ""),
        (RegKind::RegistryKey, r"HKCU\", ""),
        (RegKind::RegistryKey, r"HKCU\Software\\Atlas", ""),
        (RegKind::RegistryKey, r"HKCU\Software\..\Atlas", ""),
        (RegKind::RegistryKey, key, "a value on a key"),
        (RegKind::Shortcut, "Atlas Hub.lnk", ""),
        (RegKind::Shortcut, r"C:\Users\a\Atlas Hub.exe", ""),
        (RegKind::Shortcut, r"C:\Users\..\Atlas Hub.lnk", ""),
        (RegKind::Shortcut, r"C:\Users\a\Atlas Hub.lnk", "value"),
    ] {
        assert_eq!(
            code(Registration::new(kind, location, value)),
            "ATL-INSTALL-0001",
            "{kind:?} {location:?} {value:?}"
        );
    }
}

#[test]
fn manifest_refuses_overlaps_and_reserved_names() {
    let with = |groups: Vec<GroupEntries>| code(Manifest::new(groups));
    let mut hub = GroupEntries::new(Group::Hub);
    hub.files.push(file("hub/a.exe"));
    assert!(Manifest::new(vec![hub.clone()]).is_ok());
    // A group named twice.
    assert_eq!(with(vec![hub.clone(), hub.clone()]), "ATL-INSTALL-0001");
    // A file listed by two groups.
    let mut other = GroupEntries::new(Group::Caches);
    other.files.push(file("hub/a.exe"));
    assert_eq!(with(vec![hub.clone(), other]), "ATL-INSTALL-0001");
    // A file or a folder inside a file.
    let mut inside = GroupEntries::new(Group::Caches);
    inside.files.push(file("hub/a.exe/b"));
    assert_eq!(with(vec![hub.clone(), inside]), "ATL-INSTALL-0001");
    let mut folder_inside = GroupEntries::new(Group::Caches);
    folder_inside.folders.push(rel("hub/a.exe/c"));
    assert_eq!(with(vec![hub.clone(), folder_inside]), "ATL-INSTALL-0001");
    // A file inside a derived root, and a derived root inside another.
    let mut caches = GroupEntries::new(Group::Caches);
    caches.derived.push(rel("hub"));
    assert_eq!(with(vec![hub.clone(), caches]), "ATL-INSTALL-0001");
    let mut nested = GroupEntries::new(Group::Caches);
    nested.derived.push(rel("cache"));
    nested.derived.push(rel("cache/inner"));
    assert_eq!(with(vec![nested]), "ATL-INSTALL-0001");
    // A folder inside a derived root.
    let mut folder_in = GroupEntries::new(Group::Caches);
    folder_in.derived.push(rel("cache"));
    folder_in.folders.push(rel("cache/x"));
    assert_eq!(with(vec![folder_in]), "ATL-INSTALL-0001");
    // The install's own files and a project manifest are never listed.
    for reserved in [
        SENTINEL_FILE,
        MANIFEST_FILE,
        INSTALLED_FILE,
        "state/game/project.atl",
    ] {
        let mut group = GroupEntries::new(Group::Settings);
        group.files.push(file(reserved));
        assert_eq!(with(vec![group]), "ATL-INSTALL-0001", "{reserved}");
    }
    // Only a release lists one: its own samples, and no other place.
    for (path, good) in [
        ("engines/1/samples/lab/project.atl", true),
        ("engines/1/samples/lab/zone/project.atl", true),
        ("engines/1/samples/project.atl", false),
        ("engines/1/project.atl", false),
        ("engines/2/samples/lab/project.atl", false),
        ("state/samples/lab/project.atl", false),
    ] {
        let mut group = GroupEntries::new(Group::Release("1".to_owned()));
        group.files.push(file(path));
        assert_eq!(Manifest::new(vec![group]).is_ok(), good, "{path}");
    }
    // A registration recorded twice.
    let mut twice = GroupEntries::new(Group::Hub);
    let key = Registration::new(RegKind::UninstallKey, r"HKCU\Software\Atlas", "").unwrap();
    twice.registrations.push(key.clone());
    twice.registrations.push(key);
    assert_eq!(with(vec![twice]), "ATL-INSTALL-0001");
    // Two groups may list the same parent folder.
    let mut a = GroupEntries::new(Group::Release("1".to_owned()));
    a.folders.push(rel("engines"));
    let mut b = GroupEntries::new(Group::Release("2".to_owned()));
    b.folders.push(rel("engines"));
    assert!(Manifest::new(vec![a, b]).is_ok());
}

#[test]
fn manifest_text_errors_are_coded() {
    let parse = |text: &str| code(Manifest::parse(MANIFEST_FILE, text));
    assert_eq!(
        parse("//! atlas scene 1\n{ groups: [] }\n"),
        "ATL-INSTALL-0001"
    );
    assert_eq!(
        parse("//! atlas install_manifest 2\n{ groups: [] }\n"),
        "ATL-INSTALL-0001"
    );
    assert_eq!(
        parse("//! atlas install_manifest 1\n{ groups: [], extra: 1 }\n"),
        "ATL-INSTALL-0001"
    );
    assert_eq!(
        parse(
            "//! atlas install_manifest 1\n{ groups: [{ group: \"hub\", files: [{ path: \"../x\", size: 1, sha256: \"00\" }], folders: [], registrations: [], derived: [] }] }\n"
        ),
        "ATL-INSTALL-0002"
    );
    assert_eq!(
        parse(
            "//! atlas install_manifest 1\n{ groups: [{ group: \"hub\", files: [{ path: \"x\", size: 1, sha256: \"0g\" }], folders: [], registrations: [], derived: [] }] }\n"
        ),
        "ATL-INSTALL-0001"
    );
    assert_eq!(
        parse(
            "//! atlas install_manifest 1\n{ groups: [{ group: \"games\", files: [], folders: [], registrations: [], derived: [] }] }\n"
        ),
        "ATL-INSTALL-0006"
    );
    assert_eq!(
        parse("//! atlas install_manifest 1\n{ groups: [] }\n"),
        "ok Manifest { groups: [] }"
    );
}

#[test]
fn kept_manifest_holds_only_kept_groups() {
    let fixture = fixture("kept_manifest_holds_only_kept_groups");
    let kept = fixture
        .manifest
        .kept(&Keep::nothing().with(Group::Settings))
        .unwrap();
    assert_eq!(kept.groups().len(), 1);
    assert_eq!(kept.groups()[0].group, Group::Settings);
    assert!(fixture.manifest.kept(&Keep::nothing()).is_none());
}

#[test]
fn old_install_manifest_fixtures_load() {
    let text = include_str!("../tests/fixtures/formats/install_manifest/v1/install-manifest.atl");
    let manifest = Manifest::parse(MANIFEST_FILE, text).unwrap();
    assert_eq!(manifest.groups().len(), 4);
    assert_eq!(
        manifest.groups()[0].group,
        Group::Release("0.1.0-beta.1".to_owned())
    );
    assert_eq!(manifest.groups()[0].files[0].size, 12);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// Fuzz-lite: any text, and any small change of a valid manifest, reads or fails with a
    /// coded error, never a panic.
    #[test]
    fn random_manifest_text_never_panics(
        text in ".{0,300}",
        cut in 0usize..2000,
        insert in "[\\[\\]{}:,\"./a-z0-9 \\\\]{0,8}",
    ) {
        let _ = Manifest::parse(MANIFEST_FILE, &text);
        let _ = Manifest::parse(MANIFEST_FILE, &format!("//! atlas install_manifest 1\n{text}"));
        let valid = include_str!("../tests/fixtures/formats/install_manifest/v1/install-manifest.atl");
        let mut at = cut.min(valid.len());
        while !valid.is_char_boundary(at) {
            at -= 1;
        }
        let changed = format!("{}{insert}{}", &valid[..at], &valid[at..]);
        if let Err(error) = Manifest::parse(MANIFEST_FILE, &changed) {
            prop_assert!(error.code().to_string().starts_with("ATL-"));
        }
    }
}
