//! What an export says it did: [`ExportReport`], the lines `atlas export` prints and the value
//! `project.export` returns.

use std::path::PathBuf;

use atlas_assets::EntryKind;
use atlas_project::{BuildProfile, ExportTarget};
use atlas_reflect::Value;

use crate::export_content::NotShown;

/// How the executable of an export is made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    /// The engine's prebuilt runner, renamed: no compiler.
    Prebuilt,
    /// The project's own binary, built in release with the developer's cargo.
    Native,
}

impl Method {
    /// The words of the report.
    #[must_use]
    pub fn describe(self) -> &'static str {
        match self {
            Self::Prebuilt => "prebuilt runner",
            Self::Native => "native build (needs a Rust compiler)",
        }
    }
}

/// What a verified export ran to: the same as its project folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Verified {
    /// The ticks of both runs.
    pub ticks: u64,
    /// The result hash of both.
    pub result: String,
}

/// What an export wrote.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExportReport {
    /// The preset's name.
    pub preset: String,
    /// The target.
    pub target: ExportTarget,
    /// The profile the executable was built with; `None` when its folder does not say.
    pub profile: Option<BuildProfile>,
    /// The profile the preset asks for.
    pub preset_profile: BuildProfile,
    /// Whether the third-party notices were written.
    pub notices: bool,
    /// How the executable was made.
    pub method: Method,
    /// The output folder.
    pub out: PathBuf,
    /// Every file written and its size in bytes, sorted by name.
    pub files: Vec<(String, u64)>,
    /// Every entry of the pack besides its manifest, with its kind and size, sorted by path.
    pub entries: Vec<(String, EntryKind, u64)>,
    /// The imported products of the pack and the first place that asks for each, sorted by entry.
    pub products: Vec<(String, String)>,
    /// The files the runner does not show, by path.
    pub not_shown: Vec<NotShown>,
    /// What `--verify` found; `None` when it was not asked for.
    pub verified: Option<Verified>,
    /// What gives the project an id when it has none ([`atlas_project::Manifest::missing_id`]).
    pub missing_id: Option<String>,
    /// Why the executable is not fit to ship ([`shipped::faults`](crate::shipped::faults)).
    pub faults: Vec<String>,
    /// What the signing command printed when the executable was signed; `None` when it was not.
    pub signed: Option<Vec<String>>,
    /// Content files nothing reaches, sorted: not packed.
    pub unused: Vec<String>,
    /// The cache folder of the build (outside the project).
    pub cache: PathBuf,
}

/// The name of a pack entry's kind in the report.
fn kind_name(kind: EntryKind) -> &'static str {
    match kind {
        EntryKind::Scene => "scene",
        EntryKind::Document => "document",
        EntryKind::Script => "script",
        EntryKind::Texture => "texture",
        EntryKind::Mesh => "mesh",
        EntryKind::Sound => "sound",
        EntryKind::Font => "font",
        EntryKind::Other => "other",
        EntryKind::Model => "model",
        EntryKind::Picture => "picture",
        EntryKind::Skeleton => "skeleton",
        EntryKind::Clip => "clip",
        EntryKind::CookedSound => "cooked sound",
        EntryKind::CookedScene => "cooked scene",
    }
}

impl ExportReport {
    /// The size of everything written.
    #[must_use]
    pub fn total_bytes(&self) -> u64 {
        self.files.iter().map(|(_, size)| size).sum()
    }

    /// The pack by entry kind: the kind, the number of entries and their bytes, in kind order.
    #[must_use]
    pub fn pack_by_kind(&self) -> Vec<(EntryKind, usize, u64)> {
        let mut out: Vec<(EntryKind, usize, u64)> = Vec::new();
        for (_, kind, size) in &self.entries {
            match out.iter_mut().find(|(k, _, _)| k == kind) {
                Some(row) => {
                    row.1 += 1;
                    row.2 += size;
                }
                None => out.push((*kind, 1, *size)),
            }
        }
        out.sort_by_key(|(kind, _, _)| kind.code());
        out
    }

    /// The name of [`ExportReport::profile`] (`unknown` without one).
    fn profile_name(&self) -> &'static str {
        self.profile.map_or("unknown", BuildProfile::key)
    }

    /// What the person must know about this export, one line each: an executable whose profile is
    /// not the preset's, one that is not fit to ship, a project without an id, a
    /// target not run on its machine, each file the runner does not show, a verified run, and notices left out.
    #[must_use]
    pub fn notes(&self) -> Vec<String> {
        let mut notes = Vec::new();
        if self.profile != Some(self.preset_profile) {
            notes.push(format!(
                "warning: the preset asks for {}; the profile of the executable is {}",
                self.preset_profile.key(),
                self.profile_name()
            ));
        }
        if !self.faults.is_empty() {
            notes.push(format!(
                "warning: the executable is not fit to ship: {}",
                self.faults.join("; ")
            ));
        }
        if let Some(fields) = &self.missing_id {
            notes.push(format!(
                "warning: the project has no id, so a game of another project with its name shares its folder of saves on a player's computer; write this in project.atl once and never change it (the saves made so far are found by old_name): {fields}"
            ));
        }
        for file in &self.not_shown {
            notes.push(format!("warning: {}", file.warning()));
        }
        if crate::shipped::target(self.target).is_ok_and(|t| !t.run_on_its_machine) {
            notes.push(format!(
                "note: a {} game is checked in its file but not run: no export of it has run on its machine yet (L-cli-38)",
                self.target.key()
            ));
        }
        if let Some(output) = &self.signed {
            notes.push(format!(
                "signed with the command of {}",
                crate::sign::SIGN_VARIABLE
            ));
            notes.extend(output.iter().map(|line| format!("signing: {line}")));
        }
        if let Some(verified) = &self.verified {
            notes.push(format!(
                "verified: {} ticks, result {}, as the project",
                verified.ticks, verified.result
            ));
        }
        if !self.notices {
            notes.push(
                "third-party notices not included: a game that is distributed needs them (--notices, or notices: true in the preset)"
                    .to_owned(),
            );
        }
        notes
    }

    /// The lines `atlas export` prints: the preset and method, each file, the pack by kind, the
    /// unused files, the notes and the total.
    #[must_use]
    pub fn lines(&self) -> Vec<String> {
        let mut lines = vec![format!(
            "atlas export: preset `{}`, {} {}, {}",
            self.preset,
            self.target.key(),
            self.profile_name(),
            self.method.describe()
        )];
        for (name, size) in &self.files {
            lines.push(format!("atlas export: {name} {size} bytes"));
        }
        for (kind, count, size) in self.pack_by_kind() {
            lines.push(format!(
                "atlas export: pack {} {count} files {size} bytes",
                kind_name(kind)
            ));
        }
        for (entry, reason) in &self.products {
            lines.push(format!("atlas export: product {entry} for {reason}"));
        }
        for path in &self.unused {
            lines.push(format!("atlas export: unused {path}"));
        }
        for note in self.notes() {
            lines.push(format!("atlas export: {note}"));
        }
        lines.push(format!(
            "atlas export: {} files, {} bytes in {}",
            self.files.len(),
            self.total_bytes(),
            self.out.display()
        ));
        lines
    }
}

fn int(n: u64) -> Value {
    Value::Int(i64::try_from(n).unwrap_or(i64::MAX))
}

fn text(s: &str) -> Value {
    Value::Str(s.to_owned())
}

/// The report as the result of `project.export`.
#[must_use]
pub fn export_value(report: &ExportReport) -> Value {
    let files = report
        .files
        .iter()
        .map(|(name, size)| {
            Value::Struct(vec![
                ("name".into(), text(name)),
                ("size".into(), int(*size)),
            ])
        })
        .collect();
    let pack = report
        .entries
        .iter()
        .map(|(path, kind, size)| {
            Value::Struct(vec![
                ("path".into(), text(path)),
                ("kind".into(), text(kind_name(*kind))),
                ("size".into(), int(*size)),
            ])
        })
        .collect();
    let products = report
        .products
        .iter()
        .map(|(entry, reason)| {
            Value::Struct(vec![
                ("path".into(), text(entry)),
                ("reason".into(), text(reason)),
            ])
        })
        .collect();
    Value::Struct(vec![
        ("preset".into(), text(&report.preset)),
        ("target".into(), text(report.target.key())),
        ("profile".into(), text(report.profile_name())),
        ("preset_profile".into(), text(report.preset_profile.key())),
        ("notices".into(), Value::Bool(report.notices)),
        (
            "notes".into(),
            Value::List(report.notes().iter().map(|n| text(n)).collect()),
        ),
        ("method".into(), text(report.method.describe())),
        ("out".into(), text(&report.out.to_string_lossy())),
        ("files".into(), Value::List(files)),
        ("pack".into(), Value::List(pack)),
        ("products".into(), Value::List(products)),
        (
            "unused".into(),
            Value::List(report.unused.iter().map(|u| text(u)).collect()),
        ),
        ("total".into(), int(report.total_bytes())),
    ])
}
