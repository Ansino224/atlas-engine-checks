//! `pack.include` of the settings (L-assets-16): the globs of the files a game opens by a name it
//! builds at run time, and the cook that packs every content file they match.

use atlas_assets::{reach, CookRules, Named, Project, ProjectPath};
use atlas_core::fuzz::mutations;
use atlas_format::{parse, Limits};

use crate::testutil::Scratch;
use crate::{pack_include_of, Manifest, ProjectRules, MANIFEST_FILE};

const TEXT: &str =
    "//! atlas settings 1\n{ pack: { include: [\"sounds/voices/*.wav\", \"levels/**\"] } }\n";

fn write(dir: &std::path::Path, relative: &str, text: &str) {
    let full = dir.join(relative);
    std::fs::create_dir_all(full.parent().unwrap()).unwrap();
    std::fs::write(full, text).unwrap();
}

#[test]
fn the_declared_globs_are_read_in_their_order() {
    let found = pack_include_of("settings.atl", TEXT).unwrap();
    assert_eq!(found, ["sounds/voices/*.wav", "levels/**"]);
    for none in ["{ }", "{ pack: { } }", "{ pack: { include: [] } }"] {
        let text = format!("//! atlas settings 1\n{none}\n");
        assert!(pack_include_of("settings.atl", &text).unwrap().is_empty());
    }
}

#[test]
fn a_bad_list_names_its_key() {
    for (text, key, reason) in [
        ("pack: 3", "`pack`", "struct"),
        ("pack: { exclude: [] }", "`pack.exclude`", "unknown key"),
        ("pack: { include: \"a/*\" }", "`pack.include`", "a list"),
        ("pack: { include: [1] }", "`pack.include[0]`", "glob"),
        (
            "pack: { include: [\"a\", \"../b\"] }",
            "`pack.include[1]`",
            "glob",
        ),
        ("pack: { include: [\"\"] }", "`pack.include[0]`", "glob"),
        (
            "pack: { include: [\"a\\\\b\"] }",
            "`pack.include[0]`",
            "glob",
        ),
        (
            "pack: { include: [\"a\", \"a\"] }",
            "`pack.include[1]`",
            "twice",
        ),
    ] {
        let text = format!("//! atlas settings 1\n{{ {text} }}\n");
        let error = pack_include_of("settings.atl", &text).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-PROJECT-0037", "{text}");
        let message = error.to_string();
        assert!(message.contains(key), "{text}: {message}");
        assert!(message.contains(reason), "{text}: {message}");
        assert!(message.contains("settings.atl"), "{text}: {message}");
    }
}

#[test]
fn any_settings_text_is_read_without_a_panic() {
    for bytes in mutations(TEXT.as_bytes(), 3_000) {
        let _ = pack_include_of("settings.atl", &String::from_utf8_lossy(&bytes));
    }
}

/// A project whose settings are `settings` and which has voices, levels, a test and a hidden
/// file.
fn project(settings: &str) -> (Scratch, Project) {
    let dir = Scratch::new();
    let manifest = Manifest::new("demo").unwrap();
    write(dir.path(), MANIFEST_FILE, &manifest.to_text().unwrap());
    write(
        dir.path(),
        "scenes/main.atl",
        "//! atlas scene 1\n{ entities: [] }\n",
    );
    write(dir.path(), "settings.atl", settings);
    for (path, text) in [
        ("sounds/voices/a.wav", "a"),
        ("sounds/voices/b.wav", "b"),
        ("sounds/voices/notes.txt", "notes"),
        ("sounds/other.wav", "other"),
        ("levels/two.atl", "//! atlas scene 1\n{ entities: [] }\n"),
        (
            "levels/deep/three.atl",
            "//! atlas scene 1\n{ entities: [] }\n",
        ),
        ("levels/.hidden", "hidden"),
    ] {
        write(dir.path(), path, text);
    }
    let project = Project::open(dir.path()).unwrap();
    (dir, project)
}

fn settings_names(project: &Project, text: &str) -> Vec<(String, String)> {
    let document = parse("settings.atl", text, &Limits::default()).unwrap();
    let path = ProjectPath::new("settings.atl").unwrap();
    ProjectRules
        .document_files(project, &path, &document)
        .unwrap()
        .into_iter()
        .filter(|named| named.place.starts_with("pack."))
        .map(|Named { place, target }| (place, target))
        .collect()
}

#[test]
fn the_settings_name_every_content_file_a_glob_matches() {
    let (_dir, project) = project(TEXT);
    let pair = |place: &str, target: &str| (place.to_owned(), target.to_owned());
    assert_eq!(
        settings_names(&project, TEXT),
        [
            pair("pack.include[0]", "sounds/voices/a.wav"),
            pair("pack.include[0]", "sounds/voices/b.wav"),
            pair("pack.include[1]", "levels/deep/three.atl"),
            pair("pack.include[1]", "levels/two.atl"),
        ],
        "a hidden file is not content"
    );
    let reached = reach(
        &project,
        &[MANIFEST_FILE],
        &[&ProjectRules],
        &Limits::default(),
    )
    .unwrap();
    assert!(reached.problems.is_empty(), "{:?}", reached.problems);
    let unused: Vec<&str> = reached.unused.iter().map(ProjectPath::as_str).collect();
    assert_eq!(unused, ["sounds/other.wav", "sounds/voices/notes.txt"]);
}

#[test]
fn a_glob_that_matches_no_file_is_a_problem_of_the_cook() {
    let text =
        "//! atlas settings 1\n{ pack: { include: [\"sounds/voices/*.wav\", \"sound/*.wav\"] } }\n";
    let (_dir, project) = project(text);
    let reached = reach(
        &project,
        &[MANIFEST_FILE],
        &[&ProjectRules],
        &Limits::default(),
    )
    .unwrap();
    let found: Vec<String> = reached.problems.iter().map(ToString::to_string).collect();
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].starts_with("ATL-PROJECT-0037"), "{found:?}");
    assert!(
        found[0].contains("pack.include[1]") && found[0].contains("matches no file"),
        "{found:?}"
    );
}
