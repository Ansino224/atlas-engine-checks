//! Tests of the confined project folder.

use std::fs;

use atlas_format::Source;

use crate::testutil::{doc, make_dir_link, Scratch};
use crate::{Project, ProjectLimits, ProjectPath};

fn path(text: &str) -> ProjectPath {
    ProjectPath::new(text).unwrap()
}

fn code(error: &atlas_core::AtlasError) -> String {
    error.code().to_string()
}

#[test]
fn documents_are_listed_sorted_and_only_atl() {
    let dir = Scratch::new();
    dir.write("b.atl", &doc("a: 1"));
    dir.write("a/z.atl", &doc("a: 1"));
    dir.write("a/readme.txt", "x");
    dir.write("a.atl", &doc("a: 1"));
    let project = Project::open(dir.path()).unwrap();
    let listing = project.list_documents().unwrap();
    let names: Vec<_> = listing.documents.iter().map(ProjectPath::as_str).collect();
    assert_eq!(names, ["a.atl", "a/z.atl", "b.atl"]);
}

#[test]
fn the_cache_folder_and_hidden_folders_are_not_scanned() {
    let dir = Scratch::new();
    dir.write(".atlas/cache/x.atl", &doc("a: 1"));
    dir.write(".git/y.atl", &doc("a: 1"));
    dir.write("keep.atl", &doc("a: 1"));
    let project = Project::open(dir.path()).unwrap();
    let listing = project.list_documents().unwrap();
    assert_eq!(listing.documents, [path("keep.atl")]);
}

#[test]
fn a_file_is_read_inside_the_project() {
    let dir = Scratch::new();
    dir.write("a/b.atl", "hello");
    let project = Project::open(dir.path()).unwrap();
    assert_eq!(project.read(&path("a/b.atl")).unwrap(), "hello");
    let missing = project.read(&path("a/none.atl")).unwrap_err();
    assert_eq!(code(&missing), "ATL-ASSET-0005");
    assert!(missing.to_string().contains("a/none.atl"));
    assert!(
        !missing
            .to_string()
            .contains(&dir.path().display().to_string()),
        "messages name project paths, not machine paths"
    );
}

#[test]
fn a_directory_or_invalid_text_is_an_io_error() {
    let dir = Scratch::new();
    fs::create_dir_all(dir.path().join("folder.atl")).unwrap();
    fs::write(dir.path().join("bin.atl"), [0xff_u8, 0xfe, 0x00]).unwrap();
    let project = Project::open(dir.path()).unwrap();
    assert_eq!(
        code(&project.read(&path("folder.atl")).unwrap_err()),
        "ATL-ASSET-0005"
    );
    assert_eq!(
        code(&project.read(&path("bin.atl")).unwrap_err()),
        "ATL-ASSET-0005"
    );
}

#[test]
fn a_file_over_the_limit_is_refused() {
    let dir = Scratch::new();
    dir.write("big.atl", &"x".repeat(100));
    let limits = ProjectLimits {
        max_file_bytes: 99,
        ..ProjectLimits::default()
    };
    let project = Project::open(dir.path()).unwrap().with_limits(limits);
    let error = project.read(&path("big.atl")).unwrap_err();
    assert_eq!(code(&error), "ATL-ASSET-0007");
    let limits = ProjectLimits {
        max_file_bytes: 100,
        ..ProjectLimits::default()
    };
    let project = project.with_limits(limits);
    assert!(
        project.read(&path("big.atl")).is_ok(),
        "the limit itself is allowed"
    );
}

#[test]
fn too_many_files_or_too_deep_a_tree_stops_the_listing() {
    let dir = Scratch::new();
    for n in 0..5 {
        dir.write(&format!("f{n}.atl"), &doc("a: 1"));
    }
    let limits = ProjectLimits {
        max_files: 4,
        ..ProjectLimits::default()
    };
    let project = Project::open(dir.path()).unwrap().with_limits(limits);
    assert_eq!(
        code(&project.list_documents().unwrap_err()),
        "ATL-ASSET-0006"
    );
    let limits = ProjectLimits {
        max_files: 5,
        ..ProjectLimits::default()
    };
    assert!(project.with_limits(limits).list_documents().is_ok());

    let deep = Scratch::new();
    deep.write("a/b/c/d.atl", &doc("a: 1"));
    let limits = ProjectLimits {
        max_depth: 2,
        ..ProjectLimits::default()
    };
    let project = Project::open(deep.path()).unwrap().with_limits(limits);
    assert_eq!(
        code(&project.list_documents().unwrap_err()),
        "ATL-ASSET-0006"
    );
}

#[test]
fn a_link_out_of_the_project_is_neither_listed_nor_read() {
    let outside = Scratch::new();
    outside.write("secret.atl", &doc("id: \"sec_aaaaa\""));
    let dir = Scratch::new();
    dir.write("inside.atl", &doc("a: 1"));
    if !make_dir_link(&dir.path().join("out"), outside.path()) {
        eprintln!("skipped: this system does not allow making a directory link");
        return;
    }
    let project = Project::open(dir.path()).unwrap();
    let listing = project.list_documents().unwrap();
    assert_eq!(
        listing.documents,
        [path("inside.atl")],
        "the link is not followed"
    );
    assert_eq!(listing.skipped.len(), 1);
    assert_eq!(listing.skipped[0].path, "out");
    let error = project.read(&path("out/secret.atl")).unwrap_err();
    assert_eq!(code(&error), "ATL-ASSET-0004");
}

#[test]
fn a_link_that_stays_inside_the_project_can_be_read() {
    let dir = Scratch::new();
    dir.write("real/x.atl", "inside");
    if !make_dir_link(&dir.path().join("alias"), &dir.path().join("real")) {
        eprintln!("skipped: this system does not allow making a directory link");
        return;
    }
    let project = Project::open(dir.path()).unwrap();
    assert_eq!(project.read(&path("alias/x.atl")).unwrap(), "inside");
    // The listing still skips every link: one document, one way to name it.
    let listing = project.list_documents().unwrap();
    assert_eq!(listing.documents, [path("real/x.atl")]);
}

#[test]
fn the_source_refuses_paths_that_leave_the_project() {
    let dir = Scratch::new();
    dir.write("ok.atl", "fine");
    let outside = dir
        .path()
        .parent()
        .unwrap()
        .join("atlas-assets-outside.atl");
    fs::write(&outside, "secret").unwrap();
    let project = Project::open(dir.path()).unwrap();
    assert_eq!(Source::read(&project, "ok.atl").unwrap(), "fine");
    for attempt in [
        "../atlas-assets-outside.atl",
        "/etc/passwd",
        "a\\..\\x",
        "C:/Windows/win.ini",
    ] {
        let result = Source::read(&project, attempt);
        assert!(result.is_err(), "{attempt} was read");
        assert!(!result.unwrap_err().contains("secret"));
    }
    let _ = fs::remove_file(outside);
}

#[test]
fn opening_a_missing_folder_is_an_io_error() {
    let dir = Scratch::new();
    let error = Project::open(dir.path().join("nope")).unwrap_err();
    assert_eq!(code(&error), "ATL-ASSET-0005");
}

#[test]
fn read_bytes_returns_any_content_inside_the_limit() {
    let dir = Scratch::new();
    fs::write(dir.path().join("a.bin"), [0_u8, 255, 1, 128]).unwrap();
    let project = Project::open(dir.path()).unwrap();
    assert_eq!(
        project.read_bytes(&path("a.bin")).unwrap(),
        [0_u8, 255, 1, 128]
    );
    let small = project.with_limits(ProjectLimits {
        max_file_bytes: 3,
        ..ProjectLimits::default()
    });
    assert_eq!(
        code(&small.read_bytes(&path("a.bin")).unwrap_err()),
        "ATL-ASSET-0007"
    );
    assert_eq!(
        code(&small.read_bytes(&path("missing.bin")).unwrap_err()),
        "ATL-ASSET-0005"
    );
}

#[test]
fn list_files_finds_an_extension_ignoring_case_and_skips_hidden_folders() {
    let dir = Scratch::new();
    for name in [
        "b.png",
        "a/c.PNG",
        "d.png.atl",
        "e.txt",
        ".hidden/f.png",
        "png",
    ] {
        dir.write(name, "x");
    }
    let project = Project::open(dir.path()).unwrap();
    let listing = project.list_files("png").unwrap();
    let names: Vec<&str> = listing.documents.iter().map(ProjectPath::as_str).collect();
    assert_eq!(names, ["a/c.PNG", "b.png"]);
    let atl = project.list_files("atl").unwrap();
    assert_eq!(atl.documents.len(), 1);
}
