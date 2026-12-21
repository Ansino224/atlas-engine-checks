//! Tests of the cook rules of imported sources (EX-2): a settings document reaches its source,
//! a source reaches its settings document and the files its import reads, and a source that does
//! not import stops the cook. Written before the code.

use atlas_assets::{reach, CookRules, Project, ProjectPath, Reached};
use atlas_format::Limits;

use crate::gltf::testkit::{triangle_bytes, triangle_json};
use crate::testutil::{png, Scratch};
use crate::{register, ImportRules, ImporterSet};

fn reach_from(dir: &Scratch, root: &str) -> Reached {
    let project = Project::open(dir.path()).unwrap();
    let set = ImporterSet::standard();
    let rules = ImportRules::new(&set);
    reach(&project, &[root], &[&rules], &Limits::default()).unwrap()
}

fn keys(reached: &Reached) -> Vec<&str> {
    reached.files.keys().map(ProjectPath::as_str).collect()
}

#[test]
fn an_id_reaches_the_settings_document_and_its_source() {
    let dir = Scratch::new();
    dir.write("tex/rock.png", &png(2, 2));
    let project = Project::open(dir.path()).unwrap();
    let set = ImporterSet::standard();
    let source = ProjectPath::new("tex/rock.png").unwrap();
    let id = register(&project, &set, &source).unwrap().entry.id;
    dir.write(
        "main.atl",
        format!(
            "//! atlas scene 1\n{{ tex: {{ ref: \"{}\" }} }}\n",
            id.as_str()
        )
        .as_bytes(),
    );
    let reached = reach_from(&dir, "main.atl");
    assert!(reached.problems.is_empty(), "{:?}", reached.problems);
    assert_eq!(
        keys(&reached),
        ["main.atl", "tex/rock.png", "tex/rock.png.atl"]
    );
}

#[test]
fn a_source_reaches_its_settings_document_and_the_files_its_import_reads() {
    let dir = Scratch::new();
    dir.write("models/tri.gltf", triangle_json(Some("tri.bin")).as_bytes());
    dir.write("models/tri.bin", &triangle_bytes());
    dir.write("models/tri.gltf.atl", b"//! atlas import 1\n{ }\n");
    dir.write("models/spare.bin", b"spare");
    dir.write(
        "main.atl",
        b"//! atlas scene 1\n{ model: { ref: \"models/tri.gltf\" } }\n",
    );
    let reached = reach_from(&dir, "main.atl");
    assert!(reached.problems.is_empty(), "{:?}", reached.problems);
    assert_eq!(
        keys(&reached),
        [
            "main.atl",
            "models/tri.bin",
            "models/tri.gltf",
            "models/tri.gltf.atl"
        ]
    );
    let unused: Vec<&str> = reached.unused.iter().map(ProjectPath::as_str).collect();
    assert_eq!(unused, ["models/spare.bin"]);
}

#[test]
fn a_source_that_does_not_import_is_a_problem_with_its_code() {
    let dir = Scratch::new();
    dir.write(
        "models/tri.gltf",
        triangle_json(Some("gone.bin")).as_bytes(),
    );
    dir.write("tex/bad.png", b"not a picture");
    dir.write("notes.txt", b"text");
    dir.write(
        "main.atl",
        b"//! atlas scene 1\n{ a: { ref: \"models/tri.gltf\" }, b: { ref: \"tex/bad.png\" }, c: { ref: \"notes.txt\" } }\n",
    );
    let reached = reach_from(&dir, "main.atl");
    let codes: Vec<String> = reached
        .problems
        .iter()
        .map(|p| p.code().to_string())
        .collect();
    assert_eq!(codes.len(), 2, "{:?}", reached.problems);
    assert_eq!(codes[0], "ATL-IMPORT-0014", "{:?}", reached.problems);
    assert!(codes[1].starts_with("ATL-IMPORT-"), "{codes:?}");
    // A file no importer accepts is packed as it is.
    assert!(reached.files.keys().any(|p| p.as_str() == "notes.txt"));
}

#[test]
fn a_document_that_is_not_a_settings_document_names_nothing() {
    let dir = Scratch::new();
    let project = Project::open(dir.path()).unwrap();
    let set = ImporterSet::standard();
    let rules = ImportRules::new(&set);
    let document =
        atlas_format::parse("scene.atl", "//! atlas scene 1\n{ }\n", &Limits::default()).unwrap();
    let path = ProjectPath::new("scene.atl").unwrap();
    assert!(rules
        .document_files(&project, &path, &document)
        .unwrap()
        .is_empty());
    assert!(rules.is_content(&path));
}
