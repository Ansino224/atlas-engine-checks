//! `atlas-ci layers`: the crate layering rules
//! (`docs/design/foundations/repository-organization.md`, ADR 0024).
//!
//! The facts come from `cargo metadata --no-deps`; the rules are:
//! 1. every workspace crate (`atlas-*` and `example-*`) declares `[package.metadata.atlas]` with a
//!    tier and a family;
//! 2. a normal or build dependency on another Atlas crate never points to a higher tier (a
//!    dev-dependency on a higher tier is a warning);
//! 3. the lifecycle label is one of `experimental`, `preview` (with a `review_by` date that has not
//!    passed), `stable` or `deprecated` (with `removal_in` and `replaced_by`); a stable crate
//!    depends only on stable crates;
//! 4. a crate lives in the folder of its tier;
//! 5. every crate has its module document in `docs/modules`;
//! 6. no source file of a crate has more than 3000 lines (warning above 1500), and the runtime
//!    tiers 0 to 4 contain no `feature = "editor"`;
//! 7. every external entry of `[workspace.dependencies]` has a `## name` section in
//!    `docs/dependencies.md`.
//!
//! Lines are counted without the blank ones (as the script did, unlike `atlas-ci size`), and the
//! review date is compared with today's date in UTC.

use std::collections::BTreeMap;

use atlas_mcp::Json;

use crate::repo::Repo;
use crate::report::Report;

/// A source file above this many lines fails.
const LINE_LIMIT: usize = 3000; // fixed: the policy of the repository
/// A source file above this many lines warns.
const LINE_SOFT_CAP: usize = 1500; // fixed: the policy of the repository
/// The highest tier of the runtime (editor code is not allowed up to here).
const LAST_RUNTIME_TIER: i64 = 4; // fixed: tiers 0 to 4 are the runtime, see the repository layout
/// The lifecycle labels.
const STATUSES: [&str; 4] = ["experimental", "preview", "stable", "deprecated"]; // fixed: the lifecycle of the style guide

/// The folder each tier lives in.
pub fn folder_of_tier(tier: i64) -> Option<&'static str> {
    Some(match tier {
        0 => "crates/core/",
        1 => "crates/platform/",
        2 => "crates/services/",
        3 => "crates/framework/",
        4 => "crates/runtime/",
        5 => "crates/tools/",
        6 => "packages/",
        9 => "examples/",
        _ => return None,
    })
}

/// A calendar date.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Date {
    /// Year.
    pub year: i32,
    /// Month, 1 to 12.
    pub month: u32,
    /// Day of the month, 1 to 31.
    pub day: u32,
}

impl Date {
    /// Parses `yyyy-MM-dd` exactly (four digits, two digits, two digits, a real date).
    pub fn parse(text: &str) -> Option<Self> {
        let bytes = text.as_bytes();
        if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
            return None;
        }
        if !bytes
            .iter()
            .enumerate()
            .all(|(i, b)| i == 4 || i == 7 || b.is_ascii_digit())
        {
            return None;
        }
        let year: i32 = text[0..4].parse().ok()?;
        let month: u32 = text[5..7].parse().ok()?;
        let day: u32 = text[8..10].parse().ok()?;
        let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
        let days = match month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 if leap => 29,
            2 => 28,
            _ => return None,
        };
        (day >= 1 && day <= days).then_some(Self { year, month, day })
    }

    /// Days since 1970-01-01 (the inverse of [`Date::from_days`]).
    pub fn to_days(self) -> i64 {
        let year = i64::from(self.year) - i64::from(self.month <= 2);
        let era = year.div_euclid(400);
        let year_of_era = year.rem_euclid(400);
        let shifted_month = (i64::from(self.month) + 9) % 12; // fixed: March is month 0 of the civil-days algorithm
        let day_of_year = (153 * shifted_month + 2) / 5 + i64::from(self.day) - 1;
        let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
        era * 146_097 + day_of_era - 719_468
    }

    /// Today's date in UTC.
    pub fn today() -> Self {
        let seconds = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        Self::from_days(i64::try_from(seconds / 86_400).unwrap_or(0))
    }

    /// The date `days` after 1970-01-01 (the civil-from-days algorithm).
    pub fn from_days(days: i64) -> Self {
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let day_of_era = z.rem_euclid(146_097);
        let year_of_era =
            (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
        let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
        let shifted_month = (5 * day_of_year + 2) / 153;
        let day = (day_of_year - (153 * shifted_month + 2) / 5 + 1) as u32;
        let month = if shifted_month < 10 {
            shifted_month + 3
        } else {
            shifted_month - 9
        } as u32;
        let year = (year_of_era + era * 400) as i32 + i32::from(month <= 2);
        Self { year, month, day }
    }
}

/// A dependency as `cargo metadata` lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dep {
    /// The crate name.
    pub name: String,
    /// `None` for a normal dependency, otherwise `dev` or `build`.
    pub kind: Option<String>,
}

/// A workspace package with the `[package.metadata.atlas]` fields.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Package {
    /// Crate name.
    pub name: String,
    /// Path of `Cargo.toml` relative to the repository, with `/`.
    pub manifest: String,
    /// `tier`, if declared.
    pub tier: Option<i64>,
    /// `family`, empty if missing.
    pub family: String,
    /// `status`, empty if missing.
    pub status: String,
    /// `review_by`, empty if missing.
    pub review_by: String,
    /// `removal_in`, empty if missing.
    pub removal_in: String,
    /// `replaced_by`, empty if missing.
    pub replaced_by: String,
    /// Direct dependencies.
    pub deps: Vec<Dep>,
}

fn text_of(json: Option<&Json>) -> String {
    match json {
        Some(Json::Str(text)) => text.clone(),
        Some(Json::Int(number)) => number.to_string(),
        _ => String::new(),
    }
}

/// Reads the packages out of the text `cargo metadata --format-version 1 --no-deps` prints.
/// `root` is the repository root as cargo prints it (used to make manifest paths relative).
///
/// # Errors
/// The JSON is invalid or has no `packages` list.
pub fn parse_metadata(json: &str, root: &str) -> Result<Vec<Package>, String> {
    let value =
        atlas_mcp::parse(json).map_err(|error| format!("cannot read cargo metadata: {error:?}"))?;
    let Some(Json::Array(packages)) = value.get("packages") else {
        return Err("cargo metadata has no packages".to_string());
    };
    let root = root.replace('\\', "/");
    let root = root.trim_end_matches('/');
    let mut result = Vec::new();
    for package in packages {
        let atlas = package.get("metadata").and_then(|m| m.get("atlas"));
        let field = |key: &str| text_of(atlas.and_then(|a| a.get(key)));
        let manifest_full = text_of(package.get("manifest_path")).replace('\\', "/");
        let manifest_full = manifest_full.strip_prefix("//?/").unwrap_or(&manifest_full);
        let manifest = match manifest_full.get(..root.len()) {
            Some(head) if head.eq_ignore_ascii_case(root) => manifest_full[root.len()..]
                .trim_start_matches('/')
                .to_string(),
            _ => manifest_full.to_string(),
        };
        let deps = match package.get("dependencies") {
            Some(Json::Array(list)) => list
                .iter()
                .map(|dep| Dep {
                    name: text_of(dep.get("name")),
                    kind: match dep.get("kind") {
                        Some(Json::Str(kind)) => Some(kind.clone()),
                        _ => None,
                    },
                })
                .collect(),
            _ => Vec::new(),
        };
        result.push(Package {
            name: text_of(package.get("name")),
            manifest,
            tier: match atlas.and_then(|a| a.get("tier")) {
                Some(Json::Int(tier)) => Some(*tier),
                _ => None,
            },
            family: field("family"),
            status: field("status"),
            review_by: field("review_by"),
            removal_in: field("removal_in"),
            replaced_by: field("replaced_by"),
            deps,
        });
    }
    Ok(result)
}

/// True when the text has `feature = "editor"` (any spacing around `=`).
pub fn mentions_editor_feature(text: &str) -> bool {
    text.match_indices("feature").any(|(i, word)| {
        text[i + word.len()..]
            .trim_start()
            .strip_prefix('=')
            .is_some_and(|rest| rest.trim_start().starts_with("\"editor\""))
    })
}

/// The names of the external entries of `[workspace.dependencies]` in a root manifest.
pub fn external_dependencies(manifest: &str) -> Vec<String> {
    let mut inside = false;
    let mut names = Vec::new();
    for line in manifest.lines() {
        if line.starts_with('[') {
            inside = line.trim_end() == "[workspace.dependencies]";
            continue;
        }
        if !inside {
            continue;
        }
        let name: String = line
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
            .collect();
        if name.is_empty() || !line[name.len()..].trim_start().starts_with('=') {
            continue;
        }
        if !name.starts_with("atlas-") {
            names.push(name);
        }
    }
    names
}

/// Runs the rules on already-read packages.
///
/// # Errors
/// A message that says why the check could not run.
#[expect(
    clippy::too_many_lines,
    reason = "the rules are listed one after another and read top to bottom"
)]
pub fn check_packages(repo: &Repo, packages: &[Package], today: Date) -> Result<Report, String> {
    let ours: BTreeMap<&str, &Package> = packages
        .iter()
        .filter(|p| p.name.starts_with("atlas-") || p.name.starts_with("example-"))
        .map(|p| (p.name.as_str(), p))
        .collect();
    let tier_of = |p: &Package| if p.family.is_empty() { None } else { p.tier };
    let mut violations: Vec<String> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();

    for (name, package) in &ours {
        let Some(tier) = tier_of(package) else {
            violations.push(format!(
                "{name} : missing [package.metadata.atlas] tier/family"
            ));
            continue;
        };
        for dep in &package.deps {
            let Some(target) = ours.get(dep.name.as_str()) else {
                continue;
            };
            let Some(dep_tier) = tier_of(target) else {
                continue;
            };
            if dep_tier <= tier {
                continue;
            }
            if dep.kind.is_none() || dep.kind.as_deref() == Some("build") {
                violations.push(format!(
                    "{name} (tier {tier}) depends upward on {} (tier {dep_tier})",
                    dep.name
                ));
            } else {
                warnings.push(format!(
                    "{name} (tier {tier}) has a dev-dependency on higher tier {} (tier {dep_tier})",
                    dep.name
                ));
            }
        }
        if !STATUSES.contains(&package.status.as_str()) {
            violations.push(format!(
                "{name} : status must be one of {}, got '{}'",
                STATUSES.join(", "),
                package.status
            ));
        } else if package.status == "preview" {
            match Date::parse(&package.review_by) {
                None => violations.push(format!(
                    "{name} : a preview crate needs review_by = 'YYYY-MM-DD'"
                )),
                Some(date) if date < today => violations.push(format!(
                    "{name} : review_by {} has passed: promote, extend with a reason, or remove",
                    package.review_by
                )),
                Some(_) => {}
            }
        } else if package.status == "deprecated"
            && (package.removal_in.is_empty() || package.replaced_by.is_empty())
        {
            violations.push(format!(
                "{name} : a deprecated crate needs removal_in and replaced_by"
            ));
        }
        if package.status == "stable" {
            for dep in &package.deps {
                if dep.kind.is_none() {
                    if let Some(target) = ours.get(dep.name.as_str()) {
                        if target.status != "stable" {
                            violations.push(format!(
                                "{name} (stable) depends on {} which is {}",
                                dep.name, target.status
                            ));
                        }
                    }
                }
            }
        }
        let expected = folder_of_tier(tier);
        if !expected.is_some_and(|folder| package.manifest.starts_with(folder)) {
            violations.push(format!(
                "{name} (tier {tier}) lives in '{}' but tier {tier} crates belong under '{}'",
                package.manifest,
                expected.unwrap_or("")
            ));
        }
        if !repo.exists(&format!("docs/modules/{name}.md")) {
            violations.push(format!("{name} : missing docs/modules/{name}.md"));
        }
        let folder = package.manifest.rsplit_once('/').map_or("", |(f, _)| f);
        for rel in repo.files_with_extension(&[folder], &["rs"]) {
            let text = repo.read_text(&rel)?;
            let lines = text.lines().filter(|line| !line.trim().is_empty()).count();
            if lines > LINE_LIMIT {
                violations.push(format!("{rel} : {lines} lines (limit {LINE_LIMIT})"));
            } else if lines > LINE_SOFT_CAP {
                warnings.push(format!("{rel} : {lines} lines (soft cap {LINE_SOFT_CAP})"));
            }
            if tier <= LAST_RUNTIME_TIER && mentions_editor_feature(&text) {
                violations.push(format!(
                    "{rel} : cfg(feature = \"editor\") is not allowed in tiers 0-4"
                ));
            }
        }
    }

    let manifest = repo.read_text("Cargo.toml")?;
    let ledger = repo.read_text("docs/dependencies.md")?;
    for dep in external_dependencies(&manifest) {
        let has_section = ledger.lines().any(|line| {
            line.strip_prefix("## ")
                .is_some_and(|rest| rest.trim_end() == dep)
        });
        if !has_section {
            violations.push(format!(
                "docs/dependencies.md : no section for external dependency '{dep}'"
            ));
        }
    }

    let mut report = Report::new();
    for warning in &warnings {
        report.warn(warning);
    }
    if violations.is_empty() {
        report.note(format!(
            "layers OK ({} crates, {} warnings)",
            ours.len(),
            warnings.len()
        ));
    } else {
        report.finding("layer check FAILED:");
        for violation in &violations {
            report.finding(format!("  - {violation}"));
        }
    }
    Ok(report)
}

/// The text `cargo metadata --no-deps` prints.
///
/// # Errors
/// `cargo metadata` cannot run or fails.
pub fn metadata_text(repo: &Repo) -> Result<String, String> {
    let output = crate::quiet::command("cargo")
        .args(["metadata", "--format-version", "1", "--no-deps"])
        .current_dir(repo.root())
        .output()
        .map_err(|error| format!("cannot run cargo: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "cargo metadata failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Reads the workspace packages with `cargo metadata --no-deps`.
///
/// # Errors
/// `cargo metadata` cannot run or prints something that is not metadata.
pub fn load_packages(repo: &Repo) -> Result<Vec<Package>, String> {
    parse_metadata(&metadata_text(repo)?, &repo.root().to_string_lossy())
}

/// Runs the check on the real repository.
///
/// # Errors
/// `cargo metadata` fails (see [`load_packages`]) or a file cannot be read.
pub fn check(repo: &Repo) -> Result<Report, String> {
    check_packages(repo, &load_packages(repo)?, Date::today())
}

/// The command entry point.
///
/// # Errors
/// See [`check`].
pub fn run(repo: &Repo, _args: &[String]) -> Result<Report, String> {
    check(repo)
}
