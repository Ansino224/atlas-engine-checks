//! Tests for the documentation folder: listing, confinement and reading.

use crate::docs_fs::{kind_of, title_of, DocKind, DocsRoot, MAX_DOC_BYTES};
use crate::test_support::{sample_docs, TempTree};

fn open(t: &TempTree) -> DocsRoot {
    DocsRoot::open(&t.path().join("docs")).unwrap()
}

fn code<T: std::fmt::Debug>(r: atlas_core::Result<T>) -> String {
    r.unwrap_err().to_string()
}

#[test]
fn kinds_follow_the_first_folder() {
    let cases = [
        ("design/studio/x.md", DocKind::Design, "design"),
        ("modules/atlas-core.md", DocKind::Module, "module"),
        ("adr/0001-x.md", DocKind::Adr, "adr"),
        ("errors/codes/ATL-CORE-0001.md", DocKind::Errors, "errors"),
        ("reference/settings.md", DocKind::Reference, "reference"),
        ("plans/p.md", DocKind::Plan, "plan"),
        ("specs/s.md", DocKind::Spec, "spec"),
        ("migration/m.md", DocKind::Migration, "migration"),
        ("ROADMAP.md", DocKind::Other, "other"),
        ("misc/x.md", DocKind::Other, "other"),
    ];
    for (path, kind, name) in cases {
        assert_eq!(kind_of(path), kind, "{path}");
        assert_eq!(kind.as_str(), name);
        assert_eq!(DocKind::parse(name), Some(kind));
    }
    assert_eq!(DocKind::parse("nonsense"), None);
}

#[test]
fn titles_come_from_the_first_heading_or_the_file_name() {
    assert_eq!(title_of("intro\n# Real title \nmore", "x"), "Real title");
    assert_eq!(title_of("## Not top\ntext", "fallback"), "fallback");
    assert_eq!(title_of("", "fallback"), "fallback");
    assert_eq!(title_of("#nospace\n", "fallback"), "fallback");
    assert_eq!(title_of("#  \n# Second\n", "fallback"), "Second");
}

#[test]
fn listing_is_sorted_and_only_has_markdown() {
    let t = sample_docs();
    let docs = open(&t).list().unwrap();
    let paths: Vec<&str> = docs.iter().map(|d| d.path.as_str()).collect();
    assert_eq!(
        paths,
        [
            "adr/0001-first.md",
            "design/studio/studio-mcp.md",
            "errors/codes/ATL-SIM-0008.md",
            "modules/atlas-alpha.md",
            "modules/atlas-beta.md",
            "plans/2026-plan.md",
            "reference/settings.md",
        ]
    );
    let first = &docs[0];
    assert_eq!(first.id, "adr/0001-first");
    assert_eq!(first.title, "ADR 0001: first decision");
    assert_eq!(first.kind, DocKind::Adr);
    assert_eq!(first.bytes, 40);
    assert_eq!(docs[5].title, "2026-plan");
}

#[test]
fn hidden_folders_are_not_listed() {
    let t = sample_docs();
    t.file("docs/.git/x.md", "# hidden\n")
        .file("docs/.secret.md", "# hidden\n");
    let docs = open(&t).list().unwrap();
    assert!(docs.iter().all(|d| !d.path.contains(".git")));
    assert!(docs.iter().all(|d| !d.path.contains(".secret")));
}

#[test]
fn a_missing_folder_is_an_io_error() {
    let t = TempTree::new();
    assert!(code(DocsRoot::open(&t.path().join("nope"))).contains("ATL-MCP-0006"));
}

fn rejected(root: &DocsRoot, name: &str) {
    let message = code(root.resolve(name));
    assert!(
        message.contains("ATL-MCP-0004"),
        "{name:?} should be refused, got {message}"
    );
}

#[test]
fn paths_that_could_escape_are_refused() {
    let t = sample_docs();
    let root = open(&t);
    for name in [
        "",
        "/etc/passwd",
        "\\windows\\system.ini",
        "C:/Windows/win.ini",
        "C:\\Windows\\win.ini",
        "c:x.md",
        "..",
        "../Cargo.toml",
        "../docs/notes.md",
        "modules/../../Cargo.toml",
        "modules/..",
        "./modules/atlas-alpha.md",
        "modules/./atlas-alpha.md",
        "modules\\atlas-alpha.md",
        "modules//atlas-alpha.md",
        "modules/",
        "modules/atlas-alpha.md/",
        "notes.txt",
        "modules/atlas-alpha.md\0",
        "modules/atlas-alpha.md.",
        "modules/atlas-alpha.md ",
        "modules/atlas-alpha.md::$DATA",
        "file:///etc/passwd",
        "%2e%2e/Cargo.toml",
    ] {
        rejected(&root, name);
    }
    rejected(&root, &"a/".repeat(200));
}

#[test]
fn a_path_and_its_id_name_the_same_document() {
    let t = sample_docs();
    let root = open(&t);
    let by_path = root.resolve("modules/atlas-alpha.md").unwrap();
    let by_id = root.resolve("modules/atlas-alpha").unwrap();
    assert_eq!(by_path, by_id);
    assert!(by_path.ends_with("atlas-alpha.md"));
}

#[test]
fn missing_documents_and_folders_are_not_found() {
    let t = sample_docs();
    let root = open(&t);
    assert!(code(root.resolve("modules/atlas-zeta.md")).contains("ATL-MCP-0005"));
    assert!(code(root.resolve("modules/nothing/x.md")).contains("ATL-MCP-0005"));
    assert!(code(root.resolve("modules.md")).contains("ATL-MCP-0005"));
    t.file("docs/dir.md/inner.md", "# x\n");
    assert!(code(root.resolve("dir.md")).contains("ATL-MCP-0004"));
}

#[test]
fn reading_returns_the_body_and_the_path() {
    let t = sample_docs();
    let (path, body) = open(&t).read("modules/atlas-beta").unwrap();
    assert_eq!(path, "modules/atlas-beta.md");
    assert_eq!(body, "# `atlas-beta`\n\nBeta crate.\n");
}

#[test]
fn a_huge_document_is_cut_at_the_cap() {
    let t = sample_docs();
    t.file("docs/plans/huge.md", &"x".repeat(MAX_DOC_BYTES + 100));
    let (_, body) = open(&t).read("plans/huge").unwrap();
    assert_eq!(body.len(), MAX_DOC_BYTES);
}

#[test]
fn invalid_utf8_is_replaced_not_fatal() {
    let t = sample_docs();
    let full = t.path().join("docs/plans/bin.md");
    std::fs::write(full, [b'#', b' ', b'a', 0xff, b'\n']).unwrap();
    let (_, body) = open(&t).read("plans/bin").unwrap();
    assert!(body.starts_with("# a"));
}

#[cfg(unix)]
fn link(target: &std::path::Path, at: &std::path::Path) -> bool {
    std::os::unix::fs::symlink(target, at).is_ok()
}

#[cfg(windows)]
fn link(target: &std::path::Path, at: &std::path::Path) -> bool {
    if target.is_dir() {
        std::os::windows::fs::symlink_dir(target, at).is_ok()
    } else {
        std::os::windows::fs::symlink_file(target, at).is_ok()
    }
}

#[test]
fn links_are_never_followed() {
    let t = sample_docs();
    let outside = TempTree::new();
    outside
        .file("secret.md", "# secret\n")
        .file("d/inner.md", "# inner\n");
    let docs = t.path().join("docs");
    let made_file = link(&outside.path().join("secret.md"), &docs.join("leak.md"));
    let made_dir = link(&outside.path().join("d"), &docs.join("leakdir"));
    if !made_file && !made_dir {
        eprintln!("symbolic links cannot be created here; the link test is skipped");
        return;
    }
    let root = open(&t);
    if made_file {
        assert!(code(root.resolve("leak.md")).contains("ATL-MCP-0004"));
    }
    if made_dir {
        assert!(code(root.resolve("leakdir/inner.md")).contains("ATL-MCP-0004"));
    }
    let listed = root.list().unwrap();
    assert!(listed.iter().all(|d| !d.path.contains("leak")));
    assert!(listed.iter().all(|d| !d.path.contains("inner")));
}

#[test]
fn the_root_itself_may_be_reached_through_a_link() {
    let t = sample_docs();
    let alias = TempTree::new();
    let at = alias.path().join("docs-alias");
    if !link(&t.path().join("docs"), &at) {
        return;
    }
    let root = DocsRoot::open(&at).unwrap();
    assert!(root.read("modules/atlas-alpha").is_ok());
}
