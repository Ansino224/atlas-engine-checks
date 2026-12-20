//! How a shipped executable is built (build-system design, section 6.2, EXP-A): the
//! release runner of the engine ([`release_runner`]) and a native project's own binary take the
//! same compiler flags ([`flags`]):
//!
//! - the C runtime is linked in, so the game needs no VC++ runtime on the machine it runs on;
//! - every folder of the builder's machine a message could name is replaced by a word;
//! - the linker writes a hash where it would write the build time, and no symbol file: the hash
//!   would cover it, and it names random temporary folders of the compiler (L-cli-28).
//!
//! The flags are given on cargo's command line for the one target, so a development build, a
//! build script and a procedural macro never see them, and the `RUSTFLAGS` of the machine are
//! left out: nothing of the machine changes what is shipped. [`faults`] reads a built executable
//! and says what is wrong with it.

use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

use crate::native::CARGO_TOML;
use crate::pe;

/// The target triple of the one target the engine builds.
pub const TRIPLE: &str = "x86_64-pc-windows-msvc"; // fixed: the triple of windows-x64
/// Variables of the machine that would replace [`flags`].
pub const FLAG_VARIABLES: [&str; 2] = ["RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS"]; // fixed: cargo reads them before its configuration
/// The compiler flag that tells `atlas-runtime` it is in a native project's export, so a game
/// without its pack says so instead of taking a developer's command line.
pub const NATIVE_EXPORT_FLAG: &str = "--cfg=atlas_native_export"; // fixed: read by `atlas_runtime`'s `NATIVE_EXPORT`
/// The C compiler's flags of the release runner, as the variable the `cc` crate reads for
/// [`TRIPLE`]. Version 14.51 of the Microsoft compiler makes one of two codes of Lua's `lgc.c` at
/// `-O2`, the second in 57 of 1048 runs; without this pass it made one (300 of 300), and
/// the interpreter ran as fast. Only the engine's own build sets it: the compiler of a native
/// project's developer is unknown.
const C_FLAGS: (&str, &str) = ("CFLAGS_x86_64_pc_windows_msvc", "-d2SSAOptimizer-"); // fixed: measured 2026-12-03 (EXP-A)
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

/// The arguments that give cargo `flags` for [`TRIPLE`] alone.
#[must_use]
pub fn cargo_args(flags: &[String]) -> Vec<String> {
    let list: Vec<String> = flags
        .iter()
        .map(|f| format!("\"{}\"", f.replace('\\', "\\\\").replace('"', "\\\"")))
        .collect();
    vec![
        "--target".to_owned(),
        TRIPLE.to_owned(),
        "--config".to_owned(),
        format!("target.{TRIPLE}.rustflags=[{}]", list.join(", ")),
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

/// The build of the release runner of the engine source in `root` into `target`
/// ([`release_runner_path`]).
#[must_use]
pub fn release_runner(root: &Path, target: &Path, places: &Places) -> Command {
    let mut command = Command::new("cargo");
    command
        .args(["build", "--locked", "--release", "-p", "atlas-runner"])
        .args(cargo_args(&flags(places, &[root.to_path_buf()], target)))
        .arg("--target-dir")
        .arg(target)
        .env(C_FLAGS.0, C_FLAGS.1)
        .current_dir(root);
    for name in FLAG_VARIABLES {
        command.env_remove(name);
    }
    command
}

/// Where [`release_runner`] puts the runner in `target`.
#[must_use]
pub fn release_runner_path(target: &Path) -> PathBuf {
    target
        .join(TRIPLE)
        .join("release")
        .join(crate::export::RUNNER_FILE)
}

/// Whether `bytes` hold `path`, in any case and with either separator.
fn names_path(bytes: &[u8], path: &Path) -> bool {
    let same = |b: u8| match b {
        b'/' => b'\\',
        b => b.to_ascii_lowercase(),
    };
    let text = path.to_string_lossy();
    let needle: Vec<u8> = text.bytes().map(same).collect();
    let Some((first, rest)) = needle.split_first() else {
        return false;
    };
    bytes.iter().enumerate().any(|(i, b)| {
        same(*b) == *first
            && bytes[i + 1..]
                .get(..rest.len())
                .is_some_and(|next| next.iter().zip(rest).all(|(a, b)| same(*a) == *b))
    })
}

/// Why the executable `bytes` is not fit to ship: each library of a C runtime it loads and each
/// of the folders `paths` it names. Empty for bytes that are no Windows x64 executable, whose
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

#[cfg(test)]
#[path = "shipped_tests.rs"]
mod tests;
