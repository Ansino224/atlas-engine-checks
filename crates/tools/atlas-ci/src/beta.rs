//! `atlas-ci beta --version 0.1.0-beta.<n>`: the beta release step (INS-6, beta installer design
//! section 8). A manual command, not part of any tier.
//!
//! 1. Refuses a version that is not `<workspace version>-beta.<n>` or whose
//!    `dist/beta/<version>/` exists, before anything is built.
//! 2. Builds `atlas-studio`, `atlas`, `atlas-mcp` (as a release of the channel) and the runner an
//!    export ships with the build of `atlas_cli::shipped` (no C runtime library to load, no folder
//!    of this machine), through the example `release_engine` of `atlas-cli` and under the build
//!    lock; intermediates stay in `target/` (the build cache).
//! 3. Assembles the release folder in `target/beta/<version>/` from the allow-list
//!    ([`check_clean`]): the programs, the Hub's copy of the Studio at `hub/atlas-hub.exe`,
//!    `THIRD-PARTY-NOTICES.txt` and the tracked samples; stamps each engine executable with
//!    `atlas stamp` (WID-2); then reads every file of it and the setup's program, and later the
//!    three products, and refuses a C runtime library to load or a folder of this machine
//!    ([`Toolchain::check`], L-ci-59).
//! 4. Writes `atlas-<version>.zip` (the payload with its `release.atl`), `AtlasSetup-<version>.exe`
//!    (the Studio stamped as the setup, the payload and a trailer) and `channel.atl` into
//!    `dist/beta/<version>/`, and the copy of `channel.atl` at `dist/beta/` when this version is
//!    the newest there. The staging folder is removed; a failed run leaves no version folder.
//!
//! [`make`] does steps 1 and 3 to 4 behind a [`Toolchain`], so the tests run it on a fixture
//! build; [`run`] is the command with the real toolchain.

use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use atlas_history::Sha256;
use atlas_install::{
    date_of, install, new_install_id, write_payload, write_setup, Channel, ChannelEntry,
    InstallRequest, MemoryRegistry, Places, RelPath, Release, ZipWriter, CHANNEL_FILE, CLASSES_KEY,
    HUB_EXE, UNINSTALL_KEY,
};

use crate::exec::{Cmd, Runner};
use crate::lock::{self, Config};
use crate::repo::Repo;
use crate::report::Report;

/// The channel of every release this step makes.
pub const CHANNEL: &str = "beta"; // fixed: design section 8, the beta channel
/// Where the products go, relative to the repository (ignored by git).
pub const OUTPUT: &str = "dist/beta"; // fixed: design section 8 and decision 11
/// Where the release folder is assembled, inside the build cache.
pub const STAGE: &str = "target/beta"; // fixed: build-system design section 6.1, intermediates stay in target
/// Where the build puts the release programs, beside its intermediates (`target/shipped`).
const BUILT: &str = "target/shipped/programs"; // fixed: inside the build cache, read by the steps after the build
/// The licence notices of the release folder.
pub const NOTICES: &str = "THIRD-PARTY-NOTICES.txt"; // fixed: ADR 0010's notices file
/// The folder of the samples in the repository and in the release.
const SAMPLES: &str = "samples/"; // fixed: the samples folder of the repository
/// The built programs of a release and the role `atlas stamp` gives each (`None`: no row in the
/// identity table, left as built). The runner of each target an export can ship: the host's
/// beside `atlas`, the others in `runners/<target>/` (EXP-K), where `atlas export` looks.
pub const PROGRAMS: [(&str, Option<&str>); 6] = [
    ("atlas-studio.exe", Some("studio")),
    ("atlas.exe", Some("cli")),
    ("atlas-mcp.exe", None),
    ("atlas-runner.exe", None),
    ("runners/windows-x86/atlas-runner.exe", None),
    ("runners/windows-arm64/atlas-runner.exe", None),
]; // fixed: design section 8 step 2, the identity table of section 2.4 and the targets of atlas_cli::shipped
/// The program the Hub and the setup are copies of.
const STUDIO: &str = "atlas-studio.exe"; // fixed: design section 2.3, one build stamped twice
/// The program that stamps.
const STAMPER: &str = "atlas.exe"; // fixed: `atlas stamp` of WID-2
/// The documents the notices are made of, in order.
const NOTICE_SOURCES: [&str; 3] = [
    "LICENSE.md",
    "docs/THIRD-PARTY-LICENCES.md",
    "docs/reference/third-party-licence-texts.txt",
]; // fixed: the engine's licence and the generated third-party document with its texts
/// File extensions a build leaves that a release never holds.
const LEFTOVER_EXTENSIONS: [&str; 9] =
    ["pdb", "d", "rlib", "rmeta", "lib", "exp", "ilk", "o", "obj"]; // fixed: build-system design section 6.1, compiler leftovers
/// Folder names a build or the Studio leaves that a release never holds.
const LEFTOVER_FOLDERS: [&str; 7] = [
    "incremental",
    "deps",
    ".fingerprint",
    "build",
    "target",
    ".atlas",
    ".git",
]; // fixed: build-system design section 6.1, cargo's and the Studio's working folders
/// The largest prerelease number: the fourth number of `FileVersion` is 16 bits.
const MAX_NUMBER: u32 = 65_535; // fixed: design section 2.4, the four 16-bit numbers

/// What builds, stamps and lists the inputs of a release: cargo and `atlas stamp` in [`run`],
/// a fixture in the tests.
pub trait Toolchain {
    /// Builds the release programs of [`PROGRAMS`] and returns the folder that holds them.
    ///
    /// # Errors
    /// Why the build failed.
    fn build(&mut self, root: &Path) -> Result<PathBuf, String>;
    /// Stamps `exe` in place as `role` of the release `version`.
    ///
    /// # Errors
    /// Why the stamp failed.
    fn stamp(&mut self, exe: &Path, role: &str, version: &str) -> Result<(), String>;
    /// Reads every file of `paths` (files, and folders with all they hold).
    ///
    /// # Errors
    /// Each file that loads a C runtime library or names a folder of the machine that built it,
    /// with what it holds; or why a file could not be read.
    fn check(&mut self, paths: &[PathBuf]) -> Result<(), String>;
    /// The files under `samples/` that git tracks, relative to the repository, `/` separated.
    ///
    /// # Errors
    /// Why they could not be listed.
    fn samples(&mut self, root: &Path) -> Result<Vec<String>, String>;
}

/// One file written into `dist/`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Product {
    /// Where it is.
    pub path: PathBuf,
    /// Its size in bytes.
    pub size: u64,
    /// Its SHA-256.
    pub sha256: [u8; 32],
}

/// The `version` of the `[workspace.package]` table of the root `Cargo.toml` text.
pub fn workspace_version(cargo_toml: &str) -> Option<String> {
    let mut inside = false;
    for line in cargo_toml.lines().map(str::trim) {
        if line.starts_with('[') {
            inside = line == "[workspace.package]";
            continue;
        }
        if !inside {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if key.trim() == "version" {
            let value = value.trim();
            return value
                .strip_prefix('"')
                .and_then(|v| v.strip_suffix('"'))
                .map(str::to_owned);
        }
    }
    None
}

/// The prerelease number of `version` when it is `<workspace>-beta.<n>`, `n` from 1 to 65535
/// written without a leading zero.
fn beta_number(version: &str, workspace: &str) -> Option<u32> {
    let digits = version
        .strip_prefix(workspace)?
        .strip_prefix('-')?
        .strip_prefix(CHANNEL)?
        .strip_prefix('.')?;
    if digits.is_empty() || digits.starts_with('0') || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok().filter(|n| (1..=MAX_NUMBER).contains(n))
}

/// Checks that `version` is a beta prerelease of the workspace version: `<workspace>-beta.<n>`.
///
/// # Errors
/// The rule, naming the version.
pub fn check_version(version: &str, workspace: &str) -> Result<(), String> {
    if beta_number(version, workspace).is_some() {
        return Ok(());
    }
    Err(format!(
        "`{version}` is not a beta of the workspace version {workspace}: give {workspace}-beta.<n>, n from 1 to {MAX_NUMBER}"
    ))
}

/// True for a path of the allow-list: a program, the Hub's copy, the notices, or a file of a
/// sample (`samples/<name>/...`).
fn allowed(path: &str) -> bool {
    PROGRAMS.iter().any(|(name, _)| *name == path)
        || path == HUB_EXE
        || path == NOTICES
        || path
            .strip_prefix(SAMPLES)
            .is_some_and(|rest| rest.split('/').count() >= 2 && !rest.split('/').any(str::is_empty))
}

/// True for a path a build or the Studio leaves behind.
fn leftover(path: &str) -> bool {
    let mut parts = path.split('/');
    let name = parts.next_back().unwrap_or(path);
    let extension = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
    path.split('/')
        .any(|part| LEFTOVER_FOLDERS.contains(&part.to_ascii_lowercase().as_str()))
        || extension.is_some_and(|e| LEFTOVER_EXTENSIONS.contains(&e.as_str()))
}

/// Checks a release folder's files (relative, `/` separated, `release.atl` aside): only the
/// allow-list, and no compiler or Studio leftover (build-system design section 6.1).
///
/// # Errors
/// One line per refused file.
pub fn check_clean(paths: &[String]) -> Result<(), String> {
    let mut refused = Vec::new();
    for path in paths {
        if leftover(path) {
            refused.push(format!("`{path}` is a build leftover"));
        } else if !allowed(path) {
            refused.push(format!("`{path}` is not in the allow-list"));
        }
    }
    if refused.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "the release folder is not clean: {}",
            refused.join("; ")
        ))
    }
}

/// Makes the beta `version` of the repository at `root`, dated `date` (`yyyy-mm-dd`), with
/// `tools`; returns the three files of `dist/beta/<version>/`: `channel.atl`, the payload and
/// the setup.
///
/// # Errors
/// A refused version (nothing built), a failed build or stamp, a missing input or a write that
/// failed; after the build a failure removes the staging folder and the version folder.
pub fn make(
    root: &Path,
    version: &str,
    date: &str,
    tools: &mut dyn Toolchain,
) -> Result<Vec<Product>, String> {
    let manifest = root.join("Cargo.toml");
    let text = fs::read_to_string(&manifest)
        .map_err(|e| format!("cannot read {}: {e}", manifest.display()))?;
    let workspace = workspace_version(&text)
        .ok_or("the root Cargo.toml has no version in [workspace.package]")?;
    check_version(version, &workspace)?;
    let output = root.join(OUTPUT).join(version);
    if output.exists() {
        return Err(format!(
            "{OUTPUT}/{version} exists: a version is built once; give the next number"
        ));
    }
    let built = tools.build(root)?;
    let stage = root.join(STAGE).join(version);
    let _ = fs::remove_dir_all(&stage);
    let made = assemble(root, &built, &stage, version, tools).and_then(|files| {
        tools.check(&[stage.join("release"), setup_base(&stage, version)])?;
        write_products(root, &stage, &output, (version, date), &files, tools)
    });
    let _ = fs::remove_dir_all(&stage);
    let _ = fs::remove_dir(root.join(STAGE));
    if made.is_err() {
        let _ = fs::remove_dir_all(&output);
    }
    made
}

/// Installs `payload` in a folder of its own with a registry in memory, as a person's machine
/// would: nothing outside `scratch` is written, and `scratch` is removed.
///
/// # Errors
/// The installer's own refusal.
pub(crate) fn check_installs(
    payload: &Path,
    scratch: &Path,
    version: &str,
    date: &str,
) -> Result<(), String> {
    // the shortcut takes a path with one kind of separator
    let scratch: PathBuf = scratch.components().collect();
    let start_menu = scratch.join("menu");
    fs::create_dir_all(&start_menu).map_err(|e| io("create", &start_menu, &e))?;
    let request = InstallRequest {
        source: payload.to_path_buf(),
        places: Places {
            root: scratch.join("Atlas"),
            start_menu,
            uninstall_key: UNINSTALL_KEY.to_owned(),
            classes_key: CLASSES_KEY.to_owned(),
            system_folders: Vec::new(),
            user_folders: Vec::new(),
        },
        app_id: "AtlasEngine.Trial".to_owned(),
        publisher: "Atlas Engine".to_owned(),
        date: date.to_owned(),
        install_id: new_install_id(),
        adopt: false,
        take_association: false,
    };
    let installed = install(&request, &mut MemoryRegistry::new());
    fs::remove_dir_all(&scratch).map_err(|e| io("remove", &scratch, &e))?;
    let installed = installed.map_err(|e| format!("the payload does not install: {e}"))?;
    if installed.version != version {
        return Err(format!(
            "the payload does not install: it holds {} instead of {version}",
            installed.version
        ));
    }
    Ok(())
}

fn io(action: &str, path: &Path, error: &std::io::Error) -> String {
    format!("cannot {action} {}: {error}", path.display())
}

fn copy(from: &Path, to: &Path) -> Result<(), String> {
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent).map_err(|e| io("create", parent, &e))?;
    }
    fs::copy(from, to)
        .map(drop)
        .map_err(|e| io("copy", from, &e))
}

/// The setup's base inside the staging folder.
fn setup_base(stage: &Path, version: &str) -> PathBuf {
    stage
        .join("setup")
        .join(format!("AtlasSetup-{version}.exe"))
}

/// Assembles the release folder `stage/release` and the setup's base; returns the release
/// folder's files, sorted.
fn assemble(
    root: &Path,
    built: &Path,
    stage: &Path,
    version: &str,
    tools: &mut dyn Toolchain,
) -> Result<Vec<String>, String> {
    let release = stage.join("release");
    let mut files = Vec::new();
    for (name, role) in PROGRAMS {
        let to = release.join(name);
        copy(&built.join(name), &to)?;
        if let Some(role) = role {
            tools.stamp(&to, role, version)?;
        }
        files.push(name.to_owned());
    }
    let hub = release.join(HUB_EXE);
    copy(&built.join(STUDIO), &hub)?;
    tools.stamp(&hub, "hub", version)?;
    files.push(HUB_EXE.to_owned());
    let setup = setup_base(stage, version);
    copy(&built.join(STUDIO), &setup)?;
    tools.stamp(&setup, "setup", version)?;
    let mut notices = String::new();
    for source in NOTICE_SOURCES {
        let path = root.join(source);
        let text = fs::read_to_string(&path).map_err(|e| io("read", &path, &e))?;
        if !notices.is_empty() {
            notices.push_str("\n\n");
        }
        notices.push_str(&text);
    }
    let path = release.join(NOTICES);
    fs::write(&path, notices).map_err(|e| io("write", &path, &e))?;
    files.push(NOTICES.to_owned());
    let samples = tools.samples(root)?;
    // A sample with a crate of its own names the engine's source, which a release does not hold.
    let native: Vec<&str> = samples
        .iter()
        .filter_map(|path| path.strip_suffix("Cargo.toml"))
        .collect();
    for sample in &samples {
        if !sample.starts_with(SAMPLES)
            || leftover(sample)
            || native.iter().any(|folder| sample.starts_with(folder))
        {
            continue;
        }
        copy(&root.join(sample), &release.join(sample))?;
        files.push(sample.clone());
    }
    files.sort();
    check_clean(&files)?;
    let on_disk = walk(&release)?;
    if on_disk != files {
        return Err(format!(
            "the release folder holds {} files where the allow-list names {}",
            on_disk.len(),
            files.len()
        ));
    }
    Ok(files)
}

/// Every file under `dir`, relative and `/` separated, sorted.
pub(crate) fn walk(dir: &Path) -> Result<Vec<String>, String> {
    fn visit(root: &Path, dir: &Path, out: &mut Vec<String>) -> Result<(), String> {
        for entry in fs::read_dir(dir).map_err(|e| io("list", dir, &e))? {
            let path = entry.map_err(|e| io("list", dir, &e))?.path();
            if path.is_dir() {
                visit(root, &path, out)?;
            } else if let Ok(rel) = path.strip_prefix(root) {
                out.push(rel.to_string_lossy().replace('\\', "/"));
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    visit(dir, dir, &mut out)?;
    out.sort();
    Ok(out)
}

/// The size and SHA-256 of the file at `path`, read in pieces.
fn hash_file(path: &Path) -> Result<Product, String> {
    let mut file = File::open(path).map_err(|e| io("read", path, &e))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 64 * 1024]; // fixed: one read, far below memory trouble
    let mut size = 0u64;
    loop {
        let read = file.read(&mut buffer).map_err(|e| io("read", path, &e))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
        size += read as u64;
    }
    Ok(Product {
        path: path.to_path_buf(),
        size,
        sha256: hasher.finish(),
    })
}

/// Writes the payload, the setup and `channel.atl` into the new folder `output`, checks them, then
/// writes the copy of `channel.atl` beside it when this version is the newest.
fn write_products(
    root: &Path,
    stage: &Path,
    output: &Path,
    (version, date): (&str, &str),
    files: &[String],
    tools: &mut dyn Toolchain,
) -> Result<Vec<Product>, String> {
    if let Some(parent) = output.parent() {
        fs::create_dir_all(parent).map_err(|e| io("create", parent, &e))?;
    }
    fs::create_dir(output).map_err(|e| io("create", output, &e))?;
    let zip_name = format!("atlas-{version}.zip");
    let zip_path = output.join(&zip_name);
    let paths = files
        .iter()
        .map(|f| RelPath::new(f).map_err(|e| e.to_string()))
        .collect::<Result<Vec<_>, _>>()?;
    let head = Release {
        version: version.to_owned(),
        channel: CHANNEL.to_owned(),
        date: date.to_owned(),
        files: Vec::new(),
    };
    let out = File::create_new(&zip_path).map_err(|e| io("create", &zip_path, &e))?;
    let mut zip = ZipWriter::new(&zip_name, BufWriter::new(out));
    let release =
        write_payload(&mut zip, &stage.join("release"), head, &paths).map_err(|e| e.to_string())?;
    zip.finish()
        .map_err(|e| e.to_string())?
        .flush()
        .map_err(|e| io("write", &zip_path, &e))?;
    check_installs(&zip_path, &stage.join("trial"), version, date)?;
    let release_text = release.to_text().map_err(|e| e.to_string())?;

    let setup_path = output.join(format!("AtlasSetup-{version}.exe"));
    let base = setup_base(stage, version);
    let mut exe = File::open(&base).map_err(|e| io("read", &base, &e))?;
    let mut payload = File::open(&zip_path).map_err(|e| io("read", &zip_path, &e))?;
    let out = File::create_new(&setup_path).map_err(|e| io("create", &setup_path, &e))?;
    let mut out = BufWriter::new(out);
    let trailer =
        write_setup(&mut exe, &mut payload, &mut out, &setup_path).map_err(|e| e.to_string())?;
    out.flush().map_err(|e| io("write", &setup_path, &e))?;

    let channel = Channel {
        channels: vec![ChannelEntry {
            channel: CHANNEL.to_owned(),
            version: version.to_owned(),
            payload: zip_name,
            size: trailer.length,
            sha256: trailer.sha256,
            release_sha256: atlas_history::sha256(release_text.as_bytes()),
        }],
    };
    let text = channel.to_text().map_err(|e| e.to_string())?;
    let channel_path = output.join(CHANNEL_FILE);
    fs::write(&channel_path, &text).map_err(|e| io("write", &channel_path, &e))?;
    tools.check(&[zip_path.clone(), setup_path.clone(), channel_path.clone()])?;
    write_top_copy(root, version, &text)?;
    Ok(vec![
        hash_file(&channel_path)?,
        Product {
            path: zip_path,
            size: trailer.length,
            sha256: trailer.sha256,
        },
        hash_file(&setup_path)?,
    ])
}

/// Writes `dist/beta/channel.atl` (the folder source's file) unless the one there names a newer
/// beta of the same workspace version.
fn write_top_copy(root: &Path, version: &str, text: &str) -> Result<(), String> {
    let top = root.join(OUTPUT).join(CHANNEL_FILE);
    let workspace = version.split_once('-').map_or(version, |(w, _)| w);
    let ours = beta_number(version, workspace);
    let theirs = fs::read_to_string(&top)
        .ok()
        .and_then(|old| Channel::parse(CHANNEL_FILE, &old).ok())
        .and_then(|old| {
            old.newest(CHANNEL)
                .and_then(|e| beta_number(&e.version, workspace))
        });
    if theirs > ours {
        return Ok(());
    }
    fs::write(&top, text).map_err(|e| io("write", &top, &e))
}

/// The example of `atlas-cli` that builds and checks with the one home of the flags; this crate
/// does not depend on `atlas-cli`, which brings the whole engine.
fn release_engine(label: &str, args: &[String]) -> Cmd {
    let run = [
        "run",
        "--locked",
        "-p",
        "atlas-cli",
        "--example",
        "release_engine",
        "--",
    ];
    Cmd::cargo(label, &run).with_args(args)
}

fn owned(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// The build of the programs of [`PROGRAMS`] into `out`, with `target` for the intermediates.
pub(crate) fn build_command(target: &Path, out: &Path) -> Cmd {
    release_engine(
        "build the release programs",
        &[
            "build".to_owned(),
            owned(target),
            owned(out),
            CHANNEL.to_owned(),
        ],
    )
}

/// The check of `paths`: it prints one line per fault.
pub(crate) fn check_command(paths: &[PathBuf]) -> Cmd {
    let args: Vec<String> = std::iter::once("check".to_owned())
        .chain(paths.iter().map(|p| owned(p)))
        .collect();
    release_engine("check what is handed out", &args)
}

/// The real toolchain: cargo for the build, the built `atlas stamp`, `git ls-files`.
struct Cargo<'a> {
    runner: Runner<'a>,
}

impl Toolchain for Cargo<'_> {
    fn build(&mut self, root: &Path) -> Result<PathBuf, String> {
        let built = root.join(BUILT);
        self.runner
            .run(&build_command(&root.join("target"), &built))?;
        Ok(built)
    }

    fn check(&mut self, paths: &[PathBuf]) -> Result<(), String> {
        let found = self.runner.capture(&check_command(paths))?;
        if found.trim().is_empty() {
            return Ok(());
        }
        Err(format!(
            "not fit to hand out, nothing was written:\n{}",
            found.trim_end()
        ))
    }

    fn stamp(&mut self, exe: &Path, role: &str, version: &str) -> Result<(), String> {
        let stamper = self.runner.repo().root().join(BUILT).join(STAMPER);
        let cmd = Cmd::new(
            &format!("stamp {} as {role}", exe.display()),
            &stamper.to_string_lossy(),
            &["stamp"],
        )
        .with_args(&[
            exe.to_string_lossy().into_owned(),
            "--as".to_owned(),
            role.to_owned(),
            "--version".to_owned(),
            version.to_owned(),
        ]);
        self.runner.run(&cmd)
    }

    fn samples(&mut self, _root: &Path) -> Result<Vec<String>, String> {
        let listed = self.runner.capture(&Cmd::new(
            "list the tracked samples",
            "git",
            &["ls-files", "-z", "--", "samples"],
        ))?;
        Ok(listed
            .split('\0')
            .filter(|p| !p.is_empty())
            .map(str::to_owned)
            .collect())
    }
}

/// Reads `--version <v>`.
fn parse(rest: &[String]) -> Result<String, String> {
    const USE: &str = "usage: atlas-ci beta --version 0.1.0-beta.<n>"; // fixed: the usage line
    match rest {
        [flag, version] if flag == "--version" && !version.starts_with('-') => Ok(version.clone()),
        _ => Err(USE.to_owned()),
    }
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// `atlas-ci beta --version <v>`: [`make`] with cargo under the build lock; prints the three
/// files with their sizes and SHA-256.
///
/// # Errors
/// Bad usage, the lock, or what [`make`] refuses.
pub fn run(repo: &Repo, rest: &[String]) -> Result<Report, String> {
    let version = parse(rest)?;
    let _guard = if lock::held_by_parent() {
        None
    } else {
        let config = Config::from_process_env()?;
        Some(lock::acquire(
            &config,
            &lock::process_alive,
            &format!("atlas-ci beta --version {version}"),
            &mut std::io::stderr(),
        )?)
    };
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let date = date_of(seconds);
    let mut tools = Cargo {
        runner: Runner::new(repo),
    };
    let made = make(repo.root(), &version, &date, &mut tools)?;
    let mut report = Report::new();
    for product in made {
        let shown = product
            .path
            .strip_prefix(repo.root())
            .unwrap_or(&product.path)
            .display()
            .to_string();
        report.note(format!(
            "{shown}  {} bytes  sha256 {}",
            product.size,
            hex(&product.sha256)
        ));
    }
    Ok(report)
}
