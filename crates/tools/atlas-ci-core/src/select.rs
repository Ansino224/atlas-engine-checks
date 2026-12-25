//! Affected-crate selection ([ci-pipeline](../../../../docs/design/foundations/ci-pipeline.md)
//! section 5). From the changed paths and the package graph it decides which packages T1 must
//! check: the changed packages plus every package that depends on one of them through a normal,
//! build or dev edge.
//!
//! The selection **fails closed**: any path it cannot place, any change that can alter every
//! build (root manifest, lock file, toolchain, `.cargo`, the CI scripts, the CI code itself), or
//! any failure to compute the changes gives [`Selection::Full`], never a smaller set. Three kinds
//! of path are placed without one (WF-1, 2026-12-18): the T0 data of `scripts/` (allowed content
//! losses, extra inputs, `scripts/*.md`), the Python scripts (their own tests in the `script
//! tests` step), and a sample file that a package declares as an extra input.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crate::glob;
use crate::layers::Package;

/// Root files that can change the result of every build, lint or format check.
const FULL_FILES: [&str; 6] = [
    "Cargo.toml",
    "Cargo.lock",
    "rust-toolchain.toml",
    "clippy.toml",
    "rustfmt.toml",
    "deny.toml",
]; // fixed: the files the whole workspace is compiled, linted and formatted with
/// The root files a [`RootNarrow`] result can place instead of forcing a full run.
const ROOT_CARGO_FILES: [&str; 2] = ["Cargo.toml", "Cargo.lock"]; // fixed: the files `narrow` compares
/// The start of the reason of a package that a root manifest or lock change placed.
const ROOT_REASON: &str = "Cargo.toml and Cargo.lock: "; // fixed: written and read only here
/// The start of the reason of a package that only depends on a changed one.
const DEPENDS_REASON: &str = "depends on "; // fixed: written and read only here
/// What [`Selection::explain`] adds to a package that T1 lints and does not test.
const LEFT_TO_T2: &str = " (its tests are left to T2)"; // fixed: words for the person who reads the selection
/// The reason of a package that the previous run selected when it failed.
const DRAFTED_REASON: &str = "failed in the previous run"; // fixed: written and read only here
/// Folders whose change can alter the CI itself or every build.
const FULL_PREFIXES: [&str; 3] = [".cargo/", ".github/", "scripts/"]; // fixed: build configuration and the CI scripts
/// Files under `scripts/` that only T0 checks read: the allowed content losses (the content-loss
/// step), the extra-input table (the `inputs` step checks it against the code) and the script
/// documents. A `scripts/*.py` change is placed by the T1 step `script tests`, which runs the
/// tests of the changed scripts only ([`is_python_script`]).
const T0_SCRIPT_FILES: [&str; 2] = [
    "scripts/content-loss-allowed.txt",
    "scripts/ci-extra-inputs.txt",
]; // fixed: read only by the T0 steps content loss and extra inputs
/// The folder of the samples: a file there is placed by the packages that declare it as an
/// extra input; an undeclared one keeps the full run.
const SAMPLES_PREFIX: &str = "samples/"; // fixed: the samples folder of the repository layout
/// Folders that hold documents only (a test that reads them declares them as extra inputs).
const DOC_PREFIXES: [&str; 2] = ["docs/", "reference/"]; // fixed: documents the build never reads
/// Root files that are documents or repository bookkeeping.
const DOC_FILES: [&str; 3] = [".gitignore", "CLAUDE.md", "CONTRIBUTING.md"]; // fixed: no build reads them (a root `.md`, LICENSE.md included, is a document by its extension)
/// The CI tool's main package; its library crates are named `atlas-ci-<part>`.
pub const CI_PACKAGE: &str = "atlas-ci"; // fixed: the CI tool's own package
/// The crates most of the workspace is built on: a change to one tests the CI tool at T1 too.
pub const BASE_CRATES: [&str; 4] = ["atlas-core", "atlas-ecs", "atlas-format", "atlas-scene"]; // fixed: the base crates of the merge rule (`atlas_ci::train::BASE_CRATES`, compared by a test)

/// True for a package of the CI tool itself (`atlas-ci` or an `atlas-ci-<part>` crate): its
/// change voids the selection argument, and it may read any file of the repository.
pub fn is_ci_package(name: &str) -> bool {
    name.strip_prefix(CI_PACKAGE)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('-'))
}

/// One workspace package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pkg {
    /// Crate name.
    pub name: String,
    /// Folder relative to the repository, `/` separated, no trailing slash.
    pub dir: String,
    /// Workspace packages it depends on, through any kind of edge.
    pub deps: BTreeSet<String>,
}

/// The package graph.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Workspace {
    /// Packages sorted by name.
    pub pkgs: Vec<Pkg>,
}

impl Workspace {
    /// Builds the graph from the packages `cargo metadata` listed.
    pub fn from_packages(packages: &[Package]) -> Self {
        let names: BTreeSet<&str> = packages.iter().map(|p| p.name.as_str()).collect();
        let mut pkgs: Vec<Pkg> = packages
            .iter()
            .map(|p| Pkg {
                name: p.name.clone(),
                dir: p
                    .manifest
                    .rsplit_once('/')
                    .map_or(String::new(), |(dir, _)| dir.to_string()),
                deps: p
                    .deps
                    .iter()
                    .filter(|d| names.contains(d.name.as_str()) && d.name != p.name)
                    .map(|d| d.name.clone())
                    .collect(),
            })
            .collect();
        pkgs.sort_by(|a, b| a.name.cmp(&b.name));
        Self { pkgs }
    }

    /// Every package name, sorted.
    pub fn names(&self) -> Vec<String> {
        self.pkgs.iter().map(|p| p.name.clone()).collect()
    }

    /// The package whose folder is the longest prefix of `path`.
    pub fn package_of(&self, path: &str) -> Option<&Pkg> {
        self.pkgs
            .iter()
            .filter(|p| !p.dir.is_empty() && path.starts_with(&format!("{}/", p.dir)))
            .max_by_key(|p| p.dir.len())
    }

    /// The packages that depend on `name` directly.
    fn dependents_of(&self, name: &str) -> impl Iterator<Item = &Pkg> {
        let name = name.to_string();
        self.pkgs.iter().filter(move |p| p.deps.contains(&name))
    }
}

/// A file outside its package that a package's build or tests read: `glob` is a repository path
/// pattern, `package` the package that must be selected when a matching file changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtraInput {
    /// The package that reads the files.
    pub package: String,
    /// The pattern of the files.
    pub glob: String,
    /// Only the package's own tests read the files (the `tests` word of the table, checked by
    /// `atlas-ci inputs`): nothing compiled into the package changes, so its dependents are not
    /// selected for them.
    pub tests_only: bool,
}

/// Where one changed path belongs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Touch {
    /// Inside this package.
    Package(String),
    /// A document: only T0 checks read it (unless an extra input says otherwise).
    Document,
    /// Forces a full run, with the reason.
    Full(String),
}

/// True when `name` is a file directly in its folder with the extension `ext`.
fn plain_file_with(name: &str, ext: &str) -> bool {
    !name.contains('/')
        && std::path::Path::new(name)
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case(ext))
}

/// True for a Python script directly under `scripts/` (its tests run in the `script tests` step).
pub fn is_python_script(path: &str) -> bool {
    path.strip_prefix("scripts/")
        .is_some_and(|name| plain_file_with(name, "py"))
}

/// True for a file under `scripts/` that only the T0 checks read.
fn is_t0_script_file(path: &str) -> bool {
    T0_SCRIPT_FILES.contains(&path)
        || path
            .strip_prefix("scripts/")
            .is_some_and(|name| plain_file_with(name, "md"))
}

/// Places one changed path (relative, `/` separated).
pub fn classify(path: &str, ws: &Workspace) -> Touch {
    if FULL_FILES.contains(&path) {
        return Touch::Full(format!("{path} changed (it affects every build)"));
    }
    if is_t0_script_file(path) || is_python_script(path) {
        return Touch::Document;
    }
    if let Some(prefix) = FULL_PREFIXES.iter().find(|p| path.starts_with(**p)) {
        return Touch::Full(format!("{path} changed ({prefix} affects the whole CI)"));
    }
    if let Some(pkg) = ws.package_of(path) {
        if is_ci_package(&pkg.name) {
            return Touch::Full(format!("{path} changed (the CI code itself)"));
        }
        return Touch::Package(pkg.name.clone());
    }
    let root_document = !path.contains('/')
        && (DOC_FILES.contains(&path)
            || std::path::Path::new(path)
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("md")));
    if root_document || DOC_PREFIXES.iter().any(|p| path.starts_with(p)) {
        return Touch::Document;
    }
    Touch::Full(format!("{path} belongs to no package and no known folder"))
}

/// The outcome of the selection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Selection {
    /// Run everything, for these reasons.
    Full(Vec<String>),
    /// Run these packages; each has a line saying why.
    Packages(BTreeMap<String, String>),
}

impl Selection {
    /// True when the package is in the set (a full run contains every package).
    pub fn contains(&self, name: &str) -> bool {
        match self {
            Selection::Full(_) => true,
            Selection::Packages(set) => set.contains_key(name),
        }
    }

    /// True when any of the packages is in the set.
    pub fn contains_any(&self, names: &[&str]) -> bool {
        names.iter().any(|n| self.contains(n))
    }

    /// True for a full run.
    pub fn is_full(&self) -> bool {
        matches!(self, Selection::Full(_))
    }

    /// True when the change can alter how every package builds: a full run, or a root manifest
    /// or lock change that `narrow` placed on some packages.
    pub fn build_config_changed(&self) -> bool {
        match self {
            Selection::Full(_) => true,
            Selection::Packages(set) => set.values().any(|why| why.starts_with(ROOT_REASON)),
        }
    }

    /// The packages the change itself touches (their files, an input they read, their resolved
    /// dependencies), without those selected only because they depend on one; `None` for a full
    /// run.
    pub fn changed(&self) -> Option<Vec<String>> {
        self.only_changed().names()
    }

    /// This selection with only the packages of [`Selection::changed`].
    #[must_use]
    pub fn only_changed(&self) -> Self {
        let mut own = self.clone();
        if let Selection::Packages(set) = &mut own {
            set.retain(|_, why| !why.starts_with(DEPENDS_REASON));
        }
        own
    }

    /// This selection without the packages of the CI tool that are in it only because they depend
    /// on a changed one: T1 lints those and leaves their tests to T2 (WF-24). A change to a base
    /// crate or to how packages build keeps them.
    #[must_use]
    pub fn tested(&self) -> Self {
        let mut tested = self.clone();
        if let Selection::Packages(set) = &mut tested {
            let base = |name: &String, why: &String| {
                BASE_CRATES.contains(&name.as_str())
                    && !why.starts_with(DEPENDS_REASON)
                    && why != DRAFTED_REASON
            };
            if !self.build_config_changed() && !set.iter().any(|(n, why)| base(n, why)) {
                set.retain(|n, why| !(is_ci_package(n) && why.starts_with(DEPENDS_REASON)));
            }
        }
        tested
    }

    /// The selected package names, or `None` for a full run.
    pub fn names(&self) -> Option<Vec<String>> {
        match self {
            Selection::Full(_) => None,
            Selection::Packages(set) => Some(set.keys().cloned().collect()),
        }
    }

    /// One line per package (or per reason of a full run), sorted.
    pub fn explain(&self) -> Vec<String> {
        match self {
            Selection::Full(reasons) => {
                let mut lines: Vec<String> = reasons.iter().map(|r| format!("full: {r}")).collect();
                lines.sort();
                lines
            }
            Selection::Packages(set) => {
                let tested = self.tested();
                set.iter()
                    .map(|(n, why)| {
                        let left = if tested.contains(n) { "" } else { LEFT_TO_T2 };
                        format!("{n}: {why}{left}")
                    })
                    .collect()
            }
        }
    }
}

/// What the comparison of the root manifest and lock file found: the packages it touches (each
/// with a reason) or the reason a full run is needed.
pub type RootNarrow = Result<BTreeMap<String, String>, String>;

/// Like [`select`], but a change to the root `Cargo.toml` or `Cargo.lock` is placed by `narrow`
/// instead of forcing a full run; `None` keeps the full run.
pub fn select_with(
    changed: &[String],
    ws: &Workspace,
    extras: &[ExtraInput],
    drafted: &[String],
    narrow: Option<&RootNarrow>,
) -> Selection {
    select_inner(changed, ws, extras, drafted, narrow)
}

/// Chooses the packages for the changed paths. `drafted` are packages that must be included
/// because the previous run in this worktree failed; unknown names are ignored.
pub fn select(
    changed: &[String],
    ws: &Workspace,
    extras: &[ExtraInput],
    drafted: &[String],
) -> Selection {
    select_inner(changed, ws, extras, drafted, None)
}

fn select_inner(
    changed: &[String],
    ws: &Workspace,
    extras: &[ExtraInput],
    drafted: &[String],
    narrow: Option<&RootNarrow>,
) -> Selection {
    let mut full = Vec::new();
    let mut roots: BTreeMap<String, String> = BTreeMap::new();
    // Packages whose own tests read a changed file: selected, but their dependents are not.
    let mut leaves: BTreeMap<String, String> = BTreeMap::new();
    for path in changed {
        let touch = match (ROOT_CARGO_FILES.contains(&path.as_str()), narrow) {
            (true, Some(Ok(found))) => {
                for (name, why) in found {
                    if ws.pkgs.iter().any(|p| &p.name == name) {
                        // this reason wins over a package's own change, so the selection keeps
                        // saying the build configuration changed (`build_config_changed`)
                        let reason = roots.entry(name.clone()).or_default();
                        if !reason.starts_with(ROOT_REASON) {
                            *reason = format!("{ROOT_REASON}{why}");
                        }
                    } else {
                        full.push(format!("the root change names an unknown package '{name}'"));
                    }
                }
                Touch::Document
            }
            (true, Some(Err(reason))) => Touch::Full(format!("root manifest or lock: {reason}")),
            _ => match classify(path, ws) {
                // A sample file is placed by its declared readers; an undeclared one stays full.
                Touch::Full(_)
                    if path.starts_with(SAMPLES_PREFIX)
                        && extras.iter().any(|e| glob::matches(&e.glob, path)) =>
                {
                    Touch::Document
                }
                Touch::Full(_) if path.starts_with(SAMPLES_PREFIX) => Touch::Full(format!(
                    "{path} changed and no package declares it (add its readers to scripts/ci-extra-inputs.txt)"
                )),
                touch => touch,
            },
        };
        match touch {
            Touch::Package(name) => {
                roots
                    .entry(name)
                    .or_insert_with(|| format!("changed ({path})"));
            }
            Touch::Document => {}
            Touch::Full(reason) => full.push(reason),
        }
        for extra in extras.iter().filter(|e| glob::matches(&e.glob, path)) {
            if !ws.pkgs.iter().any(|p| p.name == extra.package) {
                full.push(format!(
                    "extra input of unknown package '{}' matched {path}",
                    extra.package
                ));
            } else if extra.tests_only {
                leaves
                    .entry(extra.package.clone())
                    .or_insert_with(|| format!("reads {path} (declared extra input of its tests)"));
            } else {
                roots
                    .entry(extra.package.clone())
                    .or_insert_with(|| format!("reads {path} (declared extra input)"));
            }
        }
    }
    if !full.is_empty() {
        full.sort();
        full.dedup();
        return Selection::Full(full);
    }
    // Not the CI tool: the list holds every package of the failed run, not those that failed, and
    // what gave the CI crates their own reason is still in the change.
    for name in drafted.iter().filter(|n| !is_ci_package(n)) {
        if ws.pkgs.iter().any(|p| &p.name == name) {
            roots
                .entry(name.clone())
                .or_insert_with(|| DRAFTED_REASON.to_string());
        }
    }
    let mut set = close(roots, ws);
    for (name, why) in leaves {
        // reading a changed file is a package's own reason, so it wins over depending on one
        let reason = set.entry(name).or_default();
        if reason.is_empty() || reason.starts_with(DEPENDS_REASON) {
            *reason = why;
        }
    }
    Selection::Packages(set)
}

/// Adds every package that depends on a member of the set, breadth first, so the reason names
/// the nearest member.
fn close(roots: BTreeMap<String, String>, ws: &Workspace) -> BTreeMap<String, String> {
    let mut set = roots;
    let mut queue: VecDeque<String> = set.keys().cloned().collect();
    while let Some(current) = queue.pop_front() {
        let dependents: Vec<String> = ws.dependents_of(&current).map(|p| p.name.clone()).collect();
        for name in dependents {
            if !set.contains_key(&name) {
                set.insert(name.clone(), format!("{DEPENDS_REASON}{current}"));
                queue.push_back(name);
            }
        }
    }
    set
}
