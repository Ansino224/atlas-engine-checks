//! The licence notices are current: regenerated from `cargo metadata` and the licence files of
//! each package, plus what cargo does not list (the Lua sources a build dependency compiles, the
//! embedded fonts, the Rust standard library), they equal `runner-notices.txt` (what the runner
//! links on Windows x64, for an export with `notices: true`) and `docs/THIRD-PARTY-LICENCES.md`
//! (every third-party package of the workspace, its
//! texts in `docs/reference/third-party-licence-texts.txt`). `ATLAS_UPDATE_NOTICES=1` writes both instead.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use atlas_mcp::{parse_with, Json, JsonLimits};

use crate::notices::RUNNER_NOTICES;

/// The document of every third-party licence, in the workspace.
const DOCUMENT: &str = "docs/THIRD-PARTY-LICENCES.md"; // fixed: the one project document (owner, 2026-12-02)
/// The licence texts of that document.
const TEXTS: &str = "docs/reference/third-party-licence-texts.txt"; // fixed: not a page, so licences stay verbatim
/// The engine's own licence, at the root of the workspace.
const ENGINE_LICENCE: &str = "LICENSE.md"; // fixed: the Atlas Engine Licence (owner, 2026-12-04)
/// The platform of the runner and the Studio.
const PLATFORM: &str = "x86_64-pc-windows-msvc"; // fixed: the tier 1 target

/// Where a package is used, in the words of the document.
const RUNNER: &str = "runner"; // fixed: the document's words
const STUDIO_AND_TOOLS: &str = "Studio and tools"; // fixed: the document's words
const BUILD_OR_TEST: &str = "build or test"; // fixed: the document's words
const OPTIONAL: &str = "optional feature"; // fixed: the document's words
const OTHER_PLATFORMS: &str = "other platforms"; // fixed: the document's words

/// The embedded fonts: name, version, licence file, where used, repository (docs/dependencies.md,
/// "Bundled data").
const FONTS: [[&str; 5]; 3] = [
    [
        "Noto Sans (font)",
        "2.015",
        "crates/framework/atlas-text/fonts/OFL.txt",
        RUNNER,
        "https://github.com/notofonts/latin-greek-cyrillic",
    ],
    [
        "Inter (font)",
        "4.1",
        "crates/tools/atlas-studio/fonts/inter/LICENSE.txt",
        STUDIO_AND_TOOLS,
        "https://github.com/rsms/inter",
    ],
    [
        "JetBrains Mono (font)",
        "2.304",
        "crates/tools/atlas-studio/fonts/jetbrains-mono/OFL.txt",
        STUDIO_AND_TOOLS,
        "https://github.com/JetBrains/JetBrainsMono",
    ],
]; // fixed: the fonts compiled into the runner and the Studio

/// The MIT licence without a copyright line, for packages that ship no licence file.
const MIT_TEXT: &str =
    "Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the \"Software\"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED \"AS IS\", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
"; // fixed: the standard text of the licence

/// One third-party package: a crate, a font or the sources another package compiles.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
struct Notice {
    /// The package name.
    name: String,
    /// Its version.
    version: String,
    /// The licence expression of its manifest (`MIT OR Apache-2.0`).
    licence: String,
    /// Where it is used.
    used: &'static str,
    /// Its repository, or empty.
    repository: String,
    /// The authors its manifest names.
    authors: Vec<String>,
    /// The licence texts found in the package.
    texts: Vec<String>,
}

impl Notice {
    fn label(&self) -> String {
        format!("{} {}", self.name, self.version)
    }
}

/// A licence text with its line ends as `\n`, no space at the end of a line and no blank line
/// at the end, so the same text read on any machine is the same bytes.
fn normalised(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.replace("\r\n", "\n").replace('\r', "\n").lines() {
        out.push_str(line.trim_end());
        out.push('\n');
    }
    while out.ends_with("\n\n") {
        out.pop();
    }
    out
}

/// Every distinct licence text once with the packages that carry it, in package order; then the
/// text of each licence that a package without a licence file needs.
fn texts_of(notices: &[Notice]) -> Vec<(String, String)> {
    let mut texts: BTreeMap<String, (usize, Vec<String>)> = BTreeMap::new();
    for (order, notice) in notices.iter().enumerate() {
        for text in &notice.texts {
            let entry = texts
                .entry(normalised(text))
                .or_insert_with(|| (order, Vec::new()));
            if !entry.1.contains(&notice.label()) {
                entry.1.push(notice.label());
            }
        }
    }
    let mut ordered: Vec<(usize, Vec<String>, String)> = texts
        .into_iter()
        .map(|(text, (order, users))| (order, users, text))
        .collect();
    ordered.sort();
    let mut out: Vec<(String, String)> = ordered
        .into_iter()
        .map(|(_, users, text)| (users.join(", "), text))
        .collect();
    let mut needed = BTreeSet::new();
    for notice in notices.iter().filter(|n| n.texts.is_empty()) {
        needed.insert(chosen_licence(notice));
    }
    for licence in needed {
        match licence {
            "MIT" => out.push(("the MIT licence".to_owned(), MIT_TEXT.to_owned())),
            // The text is there already, under the packages that ship it.
            other => {
                let words = match other {
                    "Apache-2.0" => ["Apache License", "Version 2.0, January 2004"],
                    _ => ["Boost Software License", "Version 1.0"],
                };
                let found = out
                    .iter()
                    .any(|(_, text)| words.iter().all(|w| text.contains(w)));
                assert!(found, "no package ships the text of {other}");
            }
        }
    }
    out
}

/// The licence a package without a licence file is used under: the first of the ones whose text
/// the document has that its expression offers.
fn chosen_licence(notice: &Notice) -> &'static str {
    ["MIT", "Apache-2.0", "BSL-1.0"]
        .into_iter()
        .find(|l| notice.licence.contains(l))
        .unwrap_or_else(|| panic!("{}: no text of {}", notice.label(), notice.licence))
}

/// The lines about the packages that ship no licence file.
fn without_a_file(notices: &[Notice]) -> Vec<String> {
    notices
        .iter()
        .filter(|n| n.texts.is_empty())
        .map(|n| {
            let by = if n.authors.is_empty() {
                format!("the authors of {}", n.repository)
            } else {
                n.authors.join(", ")
            };
            format!("{}: {}, by {by}", n.label(), chosen_licence(n))
        })
        .collect()
}

/// The notices text of an export: the engine's licence (named by the first line of its file, a
/// `# ` heading), the list of the software and every licence text once.
fn notices_text(engine_licence: &str, notices: &[Notice]) -> String {
    let mut notices = notices.to_vec();
    notices.sort();
    let mut out = String::from(
        "Third-party notices of the Atlas Engine runner\n\n\
         This program is the Atlas Engine runner with a game's content. It contains the software\n\
         listed below, each under its own licence. Generated from the runner's dependency list.\n\n",
    );
    let name = engine_licence.lines().next().unwrap_or_default();
    let _ = write!(
        out,
        "== Atlas Engine ({}) ==\n\n",
        name.trim_start_matches('#').trim()
    );
    out.push_str(&normalised(engine_licence));
    out.push_str("\n== Software ==\n\n");
    for n in &notices {
        let _ = write!(out, "{}: {}", n.label(), n.licence);
        if !n.repository.is_empty() {
            let _ = write!(out, " ({})", n.repository);
        }
        out.push('\n');
    }
    push_texts(&mut out, &notices);
    out
}

/// Adds the packages without a licence file and every licence text once.
fn push_texts(out: &mut String, notices: &[Notice]) {
    let without = without_a_file(notices);
    if !without.is_empty() {
        out.push_str("\n== Packages without a licence file, and the licence of each ==\n\n");
        for line in without {
            out.push_str(&line);
            out.push('\n');
        }
    }
    for (users, text) in texts_of(notices) {
        let _ = write!(out, "\n== Licence text of {users} ==\n\n{text}");
    }
}

/// The project document: a table of every third-party package.
fn document_text(notices: &[Notice]) -> String {
    let mut notices = notices.to_vec();
    notices.sort();
    let mut out = String::from(
        "# Third-party licences\n\n\
         Atlas itself is under the [Atlas Engine Licence](../LICENSE.md); these are its Third-Party \
         Parts, each under its own licence.\n\n\
         Every third-party package of the workspace, with its licence; every licence text once is in \
         [third-party-licence-texts.txt](reference/third-party-licence-texts.txt) (a text file, because the \
         language check reads the pages and a licence stays as its authors wrote it). \
         Generated; do not edit. Regenerate with `ATLAS_UPDATE_NOTICES=1 cargo test -p atlas-cli --lib notices` \
         (the test `the_third_party_document_is_current` fails when it is stale). \
         Why each direct dependency is used: [dependencies](dependencies.md). What an export writes: \
         [build system](design/distribution/build-system.md) section 6.1.\n\n\
         Where used: `runner` is linked by the runner on Windows x64, with the features the whole workspace \
         turns on (a runner built alone links fewer, for example no clipboard); `Studio and tools` is in an \
         engine program but never in a game; `build or test` runs while building or testing; `optional \
         feature` is behind a feature that is off; `other platforms` is not built on Windows x64.\n\n\
         ## Packages\n\n\
         | Name | Version | Licence | Where used | Repository |\n|---|---|---|---|---|\n",
    );
    for n in &notices {
        let _ = writeln!(
            out,
            "| {} | {} | {} | {} | {} |",
            n.name, n.version, n.licence, n.used, n.repository
        );
    }
    out
}

/// The texts beside the document: the packages without a licence file and every licence text once.
fn document_texts(notices: &[Notice]) -> String {
    let mut notices = notices.to_vec();
    notices.sort();
    let mut out = String::from(
        "Licence texts of the third-party packages of the workspace\n\n\
         The packages are listed in THIRD-PARTY-LICENCES.md. Generated; do not edit.\n",
    );
    push_texts(&mut out, &notices);
    out
}

/// The workspace this crate belongs to.
fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(3)
        .unwrap()
        .to_path_buf()
}

fn text_of<'a>(json: &'a Json, key: &str) -> &'a str {
    match json.get(key) {
        Some(Json::Str(text)) => text,
        _ => "",
    }
}

fn list_of<'a>(json: &'a Json, key: &str) -> &'a [Json] {
    match json.get(key) {
        Some(Json::Array(items)) => items,
        _ => &[],
    }
}

/// Whether a file of this name is a licence text.
fn is_licence_file(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    let source = Path::new(name).extension().is_some_and(|e| e == "rs");
    !source
        && ([
            "LICENSE",
            "LICENCE",
            "COPYING",
            "NOTICE",
            "COPYRIGHT",
            "UNLICENSE",
        ]
        .iter()
        .any(|p| upper.starts_with(p))
            || upper.ends_with("-LICENSE.TXT"))
}

/// The licence files of the package in `dir` and of the third-party code in its folders, sorted
/// by path. Its tests, benches, examples and tools are in no product.
fn licence_texts(dir: &Path) -> Vec<String> {
    fn walk(dir: &Path, found: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let name = entry.file_name().to_string_lossy().into_owned();
            if entry.file_type().unwrap().is_dir() {
                let unshipped = ["tests", "benches", "examples", "testing-tools", "testdata"];
                if !unshipped.contains(&name.as_str()) {
                    walk(&entry.path(), found);
                }
            } else if is_licence_file(&name) {
                found.push(entry.path());
            }
        }
    }
    let mut found = Vec::new();
    walk(dir, &mut found);
    found.sort_by_key(|p| p.to_string_lossy().replace('\\', "/"));
    found
        .iter()
        .map(|p| String::from_utf8_lossy(&std::fs::read(p).unwrap()).into_owned())
        .collect()
}

/// The packages and the resolved dependency graph of the workspace.
struct Graph {
    packages: BTreeMap<String, Json>,
    nodes: BTreeMap<String, Json>,
}

impl Graph {
    /// `cargo metadata` of the workspace with `extra` arguments.
    fn read(extra: &[&str]) -> Self {
        let output = std::process::Command::new(env!("CARGO"))
            .args(["metadata", "--format-version", "1", "--locked"])
            .args(extra)
            .arg("--manifest-path")
            .arg(workspace().join("Cargo.toml"))
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let limits = JsonLimits {
            max_bytes: 1 << 28,
            max_string: 1 << 24,
            ..JsonLimits::default()
        };
        let meta = parse_with(&String::from_utf8_lossy(&output.stdout), &limits).unwrap();
        let by_id = |items: &[Json]| -> BTreeMap<String, Json> {
            items
                .iter()
                .map(|item| (text_of(item, "id").to_owned(), item.clone()))
                .collect()
        };
        Self {
            packages: by_id(list_of(&meta, "packages")),
            nodes: by_id(list_of(meta.get("resolve").unwrap(), "nodes")),
        }
    }

    /// What the engine builds on Windows x64 with the default features.
    fn windows() -> Self {
        Self::read(&["--filter-platform", PLATFORM])
    }

    fn name(&self, id: &str) -> &str {
        text_of(&self.packages[id], "name")
    }

    /// `lua-src` is the work of others too: our tree holds a patched copy of it.
    fn is_external(&self, id: &str) -> bool {
        self.name(id) == "lua-src"
            || !matches!(self.packages[id].get("source"), Some(Json::Null) | None)
    }

    /// A procedural macro runs in the compiler: neither it nor what it uses is linked (its other
    /// targets are its tests).
    fn is_macro(&self, id: &str) -> bool {
        list_of(&self.packages[id], "targets").iter().any(|t| {
            list_of(t, "kind")
                .iter()
                .any(|k| matches!(k, Json::Str(k) if k == "proc-macro"))
        })
    }

    /// The dependencies of `id` of `kind` (`None`: normal ones).
    fn deps(&self, id: &str, kind: Option<&str>) -> Vec<&str> {
        list_of(&self.nodes[id], "deps")
            .iter()
            .filter(|dep| {
                list_of(dep, "dep_kinds")
                    .iter()
                    .any(|k| match k.get("kind") {
                        Some(Json::Str(found)) => kind == Some(found.as_str()),
                        _ => kind.is_none(),
                    })
            })
            .map(|dep| text_of(dep, "pkg"))
            .collect()
    }

    /// Everything the packages `roots` link: their normal dependencies, transitively.
    fn linked<'a>(&'a self, roots: impl IntoIterator<Item = &'a str>) -> BTreeSet<&'a str> {
        let mut seen = BTreeSet::new();
        let mut pending: Vec<&str> = roots.into_iter().collect();
        while let Some(id) = pending.pop() {
            if !self.is_macro(id) && seen.insert(id) {
                pending.extend(self.deps(id, None));
            }
        }
        seen
    }

    fn runner(&self) -> BTreeSet<&str> {
        let root = self
            .packages
            .keys()
            .find(|id| self.name(id) == "atlas-runner");
        self.linked(root.map(String::as_str))
    }

    fn workspace_members(&self) -> impl Iterator<Item = &str> {
        self.packages
            .keys()
            .map(String::as_str)
            .filter(|id| !self.is_external(id))
    }

    fn folder(&self, id: &str) -> PathBuf {
        Path::new(text_of(&self.packages[id], "manifest_path"))
            .parent()
            .unwrap()
            .to_path_buf()
    }

    fn notice(&self, id: &str, used: &'static str) -> Notice {
        let package = &self.packages[id];
        Notice {
            name: text_of(package, "name").to_owned(),
            version: text_of(package, "version").to_owned(),
            licence: text_of(package, "license").to_owned(),
            used,
            repository: text_of(package, "repository").to_owned(),
            authors: list_of(package, "authors")
                .iter()
                .filter_map(|a| match a {
                    Json::Str(name) => Some(name.clone()),
                    _ => None,
                })
                .collect(),
            texts: licence_texts(&self.folder(id)),
        }
    }

    /// Lua: `lua-src`, a build dependency of a linked package, compiles its C sources into the
    /// program. The notice is the one of those sources (`lua.h`).
    fn lua(&self) -> Option<Notice> {
        let id = self.packages.keys().find(|id| self.name(id) == "lua-src")?;
        let features = self
            .nodes
            .iter()
            .filter(|(id, _)| self.name(id) == "mlua-sys")
            .flat_map(|(_, node)| list_of(node, "features"));
        let lua54 = features
            .filter(|f| matches!(f, Json::Str(f) if f.starts_with("lua5")))
            .eq([&Json::Str("lua54".to_owned())]);
        assert!(lua54, "the notice is read from the Lua 5.4 sources");
        let folder = std::fs::read_dir(self.folder(id))
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .find(|n| n.starts_with("lua-5.4."))
            .unwrap();
        let header = self.folder(id).join(&folder).join("lua.h");
        let header = String::from_utf8_lossy(&std::fs::read(header).unwrap()).into_owned();
        Some(Notice {
            name: "Lua".to_owned(),
            version: folder.trim_start_matches("lua-").to_owned(),
            licence: "MIT".to_owned(),
            used: RUNNER,
            repository: "https://www.lua.org/".to_owned(),
            authors: Vec::new(),
            texts: vec![lua_notice(&header)],
        })
    }
}

/// The licence comment of `lua.h`, without its stars.
fn lua_notice(header: &str) -> String {
    header
        .lines()
        .skip_while(|l| !l.starts_with("* Copyright (C) 1994-"))
        .take_while(|l| !l.starts_with("***"))
        .fold(String::new(), |mut out, line| {
            out.push_str(line.trim_start_matches('*').trim());
            out.push('\n');
            out
        })
}

/// The embedded fonts, the Rust standard library and Lua: what `cargo metadata` does not list.
fn beyond_cargo(graph: &Graph) -> Vec<Notice> {
    let root = workspace();
    let mut out: Vec<Notice> = FONTS
        .iter()
        .map(|[name, version, file, used, repository]| Notice {
            name: (*name).to_owned(),
            version: (*version).to_owned(),
            licence: "OFL-1.1".to_owned(),
            used,
            repository: (*repository).to_owned(),
            authors: Vec::new(),
            texts: vec![std::fs::read_to_string(root.join(file)).unwrap()],
        })
        .collect();
    let manifest = std::fs::read_to_string(root.join("Cargo.toml")).unwrap();
    let rust = manifest
        .lines()
        .find_map(|l| l.strip_prefix("rust-version = "))
        .unwrap();
    out.push(Notice {
        name: "Rust standard library".to_owned(),
        version: rust.trim_matches('"').to_owned(),
        licence: "MIT OR Apache-2.0".to_owned(),
        used: RUNNER,
        repository: "https://github.com/rust-lang/rust".to_owned(),
        authors: vec!["The Rust Project Contributors".to_owned()],
        texts: Vec::new(),
    });
    out.extend(graph.lua());
    out
}

/// What the runner links.
fn runner_notices() -> Vec<Notice> {
    let graph = Graph::windows();
    let mut out: Vec<Notice> = graph
        .runner()
        .into_iter()
        .filter(|id| graph.is_external(id))
        .map(|id| graph.notice(id, RUNNER))
        .collect();
    out.extend(
        beyond_cargo(&graph)
            .into_iter()
            .filter(|n| n.used == RUNNER),
    );
    out
}

/// Every third-party package of the workspace, with every feature and for every platform.
fn all_notices() -> Vec<Notice> {
    let default = Graph::windows();
    let optional = Graph::read(&["--all-features", "--filter-platform", PLATFORM]);
    let all = Graph::read(&["--all-features"]);
    let runner = default.runner();
    let linked = default.linked(default.workspace_members());
    let mut out: Vec<Notice> = all
        .packages
        .keys()
        .map(String::as_str)
        .filter(|id| all.is_external(id))
        .map(|id| {
            let used = if runner.contains(id) {
                RUNNER
            } else if linked.contains(id) {
                STUDIO_AND_TOOLS
            } else if default.nodes.contains_key(id) {
                BUILD_OR_TEST
            } else if optional.nodes.contains_key(id) {
                OPTIONAL
            } else {
                OTHER_PLATFORMS
            };
            all.notice(id, used)
        })
        .collect();
    out.extend(beyond_cargo(&default));
    out
}

/// Compares `path` (in the workspace) with `text`, or writes it with `ATLAS_UPDATE_NOTICES=1`.
fn check_or_write(path: &str, text: &str) {
    let file = workspace().join(path);
    if std::env::var_os("ATLAS_UPDATE_NOTICES").is_some_and(|v| v == "1") {
        std::fs::write(file, text).unwrap();
        return;
    }
    assert!(
        std::fs::read_to_string(file).is_ok_and(|found| found == text),
        "{path} is stale: run `cargo test -p atlas-cli --lib notices` with ATLAS_UPDATE_NOTICES=1"
    );
}

#[test]
fn runner_notices_are_current() {
    let engine = std::fs::read_to_string(workspace().join(ENGINE_LICENCE)).unwrap();
    let text = notices_text(&engine, &runner_notices());
    check_or_write("crates/tools/atlas-cli/src/runner-notices.txt", &text);
}

/// The engine's own line of the notices names the Atlas licence and carries its text; the
/// third-party lines keep their own licences.
#[test]
fn the_engine_licence_is_the_atlas_licence() {
    let licence = std::fs::read_to_string(workspace().join(ENGINE_LICENCE)).unwrap();
    assert!(licence.starts_with("# Atlas Engine Licence 1.0\n"));
    assert!(
        RUNNER_NOTICES.contains(
            "\n== Atlas Engine (Atlas Engine Licence 1.0) ==\n\n# Atlas Engine Licence 1.0\n"
        ),
        "the engine's line names its licence"
    );
    assert!(RUNNER_NOTICES.contains(&normalised(&licence)));
    assert!(!RUNNER_NOTICES.contains("== Atlas Engine (MIT"));
    assert!(RUNNER_NOTICES.contains("\nwgpu 30.0.2: MIT OR Apache-2.0 ("));
    let text = notices_text("# Own Terms 2\n\nbody\n", &[]);
    assert!(text.contains("== Atlas Engine (Own Terms 2) ==\n\n# Own Terms 2\n\nbody\n"));
}

/// Every member of the workspace takes the licence file of the workspace, and no SPDX
/// expression: the Atlas licence has none.
#[test]
fn every_member_inherits_the_licence_file() {
    let graph = Graph::windows();
    let expected = std::fs::canonicalize(workspace().join(ENGINE_LICENCE)).unwrap();
    let mut members = 0;
    for id in graph.workspace_members() {
        let package = &graph.packages[id];
        let name = graph.name(id);
        assert_eq!(
            text_of(package, "license"),
            "",
            "{name} declares a licence expression"
        );
        let file = text_of(package, "license_file");
        assert!(
            !file.is_empty()
                && std::fs::canonicalize(graph.folder(id).join(file)).ok()
                    == Some(expected.clone()),
            "{name}: license_file is {file:?}, not the workspace's {ENGINE_LICENCE}"
        );
        members += 1;
    }
    assert!(members > 50, "{members} members");
}

#[test]
fn the_third_party_document_is_current() {
    let notices = all_notices();
    for used in [
        RUNNER,
        STUDIO_AND_TOOLS,
        BUILD_OR_TEST,
        OPTIONAL,
        OTHER_PLATFORMS,
    ] {
        assert!(notices.iter().any(|n| n.used == used), "{used}");
    }
    let of = |name: &str| notices.iter().find(|n| n.name == name).map(|n| n.used);
    assert_eq!(of("mlua"), Some(RUNNER));
    assert_eq!(of("lua-src"), Some(BUILD_OR_TEST));
    assert_eq!(of("proptest"), Some(BUILD_OR_TEST));
    assert_eq!(of("Inter (font)"), Some(STUDIO_AND_TOOLS));
    assert_eq!(of("alsa"), Some(OTHER_PLATFORMS));
    check_or_write(DOCUMENT, &document_text(&notices));
    check_or_write(TEXTS, &document_texts(&notices));
}

/// `lua-src` compiles the Lua interpreter into the runner, so `notices: true` carries the notice
/// of those C sources, and no other linked package compiles C on Windows x64.
#[test]
fn the_lua_c_sources_have_their_notice() {
    assert!(
        RUNNER_NOTICES.contains("\nLua 5.4."),
        "the list names Lua and its version"
    );
    assert!(
        RUNNER_NOTICES.contains("Lua.org, PUC-Rio."),
        "the copyright of the Lua sources"
    );
    let graph = Graph::windows();
    let compiles_c: Vec<&str> = graph
        .linked(graph.workspace_members())
        .into_iter()
        .filter(|id| graph.is_external(id))
        .filter(|id| {
            let build = graph.deps(id, Some("build"));
            let tools = graph.linked(build);
            tools.iter().any(|tool| graph.name(tool) == "cc")
        })
        .map(|id| graph.name(id))
        .collect();
    assert_eq!(
        compiles_c,
        ["mlua-sys"],
        "a new package compiles C into a program: give those sources their notice in beyond_cargo"
    );
}

fn krate(name: &str, texts: &[&str]) -> Notice {
    Notice {
        name: name.to_owned(),
        version: "1.0.0".to_owned(),
        licence: "MIT".to_owned(),
        used: RUNNER,
        repository: "https://example.com".to_owned(),
        authors: vec!["Ana".to_owned()],
        texts: texts.iter().map(|t| (*t).to_owned()).collect(),
    }
}

#[test]
fn notices_list_each_text_once_with_its_packages() {
    let notices = [
        krate("b", &["same  \r\n\r\n"]),
        krate("a", &["same\n", "own"]),
    ];
    let text = notices_text("engine\r\n", &notices);
    assert_eq!(text.matches("same").count(), 1, "{text}");
    assert!(
        text.contains("== Licence text of a 1.0.0, b 1.0.0 ==\n\nsame\n"),
        "{text}"
    );
    assert!(text.contains("a 1.0.0: MIT (https://example.com)\nb 1.0.0: MIT"));
    assert!(!text.contains('\r'));
    assert!(!text.contains("without a licence file"));
    let page = document_text(&notices);
    assert!(
        page.contains("| a | 1.0.0 | MIT | runner | https://example.com |\n"),
        "{page}"
    );
    assert_eq!(document_texts(&notices).matches("same").count(), 1);
}

#[test]
fn a_package_without_a_licence_file_gets_its_authors_and_the_standard_text() {
    let text = notices_text("engine", &[krate("bare", &[]), krate("full", &["own"])]);
    assert!(text.contains("bare 1.0.0: MIT, by Ana\n"), "{text}");
    assert!(
        text.contains("== Licence text of the MIT licence ==\n\nPermission is hereby granted"),
        "{text}"
    );
    assert!(!text.contains("full 1.0.0: MIT, by"), "{text}");
}

#[test]
fn the_lua_notice_is_the_comment_of_its_header() {
    let header =
        "code;\n/***\n* Copyright (C) 1994-2026 Lua.org, PUC-Rio.\n*\n* Permission\n***/\n#endif\n";
    assert_eq!(
        lua_notice(header),
        "Copyright (C) 1994-2026 Lua.org, PUC-Rio.\n\nPermission\n"
    );
}
