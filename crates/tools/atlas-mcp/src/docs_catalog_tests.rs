//! Tests for the crate catalog and the settings reference.

use crate::docs_catalog::{crates, parse_manifest, parse_settings, settings_of, split_row};
use crate::docs_fs::DocsRoot;
use crate::test_support::{sample_docs, TempTree};

#[test]
fn manifests_give_name_and_metadata() {
    let m = parse_manifest(concat!(
        "[package]\nname = \"atlas-x\" # comment\nversion = \"1\"\n\n",
        "[dependencies]\nname = \"other\"\n\n",
        "[package.metadata.atlas]\ntier = 3\nfamily = \"framework\"\nstatus = 'stable'\n",
        "[package.metadata.other]\ntier = 9\n",
    ));
    assert_eq!(m.name.as_deref(), Some("atlas-x"));
    assert_eq!(m.tier, Some(3));
    assert_eq!(m.family.as_deref(), Some("framework"));
    assert_eq!(m.status.as_deref(), Some("stable"));
}

#[test]
fn a_manifest_without_metadata_has_none() {
    let m = parse_manifest("[package]\nname = \"plain\"\n");
    assert_eq!(m.name.as_deref(), Some("plain"));
    assert_eq!((m.tier, m.family, m.status), (None, None, None));
    let empty = parse_manifest("");
    assert_eq!(empty.name, None);
}

#[test]
fn values_with_odd_spacing_and_hashes_are_read() {
    let m = parse_manifest("[package]\nname=\"a#b\"\n[package.metadata.atlas]\ntier=  2   # c\n");
    assert_eq!(m.name.as_deref(), Some("a#b"));
    assert_eq!(m.tier, Some(2));
}

#[test]
fn the_catalog_lists_every_crate_with_its_module_document() {
    let t = sample_docs();
    let docs = DocsRoot::open(&t.path().join("docs")).unwrap();
    let list = crates(&docs).unwrap();
    let names: Vec<&str> = list.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["atlas-alpha", "atlas-beta", "atlas-gamma"]);
    let alpha = &list[0];
    assert_eq!(alpha.tier, Some(0));
    assert_eq!(alpha.family.as_deref(), Some("core"));
    assert_eq!(alpha.status.as_deref(), Some("stable"));
    assert_eq!(alpha.dir, "crates/core/atlas-alpha");
    assert_eq!(alpha.module.as_deref(), Some("modules/atlas-alpha.md"));
    assert_eq!(list[2].module, None);
}

#[test]
fn examples_and_packages_are_included() {
    let t = sample_docs();
    t.file(
        "examples/demo/Cargo.toml",
        "[package]\nname = \"example-demo\"\n[package.metadata.atlas]\ntier = 9\nfamily = \"example\"\nstatus = \"experimental\"\n",
    )
    .file(
        "packages/pkg/Cargo.toml",
        "[package]\nname = \"atlas-pkg-x\"\n",
    );
    let docs = DocsRoot::open(&t.path().join("docs")).unwrap();
    let names: Vec<String> = crates(&docs).unwrap().into_iter().map(|c| c.name).collect();
    assert!(names.contains(&"example-demo".to_owned()));
    assert!(names.contains(&"atlas-pkg-x".to_owned()));
}

#[test]
fn a_folder_without_a_workspace_is_not_found() {
    let t = TempTree::new();
    t.file("docs/a.md", "# a\n");
    let docs = DocsRoot::open(&t.path().join("docs")).unwrap();
    let e = crates(&docs).unwrap_err().to_string();
    assert!(e.contains("ATL-MCP-0005"), "{e}");
}

#[test]
fn rows_split_on_unescaped_pipes() {
    assert_eq!(split_row("| a | b \\| c | |"), ["a", "b | c", ""]);
    assert_eq!(split_row("|x|"), ["x"]);
    assert_eq!(split_row("no bars"), ["no bars"]);
}

const TABLE: &str = concat!(
    "# S\n\n## boot\n\n| Key | Type | Default | Range or choices | Description |\n|---|---|---|---|---|\n",
    "| `boot.seed` | integer | `0` | 0 to 9 | Seed |\n",
    "| `boot.mode` | text | `a` | a, b | Mode: `a` \\| `b` |\n\n",
    "## empty\n\nno table\n\n## other\n\n| Key | Type |\n|---|---|\n| `other.k` | bool |\n",
);

#[test]
fn settings_are_read_per_group_with_normalised_columns() {
    let all = parse_settings(TABLE);
    assert_eq!(all.len(), 3);
    assert_eq!(all[0].group, "boot");
    assert_eq!(all[0].key, "boot.seed");
    assert_eq!(
        all[0].fields,
        [
            ("type".to_owned(), "integer".to_owned()),
            ("default".to_owned(), "0".to_owned()),
            ("range".to_owned(), "0 to 9".to_owned()),
            ("description".to_owned(), "Seed".to_owned()),
        ]
    );
    assert_eq!(all[1].fields[3].1, "Mode: `a` | `b`");
    assert_eq!(all[2].group, "other");
}

#[test]
fn settings_can_be_picked_by_key_or_group() {
    let all = parse_settings(TABLE);
    assert_eq!(settings_of(&all, Some("boot.mode"), None).unwrap().len(), 1);
    assert_eq!(settings_of(&all, None, Some("boot")).unwrap().len(), 2);
    assert_eq!(settings_of(&all, None, None).unwrap().len(), 3);
    let missing = settings_of(&all, Some("boot.none"), None).unwrap_err();
    assert!(missing.to_string().contains("ATL-MCP-0005"));
    assert!(settings_of(&all, None, Some("nope")).is_err());
}

#[test]
fn text_that_is_not_a_table_gives_no_settings() {
    assert!(parse_settings("").is_empty());
    assert!(parse_settings("## g\n\njust text | with a bar\n").is_empty());
}
