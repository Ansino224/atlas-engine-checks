//! Tests of the importers over a project folder.

use atlas_assets::{scan, Project, ProjectPath};
use atlas_format::Limits;

use crate::testutil::{png, Scratch};
use crate::{
    check_project, import_file, import_file_noting, register, sidecar_path, ColourSpace,
    ImportSettings, Imported, ImporterSet, Reads,
};

fn path(text: &str) -> ProjectPath {
    ProjectPath::new(text).unwrap()
}

#[test]
fn the_settings_document_sits_next_to_the_source() {
    assert_eq!(
        sidecar_path(&path("tex/rock.png")).unwrap().as_str(),
        "tex/rock.png.atl"
    );
}

#[test]
fn import_file_reads_the_source_and_its_settings() {
    let dir = Scratch::new();
    dir.write("tex/rock.png", &png(4, 4));
    let project = Project::open(dir.path()).unwrap();
    let set = ImporterSet::standard();
    let Imported::Texture(t) = import_file(&project, &set, &path("tex/rock.png")).unwrap() else {
        panic!("not a texture");
    };
    assert_eq!(t.colour_space, ColourSpace::Srgb);
    let linear = ImportSettings {
        colour_space: ColourSpace::Linear,
        ..ImportSettings::default()
    };
    dir.write("tex/rock.png.atl", linear.to_text().unwrap().as_bytes());
    let Imported::Texture(t) = import_file(&project, &set, &path("tex/rock.png")).unwrap() else {
        panic!("not a texture");
    };
    assert_eq!(t.colour_space, ColourSpace::Linear);
}

/// What an import looked at, also what is not there and what fails, and the same files now.
#[test]
fn an_import_notes_the_files_it_depends_on() {
    let dir = Scratch::new();
    dir.write("tex/rock.png", &png(4, 4));
    let project = Project::open(dir.path()).unwrap();
    let set = ImporterSet::standard();
    let (rock, side) = (path("tex/rock.png"), path("tex/rock.png.atl"));
    let note = |source: &ProjectPath| {
        let mut reads = Reads::default();
        let done = import_file_noting(&project, &set, source, &mut reads);
        (done.is_ok(), reads)
    };
    let (done, bare) = note(&rock);
    assert!(done);
    let paths: Vec<&str> = bare.iter().map(|(p, _)| p.as_str()).collect();
    assert_eq!(paths, ["tex/rock.png", "tex/rock.png.atl"]);
    assert!(bare.content(&rock).is_some() && bare.content(&side).is_none());
    // Settings that are not valid: the import fails and they are noted.
    dir.write("tex/rock.png.atl", b"//! atlas import 1\n{ max_side: 0 }\n");
    let (done, broken) = note(&rock);
    assert!(!done && broken.content(&side).is_some());
    assert_eq!(broken.content(&rock), bare.content(&rock));
    assert_eq!(Reads::now(&project, paths.iter().copied()), broken);
    // A buffer that is missing is noted, beside the model that names it.
    let model =
        br#"{ "asset": { "version": "2.0" }, "buffers": [{ "byteLength": 4, "uri": "a.bin" }] }"#;
    dir.write("models/a.gltf", model);
    let (done, missing) = note(&path("models/a.gltf"));
    assert!(!done);
    let named = missing.iter().find(|(p, _)| p.as_str() == "models/a.bin");
    assert_eq!(named.map(|(_, content)| content), Some(None));
}

#[test]
fn import_registers_asset_in_index() {
    let dir = Scratch::new();
    dir.write("tex/rock.png", &png(4, 4));
    let project = Project::open(dir.path()).unwrap();
    let set = ImporterSet::standard();
    let source = path("tex/rock.png");
    let first = register(&project, &set, &source).unwrap();
    let found = scan(&project, &Limits::default()).unwrap();
    assert_eq!(found.index.len(), 1);
    assert_eq!(found.index.get(&first.entry.id), Some(&first.entry));
    assert_eq!(first.entry.path.as_str(), "tex/rock.png.atl");
    assert_eq!(first.entry.id.prefix(), "tex");
    // Registering again keeps the id, the document and the hash.
    let before = dir.read("tex/rock.png.atl");
    let second = register(&project, &set, &source).unwrap();
    assert_eq!(second, first);
    assert_eq!(dir.read("tex/rock.png.atl"), before);
    // The source is untouched.
    assert_eq!(dir.read("tex/rock.png"), png(4, 4));
}

#[test]
fn registering_keeps_the_settings_and_adds_the_missing_id() {
    let dir = Scratch::new();
    dir.write("a.png", &png(2, 2));
    dir.write(
        "a.png.atl",
        b"//! atlas import 1\n{ colour_space: \"linear\" }\n",
    );
    let project = Project::open(dir.path()).unwrap();
    let registered = register(&project, &ImporterSet::standard(), &path("a.png")).unwrap();
    let Imported::Texture(t) = &registered.imported else {
        panic!("not a texture");
    };
    assert_eq!(t.colour_space, ColourSpace::Linear);
    let text = String::from_utf8(dir.read("a.png.atl")).unwrap();
    let settings = ImportSettings::parse("a.png.atl", &text).unwrap();
    assert_eq!(settings.id.as_ref(), Some(&registered.entry.id));
    assert_eq!(settings.colour_space, ColourSpace::Linear);
}

#[test]
fn registering_a_bad_png_writes_nothing() {
    let dir = Scratch::new();
    dir.write("bad.png", b"not a png at all");
    let project = Project::open(dir.path()).unwrap();
    let error = register(&project, &ImporterSet::standard(), &path("bad.png")).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-IMPORT-0001");
    assert!(!dir.path().join("bad.png.atl").exists());
}

#[test]
fn check_project_lists_only_the_files_that_fail() {
    let dir = Scratch::new();
    dir.write("good.png", &png(3, 3));
    dir.write("sub/bad.PNG", &png(3, 3)[..30]);
    dir.write("notes.txt", b"hello");
    dir.write("worse.png", b"nope");
    dir.write("limit.png", &png(9, 1));
    dir.write("limit.png.atl", b"//! atlas import 1\n{ max_side: 4 }\n");
    dir.write("broken.png", &png(2, 2));
    dir.write("broken.png.atl", b"//! atlas import 1\n{ max_side: 0 }\n");
    let project = Project::open(dir.path()).unwrap();
    let problems = check_project(&project, &ImporterSet::standard()).unwrap();
    let seen: Vec<(String, String)> = problems
        .iter()
        .map(|(p, e)| (p.to_string(), e.code().to_string()))
        .collect();
    assert_eq!(
        seen,
        [
            ("broken.png".to_owned(), "ATL-IMPORT-0005".to_owned()),
            ("limit.png".to_owned(), "ATL-IMPORT-0003".to_owned()),
            ("sub/bad.PNG".to_owned(), "ATL-IMPORT-0002".to_owned()),
            ("worse.png".to_owned(), "ATL-IMPORT-0001".to_owned()),
        ]
    );
}

#[test]
fn a_document_that_already_has_an_id_is_left_as_written() {
    let dir = Scratch::new();
    dir.write("a.png", &png(2, 2));
    let hand = b"//! atlas import 1\n// my notes\n{ max_side: 100, id: \"tex_abcde12345\" }\n";
    dir.write("a.png.atl", hand);
    let project = Project::open(dir.path()).unwrap();
    let registered = register(&project, &ImporterSet::standard(), &path("a.png")).unwrap();
    assert_eq!(dir.read("a.png.atl"), hand);
    assert_eq!(registered.entry.id.as_str(), "tex_abcde12345");
}

#[test]
fn register_keeps_comments_when_it_adds_an_id() {
    let dir = Scratch::new();
    dir.write("a.png", &png(2, 2));
    let hand = "//! atlas import 1\r\n// my notes\r\n{\r\n  // how it is sampled\r\n  colour_space: \"linear\", // keep\r\n\r\n  max_side: 100\r\n}\r\n";
    dir.write("a.png.atl", hand.as_bytes());
    let project = Project::open(dir.path()).unwrap();
    let registered = register(&project, &ImporterSet::standard(), &path("a.png")).unwrap();
    let text = String::from_utf8(dir.read("a.png.atl")).unwrap();
    let id = registered.entry.id.as_str();
    assert_eq!(
        text,
        hand.replace(
            "max_side: 100\r\n",
            &format!("max_side: 100,\r\n  id: \"{id}\"\r\n")
        )
    );
    let settings = ImportSettings::parse("a.png.atl", &text).unwrap();
    assert_eq!(settings.id.as_ref(), Some(&registered.entry.id));
    assert_eq!(settings.max_side, 100);
    let again = register(&project, &ImporterSet::standard(), &path("a.png")).unwrap();
    assert_eq!(dir.read("a.png.atl"), text.as_bytes());
    assert_eq!(again.entry.hash, registered.entry.hash);
}
