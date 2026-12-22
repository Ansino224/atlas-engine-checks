//! How a shipped executable is built (build-system design, section 6.2, EXP-A): the
//! release runner of the engine ([`release_runner`]), the engine's own programs
//! ([`release_programs`]) and a native project's binary take the same compiler flags ([`flags`]):
//!
//! - the C runtime is linked in, so it needs no VC++ runtime on the machine it runs on;
//! - every folder of the builder's machine a message could name is replaced by a word;
//! - the linker writes a hash where it would write the build time, and no symbol file: the hash
//!   would cover it, and it names random temporary folders of the compiler (L-cli-28).
//!
//! The flags are given on cargo's command line for one target ([`TARGETS`]), so a development build, a
//! build script and a procedural macro never see them, and the `RUSTFLAGS` of the machine are
//! left out: nothing of the machine changes what is shipped. [`faults`] reads a built executable
//! and says what is wrong with it, [`check_files`] every file of a release.

use std::ffi::OsString;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

use atlas_core::{err, Result};
use atlas_project::ExportTarget;

use crate::errors::TARGET_NOT_BUILT;
use crate::native::CARGO_TOML;
use crate::pe;

/// A target the engine builds: one row of [`TARGETS`], the only place a target is named
/// (EXP-K).
#[derive(Debug, PartialEq, Eq)]
pub struct Target {
    /// Its name in `export.atl`.
    pub export: ExportTarget,
    /// Its Rust target triple.
    pub triple: &'static str,
    /// The machine number of its executables.
    pub machine: u16,
    /// The C compiler's flags of the engine's shipped programs, as the variable the `cc` crate
    /// reads for the triple. Version 14.51 of the Microsoft compiler makes one of two codes of
    /// Lua's `lgc.c` at `-O2`, the second in 57 of 1048 runs; without this pass it made one (300
    /// of 300), and the interpreter ran as fast (measured on x64, 2026-12-03, EXP-A; x86 takes the
    /// same flag, L-cli-28). Only the engine's own build sets it: the compiler of a native
    /// project's developer is unknown.
    pub c_flags: (&'static str, &'static str),
    /// Whether an export of it has been run on its machine: an arm64 program does not run on the
    /// engine's x64 machine, so its export is checked in the file only and its report says so
    /// until a run is written in the phase-close ledger (L-cli-38).
    pub run_on_its_machine: bool,
}

/// Every target the engine builds, the host first.
pub const TARGETS: [Target; 3] = [
    Target {
        export: ExportTarget::WindowsX64,
        triple: "x86_64-pc-windows-msvc",
        machine: 0x8664,
        c_flags: ("CFLAGS_x86_64_pc_windows_msvc", "-d2SSAOptimizer-"),
        run_on_its_machine: true,
    },
    Target {
        export: ExportTarget::WindowsX86,
        triple: "i686-pc-windows-msvc",
        machine: 0x14c,
        c_flags: ("CFLAGS_i686_pc_windows_msvc", "-d2SSAOptimizer-"),
        run_on_its_machine: true,
    },
    // arm64 has a fused multiply-add: strict floating point keeps the C compiler from joining a
    // multiplication and an addition into one rounding, which would change a result of Lua.
    Target {
        export: ExportTarget::WindowsArm64,
        triple: "aarch64-pc-windows-msvc",
        machine: 0xaa64,
        c_flags: (
            "CFLAGS_aarch64_pc_windows_msvc",
            "-d2SSAOptimizer- -fp:strict",
        ),
        run_on_its_machine: false,
    },
]; // fixed: the targets built (EXP-K, EXP-L); the C flag measured 2026-12-03 (EXP-A)

/// The target the engine's own programs are built for, whose runner sits beside `atlas`.
#[must_use]
pub fn host() -> &'static Target {
    &TARGETS[0]
}

/// The names of the targets built, as a list for a message.
fn known() -> String {
    let names: Vec<&str> = TARGETS.iter().map(|t| t.export.key()).collect();
    names.join(", ")
}

/// The row of `export`.
///
/// # Errors
/// `ATL-EXPORT-0001` for a target the engine does not build, listing those it builds.
pub fn target(export: ExportTarget) -> Result<&'static Target> {
    TARGETS
        .iter()
        .find(|t| t.export == export)
        .ok_or_else(|| err!(TARGET_NOT_BUILT, target = export.key(), known = known()))
}

/// The row named `key` (`windows-x86`).
///
/// # Errors
/// `ATL-EXPORT-0001` for a name of no target the engine builds, listing those it builds.
pub fn target_named(key: &str) -> Result<&'static Target> {
    TARGETS
        .iter()
        .find(|t| t.export.key() == key)
        .ok_or_else(|| err!(TARGET_NOT_BUILT, target = key, known = known()))
}

/// Where the runner of `target` is, relative to the folder of the installed engine's own runner:
/// that runner for the host, `runners/<target>/atlas-runner.exe` for another.
#[must_use]
pub fn runner_place(target: &Target) -> PathBuf {
    let file = PathBuf::from(crate::export::RUNNER_FILE);
    if target == host() {
        file
    } else {
        Path::new(RUNNERS).join(target.export.key()).join(file)
    }
}

/// The folder of the runners of the other targets beside the host's.
pub const RUNNERS: &str = "runners"; // fixed: build-system design section 6.2, item 5
/// Variables of the machine that would replace [`flags`].
pub const FLAG_VARIABLES: [&str; 2] = ["RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS"]; // fixed: cargo reads them before its configuration
/// The compiler flag that tells `atlas-runtime` it is in a native project's export, so a game
/// without its pack says so instead of taking a developer's command line.
pub const NATIVE_EXPORT_FLAG: &str = "--cfg=atlas_native_export"; // fixed: read by `atlas_runtime`'s `NATIVE_EXPORT`
/// The variable that makes a build of the engine's programs a release build, with its channel.
pub const RELEASE_VARIABLE: &str = "ATLAS_RELEASE_CHANNEL"; // fixed: read with option_env! by the Studio and this crate
/// What the names of the C and C++ runtime libraries of the machine start with.
const RUNTIME_LIBRARIES: [&str; 4] = ["vcruntime", "msvcp", "api-ms-win-crt", "ucrtbase"]; // fixed: the libraries a static C runtime replaces

/// The folders of the builder's machine that must not be named in a shipped executable.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Places {
    /// The user's folder.
    pub home: Option<PathBuf>,
    /// Cargo's folder (the registry).
    pub cargo: Option<PathBuf>,
    /// Rustup's folder (the compiler's own sources).
    pub rustup: Option<PathBuf>,
}

impl Places {
    /// The places the environment `var` names: `USERPROFILE` or `HOME`, and `CARGO_HOME` and
    /// `RUSTUP_HOME`, or their folders in the user's.
    #[must_use]
    pub fn from_vars(var: impl Fn(&str) -> Option<OsString>) -> Self {
        let set = |k: &str| var(k).filter(|v| !v.is_empty()).map(PathBuf::from);
        let home = set("USERPROFILE").or_else(|| set("HOME"));
        let under = |k: &str, name: &str| set(k).or_else(|| Some(home.as_ref()?.join(name)));
        Self {
            cargo: under("CARGO_HOME", ".cargo"),
            rustup: under("RUSTUP_HOME", ".rustup"),
            home,
        }
    }
}

/// The only place that reads the variables of [`Places`] of the process environment; the library
/// entries take the folders as a value.
#[must_use]
pub fn process_places() -> Places {
    Places::from_vars(|k| std::env::var_os(k))
}

/// The compiler flags of a shipped executable whose crates come from `sources` and cargo's
/// registry and which is built into `target`. The last prefix that matches a path wins.
#[must_use]
pub fn flags(places: &Places, sources: &[PathBuf], target: &Path) -> Vec<String> {
    let mut flags = vec![
        "-Ctarget-feature=+crt-static".to_owned(),
        "-Clink-arg=/Brepro".to_owned(),
        "-Clink-arg=/DEBUG:NONE".to_owned(),
    ];
    let named = [
        (&places.home, "home"),
        (&places.rustup, "rustup"),
        (&places.cargo, "cargo"),
    ];
    let mut remap = |from: &Path, to: &str| {
        flags.push(format!("--remap-path-prefix={}={to}", from.display()));
    };
    for (place, word) in named {
        if let Some(place) = place {
            remap(place, word);
        }
    }
    for source in sources {
        remap(source, "source");
    }
    remap(target, "target");
    flags
}

/// The arguments that build for `target` and give cargo `flags` for its triple alone.
#[must_use]
pub fn cargo_args(target: &Target, flags: &[String]) -> Vec<String> {
    let list: Vec<String> = flags
        .iter()
        .map(|f| format!("\"{}\"", f.replace('\\', "\\\\").replace('"', "\\\"")))
        .collect();
    let triple = target.triple;
    vec![
        "--target".to_owned(),
        triple.to_owned(),
        "--config".to_owned(),
        format!("target.{triple}.rustflags=[{}]", list.join(", ")),
    ]
}

/// `path` without its `.` and `..` parts, read as text (as cargo writes a path dependency).
fn plain(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            part => out.push(part),
        }
    }
    out
}

/// The value of `path = ".."` in a line of a `Cargo.toml`.
fn path_value(line: &str) -> Option<&str> {
    let line = line.split('#').next().unwrap_or_default();
    line.match_indices("path").find_map(|(at, _)| {
        let value = line[at + 4..].trim_start().strip_prefix('=')?.trim_start();
        let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        value[1..].split(quote).next()
    })
}

/// The source folders outside the project in `dir` that its crate uses by path, sorted: the
/// workspace a crate is in, or the crate. The compiler writes their absolute paths into messages.
#[must_use]
pub fn path_sources(dir: &Path) -> Vec<PathBuf> {
    let dir = plain(&std::path::absolute(dir).unwrap_or_else(|_| dir.to_path_buf()));
    let manifest = |folder: &Path| std::fs::read_to_string(folder.join(CARGO_TOML));
    let mut sources: Vec<PathBuf> = manifest(&dir)
        .unwrap_or_default()
        .lines()
        .filter_map(path_value)
        .map(|path| plain(&dir.join(path)))
        .filter(|path| !path.starts_with(&dir))
        .map(|path| {
            let workspace = path.ancestors().find(|folder| {
                manifest(folder)
                    .is_ok_and(|text| text.lines().any(|l| l.trim_end() == "[workspace]"))
            });
            workspace.unwrap_or(&path).to_path_buf()
        })
        .collect();
    sources.sort();
    sources.dedup();
    sources
}

/// The shipped build for `machine` of `what` (packages and binaries) of the engine source in
/// `root` into the target folder `target` ([`release_folder`]).
fn release_build(
    root: &Path,
    target: &Path,
    places: &Places,
    machine: &Target,
    what: &[&str],
) -> Command {
    let mut command = Command::new("cargo");
    command
        .args(["build", "--locked", "--release"])
        .args(what)
        .args(cargo_args(
            machine,
            &flags(places, &[root.to_path_buf()], target),
        ))
        .arg("--target-dir")
        .arg(target)
        .env(machine.c_flags.0, machine.c_flags.1)
        .current_dir(root);
    for name in FLAG_VARIABLES {
        command.env_remove(name);
    }
    command
}

/// The build for `machine` of the release runner of the engine source in `root` into the target
/// folder `target` ([`release_folder`]); each target has its own folder there.
#[must_use]
pub fn release_runner(root: &Path, target: &Path, places: &Places, machine: &Target) -> Command {
    release_build(root, target, places, machine, &["-p", "atlas-runner"])
}

/// The build of the engine's own programs (the Studio, which is the Hub and the setup too,
/// `atlas` and `atlas-mcp`) for the [`host`] as a release of `channel`, into `target`
/// ([`release_folder`]).
#[must_use]
pub fn release_programs(root: &Path, target: &Path, places: &Places, channel: &str) -> Command {
    let what = ["-p", "atlas-studio", "-p", "atlas-cli", "--bins"];
    let mut command = release_build(root, target, places, host(), &what);
    command.env(RELEASE_VARIABLE, channel);
    command
}

/// The folder of the target folder `target` where the shipped builds for `machine` put their
/// programs.
#[must_use]
pub fn release_folder(target: &Path, machine: &Target) -> PathBuf {
    target.join(machine.triple).join("release")
}

/// Where [`release_runner`] puts the runner of `machine` in `target`.
#[must_use]
pub fn release_runner_path(target: &Path, machine: &Target) -> PathBuf {
    release_folder(target, machine).join(crate::export::RUNNER_FILE)
}

/// `unit` as a path is compared: no case, one kind of separator.
fn same(unit: u16) -> u16 {
    match u8::try_from(unit) {
        Ok(b'/') => u16::from(b'\\'),
        Ok(byte) => u16::from(byte.to_ascii_lowercase()),
        Err(_) => unit,
    }
}

/// Whether the text `needle` starts at `at` of `bytes`, whose characters are `width` bytes wide. A
/// separator matches any number of them (a path in a string of a document or of code).
fn starts(bytes: &[u8], mut at: usize, needle: &[u16], width: usize) -> bool {
    let unit = |at: usize| match *bytes.get(at..at + width)? {
        [low, high] => Some(same(u16::from_le_bytes([low, high]))),
        [byte] => Some(same(u16::from(byte))),
        _ => None,
    };
    let separator = u16::from(b'\\');
    for want in needle {
        if unit(at) != Some(*want) {
            return false;
        }
        at += width;
        while *want == separator && unit(at) == Some(separator) {
            at += width;
        }
    }
    true
}

/// Whether `bytes` hold `path`, in any case, with either separator, once or repeated, as plain
/// text or as Windows' wide text.
fn names_path(bytes: &[u8], path: &Path) -> bool {
    let text = path.to_string_lossy();
    let compared = |units: &mut dyn Iterator<Item = u16>| {
        let mut needle: Vec<u16> = units.map(same).collect();
        needle.dedup_by(|a, b| a == b && *a == u16::from(b'\\'));
        needle
    };
    let plain = compared(&mut text.bytes().map(u16::from));
    let wide = compared(&mut text.encode_utf16());
    !plain.is_empty()
        && (0..bytes.len()).any(|at| starts(bytes, at, &plain, 1) || starts(bytes, at, &wide, 2))
}

/// Why the executable `bytes` is not fit to ship: each library of a C runtime it loads and each
/// of the folders `paths` it names. Empty for bytes that are no Windows executable, whose
/// libraries cannot be read, and no path.
#[must_use]
pub fn faults(bytes: &[u8], paths: &[&Path]) -> Vec<String> {
    let libraries = pe::read(bytes).map_or_else(Vec::new, |e| e.libraries);
    let mut found: Vec<String> = libraries
        .iter()
        .filter(|library| {
            let name = library.to_ascii_lowercase();
            RUNTIME_LIBRARIES.iter().any(|r| name.starts_with(r))
        })
        .map(|library| format!("it needs {library}"))
        .collect();
    found.extend(
        paths
            .iter()
            .filter(|path| names_path(bytes, path))
            .map(|path| format!("it names the folder {}", path.display())),
    );
    found
}

/// The folders no shipped file names: the outermost of `places` and of the engine source `root`,
/// sorted. `None` when the user's folder is not known: nothing could be called clean.
#[must_use]
pub fn machine_folders(places: &Places, root: &Path) -> Option<Vec<PathBuf>> {
    let home = places.home.clone()?;
    let mut all = vec![home, root.to_path_buf()];
    all.extend(
        [&places.cargo, &places.rustup]
            .into_iter()
            .flatten()
            .cloned(),
    );
    all.sort();
    // sorted, a folder comes right after the one it is in
    all.dedup_by(|inner, outer| inner.starts_with(outer));
    Some(all)
}

/// Reads every file of `paths` (files, and folders with all they hold) and gives one line per
/// fault, the file first: the [`faults`] of its bytes against `folders`, and an `.exe` that is no
/// Windows executable, whose libraries cannot be read.
///
/// # Errors
/// A path that cannot be read, named in the message.
pub fn check_files(paths: &[PathBuf], folders: &[PathBuf]) -> io::Result<Vec<String>> {
    let named =
        |path: &Path, e: &io::Error| io::Error::new(e.kind(), format!("{}: {e}", path.display()));
    let mut found = Vec::new();
    for path in paths {
        if path.is_dir() {
            let mut inside = std::fs::read_dir(path)
                .and_then(|list| list.map(|e| Ok(e?.path())).collect::<io::Result<Vec<_>>>())
                .map_err(|e| named(path, &e))?;
            inside.sort();
            found.extend(check_files(&inside, folders)?);
            continue;
        }
        let bytes = std::fs::read(path).map_err(|e| named(path, &e))?;
        let program = path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("exe"));
        let mut wrong = Vec::new();
        if program && pe::read(&bytes).is_none() {
            wrong.push("it is no Windows executable".to_owned());
        }
        let folders: Vec<&Path> = folders.iter().map(PathBuf::as_path).collect();
        wrong.extend(faults(&bytes, &folders));
        found.extend(wrong.iter().map(|w| format!("{}: {w}", path.display())));
    }
    Ok(found)
}

#[cfg(test)]
#[path = "shipped_tests.rs"]
mod tests;
