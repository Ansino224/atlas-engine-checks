//! The save kinds document: what the smallest example gives, and every mistake refused at its
//! place, with the words that fix it.

use atlas_assets::{reach, Project, ProjectPath};
use atlas_format::Limits;

use crate::testutil::Scratch;
use crate::{
    save_ceiling_of, save_kinds_file_of, save_kinds_of, KeepRule, Manifest, ProjectRules, SaveKind,
    SaveKinds, Start, StartValue, MANIFEST_FILE, SAVE_KINDS_FILE,
};

/// The document of section 2 of the design.
const SMALLEST: &str = "//! atlas save_kinds 1
{
  values: [
    { name: \"hero.health\", start: 100.0 },
    { name: \"bag.coins\", start: 0 },
    { name: \"bag.red_key\", start: false },
  ],
  kinds: [
    { name: \"checkpoint\", load: \"restart\",
      entities: [ { id: \"ent_hero1\", keep: [\"LocalTransform\"] } ],
      values: [\"hero.health\", \"bag.*\"] },
  ],
}
";

fn refused(text: &str) -> String {
    let error = save_kinds_of(SAVE_KINDS_FILE, text).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-PROJECT-0054", "{text}");
    error.to_string()
}

/// The document with one kind of the fields `kind`.
fn kind(kind: &str) -> String {
    format!("//! atlas save_kinds 1\n{{ values: [ {{ name: \"a\", start: 1 }} ], kinds: [ {{ {kind} }} ] }}\n")
}

#[test]
fn the_smallest_example_reads() {
    let start = |name: &str, start| StartValue {
        name: name.to_owned(),
        start,
    };
    let kinds = SaveKinds {
        values: vec![
            start("hero.health", Start::Number(100.0)),
            start("bag.coins", Start::Number(0.0)),
            start("bag.red_key", Start::Flag(false)),
        ],
        kinds: vec![SaveKind {
            name: "checkpoint".to_owned(),
            entities: vec![KeepRule {
                id: "ent_hero1".to_owned(),
                keep: vec!["LocalTransform".to_owned()],
            }],
            values: vec!["hero.health".to_owned(), "bag.*".to_owned()],
        }],
    };
    assert_eq!(save_kinds_of(SAVE_KINDS_FILE, SMALLEST).unwrap(), kinds);
    let empty = save_kinds_of(SAVE_KINDS_FILE, "//! atlas save_kinds 1\n{}\n").unwrap();
    assert_eq!(empty, SaveKinds::default());
}

#[test]
fn a_pattern_takes_what_is_under_the_name() {
    let kind = &save_kinds_of(SAVE_KINDS_FILE, SMALLEST).unwrap().kinds[0];
    for name in ["hero.health", "bag.coins", "bag.a.b"] {
        assert!(kind.keeps_value(name), "{name}");
    }
    for name in ["hero", "hero.health.max", "bag", "bagpipe", "bagpipe.x"] {
        assert!(!kind.keeps_value(name), "{name}");
    }
}

#[test]
fn a_kind_without_load_is_refused_at_its_place() {
    for load in ["", ", load: \"merge\"", ", load: \"all\"", ", load: 1"] {
        let message = refused(&kind(&format!("name: \"checkpoint\"{load}")));
        for part in [
            SAVE_KINDS_FILE,
            "`kinds[0].load`",
            "\"restart\"",
            "\"merge\"",
        ] {
            assert!(message.contains(part), "{part} in {message}");
        }
    }
}

#[test]
fn a_mistake_is_refused_at_its_place() {
    let entities = |rule: &str| {
        kind(&format!(
            "name: \"k\", load: \"restart\", entities: [ {rule} ]"
        ))
    };
    let values = |list: &str| {
        kind(&format!(
            "name: \"k\", load: \"restart\", values: [ {list} ]"
        ))
    };
    let named = |name: &str| kind(&format!("name: \"{name}\", load: \"restart\""));
    let top = |body: &str| format!("//! atlas save_kinds 1\n{{ {body} }}\n");
    let one = "{ name: \"k\", load: \"restart\" }";
    for (text, place) in [
        ("//! atlas input 1\n{ contexts: [] }\n".to_owned(), "header"),
        (top("kind: []"), "kind"),
        (top("kinds: 1"), "kinds"),
        (top("kinds: [1]"), "kinds[0]"),
        (top(&format!("kinds: [ {one}, {one} ]")), "kinds[1].name"),
        (top("values: [ { name: \"a\" } ]"), "values[0].start"),
        (
            top("values: [ { name: \"a\", start: \"b\" } ]"),
            "values[0].start",
        ),
        (top("values: [ { start: 1 } ]"), "values[0].name"),
        (
            top("values: [ { name: \"a\", start: 1, unit: \"m\" } ]"),
            "values[0].unit",
        ),
        (
            top("values: [ { name: \"a\", start: 1 }, { name: \"a\", start: true } ]"),
            "values[1].name",
        ),
        (named(""), "kinds[0].name"),
        (named("Checkpoint"), "kinds[0].name"),
        (named("run"), "kinds[0].name"),
        (named(&"k".repeat(33)), "kinds[0].name"),
        (
            kind("name: \"k\", load: \"restart\", keep: []"),
            "kinds[0].keep",
        ),
        (entities("{ keep: [\"A\"] }"), "kinds[0].entities[0].id"),
        (entities("{ id: \"e\" }"), "kinds[0].entities[0].keep"),
        (
            entities("{ id: \"e\", keep: [] }"),
            "kinds[0].entities[0].keep",
        ),
        (
            entities("{ id: \"e\", keep: \"all\" }"),
            "kinds[0].entities[0].keep",
        ),
        (
            entities("{ id: \"e\", keep: [1] }"),
            "kinds[0].entities[0].keep[0]",
        ),
        (
            entities("{ id: \"e\", keep: [\"A\", \"A\"] }"),
            "kinds[0].entities[0].keep[1]",
        ),
        (values("\"b\""), "kinds[0].values[0]"),
        (values("\"a\", \"*\""), "kinds[0].values[1]"),
        (values("\".*\""), "kinds[0].values[0]"),
        (values("\"a.*.*\""), "kinds[0].values[0]"),
        (values("\"\""), "kinds[0].values[0]"),
    ] {
        let message = refused(&text);
        assert!(
            message.contains(&format!("`{place}`")),
            "{place} in {message}"
        );
    }
    assert!(save_kinds_of(SAVE_KINDS_FILE, &named(&"k".repeat(32))).is_ok());
}

#[test]
fn a_planned_key_is_refused_with_the_package_that_brings_it() {
    let k = |key: &str| kind(&format!("name: \"k\", load: \"restart\", {key}: []"));
    let rule = |key: &str| {
        kind(&format!(
            "name: \"k\", load: \"restart\", entities: [ {{ id: \"e\", keep: [\"A\"], {key}: 1 }} ]"
        ))
    };
    let renamed = "//! atlas save_kinds 1\n{ renamed: [] }\n".to_owned();
    for (text, key, package) in [
        (renamed, "renamed", "SV-13"),
        (k("stays"), "stays", "SV-9"),
        (k("scripts"), "scripts", "SV-11"),
        (k("resources"), "resources", "SV-11"),
        (k("autosave"), "autosave", "SV-14"),
        (k("info"), "info", "SV-14"),
        (rule("with"), "with", "SV-10"),
        (rule("under"), "under", "SV-10"),
        (rule("made"), "made", "SV-10"),
        (rule("every"), "every", "SV-10"),
        (rule("leave"), "leave", "SV-10"),
    ] {
        let message = refused(&text);
        assert!(message.contains(&format!("{key}`")), "{key} in {message}");
        assert!(message.contains(package), "{package} in {message}");
    }
}

/// Every cut of the document and every byte of it changed: read or refused, never a panic.
#[test]
fn a_damaged_document_never_panics() {
    let mut read = 0;
    for end in 0..SMALLEST.len() {
        read += usize::from(save_kinds_of(SAVE_KINDS_FILE, &SMALLEST[..end]).is_ok());
    }
    assert!(read <= 1, "only the last line break may be missing: {read}");
    for at in 0..SMALLEST.len() {
        for byte in *b"\0{}[],:\"1*.x \n" {
            let mut damaged = SMALLEST.as_bytes().to_vec();
            damaged[at] = byte;
            let text = String::from_utf8(damaged).unwrap();
            if let Ok(kinds) = save_kinds_of(SAVE_KINDS_FILE, &text) {
                assert!(kinds.kinds.len() <= 1 && kinds.values.len() <= 3);
            }
        }
    }
}

#[test]
fn the_settings_name_another_document() {
    let named =
        |body: &str| save_kinds_file_of("settings.atl", &format!("//! atlas settings 1\n{body}\n"));
    assert_eq!(named("{}").unwrap(), None);
    assert_eq!(named("{ saves: {} }").unwrap(), None);
    let file = named("{ saves: { kinds: \"data/kinds.atl\" } }").unwrap();
    assert_eq!(file.as_deref(), Some("data/kinds.atl"));
    for (body, place) in [
        ("{ saves: 1 }", "`saves`"),
        ("{ saves: { kinds: \"\" } }", "`saves.kinds`"),
        ("{ saves: { kinds: 1 } }", "`saves.kinds`"),
    ] {
        let error = named(body).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-PROJECT-0054");
        assert!(error.to_string().contains(place), "{error}");
    }
}

#[test]
fn a_ceiling_over_the_bound_is_a_coded_error() {
    let ceiling =
        |body: &str| save_ceiling_of("settings.atl", &format!("//! atlas settings 1\n{body}\n"));
    assert_eq!(ceiling("{}").unwrap(), 64 << 20);
    assert_eq!(
        ceiling("{ saves: { kinds: \"a.atl\" } }").unwrap(),
        64 << 20
    );
    assert_eq!(ceiling("{ saves: { max_mib: 1 } }").unwrap(), 1 << 20);
    assert_eq!(ceiling("{ saves: { max_mib: 4096 } }").unwrap(), 4 << 30);
    for bad in ["4097", "0", "-1", "64.5", "\"64\"", "18446744073709551615"] {
        let error = ceiling(&format!("{{ saves: {{ max_mib: {bad} }} }}")).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-PROJECT-0022", "{bad}");
        let said = error.to_string();
        assert!(
            said.contains("`saves.max_mib`") && said.contains("4096"),
            "{said}"
        );
    }
    let error = ceiling("{ saves: 1 }").unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-PROJECT-0054");
}

/// The exported game holds the document the run reads: the default one with and without a
/// settings file, or the one the settings name.
#[test]
fn an_export_packs_the_save_kinds() {
    let scratch = Scratch::new();
    let root = scratch.path();
    let write = |file: &str, text: &str| std::fs::write(root.join(file), text).unwrap();
    let packed = || -> Vec<String> {
        let project = Project::open(root).unwrap();
        let rules = ProjectRules;
        let reached = reach(&project, &[MANIFEST_FILE], &[&rules], &Limits::default()).unwrap();
        assert!(reached.problems.is_empty(), "{:?}", reached.problems);
        let files = reached.files.keys().map(ProjectPath::as_str);
        let extra = files.filter(|f| f.contains("kinds") || f.contains("saves"));
        extra.map(str::to_owned).collect()
    };
    write(
        MANIFEST_FILE,
        &Manifest::new("demo").unwrap().to_text().unwrap(),
    );
    std::fs::create_dir_all(root.join("scenes")).unwrap();
    write("scenes/main.atl", "//! atlas scene 1\n{ entities: [] }\n");
    assert_eq!(packed(), [""; 0]);
    write(SAVE_KINDS_FILE, SMALLEST);
    assert_eq!(packed(), [SAVE_KINDS_FILE]);
    write("settings.atl", "//! atlas settings 1\n{}\n");
    assert_eq!(packed(), [SAVE_KINDS_FILE]);
    write("kinds.atl", SMALLEST);
    write(
        "settings.atl",
        "//! atlas settings 1\n{ saves: { kinds: \"kinds.atl\" } }\n",
    );
    assert_eq!(packed(), ["kinds.atl"]);
}
