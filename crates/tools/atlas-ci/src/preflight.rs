//! The first step of every run: is the machine able to build at all? On 2026-10-23 the Windows
//! SDK import libraries disappeared (Visual Studio was removed) and every build failed late with
//! `rust-lld: error: could not open 'kernel32.lib'`. This step looks for what a build needs in a
//! few milliseconds and, when something is missing, fails with one short message that names it
//! and the remedy.
//!
//! The decision is [`check`], a pure function of a [`Probe`]; [`SystemProbe`] is the thin shell
//! around `std` (and, for free disk space, one short process start).

use std::io::Write;
use std::path::{Path, PathBuf};

use crate::plan::Ctx;
use crate::tier::Tier;

/// The tools a build starts, looked up on `PATH`.
const TOOLS: [&str; 2] = ["rustc", "cargo"]; // fixed: the two programs every build step starts
/// The import library the linker cannot do without.
const KERNEL32: &str = "kernel32.lib"; // fixed: the file whose absence caused the 2026-10-23 failures
/// The Visual Studio Build Tools component that installs the Windows SDK libraries.
const SDK_COMPONENT: &str = "Microsoft.VisualStudio.Component.Windows11SDK.26100"; // fixed: the exact installer component name
/// Where the Windows SDK is installed when `ProgramFiles(x86)` is not set.
const DEFAULT_PROGRAM_FILES: &str = "C:\\Program Files (x86)"; // fixed: the standard location of the Windows Kits
/// Least free space on the repository's drive: a cold build folder of this workspace is about
/// 8 GiB and a full disk ends a run late; 5 GiB is the smallest space a build can be expected to
/// finish in.
pub const MIN_FREE_BYTES: u64 = 5 * 1024 * 1024 * 1024; // fixed: smallest free space a build can be expected to finish in
/// Bytes in a gibibyte, for the message.
const GIB: u64 = 1024 * 1024 * 1024; // fixed: unit conversion

/// What the check asks the machine.
pub trait Probe {
    /// True on a Windows host with the MSVC target (where the SDK libraries are needed).
    fn windows_msvc(&self) -> bool;
    /// The value of an environment variable.
    fn env(&self, key: &str) -> Option<String>;
    /// True when the path exists.
    fn exists(&self, path: &Path) -> bool;
    /// The names of the entries of a folder (empty when it cannot be read).
    fn list_dir(&self, path: &Path) -> Vec<String>;
    /// Free bytes on the drive of the repository, `None` when it cannot be found out.
    fn free_bytes(&self) -> Option<u64>;
}

/// The folder that holds the `um\x64` libraries of one SDK version.
pub fn sdk_lib_dir(program_files_x86: &str, version: &str) -> PathBuf {
    sdk_root(program_files_x86)
        .join(version)
        .join("um")
        .join("x64")
}

fn sdk_root(program_files_x86: &str) -> PathBuf {
    Path::new(program_files_x86)
        .join("Windows Kits")
        .join("10")
        .join("Lib")
}

/// A dotted version as numbers, `None` for a folder name that is not one.
fn version_key(name: &str) -> Option<Vec<u32>> {
    name.split('.').map(|part| part.parse().ok()).collect()
}

/// The newest of the version folders.
fn newest(names: &[String]) -> Option<&String> {
    names
        .iter()
        .filter_map(|name| version_key(name).map(|key| (key, name)))
        .max_by(|a, b| a.0.cmp(&b.0))
        .map(|(_, name)| name)
}

fn tool_on_path(probe: &dyn Probe, tool: &str) -> bool {
    let Some(path) = probe.env("PATH") else {
        return false;
    };
    std::env::split_paths(&path)
        .any(|dir| probe.exists(&dir.join(tool)) || probe.exists(&dir.join(format!("{tool}.exe"))))
}

fn kernel32_in_lib(probe: &dyn Probe) -> bool {
    probe.env("LIB").is_some_and(|lib| {
        lib.split(';')
            .filter(|entry| !entry.is_empty())
            .any(|entry| probe.exists(&Path::new(entry).join(KERNEL32)))
    })
}

fn check_sdk(probe: &dyn Probe) -> Result<(), String> {
    if kernel32_in_lib(probe) {
        return Ok(());
    }
    let program_files = probe
        .env("ProgramFiles(x86)")
        .unwrap_or_else(|| DEFAULT_PROGRAM_FILES.to_string());
    let remedy = format!(
        "install the Windows 11 SDK component of Visual Studio Build Tools ({SDK_COMPONENT})"
    );
    let versions = probe.list_dir(&sdk_root(&program_files));
    let Some(version) = newest(&versions) else {
        return Err(format!("no Windows SDK libraries found; {remedy}"));
    };
    if probe.exists(&sdk_lib_dir(&program_files, version).join(KERNEL32)) {
        Ok(())
    } else {
        Err(format!(
            "{KERNEL32} missing in Windows SDK {version}; {remedy}"
        ))
    }
}

fn check_disk(probe: &dyn Probe) -> Result<(), String> {
    match probe.free_bytes() {
        Some(free) if free < MIN_FREE_BYTES => Err(format!(
            "only {} GiB free on the repository drive, at least {} GiB needed; free space (cargo clean, delete the target folders of old worktrees)",
            free / GIB,
            MIN_FREE_BYTES / GIB
        )),
        _ => Ok(()),
    }
}

/// The decision: `Ok` when the machine can build, otherwise the first problem with its remedy.
///
/// # Errors
/// One short message naming what is missing and what to do.
pub fn check(probe: &dyn Probe) -> Result<(), String> {
    for tool in TOOLS {
        if !tool_on_path(probe, tool) {
            return Err(format!(
                "{tool} not found on PATH; install Rust with rustup and open a new terminal"
            ));
        }
    }
    if probe.windows_msvc() {
        check_sdk(probe)?;
    }
    check_disk(probe)
}

/// The Visual Studio Build Tools component whose libraries the aarch64 cross-check links with.
const ARM64_COMPONENT: &str = "Microsoft.VisualStudio.Component.VC.Tools.ARM64"; // fixed: the exact installer component name
/// The ARM64 C runtime import library every aarch64 Windows link needs, below a tools folder.
const ARM64_CRT: [&str; 3] = ["lib", "arm64", "msvcrt.lib"]; // fixed: the layout of an MSVC tools folder
/// Where Visual Studio installs when `ProgramFiles` is not set.
const DEFAULT_PROGRAM_FILES_64: &str = "C:\\Program Files"; // fixed: the standard location of Visual Studio 2022 and later

fn arm64_crt(tools: &Path) -> PathBuf {
    ARM64_CRT
        .iter()
        .fold(tools.to_path_buf(), |p, part| p.join(part))
}

/// True when an MSVC tools folder has the ARM64 libraries: the one a developer prompt names in
/// `VCToolsInstallDir`, or any version of any Visual Studio under the two program folders
/// (`<root>\Microsoft Visual Studio\<year>\<edition>\VC\Tools\MSVC\<version>`).
fn arm64_tools_present(probe: &dyn Probe) -> bool {
    if probe
        .env("VCToolsInstallDir")
        .is_some_and(|dir| probe.exists(&arm64_crt(Path::new(&dir))))
    {
        return true;
    }
    let roots = [
        probe
            .env("ProgramFiles(x86)")
            .unwrap_or_else(|| DEFAULT_PROGRAM_FILES.to_string()),
        probe
            .env("ProgramFiles")
            .unwrap_or_else(|| DEFAULT_PROGRAM_FILES_64.to_string()),
    ];
    roots.iter().any(|root| {
        let vs = Path::new(root).join("Microsoft Visual Studio");
        probe.list_dir(&vs).iter().any(|year| {
            probe.list_dir(&vs.join(year)).iter().any(|edition| {
                let msvc = vs
                    .join(year)
                    .join(edition)
                    .join("VC")
                    .join("Tools")
                    .join("MSVC");
                probe
                    .list_dir(&msvc)
                    .iter()
                    .any(|version| probe.exists(&arm64_crt(&msvc.join(version))))
            })
        })
    })
}

/// [`check`] for a run of `tier`: a T2 or T3 cross-compiles for aarch64 Windows, so on an MSVC
/// host it also needs the ARM64 build tools (audit F-007: a machine without them failed at the
/// second-to-last T2 step instead of in the first).
///
/// # Errors
/// One short message naming what is missing and what to do.
pub fn check_for(probe: &dyn Probe, tier: Tier) -> Result<(), String> {
    check(probe)?;
    if tier >= Tier::T2 && probe.windows_msvc() && !arm64_tools_present(probe) {
        return Err(format!(
            "the ARM64 build tools are missing (the aarch64 cross-compilation of {tier} links with them); install the Visual Studio Build Tools component {ARM64_COMPONENT}"
        ));
    }
    Ok(())
}

/// The probe of the real machine, for the repository at `root`.
pub struct SystemProbe {
    /// The repository root (its drive is the one whose free space counts).
    pub root: PathBuf,
}

impl Probe for SystemProbe {
    fn windows_msvc(&self) -> bool {
        cfg!(all(windows, target_env = "msvc"))
    }

    fn env(&self, key: &str) -> Option<String> {
        std::env::var(key).ok()
    }

    fn exists(&self, path: &Path) -> bool {
        path.exists()
    }

    fn list_dir(&self, path: &Path) -> Vec<String> {
        std::fs::read_dir(path)
            .map(|entries| {
                entries
                    .filter_map(Result::ok)
                    .filter_map(|entry| entry.file_name().into_string().ok())
                    .collect()
            })
            .unwrap_or_default()
    }

    fn free_bytes(&self) -> Option<u64> {
        // std has no call for free space and `unsafe` is forbidden: ask the shell (about 30 ms).
        let (output, parse): (_, fn(&str) -> Option<u64>) = if cfg!(windows) {
            (
                crate::quiet::command("cmd")
                    .args(["/c", "dir", "/-c"])
                    .current_dir(&self.root)
                    .output(),
                parse_dir_free,
            )
        } else {
            (
                crate::quiet::command("df")
                    .args(["-Pk", "."])
                    .current_dir(&self.root)
                    .output(),
                parse_df_free,
            )
        };
        parse(&String::from_utf8_lossy(&output.ok()?.stdout))
    }
}

/// The free bytes of the last line of `dir /-c` (`... 123456 bytes free`): the last number of
/// the last non-empty line, so the words of any language do not matter.
pub fn parse_dir_free(text: &str) -> Option<u64> {
    let line = text.lines().rev().find(|line| !line.trim().is_empty())?;
    line.split_whitespace()
        .rev()
        .find_map(|word| word.parse().ok())
}

/// The available kibibytes of the data line of `df -Pk`, in bytes.
pub fn parse_df_free(text: &str) -> Option<u64> {
    let line = text.lines().nth(1)?;
    let kib: u64 = line.split_whitespace().nth(3)?.parse().ok()?;
    kib.checked_mul(1024)
}

/// The step.
///
/// # Errors
/// The message of [`check`].
pub fn check_environment(ctx: &Ctx<'_>, _out: &mut dyn Write) -> Result<(), String> {
    check_for(
        &SystemProbe {
            root: ctx.repo.root().to_path_buf(),
        },
        ctx.plan.tier,
    )
}
