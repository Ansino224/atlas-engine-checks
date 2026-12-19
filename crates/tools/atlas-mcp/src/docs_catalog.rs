//! The crate catalog (from `Cargo.toml` metadata and the module documents) and the settings
//! reference read as data. Both are read-only views over files.

use std::fs;
use std::path::Path;

use atlas_core::{err, Result};

use crate::docs_fs::DocsRoot;
use crate::errors::{DOC_IO, DOC_NOT_FOUND};

// fixed: safety limit of the read-only docs server, not a project setting
const MAX_MANIFEST: usize = 64 << 10;

/// What a crate manifest says about the crate.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Manifest {
    /// `[package] name`.
    pub name: Option<String>,
    /// `[package.metadata.atlas] tier`.
    pub tier: Option<u32>,
    /// `[package.metadata.atlas] family`.
    pub family: Option<String>,
    /// `[package.metadata.atlas] status`.
    pub status: Option<String>,
}

/// One workspace crate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CrateInfo {
    /// Package name.
    pub name: String,
    /// Layer number.
    pub tier: Option<u32>,
    /// Family label.
    pub family: Option<String>,
    /// Lifecycle label.
    pub status: Option<String>,
    /// Folder relative to the workspace, with forward slashes.
    pub dir: String,
    /// Path of its module document relative to the documentation folder.
    pub module: Option<String>,
}

fn value_of(raw: &str) -> String {
    let raw = raw.trim();
    for quote in ['"', '\''] {
        if let Some(rest) = raw.strip_prefix(quote) {
            return rest.split(quote).next().unwrap_or("").to_owned();
        }
    }
    raw.split('#').next().unwrap_or("").trim().to_owned()
}

/// Reads the few manifest fields the catalog needs (not a general TOML reader).
#[must_use]
pub fn parse_manifest(text: &str) -> Manifest {
    let mut manifest = Manifest::default();
    let mut section = "";
    for line in text.lines() {
        let line = line.trim();
        if let Some(header) = line.strip_prefix('[') {
            section = header.trim_end_matches(']').trim();
            continue;
        }
        let Some((key, raw)) = line.split_once('=') else {
            continue;
        };
        let (key, value) = (key.trim(), value_of(raw));
        match (section, key) {
            ("package", "name") => manifest.name = Some(value),
            ("package.metadata.atlas", "tier") => manifest.tier = value.parse().ok(),
            ("package.metadata.atlas", "family") => manifest.family = Some(value),
            ("package.metadata.atlas", "status") => manifest.status = Some(value),
            _ => {}
        }
    }
    manifest
}

fn subdirs(dir: &Path) -> Vec<std::path::PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<_> = entries
        .filter_map(std::result::Result::ok)
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.path())
        .collect();
    out.sort();
    out
}

/// Lists the workspace crates found next to the documentation folder
/// (`crates/*/*`, `examples/*` and `packages/*`), sorted by name.
///
/// # Errors
/// `ATL-MCP-0005` if the folder above the documentation has no `Cargo.toml`, `ATL-MCP-0006`
/// if a manifest cannot be read.
pub fn crates(docs: &DocsRoot) -> Result<Vec<CrateInfo>> {
    let workspace = docs.root().parent().unwrap_or(docs.root());
    if !workspace.join("Cargo.toml").is_file() {
        return Err(err!(
            DOC_NOT_FOUND,
            what = "a workspace Cargo.toml above the documentation folder"
        ));
    }
    let mut folders = Vec::new();
    for tier in subdirs(&workspace.join("crates")) {
        folders.extend(subdirs(&tier));
    }
    folders.extend(subdirs(&workspace.join("examples")));
    folders.extend(subdirs(&workspace.join("packages")));
    let mut out = Vec::new();
    for folder in folders {
        let manifest_path = folder.join("Cargo.toml");
        if !manifest_path.is_file() {
            continue;
        }
        let bytes = fs::read(&manifest_path).map_err(|e| {
            err!(
                DOC_IO,
                path = manifest_path.display().to_string(),
                detail = e.to_string()
            )
        })?;
        let text = String::from_utf8_lossy(&bytes[..bytes.len().min(MAX_MANIFEST)]).into_owned();
        let manifest = parse_manifest(&text);
        let Some(name) = manifest.name else {
            continue;
        };
        let module = format!("modules/{name}.md");
        let has_module = docs.resolve(&module).is_ok();
        let dir = folder
            .strip_prefix(workspace)
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        out.push(CrateInfo {
            name,
            tier: manifest.tier,
            family: manifest.family,
            status: manifest.status,
            dir,
            module: has_module.then_some(module),
        });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

/// One row of the settings reference.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Setting {
    /// The `##` heading the table is under.
    pub group: String,
    /// The setting key.
    pub key: String,
    /// The other columns, `(name, value)`, named after the first word of the header.
    pub fields: Vec<(String, String)>,
}

/// Splits a Markdown table row into trimmed cells; `\|` is a literal bar.
#[must_use]
pub fn split_row(line: &str) -> Vec<String> {
    let line = line.trim();
    let line = line.strip_prefix('|').unwrap_or(line);
    let line = line.strip_suffix('|').unwrap_or(line);
    let mut cells = Vec::new();
    let mut cell = String::new();
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' && chars.peek() == Some(&'|') {
            cell.push('|');
            chars.next();
        } else if c == '|' {
            cells.push(cell.trim().to_owned());
            cell.clear();
        } else {
            cell.push(c);
        }
    }
    cells.push(cell.trim().to_owned());
    cells
}

fn is_separator(line: &str) -> bool {
    let line = line.trim();
    line.starts_with('|')
        && line.contains('-')
        && line.chars().all(|c| matches!(c, '|' | '-' | ':' | ' '))
}

fn unquote(cell: &str) -> String {
    cell.strip_prefix('`')
        .and_then(|c| c.strip_suffix('`'))
        .unwrap_or(cell)
        .to_owned()
}

/// Reads every table of the settings reference (`## group`, then a table whose first column is
/// the key).
#[must_use]
pub fn parse_settings(body: &str) -> Vec<Setting> {
    let lines: Vec<&str> = body.lines().collect();
    let mut out = Vec::new();
    let mut group = String::new();
    let mut header: Vec<String> = Vec::new();
    let mut in_rows = false;
    for (i, line) in lines.iter().enumerate() {
        if let Some(name) = line.strip_prefix("## ") {
            name.trim().clone_into(&mut group);
            in_rows = false;
        } else if is_separator(line) {
            in_rows = true;
        } else if line.trim_start().starts_with('|') {
            if !in_rows {
                if lines.get(i + 1).is_some_and(|next| is_separator(next)) {
                    header = split_row(line)
                        .iter()
                        .map(|h| {
                            h.split_whitespace()
                                .next()
                                .unwrap_or("")
                                .to_ascii_lowercase()
                        })
                        .collect();
                }
                continue;
            }
            let cells = split_row(line);
            let Some(key) = cells.first() else {
                continue;
            };
            let fields = header
                .iter()
                .zip(&cells)
                .skip(1)
                .map(|(name, value)| (name.clone(), unquote(value)))
                .collect();
            out.push(Setting {
                group: group.clone(),
                key: unquote(key),
                fields,
            });
        } else {
            in_rows = false;
        }
    }
    out
}

/// Picks settings by exact key or by group; with neither, all of them.
///
/// # Errors
/// `ATL-MCP-0005` if nothing matches.
pub fn settings_of<'a>(
    all: &'a [Setting],
    key: Option<&str>,
    group: Option<&str>,
) -> Result<Vec<&'a Setting>> {
    let picked: Vec<&Setting> = all
        .iter()
        .filter(|s| key.is_none_or(|k| s.key == k) && group.is_none_or(|g| s.group == g))
        .collect();
    if picked.is_empty() && (key.is_some() || group.is_some()) {
        let what = key.or(group).unwrap_or("");
        return Err(err!(
            DOC_NOT_FOUND,
            what = format!("the setting or group {what:?}")
        ));
    }
    Ok(picked)
}
