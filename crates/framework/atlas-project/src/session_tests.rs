//! Session: lock, revision, canonical atomic save.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use crate::testutil::Scratch;
use crate::{Fs, Session, StdFs, Trust, MANIFEST_FILE};

fn code<T>(result: atlas_core::Result<T>) -> String {
    match result {
        Ok(_) => "ok".to_owned(),
        Err(error) => error.code().to_string(),
    }
}

fn lock_path(dir: &Scratch) -> std::path::PathBuf {
    dir.path().join(".atlas").join("session.lock")
}

#[test]
fn second_open_fails_while_locked() {
    let dir = Scratch::project("arena");
    let first = Session::open(dir.path()).unwrap();
    let error = Session::open(dir.path())
        .err()
        .expect("second open must fail");
    assert_eq!(error.code().to_string(), "ATL-PROJECT-0003");
    let text = error.to_string();
    assert!(text.contains(&std::process::id().to_string()), "{text}");
    assert_eq!(first.manifest().name, "arena");
}

#[test]
fn lock_released_on_drop() {
    let dir = Scratch::project("arena");
    drop(Session::open(dir.path()).unwrap());
    assert!(!lock_path(&dir).exists());
    assert_eq!(code(Session::open(dir.path())), "ok");
}

#[test]
fn open_without_manifest_or_with_bad_manifest_fails_and_leaves_no_lock() {
    let empty = Scratch::new();
    assert_eq!(code(Session::open(empty.path())), "ATL-PROJECT-0004");
    assert!(!lock_path(&empty).exists());
    std::fs::write(
        empty.path().join(MANIFEST_FILE),
        "//! atlas project 1\n{ }\n",
    )
    .unwrap();
    assert_eq!(code(Session::open(empty.path())), "ATL-PROJECT-0001");
    assert!(!lock_path(&empty).exists());
}

#[test]
fn save_is_byte_identical_when_unchanged() {
    let dir = Scratch::project("arena");
    let mut session = Session::open(dir.path()).unwrap();
    let before = dir.manifest_bytes();
    assert!(!session.save().unwrap(), "nothing to write");
    assert_eq!(dir.manifest_bytes(), before);
    session.update(|m| m.name = "other".into()).unwrap();
    assert!(session.save().unwrap());
    let first = dir.manifest_bytes();
    assert_ne!(first, before);
    assert!(!session.save().unwrap());
    assert_eq!(dir.manifest_bytes(), first);
    assert!(!dir.path().join(".atlas").join("project.atl.tmp").exists());
}

/// L-format-07: the manifest a person wrote keeps its comments, blank lines and order; a save
/// changes only the changed value (it used to rewrite the file canonically).
#[test]
fn save_keeps_a_hand_written_manifest() {
    let dir = Scratch::project("arena");
    let canonical = String::from_utf8(dir.manifest_bytes()).unwrap();
    let lines: Vec<&str> = canonical.lines().collect();
    let fields = &lines[2..lines.len() - 1];
    let mut hand = format!("{}\n// My project.\n{{\n", lines[0]);
    for (i, line) in fields.iter().rev().enumerate() {
        hand.push_str("  // field ");
        hand.push_str(&i.to_string());
        hand.push('\n');
        hand.push_str(line);
        hand.push_str(" // kept\n\n");
    }
    hand.push_str("}\n");
    std::fs::write(dir.path().join(MANIFEST_FILE), &hand).unwrap();
    let mut session = Session::open(dir.path()).unwrap();
    assert!(!session.is_dirty(), "same content, only the layout differs");
    assert!(!session.save().unwrap(), "nothing to write");
    assert_eq!(String::from_utf8(dir.manifest_bytes()).unwrap(), hand);
    session.update(|m| m.name = "other".into()).unwrap();
    assert!(session.is_dirty());
    assert!(session.save().unwrap());
    assert_eq!(
        String::from_utf8(dir.manifest_bytes()).unwrap(),
        hand.replace("\"arena\"", "\"other\"")
    );
    session.update(|m| m.name = "arena".into()).unwrap();
    assert!(session.save().unwrap());
    assert_eq!(String::from_utf8(dir.manifest_bytes()).unwrap(), hand);
}

/// Writes half of the bytes and fails, or fails the rename.
struct Failing {
    on_rename: bool,
    armed: Arc<AtomicBool>,
}

impl Fs for Failing {
    fn write(&self, path: &Path, bytes: &[u8]) -> std::io::Result<()> {
        if self.armed.load(Ordering::SeqCst) && !self.on_rename {
            StdFs.write(path, &bytes[..bytes.len() / 2])?;
            return Err(std::io::Error::other("disk full"));
        }
        StdFs.write(path, bytes)
    }
    fn sync(&self, path: &Path) -> std::io::Result<()> {
        StdFs.sync(path)
    }
    fn rename(&self, from: &Path, to: &Path) -> std::io::Result<()> {
        if self.armed.load(Ordering::SeqCst) && self.on_rename {
            return Err(std::io::Error::other("denied"));
        }
        StdFs.rename(from, to)
    }
}

#[test]
fn save_is_atomic_when_write_fails() {
    for on_rename in [false, true] {
        let dir = Scratch::project("arena");
        let armed = Arc::new(AtomicBool::new(true));
        let fs = Failing {
            on_rename,
            armed: armed.clone(),
        };
        let mut session = Session::open_with(dir.path(), Box::new(fs)).unwrap();
        let old = dir.manifest_bytes();
        session.update(|m| m.name = "changed".into()).unwrap();
        assert_eq!(code(session.save()), "ATL-PROJECT-0005");
        assert_eq!(
            dir.manifest_bytes(),
            old,
            "old file intact (rename={on_rename})"
        );
        assert!(session.is_dirty(), "state is still unsaved");
        assert!(
            !dir.path().join(".atlas").join("project.atl.tmp").exists(),
            "temp file removed"
        );
        armed.store(false, Ordering::SeqCst);
        assert!(session.save().unwrap(), "a later save works");
        assert!(String::from_utf8(dir.manifest_bytes())
            .unwrap()
            .contains("changed"));
    }
}

#[test]
fn revision_increases_on_change_only() {
    let dir = Scratch::project("arena");
    let mut session = Session::open(dir.path()).unwrap();
    assert_eq!(session.revision(), 0);
    assert!(!session.update(|_| {}).unwrap());
    assert!(!session.update(|m| m.name = "arena".into()).unwrap());
    assert_eq!(session.revision(), 0);
    assert!(session.update(|m| m.trust = Trust::Locked).unwrap());
    assert_eq!(session.revision(), 1);
    assert!(session.update(|m| m.trust = Trust::Full).unwrap());
    assert_eq!(session.revision(), 2);
    // An invalid change is refused and changes nothing.
    let hash = session.content_hash();
    assert_eq!(
        code(session.update(|m| m.name = "Bad Name".into())),
        "ATL-PROJECT-0001"
    );
    assert_eq!(session.revision(), 2);
    assert_eq!(session.manifest().name, "arena");
    assert_eq!(session.content_hash(), hash);
    // Saving does not change the revision.
    session.save().unwrap();
    assert_eq!(session.revision(), 2);
}

#[test]
fn dirty_follows_the_file() {
    let dir = Scratch::project("arena");
    let mut session = Session::open(dir.path()).unwrap();
    assert!(!session.is_dirty());
    session.update(|m| m.name = "b".into()).unwrap();
    assert!(session.is_dirty());
    session.update(|m| m.name = "arena".into()).unwrap();
    assert!(!session.is_dirty(), "back to the saved content");
    session.update(|m| m.name = "c".into()).unwrap();
    session.save().unwrap();
    assert!(!session.is_dirty());
}

#[test]
fn reopen_gives_same_revision_and_hash() {
    let dir = Scratch::project("arena");
    let (revision, hash) = {
        let session = Session::open(dir.path()).unwrap();
        (session.revision(), session.content_hash())
    };
    let again = Session::open(dir.path()).unwrap();
    assert_eq!((again.revision(), again.content_hash()), (revision, hash));
    drop(again);
    // After a saved change the content hash survives a reopen; the revision counts the changes
    // of one session, so it starts again at 0.
    let mut session = Session::open(dir.path()).unwrap();
    session.update(|m| m.name = "other".into()).unwrap();
    session.save().unwrap();
    let saved_hash = session.content_hash();
    assert_ne!(saved_hash, hash);
    drop(session);
    let reopened = Session::open(dir.path()).unwrap();
    assert_eq!(reopened.content_hash(), saved_hash);
    assert_eq!(reopened.revision(), 0);
}

#[test]
fn stale_session_lock_with_dead_pid_is_taken_over() {
    let dir = Scratch::project("arena");
    let path = lock_path(&dir);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    // A lock file left by a process that is gone: nothing holds it.
    std::fs::write(&path, "999999\n").unwrap();
    let session = Session::open(dir.path()).expect("a stale lock must be taken over");
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(text.trim(), std::process::id().to_string());
    drop(session);
    assert!(!path.exists());
}

#[test]
fn live_session_lock_still_refuses() {
    let dir = Scratch::project("arena");
    let first = Session::open(dir.path()).unwrap();
    assert_eq!(code(Session::open(dir.path())), "ATL-PROJECT-0003");
    // Still refused after the refusal: the refused opener must not disturb the live lock.
    assert_eq!(code(Session::open(dir.path())), "ATL-PROJECT-0003");
    assert!(lock_path(&dir).exists());
    drop(first);
    assert_eq!(code(Session::open(dir.path())), "ok");
}

/// MF-3 (MCP audit 2026-12-04): a scene that is not there is its own code, named by the path the
/// caller gave, with no operating-system text and no advice about free space.
#[test]
fn a_missing_scene_is_not_found_with_the_path_as_given() {
    let dir = Scratch::project("arena");
    // A server opens the canonical folder, which carries the verbatim prefix on Windows.
    let root = std::fs::canonicalize(dir.path()).unwrap();
    let mut session = Session::open(&root).unwrap();
    let error = session.open_scene("scenes/nope.atl").err().unwrap();
    assert_eq!(error.code().to_string(), "ATL-PROJECT-0035", "{error}");
    let text = error.to_string();
    assert!(text.contains("`scenes/nope.atl`"), "{text}");
    assert!(!text.contains(r"\\?\"), "{text}");
    assert!(!text.contains("os error"), "{text}");
    let hints = error.to_diagnostic().hints.join(" ");
    assert!(!hints.contains("free space"), "{hints}");
    assert!(hints.contains("scene.open"), "{hints}");
}

/// MF-3: `project.state` names the folder without the `\\?\` prefix of a canonical path.
#[test]
fn project_state_shows_the_folder_without_the_verbatim_prefix() {
    use atlas_command::{Actor, Dispatcher, HostKind, Registry, Request};
    use atlas_reflect::Value;

    let dir = Scratch::project("arena");
    let root = std::fs::canonicalize(dir.path()).unwrap();
    let mut registry = Registry::new();
    crate::register(&mut registry).unwrap();
    let mut d = Dispatcher::new(registry, HostKind::Headless);
    let mut host = crate::ProjectHost::default();
    let ana = Actor::person("ana").unwrap();
    let open = Value::Struct(vec![(
        "path".into(),
        Value::Str(root.display().to_string()),
    )]);
    d.run(&mut host, &ana, &Request::new("project.open", open))
        .unwrap();
    let state = d
        .run(
            &mut host,
            &ana,
            &Request::new("project.state", Value::Struct(Vec::new())),
        )
        .unwrap();
    let Some(Value::Str(path)) = state.value.field("path") else {
        panic!("{state:?}")
    };
    assert!(!path.starts_with(r"\\?\"), "{path}");
    let name = dir.path().file_name().unwrap().to_string_lossy();
    assert!(path.ends_with(&*name), "{path}");
    assert!(Path::new(path).join(MANIFEST_FILE).is_file(), "{path}");
}
