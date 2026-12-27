//! `atlas-ci tools [status|install]`: the project-local tools of `scripts/tools.toml`.
//!
//! Owner rules: nothing is installed outside the repository (`.tools/`, git-ignored), only the
//! official release at a pinned address with a pinned SHA-256, and nothing runs by itself: `run`
//! never calls this command. The archive is downloaded with the system `curl.exe` and unpacked
//! with the system `tar.exe`, both through [`crate::quiet`] (no console window). The archive is
//! checked before it is unpacked and the extracted file after, so a changed release is an error
//! that leaves nothing in the tool folder. In an agent worktree the command reads and installs the
//! tools of the main checkout, so no worktree has a private (cold) compile cache.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use atlas_history::Hash;

use crate::quiet;
use crate::repo::Repo;
use crate::report::Report;

/// The manifest, relative to the repository root.
const MANIFEST: &str = "scripts/tools.toml";
/// The folder of the tools, relative to the repository root.
const TOOLS_DIR: &str = ".tools";
/// The keys of one `[[tool]]` entry.
const KEYS: [&str; 7] = [
    "name",
    "version",
    "url",
    "sha256",
    "extract",
    "file_sha256",
    "path",
];

/// The `(key, value, line)` triples of one block.
type Fields<'a> = Vec<(&'a str, String, usize)>;

/// One tool of `scripts/tools.toml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tool {
    /// The name, also the folder under `.tools/`.
    pub name: String,
    /// The release version.
    pub version: String,
    /// The official download address of the archive.
    pub url: String,
    /// SHA-256 of the archive.
    pub archive_sha256: Hash,
    /// The file inside the archive.
    pub member: String,
    /// SHA-256 of the extracted file.
    pub file_sha256: Hash,
    /// Where the file goes, relative to `.tools/`.
    pub path: String,
}

/// What `status` knows about a tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// No file.
    Missing,
    /// The file has the pinned hash.
    Installed,
    /// A file is there with another hash.
    WrongHash,
}

/// Downloads and unpacks; the system tools in production, a fake in tests.
pub trait Fetch {
    /// Saves `url` to `dest`.
    ///
    /// # Errors
    /// The message of the failed transfer.
    fn download(&self, url: &str, dest: &Path) -> Result<(), String>;
    /// Extracts `member` of `archive` below `into`.
    ///
    /// # Errors
    /// The message of the failed extraction.
    fn unpack(&self, archive: &Path, member: &str, into: &Path) -> Result<(), String>;
}

/// A relative path that cannot leave its folder: no empty, `.` or `..` part, no backslash, no
/// drive letter, not absolute.
fn confined(path: &str) -> bool {
    !path.contains(['\\', ':'])
        && path
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

/// Parses the manifest: `[[tool]]` blocks of `key = "value"` lines, `#` comments.
///
/// # Errors
/// The first problem, naming its line.
pub fn parse_manifest(text: &str) -> Result<Vec<Tool>, String> {
    let mut blocks: Vec<(usize, Fields<'_>)> = Vec::new();
    for (index, raw) in text.lines().enumerate() {
        let (number, line) = (index + 1, raw.trim());
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line == "[[tool]]" {
            blocks.push((number, Vec::new()));
            continue;
        }
        let pair = line.split_once('=').and_then(|(key, value)| {
            let value = value.trim().strip_prefix('"')?.strip_suffix('"')?;
            Some((key.trim(), value.to_string()))
        });
        let (Some((key, value)), Some(block)) = (pair, blocks.last_mut()) else {
            return Err(format!(
                "{MANIFEST}: line {number}: expected `[[tool]]` or `key = \"value\"`"
            ));
        };
        if !KEYS.contains(&key) {
            return Err(format!("{MANIFEST}: line {number}: unknown key `{key}`"));
        }
        block.1.push((key, value, number));
    }
    blocks
        .iter()
        .map(|(start, fields)| build(*start, fields))
        .collect()
}

/// One validated tool from the fields of its block.
fn build(start: usize, fields: &Fields<'_>) -> Result<Tool, String> {
    let get = |key: &str| {
        fields
            .iter()
            .find(|f| f.0 == key)
            .map(|f| (f.1.clone(), f.2))
            .ok_or_else(|| format!("{MANIFEST}: line {start}: `[[tool]]` lacks `{key}`"))
    };
    let bad = |line: usize, why: &str| format!("{MANIFEST}: line {line}: {why}");
    let hash = |key: &str| {
        let (value, line) = get(key)?;
        Hash::from_hex(&value).ok_or_else(|| bad(line, &format!("`{key}` is not 64 hex digits")))
    };
    let (name, name_line) = get("name")?;
    let (url, url_line) = get("url")?;
    let (member, member_line) = get("extract")?;
    let (path, path_line) = get("path")?;
    if !url.starts_with("https://") {
        return Err(bad(url_line, "`url` must be https"));
    }
    if !confined(&member) {
        return Err(bad(member_line, "`extract` leaves the archive folder"));
    }
    if !confined(&path) || !path.starts_with(&format!("{name}/")) {
        return Err(bad(
            path_line,
            "`path` must stay inside `<name>/` of the tools folder",
        ));
    }
    if !confined(&name) {
        return Err(bad(name_line, "`name` is not a folder name"));
    }
    Ok(Tool {
        name,
        version: get("version")?.0,
        url,
        archive_sha256: hash("sha256")?,
        member,
        file_sha256: hash("file_sha256")?,
        path,
    })
}

fn installed_path(root: &Path, tool: &Tool) -> PathBuf {
    root.join(TOOLS_DIR).join(&tool.path)
}

/// The state of a tool below `root`.
pub fn state(root: &Path, tool: &Tool) -> State {
    match fs::read(installed_path(root, tool)) {
        Err(_) => State::Missing,
        Ok(bytes) if Hash::of(&bytes) == tool.file_sha256 => State::Installed,
        Ok(_) => State::WrongHash,
    }
}

fn read_checked(path: &Path, want: Hash, what: &str) -> Result<(), String> {
    let bytes = fs::read(path).map_err(|e| format!("{what}: {e}"))?;
    let got = Hash::of(&bytes);
    if got == want {
        Ok(())
    } else {
        Err(format!("sha256 of the {what} is {got}, expected {want}"))
    }
}

/// Download, check, unpack, check and move into place, all inside `work`.
fn stage(root: &Path, tool: &Tool, fetch: &dyn Fetch, work: &Path) -> Result<(), String> {
    let archive = work.join("archive");
    fetch.download(&tool.url, &archive)?;
    read_checked(&archive, tool.archive_sha256, "archive")?;
    let out = work.join("out");
    fetch.unpack(&archive, &tool.member, &out)?;
    let file = out.join(&tool.member);
    read_checked(&file, tool.file_sha256, "extracted file")?;
    let dest = installed_path(root, tool);
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    fs::rename(&file, &dest).map_err(|e| format!("{}: {e}", dest.display()))
}

/// Installs a tool unless it is installed; true when something was installed.
///
/// # Errors
/// The message of the failed step; nothing is left in the tool folder.
pub fn install(root: &Path, tool: &Tool, fetch: &dyn Fetch) -> Result<bool, String> {
    if state(root, tool) == State::Installed {
        return Ok(false);
    }
    let work = root.join(TOOLS_DIR).join(format!(".work-{}", tool.name));
    let _ = fs::remove_dir_all(&work);
    fs::create_dir_all(&work).map_err(|e| format!("{}: {e}", work.display()))?;
    let result = stage(root, tool, fetch, &work);
    let _ = fs::remove_dir_all(&work);
    result.map(|()| true)
}

/// `curl.exe` and `tar.exe` of Windows (`tar.exe` must be the one that reads zip files, not a
/// GNU `tar` earlier in the path).
struct System;

fn system_tool(name: &str) -> PathBuf {
    std::env::var_os("SystemRoot").map_or_else(
        || PathBuf::from(name),
        |root| PathBuf::from(root).join("System32").join(name),
    )
}

fn finish(mut command: Command, what: &str) -> Result<(), String> {
    let output = command.output().map_err(|e| format!("{what}: {e}"))?;
    if output.status.success() {
        Ok(())
    } else {
        let error = String::from_utf8_lossy(&output.stderr);
        Err(format!("{what} failed: {}", error.trim()))
    }
}

impl Fetch for System {
    fn download(&self, url: &str, dest: &Path) -> Result<(), String> {
        let mut command = quiet::command(system_tool("curl.exe"));
        command
            .args([
                "--location",
                "--fail",
                "--silent",
                "--show-error",
                "--output",
            ])
            .arg(dest)
            .arg(url);
        finish(command, "curl.exe")
    }

    fn unpack(&self, archive: &Path, member: &str, into: &Path) -> Result<(), String> {
        fs::create_dir_all(into).map_err(|e| format!("{}: {e}", into.display()))?;
        let mut command = quiet::command(system_tool("tar.exe"));
        command
            .arg("-xf")
            .arg(archive)
            .arg("-C")
            .arg(into)
            .arg(member);
        finish(command, "tar.exe")
    }
}

/// `atlas-ci tools`.
///
/// # Errors
/// A usage or manifest error.
pub fn run(repo: &Repo, args: &[String]) -> Result<Report, String> {
    run_with(repo, args, &System)
}

/// [`run`] with the transfer given.
///
/// # Errors
/// A usage or manifest error.
pub fn run_with(repo: &Repo, args: &[String], fetch: &dyn Fetch) -> Result<Report, String> {
    let word = args.first().map_or("status", String::as_str);
    if !matches!(word, "status" | "install") || args.len() > 1 {
        return Err("usage: atlas-ci tools [status|install]".to_string());
    }
    let tools = parse_manifest(&repo.read_text(MANIFEST)?)?;
    // An agent worktree uses the tools of its main checkout: a private `.tools/sccache` pointed a
    // slot at a cold cache of its own (CI-B, 2026-12-01).
    let home = crate::repo::main_checkout(repo.root()).unwrap_or_else(|| repo.root().to_path_buf());
    let mut report = Report::new();
    if home != repo.root() {
        report.note(format!(
            "a worktree: the tools live in the main checkout {}",
            home.display()
        ));
    }
    for tool in &tools {
        let place = format!("{TOOLS_DIR}/{}", tool.path);
        let head = format!("{} {}", tool.name, tool.version);
        if word == "install" {
            match install(&home, tool, fetch) {
                Ok(true) => report.note(format!("{head}: installed now ({place})")),
                Ok(false) => report.note(format!("{head}: already installed ({place})")),
                Err(why) => report.error(&format!("{head}: {why}")),
            }
            continue;
        }
        report.note(match state(&home, tool) {
            State::Installed => format!("{head}: installed ({place})"),
            State::Missing => format!("{head}: missing"),
            State::WrongHash => format!("{head}: wrong hash ({place})"),
        });
    }
    Ok(report)
}
