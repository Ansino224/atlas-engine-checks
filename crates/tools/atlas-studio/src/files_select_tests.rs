//! Multi-select and Delete in Files (package FB-2, studio-ux section 9.1): click, `Ctrl`+click,
//! `Shift`+click and `Ctrl+A` select files; Delete asks once, naming the documents that still
//! name them, then moves them to the Recycle Bin. The bin here is a test double behind the
//! [`RecycleBin`] trait: no test reaches the person's own Recycle Bin.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use atlas_platform::Key as PKey;
use atlas_ui::UiNode;

use crate::files_tests::{listed, rig, row};
use crate::panels::files::edit::RecycleBin;
use crate::studio_support::{key, Rig, CTRL, FRAME, SHIFT};

/// The dialog under the window's root (the one modal question of the shell).
const DIALOG: &str = "leave";

/// A Recycle Bin that removes what it is given (inside the test's own folder) and keeps the list.
#[derive(Clone, Default)]
struct FakeBin(Arc<Mutex<Vec<PathBuf>>>);

impl RecycleBin for FakeBin {
    fn recycle(&mut self, paths: &[PathBuf]) -> atlas_core::Result<()> {
        for path in paths {
            if path.is_dir() {
                std::fs::remove_dir_all(path).unwrap();
            } else {
                std::fs::remove_file(path).unwrap();
            }
        }
        self.0.lock().unwrap().extend(paths.iter().cloned());
        Ok(())
    }
}

impl FakeBin {
    /// What went to the bin, relative to `root` with `/`, sorted.
    fn taken(&self, root: &Path) -> Vec<String> {
        let mut out: Vec<String> = self
            .0
            .lock()
            .unwrap()
            .iter()
            .map(|p| {
                let rel = p.strip_prefix(root).unwrap_or(p);
                rel.to_string_lossy().replace('\\', "/")
            })
            .collect();
        out.sort();
        out
    }
}

/// The Files rig with the test bin.
fn bin_rig(test: &str) -> (Rig, FakeBin) {
    let mut r = rig(test);
    let bin = FakeBin::default();
    r.s.app_mut().shared_mut().bin = Some(Box::new(bin.clone()));
    for path in [
        "art/a.png",
        "art/b.png",
        "notes/todo.txt",
        "sounds/step.wav",
    ] {
        listed(&mut r, path);
    }
    (r, bin)
}

fn click(r: &mut Rig, path: &str, held: &[PKey]) {
    let node = row(r, path).unwrap_or_else(|| panic!("no row {path}"));
    let name = r.under(node, &["name"]).unwrap_or(node);
    r.click_node(name, held);
}

/// The selected files of the panel, sorted.
fn selected(r: &Rig) -> Vec<String> {
    let mut out: Vec<String> = r.studio().shared().files.ids().to_vec();
    out.sort();
    out
}

fn at(r: &Rig, path: &[&str]) -> Option<UiNode> {
    let root = r.tree().root()?;
    r.under(root, path)
}

fn asked(r: &Rig) -> bool {
    at(r, &[DIALOG]).is_some_and(|n| r.tree().is_visible(n) == Some(true))
}

fn lines_at(r: &Rig, path: &[&str]) -> Vec<String> {
    let Some(node) = at(r, path) else {
        return Vec::new();
    };
    let tree = r.tree();
    tree.children(node)
        .filter_map(|n| tree.text(n).map(str::to_owned))
        .collect()
}

fn tap(r: &mut Rig, k: PKey) {
    r.s.frame(&[key(k, true), key(k, false)], FRAME);
    r.settle();
}

#[test]
fn shift_click_selects_the_range() {
    let (mut r, _) = bin_rig("fb2-range");
    click(&mut r, "art/a.png", &[]);
    assert_eq!(selected(&r), ["art/a.png"]);
    // Shift takes every row from the anchor: the folders between them and their files too.
    click(&mut r, "notes/todo.txt", &[SHIFT]);
    let range = [
        "art/a.png",
        "art/b.png",
        "models",
        "models/box.gltf",
        "models/spare.gltf",
        "notes",
        "notes/todo.txt",
    ];
    assert_eq!(selected(&r), range);
    // Ctrl adds and removes one row; a plain click selects one again.
    click(&mut r, "art/b.png", &[CTRL]);
    let without: Vec<&str> = range
        .iter()
        .copied()
        .filter(|p| *p != "art/b.png")
        .collect();
    assert_eq!(selected(&r), without);
    click(&mut r, "sounds/step.wav", &[CTRL]);
    let mut with = without.clone();
    with.push("sounds/step.wav");
    assert_eq!(selected(&r), with);
    click(&mut r, "art/b.png", &[]);
    assert_eq!(selected(&r), ["art/b.png"]);
    // Ctrl+A takes every row of the panel.
    r.key(PKey::Char('A'), &[CTRL]);
    let all = selected(&r);
    assert!(all.len() > 8, "{all:?}");
    assert!(all.contains(&"project.atl".to_owned()), "{all:?}");
    assert_eq!(r.selected(), Vec::<String>::new(), "no entity was selected");
}

#[test]
fn delete_moves_every_selected_file_to_the_recycle_bin() {
    let (mut r, bin) = bin_rig("fb2-delete");
    click(&mut r, "art/b.png", &[]);
    click(&mut r, "notes/todo.txt", &[CTRL]);
    click(&mut r, "sounds/step.wav", &[CTRL]);
    r.key(PKey::Delete, &[]);
    r.settle();
    assert!(asked(&r), "a file delete asks once");
    assert_eq!(
        lines_at(&r, &[DIALOG, "box", "names"]),
        ["art/b.png", "notes/todo.txt", "sounds/step.wav"]
    );
    assert_eq!(bin.taken(r.dir.path()), Vec::<String>::new(), "not yet");
    tap(&mut r, PKey::Enter);
    assert!(!asked(&r));
    assert_eq!(
        bin.taken(r.dir.path()),
        ["art/b.png", "notes/todo.txt", "sounds/step.wav"]
    );
    for path in ["art/b.png", "notes/todo.txt", "sounds/step.wav"] {
        assert!(!r.dir.path().join(path).exists(), "{path}");
    }
    assert!(r.dir.path().join("art/a.png").is_file(), "the rest stays");
    // A selected folder takes what is under it: it goes once, not file by file.
    click(&mut r, "notes", &[]);
    click(&mut r, "art/a.png", &[CTRL]);
    let _ =
        r.s.app_mut()
            .shared_mut()
            .run(crate::panels::files::DELETE, crate::project::obj(&[]));
    r.settle();
    assert!(asked(&r));
    tap(&mut r, PKey::Enter);
    assert_eq!(
        bin.taken(r.dir.path()),
        [
            "art/a.png",
            "art/b.png",
            "notes",
            "notes/todo.txt",
            "sounds/step.wav"
        ]
    );
}

#[test]
fn cancel_keeps_every_file() {
    let (mut r, bin) = bin_rig("fb2-cancel");
    click(&mut r, "art/b.png", &[]);
    click(&mut r, "sounds/step.wav", &[CTRL]);
    r.key(PKey::Delete, &[]);
    r.settle();
    assert!(asked(&r));
    tap(&mut r, PKey::Escape);
    assert!(!asked(&r));
    assert_eq!(bin.taken(r.dir.path()), Vec::<String>::new());
    assert!(r.dir.path().join("art/b.png").is_file());
    assert!(r.dir.path().join("sounds/step.wav").is_file());
    assert_eq!(selected(&r), ["art/b.png", "sounds/step.wav"], "kept");
    // A confirmation nobody was asked about (a script or an agent calling it) deletes nothing.
    let paths = atlas_reflect::Value::List(vec![crate::project::text("art/b.png")]);
    let forged = crate::project::obj(&[
        ("paths", paths),
        ("confirmed", atlas_reflect::Value::Bool(true)),
    ]);
    let _ =
        r.s.app_mut()
            .shared_mut()
            .run(crate::panels::files::DELETE, forged);
    r.settle();
    assert_eq!(bin.taken(r.dir.path()), Vec::<String>::new());
    assert!(r.dir.path().join("art/b.png").is_file());
}

#[test]
fn delete_dialog_names_the_referrers() {
    let (mut r, bin) = bin_rig("fb2-referrers");
    click(&mut r, "art/a.png", &[]);
    r.key(PKey::Delete, &[]);
    r.settle();
    assert!(asked(&r));
    assert_eq!(
        lines_at(&r, &[DIALOG, "box", "referrers"]),
        ["Used by", "scenes/main.atl"]
    );
    tap(&mut r, PKey::Escape);
    // A file nothing names: no such list.
    click(&mut r, "notes/todo.txt", &[]);
    r.key(PKey::Delete, &[]);
    r.settle();
    assert!(asked(&r));
    assert!(at(&r, &[DIALOG, "box", "referrers"]).is_none());
    tap(&mut r, PKey::Escape);
    // The files the engine reads by name and the open scene are never offered.
    click(&mut r, "project.atl", &[]);
    r.key(PKey::Delete, &[]);
    r.settle();
    assert!(!asked(&r), "project.atl is not deleted");
    assert_eq!(bin.taken(r.dir.path()), Vec::<String>::new());
}
