//! `atlas-ci formats`: every persisted format keeps loading its old files.
//!
//! The registry `docs/reference/formats.toml` lists one `[[format]]` per versioned file format:
//! `name`, `crate` (folder), `version_file` and `version_const` (where the current version is
//! written, relative to the crate) or a literal `version` for a format without a constant,
//! `oldest` (first readable version, default 1), `files` (the fixtures, relative to
//! `<crate>/tests/fixtures/formats/<name>/`, as `v<N>/<file>`), `test` (the name of the test that
//! loads them) and `header` (default true: a `//! atlas <type> <N>` first line must agree with
//! the folder). The check fails when a version has no fixture (a bump needs one), a registered
//! fixture is missing (deleted), a fixture is not registered, or the loading test does not exist.
//! Rule and upgrade notes: `docs/design/foundations/format-upgrades.md`.

use crate::repo::Repo;
use crate::report::Report;

/// The registry file.
const REGISTRY: &str = "docs/reference/formats.toml"; // fixed: the one home of the format list

/// One entry of the registry.
#[derive(Debug, Default)]
struct Format {
    name: String,
    crate_dir: String,
    version_file: String,
    version_const: String,
    version: Option<u32>,
    oldest: Option<u32>,
    files: Vec<String>,
    test: String,
    header: Option<bool>,
}

fn quoted(value: &str) -> Option<String> {
    let inner = value.strip_prefix('"')?.strip_suffix('"')?;
    Some(inner.to_string())
}

fn parse_registry(text: &str) -> Result<Vec<Format>, String> {
    let mut formats: Vec<Format> = Vec::new();
    for (at, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line == "[[format]]" {
            formats.push(Format::default());
            continue;
        }
        let place = format!("{REGISTRY}:{}", at + 1);
        let (key, value) = line
            .split_once('=')
            .map(|(k, v)| (k.trim(), v.trim()))
            .ok_or_else(|| format!("{place}: expected `key = value`"))?;
        let entry = formats
            .last_mut()
            .ok_or_else(|| format!("{place}: a key before the first [[format]]"))?;
        let text_value =
            || quoted(value).ok_or_else(|| format!("{place}: `{key}` must be a quoted text"));
        let number = || {
            value
                .parse::<u32>()
                .map_err(|_| format!("{place}: `{key}` must be a number"))
        };
        match key {
            "name" => entry.name = text_value()?,
            "crate" => entry.crate_dir = text_value()?,
            "version_file" => entry.version_file = text_value()?,
            "version_const" => entry.version_const = text_value()?,
            "test" => entry.test = text_value()?,
            "version" => entry.version = Some(number()?),
            "oldest" => entry.oldest = Some(number()?),
            "header" => entry.header = Some(value == "true"),
            "files" => {
                let inner = value
                    .strip_prefix('[')
                    .and_then(|v| v.strip_suffix(']'))
                    .ok_or_else(|| format!("{place}: `files` must be a one-line list"))?;
                for item in inner.split(',').map(str::trim).filter(|i| !i.is_empty()) {
                    entry.files.push(
                        quoted(item).ok_or_else(|| format!("{place}: a file must be quoted"))?,
                    );
                }
            }
            _ => return Err(format!("{place}: unknown key `{key}`")),
        }
    }
    Ok(formats)
}

/// The number of `const NAME: type = N;` in the source, if the constant is there.
fn const_value(source: &str, name: &str) -> Option<u32> {
    let marker = format!("const {name}:");
    source.lines().find_map(|line| {
        let rest = line.split_once(&marker)?.1;
        let value = rest.split_once('=')?.1.trim_start();
        let digits: String = value.chars().take_while(char::is_ascii_digit).collect();
        digits.parse().ok()
    })
}

/// The version a fixture header claims: `//! atlas <type> <N> ...`, if the first line is one.
fn header_version(text: &str) -> Option<u32> {
    let line = text.lines().next()?.strip_prefix("//! atlas ")?;
    line.split_whitespace().nth(1)?.parse().ok()
}

fn current_version(repo: &Repo, format: &Format) -> Result<u32, String> {
    if let Some(version) = format.version {
        return Ok(version);
    }
    let rel = format!("{}/{}", format.crate_dir, format.version_file);
    let source = repo.read_text(&rel)?;
    const_value(&source, &format.version_const).ok_or_else(|| {
        format!(
            "format {}: constant {} not found in {rel}",
            format.name, format.version_const
        )
    })
}

fn has_test(repo: &Repo, format: &Format) -> bool {
    let needle = format!("fn {}(", format.test);
    repo.files_with_extension(&[format.crate_dir.as_str()], &["rs"])
        .iter()
        .any(|rel| repo.read_text(rel).is_ok_and(|text| text.contains(&needle)))
}

fn check_format(repo: &Repo, format: &Format, report: &mut Report) -> usize {
    let name = &format.name;
    let before = report.lines().len();
    if name.is_empty() || format.crate_dir.is_empty() || format.test.is_empty() {
        report.finding(format!(
            "format entry {name:?}: name, crate and test are required"
        ));
        return 1;
    }
    let current = match current_version(repo, format) {
        Ok(version) => version,
        Err(message) => {
            report.finding(message);
            return 1;
        }
    };
    let oldest = format.oldest.unwrap_or(1);
    let folder = format!("{}/tests/fixtures/formats/{name}", format.crate_dir);
    for version in oldest..=current {
        let prefix = format!("v{version}/");
        if !format.files.iter().any(|f| f.starts_with(&prefix)) {
            report.finding(format!(
                "format {name}: version {version} has no fixture (a version needs a fixture in {folder}/v{version}/, a migration and a test)"
            ));
        }
    }
    for file in &format.files {
        let rel = format!("{folder}/{file}");
        if !repo.is_file(&rel) {
            report.finding(format!(
                "format {name}: fixture {file} is missing (fixtures are never deleted)"
            ));
            continue;
        }
        let version = file
            .strip_prefix('v')
            .and_then(|rest| rest.split('/').next())
            .and_then(|digits| digits.parse::<u32>().ok());
        if format.header.unwrap_or(true) {
            let claimed = repo.read_text(&rel).ok().and_then(|t| header_version(&t));
            if claimed.is_none() || claimed != version {
                report.finding(format!(
                    "format {name}: the header of fixture {file} does not name version {}",
                    version.map_or("?".to_string(), |v| v.to_string())
                ));
            }
        }
    }
    for rel in repo.files(&[folder.as_str()]) {
        let short = rel.strip_prefix(&format!("{folder}/")).unwrap_or(&rel);
        if !format.files.iter().any(|f| f == short) {
            report.finding(format!(
                "format {name}: fixture {short} is not in the registry ({REGISTRY})"
            ));
        }
    }
    if !has_test(repo, format) {
        report.finding(format!(
            "format {name}: no test named {} in {}",
            format.test, format.crate_dir
        ));
    }
    report.lines().len() - before
}

/// Runs the check on the repository.
///
/// # Errors
/// A message when the registry cannot be read or parsed.
pub fn run(repo: &Repo, _rest: &[String]) -> Result<Report, String> {
    let formats = parse_registry(&repo.read_text(REGISTRY)?)?;
    let mut report = Report::new();
    let mut findings = 0_usize;
    for format in &formats {
        findings += check_format(repo, format, &mut report);
    }
    report.note(format!(
        "formats: {} registered, {findings} findings",
        formats.len()
    ));
    Ok(report)
}
