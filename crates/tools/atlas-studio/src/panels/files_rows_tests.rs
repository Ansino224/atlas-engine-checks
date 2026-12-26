//! The rows of the Files panel: order, icons and the listing's errors.

use super::*;

fn rows_of(paths: &[String]) -> Vec<Row> {
    super::rows_of(paths, &[], &BTreeSet::new())
}

#[test]
fn folders_come_first_and_files_sit_under_their_folder() {
    let paths: Vec<String> = [
        "project.atl",
        "scenes/main.atl",
        "a/b/c.txt",
        "scenes/x.atl",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    let rows: Vec<(String, usize, bool)> = rows_of(&paths)
        .into_iter()
        .map(|r| (r.path, r.depth, r.folder))
        .collect();
    assert_eq!(
        rows,
        vec![
            ("a".to_owned(), 0, true),
            ("a/b".to_owned(), 1, true),
            ("a/b/c.txt".to_owned(), 2, false),
            ("scenes".to_owned(), 0, true),
            ("scenes/main.atl".to_owned(), 1, false),
            ("scenes/x.atl".to_owned(), 1, false),
            ("project.atl".to_owned(), 0, false),
        ]
    );
}

#[test]
fn a_row_shows_the_icon_of_its_kind() {
    let row = |path: &str, folder: bool| Row {
        path: path.to_owned(),
        name: path.rsplit('/').next().unwrap_or(path).to_owned(),
        depth: 0,
        folder,
    };
    assert_eq!(kind_of(&row("scenes", true)).0, StudioIcon::Folder);
    assert_eq!(kind_of(&row("scenes/main.atl", false)).0.name(), "scene");
    assert_eq!(kind_of(&row("project.atl", false)).0, StudioIcon::File);
    assert_eq!(kind_of(&row("scripts/a.lua", false)).0.name(), "script_lua");
}

fn icon_name(path: &str) -> &'static str {
    let row = Row {
        path: path.to_owned(),
        name: path.rsplit('/').next().unwrap_or(path).to_owned(),
        depth: 0,
        folder: false,
    };
    kind_of(&row).0.name()
}

#[test]
fn files_kind_of_each_extension() {
    // ICN-2: each kind of file has its own icon (icons-and-logo section 7).
    for (path, icon) in [
        ("scripts/a.as", "script_as"),
        ("scripts/a.lua", "script_lua"),
        ("src/lib.rs", "script_rust"),
        ("scenes/main.atl", "scene"),
        ("models/box.gltf", "mesh"),
        ("models/box.GLB", "mesh"),
        ("art/a.png", "image"),
        ("art/a.jpg", "image"),
        ("art/a.jpeg", "image"),
        ("materials/stone.atl", "material"),
        ("shaders/water.wgsl", "shader"),
        ("fonts/a.ttf", "font"),
        ("fonts/a.otf", "font"),
        ("sounds/step.wav", "audio"),
        ("sounds/step.qoa", "audio"),
        ("project.atl", "file"),
        ("notes/todo.txt", "file"),
    ] {
        assert_eq!(icon_name(path), icon, "{path}");
    }
}

#[test]
fn script_languages_have_their_own_icon() {
    let icons = [icon_name("a.as"), icon_name("a.lua"), icon_name("a.rs")];
    assert!(icons[0] != icons[1] && icons[1] != icons[2] && icons[0] != icons[2]);
}

#[test]
fn scene_and_model_are_told_apart() {
    assert_ne!(icon_name("scenes/main.atl"), icon_name("models/box.glb"));
    assert_eq!(icon_name("scenes/main.atl"), "scene");
    assert_eq!(icon_name("models/box.glb"), "mesh");
}

#[test]
fn names_sort_without_case_and_ties_by_bytes() {
    let paths: Vec<String> = ["b.txt", "A.txt", "a.txt", "Zeta/x", "alpha/y"]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
    let rows: Vec<String> = rows_of(&paths).into_iter().map(|r| r.path).collect();
    assert_eq!(
        rows,
        ["alpha", "alpha/y", "Zeta", "Zeta/x", "A.txt", "a.txt", "b.txt"]
    );
}

/// A folder of `files` empty files, deleted on drop.
struct Folder(std::path::PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn folder(test: &str, files: usize) -> Folder {
    let dir = std::env::temp_dir().join(format!("atlas-files-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for i in 0..files {
        std::fs::write(dir.join(format!("f{i}.txt")), "").unwrap();
    }
    Folder(dir)
}

#[test]
fn a_listing_error_keeps_the_rows_and_is_reported_once_per_revision() {
    let dir = folder("error", 3);
    let open = atlas_assets::Project::open(&dir.0).unwrap();
    let mut listing = Listing::default();
    assert!(listing.take(1, list::walk(&open)).is_none());
    assert_eq!(listing.paths(), ["f0.txt", "f1.txt", "f2.txt"]);
    // Too many files for the limits: the rows stay and the coded error comes once.
    let tight = open.with_limits(atlas_assets::ProjectLimits {
        max_files: 1,
        ..atlas_assets::ProjectLimits::default()
    });
    let error = listing.take(2, list::walk(&tight)).expect("a coded error");
    assert_eq!(error.code().to_string(), "ATL-ASSET-0006");
    assert_eq!(listing.paths(), ["f0.txt", "f1.txt", "f2.txt"]);
    assert_eq!(listing.revision(), Some(2));
}
