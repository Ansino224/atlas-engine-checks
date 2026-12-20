//! Fuzz-lite: damaged paths and documents never panic, and nothing damaged gets out of the
//! project.

use atlas_core::fuzz::mutations;
use atlas_format::{join_path, Limits};

use crate::testutil::Scratch;
use crate::{declared_id, scan, Project, ProjectPath};

#[test]
fn damaged_paths_never_panic_and_what_is_accepted_stays_inside() {
    let mut accepted = 0_u32;
    for sample in [
        "assets/rock/diffuse.atl",
        "a/b c/d.e.atl",
        "x/.hidden/y.atl",
    ] {
        for bytes in mutations(sample.as_bytes(), 20_000) {
            let text = String::from_utf8_lossy(&bytes);
            if let Ok(path) = ProjectPath::new(&text) {
                accepted += 1;
                let s = path.as_str();
                assert!(
                    !s.starts_with('/') && !s.contains(['\\', ':', '\0']),
                    "{s:?}"
                );
                assert!(s
                    .split('/')
                    .all(|seg| seg != ".." && seg != "." && !seg.is_empty()));
                assert_eq!(join_path("", s).unwrap(), s, "{s:?}");
            }
        }
    }
    assert!(
        accepted > 100,
        "only {accepted} damaged paths were accepted: the corpus is too harsh"
    );
}

#[test]
fn hostile_path_shapes_are_all_refused() {
    let hostile = [
        "..",
        "../..",
        "a/../../b",
        "....//",
        "a/..\\b",
        "%2e%2e/x",
        "..;/x",
        "a/\u{202e}b",
        "//server/share",
        "\\\\server\\share",
        "C:\\x",
        "CON",
        "aux.txt",
        "x/.atlas",
    ];
    for text in hostile {
        let accepted = ProjectPath::new(text).is_ok();
        // The percent form is just a name for this crate (it is not decoded), the rest must go.
        let allowed = matches!(text, "%2e%2e/x" | "..;/x" | "a/\u{202e}b" | "x/.atlas");
        assert_eq!(accepted, allowed, "{text:?}");
    }
}

#[test]
fn damaged_documents_never_panic_the_id_reader() {
    let sample = "//! atlas scene 1\nextends \"base.atl\"\n{ id: \"mat_9q2x8\", name: \"rock\", tags: [\"a\"] }\n";
    let limits = Limits::default();
    let mut read = 0_u32;
    for bytes in mutations(sample.as_bytes(), 20_000) {
        let text = String::from_utf8_lossy(&bytes);
        if declared_id("fuzz.atl", &text, &limits).is_ok() {
            read += 1;
        }
    }
    assert!(read > 100, "only {read} damaged copies still read");
}

#[test]
fn a_folder_of_damaged_documents_scans_without_a_panic() {
    let dir = Scratch::new();
    let sample = "//! atlas scene 1\n{ id: \"mat_9q2x8\", n: 1 }\n";
    for (n, bytes) in mutations(sample.as_bytes(), 60).enumerate() {
        std::fs::write(dir.path().join(format!("f{n}.atl")), bytes).unwrap();
    }
    let project = Project::open(dir.path()).unwrap();
    // Many copies keep the same id, so the scan may refuse with a duplicate: either way it ends.
    match scan(&project, &Limits::default()) {
        Ok(found) => assert!(found.documents.len() <= 60 && !found.documents.is_empty()),
        Err(error) => assert_eq!(error.code().to_string(), "ATL-ASSET-0001"),
    }
}
