//! Property tests of the uninstall plan: it never names a path outside the install folder or
//! the recorded entries, and never one a kept group lists.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Component, Path, PathBuf};

use proptest::prelude::*;

use crate::test_support::{TempDir, INSTALL_ID};
use crate::{
    plan, Action, FileEntry, Group, GroupEntries, Keep, Manifest, RegKind, Registration, RelPath,
    Sentinel, INSTALLED_FILE, MANIFEST_FILE, SENTINEL_FILE,
};

fn part() -> impl Strategy<Value = String> {
    prop_oneof![
        "[a-c]{1,2}",
        Just("..".to_owned()),
        Just(".".to_owned()),
        Just(String::new()),
        Just("C:".to_owned()),
        Just(r"\".to_owned()),
        Just("a b".to_owned()),
        "[ -~]{1,3}",
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// A path that passes the check stays under any folder it is joined to, one normal part per
    /// part of the text.
    #[test]
    fn checked_path_never_leaves_the_folder(parts in prop::collection::vec(part(), 1..5)) {
        let text = parts.join("/");
        if let Ok(path) = RelPath::new(&text) {
            let root = Path::new("base").join("root");
            let joined = path.on(&root);
            let rest = joined.strip_prefix(&root).unwrap();
            prop_assert!(rest.components().all(|c| matches!(c, Component::Normal(_))));
            prop_assert_eq!(rest.components().count(), path.depth());
            prop_assert!(!text.split('/').any(|part| part.ends_with('.')));
        }
    }
}

/// Two dots inside a name are a name; a part that ends in a dot is refused.
#[test]
fn dots_inside_a_name_are_plain() {
    for text in ["..0", "a..b/c", ".a"] {
        assert!(RelPath::new(text).is_ok(), "{text}");
    }
    for text in ["..", "a/..", "a../b", "..."] {
        assert!(RelPath::new(text).is_err(), "{text}");
    }
}

const POOL: [&str; 9] = ["a", "b", "c", "a/b", "a/c", "b/a", "c/c/c", "x", "a b"];

fn rel_strategy() -> impl Strategy<Value = String> {
    prop::sample::select(&POOL[..]).prop_map(str::to_owned)
}

#[derive(Debug, Clone)]
struct GroupSpec {
    group: Group,
    files: Vec<String>,
    folders: Vec<String>,
    derived: Vec<String>,
    shortcut: bool,
}

fn group_spec(group: Group) -> impl Strategy<Value = GroupSpec> {
    (
        prop::collection::vec(rel_strategy(), 0..3),
        prop::collection::vec(rel_strategy(), 0..3),
        prop::collection::vec(rel_strategy(), 0..2),
        any::<bool>(),
    )
        .prop_map(move |(files, folders, derived, shortcut)| GroupSpec {
            group: group.clone(),
            files,
            folders,
            derived,
            shortcut,
        })
}

fn specs() -> impl Strategy<Value = Vec<GroupSpec>> {
    (
        group_spec(Group::Hub),
        group_spec(Group::Caches),
        group_spec(Group::Settings),
        group_spec(Group::Release("1".to_owned())),
        prop::collection::vec(any::<bool>(), 4),
    )
        .prop_map(|(a, b, c, d, take)| {
            [a, b, c, d]
                .into_iter()
                .zip(take)
                .filter_map(|(spec, keep)| keep.then_some(spec))
                .collect()
        })
}

/// Builds the manifest of `specs` on disk; `None` when the manifest is refused (overlaps).
fn build(dir: &Path, root: &Path, specs: &[GroupSpec]) -> Option<Manifest> {
    let mut groups = Vec::new();
    for (index, spec) in specs.iter().enumerate() {
        let mut entries = GroupEntries::new(spec.group.clone());
        let mut seen = BTreeSet::new();
        for path in &spec.files {
            if seen.insert(path.clone()) {
                entries.files.push(FileEntry {
                    path: RelPath::new(path).ok()?,
                    size: 1,
                    sha256: [0; 32],
                });
            }
        }
        for path in spec.folders.iter().filter(|p| seen.insert((*p).clone())) {
            entries.folders.push(RelPath::new(path).ok()?);
        }
        for path in spec.derived.iter().filter(|p| seen.insert((*p).clone())) {
            entries.derived.push(RelPath::new(path).ok()?);
        }
        if spec.shortcut {
            let link = dir.join("Start").join(format!("Atlas {index}.lnk"));
            let text = link.to_string_lossy().into_owned();
            entries
                .registrations
                .push(Registration::new(RegKind::Shortcut, &text, "").ok()?);
        }
        groups.push(entries);
    }
    let manifest = Manifest::new(groups).ok()?;
    for entries in manifest.groups() {
        for folder in &entries.folders {
            fs::create_dir_all(folder.on(root)).ok()?;
        }
        for derived in &entries.derived {
            let full = derived.on(root);
            fs::create_dir_all(&full).ok()?;
            let sentinel = Sentinel::new(INSTALL_ID, &full).ok()?;
            fs::write(full.join(SENTINEL_FILE), sentinel.to_text().ok()?).ok()?;
            fs::write(full.join("content"), b"derived").ok()?;
        }
    }
    for entries in manifest.groups() {
        for file in &entries.files {
            let full = file.path.on(root);
            fs::create_dir_all(full.parent()?).ok()?;
            fs::write(full, b"f").ok()?;
        }
    }
    Some(manifest)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    /// The plan names only the install folder joined with a path the manifest lists (or the
    /// install's own files, or the folder itself) and the shortcuts it records; never a path a
    /// kept group lists as a file or a derived root, nor a folder a kept group lists.
    #[test]
    fn plan_never_names_a_path_outside_the_root_or_the_manifest(
        specs in specs(),
        keep_mask in prop::collection::vec(any::<bool>(), 4),
        strays in prop::collection::vec(rel_strategy(), 0..3),
    ) {
        let dir = TempDir::new("plan_props");
        let root = dir.path().join("Atlas");
        fs::create_dir_all(&root).unwrap();
        let sentinel = Sentinel::new(INSTALL_ID, &root).unwrap();
        fs::write(root.join(SENTINEL_FILE), sentinel.to_text().unwrap()).unwrap();
        let Some(manifest) = build(dir.path(), &root, &specs) else {
            return Ok(());
        };
        for stray in &strays {
            let full = RelPath::new(&format!("{stray}-stray")).unwrap().on(&root);
            // Only beside what exists: a new parent folder would itself be the stray.
            if full.parent().is_some_and(Path::is_dir) {
                let _ = fs::write(full, b"mine");
            }
        }
        let mut keep = Keep::nothing();
        for (spec, kept) in specs.iter().zip(&keep_mask) {
            if *kept {
                keep = keep.with(spec.group.clone());
            }
        }
        let plan = plan(&root, &manifest, &keep, &[]).unwrap();

        let mut allowed: BTreeSet<PathBuf> = BTreeSet::new();
        let mut kept_paths: BTreeSet<RelPath> = BTreeSet::new();
        for entries in manifest.groups() {
            let kept = keep.keeps(&entries.group);
            for path in entries
                .files
                .iter()
                .map(|f| &f.path)
                .chain(&entries.folders)
                .chain(&entries.derived)
            {
                allowed.insert(path.on(&root));
                if kept {
                    kept_paths.insert(path.clone());
                }
            }
            for registration in &entries.registrations {
                allowed.insert(PathBuf::from(&registration.location));
            }
        }
        for name in [MANIFEST_FILE, INSTALLED_FILE, SENTINEL_FILE] {
            allowed.insert(root.join(name));
        }
        allowed.insert(root.clone());
        for path in plan.paths(&root) {
            prop_assert!(allowed.contains(&path), "{} is not recorded", path.display());
        }
        for action in &plan.actions {
            let named = match action {
                Action::RemoveFile { path, .. }
                | Action::RemoveTree { path, .. }
                | Action::RemoveEmptyFolder(path) => Some(path),
                _ => None,
            };
            if let Some(path) = named {
                prop_assert!(!kept_paths.contains(path), "{path:?} belongs to a kept group");
                prop_assert!(path.on(&root).starts_with(&root));
            }
        }
        for left in &plan.left {
            prop_assert!(left.contains("-stray"), "{left} was installed");
        }
    }
}
