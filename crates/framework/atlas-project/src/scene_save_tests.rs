//! Saving scenes (one save plan for every dirty document), reopening, external edits and damaged
//! scene text.

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use atlas_core::fuzz::mutations;
use atlas_reflect::Value;

use crate::scene_rig::{code, find_ids, obj, text, Rig, SCENE, SCENE_PATH};
use crate::testutil::Scratch;
use crate::{Fs, Session, StdFs, MANIFEST_FILE};

/// A temporary or backup file of a save plan.
fn is_leftover(name: &str) -> bool {
    ["tmp", "bak", "old"].iter().any(|ext| {
        std::path::Path::new(name)
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case(ext))
    })
}

fn manifest_file(rig: &Rig) -> String {
    std::fs::read_to_string(rig.dir.path().join(MANIFEST_FILE)).unwrap()
}

#[test]
fn reopen_gives_the_same_content_hash() {
    let mut rig = Rig::new();
    let id = rig.create("Door");
    rig.run(
        "scene.entity.rename",
        &[("id", text(&id)), ("name", text("Gate"))],
    )
    .unwrap();
    rig.run(
        "scene.entity.set",
        &[
            ("id", text("ent_floor1")),
            ("path", text("hp")),
            ("value", Value::Int(7)),
        ],
    )
    .unwrap();
    let saved = rig.run("project.save", &[]).unwrap();
    assert_eq!(saved.value.field("saved"), Some(&Value::Bool(true)));
    let (hash, content) = (
        rig.session().scene(SCENE_PATH).unwrap().content_hash(),
        rig.scene_text(),
    );
    assert_eq!(
        rig.file_text(),
        content,
        "the file is the document, byte for byte"
    );
    assert!(!rig.session().is_dirty());
    let again = rig.run("project.save", &[]).unwrap();
    assert_eq!(
        again.value.field("saved"),
        Some(&Value::Bool(false)),
        "nothing to write"
    );

    // Close the session, open it again, open the scene again.
    let Rig { dir, host, .. } = rig;
    drop(host);
    let session = Session::open(dir.path()).unwrap();
    let rig = Rig::from_session(dir, session);
    let doc = rig.session().scene(SCENE_PATH).unwrap();
    assert_eq!(doc.content_hash(), hash);
    assert_eq!(doc.text(), content);
    assert_eq!(doc.revision(), 0);
}

#[test]
fn close_refuses_unsaved_changes_unless_discarded() {
    let mut rig = Rig::new();
    rig.create("Door");
    assert_eq!(code(&rig.run("scene.close", &[])), "ATL-PROJECT-0016");
    rig.run("scene.close", &[("discard", Value::Bool(true))])
        .unwrap();
    assert!(rig.session().scene(SCENE_PATH).is_none());
    assert_eq!(code(&rig.run("scene.find", &[])), "ATL-PROJECT-0010");
    rig.run("scene.open", &[]).unwrap();
    assert_eq!(rig.scene_text(), SCENE, "the discarded edit is gone");
    rig.run("scene.close", &[]).unwrap();
}

#[test]
fn save_leaves_a_clean_scene_and_other_files_alone() {
    let mut rig = Rig::new();
    let manifest = manifest_file(&rig);
    let saved = rig.run("project.save", &[]).unwrap();
    assert_eq!(saved.value.field("saved"), Some(&Value::Bool(false)));
    assert_eq!(rig.file_text(), SCENE);
    assert_eq!(manifest_file(&rig), manifest);
    let temp = rig.dir.path().join(".atlas");
    let leftovers: Vec<_> = std::fs::read_dir(temp)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| is_leftover(n))
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");
}

/// Fails the `n`th rename (counting from 1) and lets everything else through.
struct FailsRename {
    n: usize,
    calls: Arc<AtomicUsize>,
}

impl Fs for FailsRename {
    fn write(&self, path: &Path, bytes: &[u8]) -> std::io::Result<()> {
        StdFs.write(path, bytes)
    }
    fn sync(&self, path: &Path) -> std::io::Result<()> {
        StdFs.sync(path)
    }
    fn rename(&self, from: &Path, to: &Path) -> std::io::Result<()> {
        if self.calls.fetch_add(1, Ordering::SeqCst) + 1 == self.n {
            return Err(std::io::Error::other("denied"));
        }
        StdFs.rename(from, to)
    }
}

#[test]
fn save_writes_all_dirty_documents_or_none() {
    // Two dirty documents: the manifest and the scene. Failing any one rename of the plan must
    // leave both old files exactly as they were and the state unsaved. One rename a file since
    // 2026-12-25 (it was two); `session_save_tests.rs` fails every other step.
    for n in 1..=2 {
        let dir = Scratch::project("arena");
        std::fs::create_dir_all(dir.path().join("scenes")).unwrap();
        std::fs::write(dir.path().join(SCENE_PATH), SCENE).unwrap();
        let calls = Arc::new(AtomicUsize::new(0));
        let fs = FailsRename {
            n,
            calls: calls.clone(),
        };
        let session = Session::open_with(dir.path(), Box::new(fs)).unwrap();
        let mut rig = Rig::from_session(dir, session);
        let old_manifest = manifest_file(&rig);
        rig.create("Door");
        rig.host
            .session
            .as_mut()
            .unwrap()
            .update(|m| m.name = "changed".into())
            .unwrap();
        let failed = rig.run("project.save", &[]);
        assert_eq!(code(&failed), "ATL-PROJECT-0005", "rename {n}");
        assert_eq!(rig.file_text(), SCENE, "old scene intact (rename {n})");
        assert_eq!(
            manifest_file(&rig),
            old_manifest,
            "old manifest intact (rename {n})"
        );
        assert!(rig.session().is_dirty(), "still unsaved (rename {n})");
        let leftovers = std::fs::read_dir(rig.dir.path().join(".atlas"))
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                is_leftover(&name)
            })
            .count();
        assert_eq!(
            leftovers, 0,
            "temporary and backup files removed (rename {n})"
        );
        // The failure was once: the next save writes both.
        let saved = rig.run("project.save", &[]).unwrap();
        assert_eq!(saved.value.field("saved"), Some(&Value::Bool(true)));
        assert!(rig.file_text().contains("Door"));
        assert!(manifest_file(&rig).contains("changed"));
        assert!(!rig.session().is_dirty());
    }
}

#[test]
fn an_external_edit_is_detected_before_a_command_and_before_a_save() {
    let mut rig = Rig::new();
    rig.create("Door");
    let mine = rig.scene_text();
    let theirs = SCENE.replace("Floor", "A much longer floor name");
    std::fs::write(rig.dir.path().join(SCENE_PATH), &theirs).unwrap();
    // Every scene command refuses, edit or read, and changes nothing.
    for (id, args) in [
        ("scene.find", vec![]),
        ("scene.get", vec![("id", text("ent_floor1"))]),
        ("scene.entity.create", vec![("name", text("More"))]),
        (
            "scene.entity.rename",
            vec![("id", text("ent_floor1")), ("name", text("x"))],
        ),
    ] {
        let failed = rig.run(id, &args);
        assert_eq!(code(&failed), "ATL-PROJECT-0009", "{id}");
    }
    assert_eq!(rig.scene_text(), mine);
    // A save refuses and the other person's file is not overwritten.
    assert_eq!(code(&rig.run("project.save", &[])), "ATL-PROJECT-0009");
    assert_eq!(rig.file_text(), theirs);
    assert!(rig.session().is_dirty());
    // Discard and open again: the session now holds their text.
    rig.run("scene.close", &[("discard", Value::Bool(true))])
        .unwrap();
    rig.run("scene.open", &[]).unwrap();
    assert_eq!(rig.scene_text(), theirs);
    assert_eq!(code(&rig.run("scene.find", &[])), "ok");
}

#[test]
fn rebase_keeps_mine_over_an_external_edit_and_the_next_save_writes_it() {
    let mut rig = Rig::new();
    rig.create("Door");
    let mine = rig.scene_text();
    let theirs = SCENE.replace("Floor", "A much longer floor name");
    std::fs::write(rig.dir.path().join(SCENE_PATH), &theirs).unwrap();
    assert_eq!(code(&rig.run("project.save", &[])), "ATL-PROJECT-0009");
    // Keep mine (L-studio-25): the file on disk becomes the base, the text stays the session's.
    assert_eq!(code(&rig.run("scene.rebase", &[])), "ok");
    assert_eq!(rig.scene_text(), mine);
    assert!(rig.session().is_dirty(), "mine differs from the file");
    assert_eq!(code(&rig.run("scene.find", &[])), "ok");
    assert_eq!(code(&rig.run("project.save", &[])), "ok");
    assert_eq!(rig.file_text(), mine);
    assert!(!rig.session().is_dirty());
    // A change made outside after the rebase is still caught.
    rig.create("Window");
    std::fs::write(rig.dir.path().join(SCENE_PATH), &theirs).unwrap();
    assert_eq!(code(&rig.run("project.save", &[])), "ATL-PROJECT-0009");
    assert_eq!(rig.file_text(), theirs);
}

#[test]
fn rebase_of_a_scene_that_is_not_open_or_whose_file_is_gone_is_refused() {
    let mut rig = Rig::new();
    let mine = rig.scene_text();
    std::fs::remove_file(rig.dir.path().join(SCENE_PATH)).unwrap();
    assert_eq!(code(&rig.run("scene.rebase", &[])), "ATL-PROJECT-0035");
    assert_eq!(rig.scene_text(), mine, "nothing changed");
    rig.run("scene.close", &[("discard", Value::Bool(true))])
        .unwrap();
    assert_eq!(code(&rig.run("scene.rebase", &[])), "ATL-PROJECT-0010");
}

#[test]
fn a_touched_file_with_the_same_content_is_not_a_conflict() {
    let mut rig = Rig::new();
    std::fs::write(rig.dir.path().join(SCENE_PATH), SCENE).unwrap();
    assert_eq!(code(&rig.run("scene.find", &[])), "ok");
    rig.create("Door");
    assert_eq!(code(&rig.run("project.save", &[])), "ok");
}

#[test]
fn a_deleted_file_is_a_conflict_too() {
    let mut rig = Rig::new();
    std::fs::remove_file(rig.dir.path().join(SCENE_PATH)).unwrap();
    assert_eq!(code(&rig.run("scene.find", &[])), "ATL-PROJECT-0009");
}

#[test]
fn a_bad_scene_is_refused_with_a_coded_error_and_leaves_no_state() {
    let bad = [
        "//! atlas scene 1\n{ entities: [ { id: \"ent_aaaaa\" }, { id: \"ent_aaaaa\" } ] }\n",
        "//! atlas scene 1\n{ entities: [ { name: \"no id\" } ] }\n",
        "//! atlas scene 1\n{ entities: 3 }\n",
        "//! atlas scene 1\n{ entities: [ { id: \"ent_aaaaa\" } ], relations: [ { kind: \"parent\", from: \"ent_aaaaa\", to: \"ent_gone1\" } ] }\n",
        "//! atlas scene 1\n{ entities: [ { id: \"ent_aaaaa\" }, { id: \"ent_bbbbb\" } ], relations: [ { kind: \"parent\", from: \"ent_aaaaa\", to: \"ent_bbbbb\" }, { kind: \"parent\", from: \"ent_bbbbb\", to: \"ent_aaaaa\" } ] }\n",
        "//! atlas prefab 1\n{ }\n",
        "not a document",
    ];
    for source in bad {
        let dir = Scratch::project("arena");
        std::fs::create_dir_all(dir.path().join("scenes")).unwrap();
        std::fs::write(dir.path().join(SCENE_PATH), source).unwrap();
        let session = Session::open(dir.path()).unwrap();
        let mut registry = atlas_command::Registry::new();
        crate::register(&mut registry).unwrap();
        let mut d = atlas_command::Dispatcher::new(registry, atlas_command::HostKind::Headless);
        d.set_default_grants(atlas_command::Grants::read_only());
        let mut host = crate::ProjectHost {
            session: Some(session),
            ..crate::ProjectHost::default()
        };
        let ana = atlas_command::Actor::agent("ana").unwrap();
        let result = d.run(
            &mut host,
            &ana,
            &atlas_command::Request::new("scene.open", obj(&[])),
        );
        let found = code(&result);
        assert!(
            found == "ATL-PROJECT-0011" || found.starts_with("ATL-FORMAT-"),
            "{found} for {source}"
        );
        assert!(host.session.as_ref().unwrap().scene(SCENE_PATH).is_none());
    }
}

#[test]
fn damaged_scene_text_never_panics() {
    let mut opened = 0_u32;
    // One project, its scene file rewritten per copy, a fresh session each time: making and
    // deleting 3 000 folders was most of the test's time (L-ci-30).
    let dir = Scratch::project("arena");
    std::fs::create_dir_all(dir.path().join("scenes")).unwrap();
    let files = |dir: &Scratch| {
        let mut names: Vec<_> = walk(dir.path());
        names.sort();
        names
    };
    std::fs::write(dir.path().join(SCENE_PATH), SCENE).unwrap();
    let before = files(&dir);
    for bytes in mutations(SCENE.as_bytes(), 3_000) {
        std::fs::write(dir.path().join(SCENE_PATH), &bytes).unwrap();
        let mut session = Session::open(dir.path()).unwrap();
        if session.open_scene(SCENE_PATH).is_err() {
            continue;
        }
        opened += 1;
        let mut registry = atlas_command::Registry::new();
        crate::register(&mut registry).unwrap();
        let mut d = atlas_command::Dispatcher::new(registry, atlas_command::HostKind::Headless);
        d.set_default_grants(atlas_command::Grants::read_only().with(atlas_command::Tier::Edit));
        let mut host = crate::ProjectHost {
            session: Some(session),
            ..crate::ProjectHost::default()
        };
        let ana = atlas_command::Actor::agent("ana").unwrap();
        // Whatever the damaged text still holds, commands answer with a value or a coded error.
        for (id, args) in [
            ("scene.find", obj(&[])),
            ("scene.entity.create", obj(&[("name", text("N"))])),
            (
                "scene.entity.rename",
                obj(&[("id", text("ent_floor1")), ("name", text("R"))]),
            ),
            (
                "scene.entity.reparent",
                obj(&[("id", text("ent_light")), ("parent", text("ent_floor1"))]),
            ),
            (
                "scene.entity.set",
                obj(&[
                    ("id", text("ent_floor1")),
                    ("path", text("hp")),
                    ("value", Value::Int(1)),
                ]),
            ),
            ("scene.entity.delete", obj(&[("id", text("ent_light"))])),
        ] {
            let _ = d.run(&mut host, &ana, &atlas_command::Request::new(id, args));
        }
    }
    assert!(opened > 50, "only {opened} damaged copies still opened");
    // Nothing a copy did stays on disk for the next one: the project holds the same files.
    assert_eq!(files(&dir), before);
}

/// Every file below `root`, as paths relative to it.
fn walk(root: &Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    let mut todo = vec![root.to_path_buf()];
    while let Some(dir) = todo.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                todo.push(path);
            } else {
                out.push(path.strip_prefix(root).unwrap().to_path_buf());
            }
        }
    }
    out
}

fn set_mtime(path: &Path, time: std::time::SystemTime) {
    let file = std::fs::File::options().write(true).open(path).unwrap();
    file.set_modified(time).unwrap();
}

#[test]
fn the_check_goes_by_time_and_length_first_and_then_by_content() {
    let mut rig = Rig::new();
    let file = rig.dir.path().join(SCENE_PATH);
    let before = std::fs::metadata(&file).unwrap().modified().unwrap();
    let later = before + std::time::Duration::from_secs(5);
    // Other bytes of the same length with the same time are not looked at (the fast path).
    std::fs::write(&file, SCENE.replace("Floor", "Flour")).unwrap();
    set_mtime(&file, before);
    assert_eq!(code(&rig.run("scene.find", &[])), "ok");
    // The same length with a new time is read, and the bytes differ.
    set_mtime(&file, later);
    assert_eq!(code(&rig.run("scene.find", &[])), "ATL-PROJECT-0009");
    // Another length with the old time is read too.
    std::fs::write(&file, SCENE.replace("Floor", "Flooring")).unwrap();
    set_mtime(&file, before);
    assert_eq!(code(&rig.run("scene.find", &[])), "ATL-PROJECT-0009");
    // The original bytes under any time are no conflict, and the new time is remembered.
    std::fs::write(&file, SCENE).unwrap();
    set_mtime(&file, later);
    assert_eq!(code(&rig.run("scene.find", &[])), "ok");
}

#[test]
fn the_session_lists_its_open_scenes() {
    let mut rig = Rig::new();
    let list: Vec<&str> = rig.session().open_scenes().collect();
    assert_eq!(list, [SCENE_PATH]);
    rig.run("scene.close", &[]).unwrap();
    assert_eq!(rig.session().open_scenes().count(), 0);
}

/// Save Scene As (SE-8): the open scene's text, unsaved work included, goes to a new file; the
/// scene that was open and its file do not change.
#[test]
fn write_scene_as_copies_the_open_text_and_never_writes_over() {
    let mut rig = Rig::new();
    rig.create("Door");
    let edited = rig.scene_text();
    let session = rig.host.session.as_mut().unwrap();
    session
        .write_scene_as("levels/b.atl", Some(SCENE_PATH))
        .unwrap();
    let copy = std::fs::read_to_string(rig.dir.path().join("levels/b.atl")).unwrap();
    assert_eq!(copy, edited);
    assert_eq!(rig.file_text(), SCENE, "the open scene's file is not saved");
    assert_eq!(rig.scene_text(), edited);
    assert!(rig.session().is_dirty(), "nor marked saved");
    assert_eq!(rig.session().open_scenes().count(), 1, "nothing opens");
    // A file that is there already is never written over, the open scene's own neither.
    let session = rig.host.session.as_mut().unwrap();
    for there in ["levels/b.atl", SCENE_PATH] {
        let refused = session.write_scene_as(there, Some(SCENE_PATH));
        assert_eq!(code(&refused), "ATL-PROJECT-0011", "{there}");
    }
    assert_eq!(rig.file_text(), SCENE);
    let copy = std::fs::read_to_string(rig.dir.path().join("levels/b.atl")).unwrap();
    assert_eq!(copy, edited);
    // A scene that is not open has no text to copy.
    let session = rig.host.session.as_mut().unwrap();
    let closed = session.write_scene_as("levels/c.atl", Some("scenes/gone.atl"));
    assert_eq!(code(&closed), "ATL-PROJECT-0010");
    assert!(!rig.dir.path().join("levels/c.atl").exists());
}

/// New Scene (SE-8): an empty scene file that opens with no entity.
#[test]
fn write_scene_as_makes_an_empty_scene() {
    let mut rig = Rig::new();
    let session = rig.host.session.as_mut().unwrap();
    session.write_scene_as("scenes/new/a.atl", None).unwrap();
    let doc = session.open_scene("scenes/new/a.atl").unwrap();
    assert!(!doc.is_dirty());
    assert!(doc.entities().is_empty());
    // It takes entities and saves as any scene does.
    let args = [("scene", text("scenes/new/a.atl")), ("name", text("Door"))];
    rig.run("scene.entity.create", &args).unwrap();
    rig.run("project.save", &[]).unwrap();
    let saved = std::fs::read_to_string(rig.dir.path().join("scenes/new/a.atl")).unwrap();
    assert!(saved.contains("Door"), "{saved}");
    assert_eq!(find_ids(&mut rig).len(), 2, "the entry scene is untouched");
}

/// A path outside the project, or not a scene's, writes nothing.
#[test]
fn write_scene_as_refuses_a_bad_path() {
    let mut rig = Rig::new();
    let outside = rig.dir.path().with_extension("atl");
    let session = rig.host.session.as_mut().unwrap();
    let bad = [
        "../b.atl".to_owned(),
        "scenes/b.txt".to_owned(),
        r"scenes\b.atl".to_owned(),
        outside.to_string_lossy().into_owned(),
        String::new(),
    ];
    for path in &bad {
        let refused = session.write_scene_as(path, Some(SCENE_PATH));
        assert_eq!(code(&refused), "ATL-PROJECT-0011", "{path}");
    }
    assert!(!outside.exists());
    assert!(!rig.dir.path().join("scenes/b.txt").exists());
}
