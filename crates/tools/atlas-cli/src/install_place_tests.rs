//! Tests of where `atlas uninstall` looks for a running Hub or Studio (L-install-18): in the
//! install's own state folder and in the person's, whatever folder the install is in. Every place
//! is a folder of the test's own and the registry is a `MemoryRegistry`.

#![expect(clippy::unwrap_used, reason = "a helper of a test may unwrap")]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use atlas_install::{person_states, MemoryRegistry, Places, RunningLock, Watch};

use super::tests::{installed_in, places};
use super::{copy_first, uninstall_request, uninstall_with, UninstallArgs};
use crate::testutil::Scratch;

/// Every file under `dir` with its bytes.
fn files(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(folder) = stack.pop() {
        for entry in fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
            } else if let Ok(bytes) = fs::read(&path) {
                found.insert(path, bytes);
            }
        }
    }
    found
}

/// An install in a folder of the person's choosing, not `%LOCALAPPDATA%\Atlas`.
fn elsewhere(dir: &Path, registry: &mut MemoryRegistry) -> (Places, Watch) {
    let places = Places {
        root: dir.join("Local").join("Programs").join("Atlas Engine"),
        ..places(dir)
    };
    fs::create_dir_all(places.root.parent().unwrap()).unwrap();
    installed_in(dir, places, registry)
}

fn yes() -> UninstallArgs {
    UninstallArgs {
        yes: true,
        remove_settings: true,
        ..UninstallArgs::default()
    }
}

#[test]
fn uninstall_elsewhere_refuses_while_a_hub_holds_the_persons_state_and_removes_nothing() {
    let scratch = Scratch::new();
    let mut registry = MemoryRegistry::new();
    let (places, watch) = elsewhere(scratch.path(), &mut registry);
    let states = person_states(Some(&scratch.path().join("Local")));
    let hub = RunningLock::hold(&states[0], "Atlas Hub").unwrap();
    let before = files(scratch.path());
    let kept = registry.clone();

    let outcome = uninstall_with(
        &yes(),
        &places.root,
        states.clone(),
        watch.clone(),
        &mut registry,
    );
    assert_eq!(outcome.code, 2, "{outcome:?}");
    assert!(
        outcome.stderr.join("\n").contains("ATL-INSTALL-0016"),
        "{outcome:?}"
    );
    assert_eq!(files(scratch.path()), before, "nothing was removed");
    assert_eq!(registry, kept);

    drop(hub);
    let outcome = uninstall_with(&yes(), &places.root, states, watch, &mut registry);
    assert_eq!(outcome.code, 0, "{outcome:?}");
    assert!(!places.root.exists());
}

#[test]
fn the_first_process_refuses_before_its_copy_starts() {
    let scratch = Scratch::new();
    let mut registry = MemoryRegistry::new();
    let (places, watch) = elsewhere(scratch.path(), &mut registry);
    let states = person_states(Some(&scratch.path().join("Local")));
    let request = uninstall_request(&yes(), &places.root, states, watch).unwrap();
    let exe = places.root.join("atlas.exe");
    let hub = RunningLock::hold(&request.states[0], "Atlas Hub").unwrap();
    let mut started = 0;

    let refused = copy_first(&yes(), &request, Some(&exe), &mut |_| {
        started += 1;
        Ok(PathBuf::from("copy"))
    });
    let refused = refused.expect("the first process answers itself");
    assert_eq!(refused.code, 2, "{refused:?}");
    assert!(
        refused.stderr.join("\n").contains("ATL-INSTALL-0016"),
        "{refused:?}"
    );
    assert_eq!(started, 0, "no copy starts while a Hub runs");

    drop(hub);
    let handed = copy_first(&yes(), &request, Some(&exe), &mut |_| {
        started += 1;
        Ok(PathBuf::from("copy"))
    });
    assert_eq!(handed.map(|o| o.code), Some(0));
    assert_eq!(started, 1);
    let outside = scratch.path().join("atlas.exe");
    let mut refuse = |_: &Path| -> atlas_core::Result<PathBuf> { panic!("no copy outside") };
    assert!(copy_first(&yes(), &request, Some(&outside), &mut refuse).is_none());
}
