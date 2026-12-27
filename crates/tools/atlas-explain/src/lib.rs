//! The error code registry as a whole: every crate registers its codes with
//! `define_errors!`; this crate gathers them, checks them together, explains one code offline and
//! generates the reference page ([ADR 0022](../../../../docs/adr/0022-structured-diagnostics.md)).
//!
//! `atlas-explain ATL-RENDER-0003` prints the explanation of a code, `--markdown` prints the
//! generated reference (checked into `docs/reference/error-codes.md`; CI fails when it is stale),
//! and `--check` runs the cross-crate rules: valid registries, no code defined twice, no active
//! code that was retired, and a hint for every code a user can act on.

use std::fmt::Write as _;

use atlas_core::{validate_registry, ErrorCode, ErrorInfo, Kind, Severity};

mod samples;
pub use samples::{samples, Sample, NO_SAMPLE, SAMPLE_GROUPS, TODO_SAMPLE};

/// The text of the files with the sample programs (the pages copy the bodies from them).
const SAMPLES_SOURCES: &[&str] = &[
    include_str!("samples.rs"),
    include_str!("samples/programs_a.rs"),
    include_str!("samples/programs_anim.rs"),
    include_str!("samples/programs_ats.rs"),
    include_str!("samples/programs_b.rs"),
    include_str!("samples/programs_c.rs"),
    include_str!("samples/programs_capi.rs"),
    include_str!("samples/programs_d.rs"),
    include_str!("samples/programs_e.rs"),
    include_str!("samples/programs_export.rs"),
    include_str!("samples/programs_f.rs"),
    include_str!("samples/programs_g.rs"),
    include_str!("samples/programs_group.rs"),
    include_str!("samples/programs_h.rs"),
    include_str!("samples/programs_audio.rs"),
    include_str!("samples/programs_i.rs"),
    include_str!("samples/programs_install.rs"),
    include_str!("samples/programs_level.rs"),
    include_str!("samples/programs_lua.rs"),
    include_str!("samples/programs_save.rs"),
    include_str!("samples/programs_mcp.rs"),
    include_str!("samples/programs_nav.rs"),
    include_str!("samples/programs_net.rs"),
    include_str!("samples/programs_pack.rs"),
    include_str!("samples/programs_platform.rs"),
    include_str!("samples/programs_scene.rs"),
    include_str!("samples/programs_shader.rs"),
    include_str!("samples/programs_test.rs"),
];

/// Every registry of the workspace, by crate name. A crate that defines codes must be listed
/// here (the check below counts the `errors` modules it knows about).
#[must_use]
pub fn registries() -> Vec<(&'static str, &'static [ErrorInfo])> {
    vec![
        ("atlas-anim", atlas_anim::errors::REGISTRY),
        ("atlas-assets", atlas_assets::errors::REGISTRY),
        ("atlas-audio", atlas_audio::errors::REGISTRY),
        ("atlas-camera", atlas_camera::errors::REGISTRY),
        ("atlas-capi", atlas_capi::errors::REGISTRY),
        ("atlas-cli", atlas_cli::errors::REGISTRY),
        ("atlas-collision", atlas_collision::errors::REGISTRY),
        ("atlas-command", atlas_command::errors::REGISTRY),
        ("atlas-config", atlas_config::errors::REGISTRY),
        ("atlas-core", atlas_core::errors::REGISTRY),
        ("atlas-determinism", atlas_determinism::errors::REGISTRY),
        ("atlas-ecs", atlas_ecs::errors::REGISTRY),
        ("atlas-format", atlas_format::errors::REGISTRY),
        ("atlas-handles", atlas_handles::errors::REGISTRY),
        ("atlas-history", atlas_history::errors::REGISTRY),
        ("atlas-image", atlas_image::errors::REGISTRY),
        ("atlas-import", atlas_import::errors::REGISTRY),
        ("atlas-input", atlas_input::errors::REGISTRY),
        ("atlas-install", atlas_install::errors::REGISTRY),
        ("atlas-l10n", atlas_l10n::errors::REGISTRY),
        ("atlas-mcp", atlas_mcp::errors::REGISTRY),
        ("atlas-nav", atlas_nav::errors::REGISTRY),
        ("atlas-net", atlas_net::errors::REGISTRY),
        ("atlas-physics", atlas_physics::errors::REGISTRY),
        ("atlas-platform", atlas_platform::errors::REGISTRY),
        ("atlas-profile", atlas_profile::errors::REGISTRY),
        ("atlas-project", atlas_project::errors::REGISTRY),
        ("atlas-render", atlas_render::errors::REGISTRY),
        ("atlas-replay", atlas_replay::errors::REGISTRY),
        ("atlas-save", atlas_save::errors::REGISTRY),
        ("atlas-scene", atlas_scene::errors::REGISTRY),
        ("atlas-scene-render", atlas_scene_render::errors::REGISTRY),
        ("atlas-shader", atlas_shader::errors::REGISTRY),
        ("atlas-script", atlas_script::errors::REGISTRY),
        ("atlas-script-as", atlas_script_as::errors::REGISTRY),
        ("atlas-script-ats", atlas_script_ats::errors::REGISTRY),
        ("atlas-script-lua", atlas_script_lua::errors::REGISTRY),
        ("atlas-script-native", atlas_script_native::errors::REGISTRY),
        ("atlas-rhi", atlas_rhi::errors::REGISTRY),
        ("atlas-sim", atlas_sim::errors::REGISTRY),
        ("atlas-spatial", atlas_spatial::errors::REGISTRY),
        ("atlas-spline", atlas_spline::errors::REGISTRY),
        ("atlas-studio", atlas_studio::errors::REGISTRY),
        ("atlas-test", atlas_test::errors::REGISTRY),
        ("atlas-text", atlas_text::errors::REGISTRY),
        ("atlas-ui", atlas_ui::errors::REGISTRY),
        ("atlas-ui-runtime", atlas_ui_runtime::errors::REGISTRY),
        ("atlas-ui-style", atlas_ui_style::errors::REGISTRY),
        ("atlas-vm", atlas_vm::errors::REGISTRY),
        ("atlas-wire", atlas_wire::errors::REGISTRY),
    ]
}

/// A code with the crate that defines it.
#[derive(Clone, Copy, Debug)]
pub struct Entry {
    /// The crate.
    pub krate: &'static str,
    /// The registry entry.
    pub info: ErrorInfo,
}

/// Every code, sorted by code.
#[must_use]
pub fn entries(registries: &[(&'static str, &'static [ErrorInfo])]) -> Vec<Entry> {
    let mut all: Vec<Entry> = registries
        .iter()
        .flat_map(|(krate, list)| list.iter().map(move |info| Entry { krate, info: *info }))
        .collect();
    all.sort_by(|a, b| {
        (a.info.code.domain(), a.info.code.number())
            .cmp(&(b.info.code.domain(), b.info.code.number()))
    });
    all
}

fn severity_name(severity: Severity) -> &'static str {
    severity.name()
}

fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Bug => "bug in Atlas",
        Kind::Usage => "incorrect use",
        Kind::Content => "problem in content",
        Kind::Environment => "problem in the environment",
        Kind::External => "failure of an external dependency",
    }
}

/// Whether a code must carry a hint: one a user can act on. Bugs are reported, not fixed, and
/// informational notes need no remedy.
#[must_use]
pub fn needs_hint(info: &ErrorInfo) -> bool {
    info.kind != Kind::Bug && info.severity >= Severity::Warning
}

/// The cross-crate rules. Returns every problem found (empty when the registry is sound).
///
/// `retired` is the text of the list of retired codes: one code per line, `#` starts a comment.
#[must_use]
pub fn check(registries: &[(&'static str, &'static [ErrorInfo])], retired: &str) -> Vec<String> {
    let mut problems = Vec::new();
    for (krate, list) in registries {
        if let Err(problem) = validate_registry(list) {
            problems.push(format!("{krate}: {problem}"));
        }
    }
    let all = entries(registries);
    for pair in all.windows(2) {
        if pair[0].info.code == pair[1].info.code {
            problems.push(format!(
                "{} is defined by both {} and {}",
                pair[0].info.code, pair[0].krate, pair[1].krate
            ));
        }
    }
    for entry in &all {
        if needs_hint(&entry.info) && entry.info.hint.is_empty() {
            problems.push(format!(
                "{} ({}) has no hint: a user cannot act on it",
                entry.info.code, entry.krate
            ));
        }
    }
    for (number, line) in retired.lines().enumerate() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        match ErrorCode::parse(line) {
            Ok(code) => {
                if let Some(entry) = all.iter().find(|e| e.info.code == code) {
                    problems.push(format!(
                        "{code} was retired but {} defines it again",
                        entry.krate
                    ));
                }
            }
            Err(_) => problems.push(format!(
                "retired list, line {}: `{line}` is not a code",
                number + 1
            )),
        }
    }
    problems
}

/// The offline explanation of one code, or `None` if no crate defines it.
#[must_use]
pub fn explain(registries: &[(&'static str, &'static [ErrorInfo])], code: &str) -> Option<String> {
    let code = ErrorCode::parse(code).ok()?;
    let entry = entries(registries)
        .into_iter()
        .find(|e| e.info.code == code)?;
    let mut text = format!(
        "{}  ({}, {})\n  {}\n  defined in {}\n",
        entry.info.code,
        severity_name(entry.info.severity),
        kind_name(entry.info.kind),
        entry.info.message,
        entry.krate
    );
    if !entry.info.hint.is_empty() {
        let _ = write!(text, "\nWhat to do: {}\n", entry.info.hint);
    }
    Some(text)
}

/// The body of the sample function `function`, without its braces and indented to the left, or
/// `None` if the file has no such function.
#[must_use]
pub fn sample_source(function: &str) -> Option<String> {
    let header = format!("fn {function}() -> AtlasError {{");
    let shared = format!("pub(super) {header}");
    let mut lines = SAMPLES_SOURCES.iter().flat_map(|source| source.lines());
    lines.find(|line| *line == header || *line == shared)?;
    let body: Vec<&str> = lines.take_while(|line| *line != "}").collect();
    Some(
        body.iter()
            .map(|line| line.strip_prefix("    ").unwrap_or(line))
            .collect::<Vec<_>>()
            .join("\n"),
    )
}

/// The sample of a code, if there is one.
#[must_use]
pub fn sample_of(code: &str) -> Option<&'static Sample> {
    samples().find(|s| s.code == code)
}

/// The reason a code has no sample, if it is one of the exempt ones.
#[must_use]
pub fn exemption_of(code: &str) -> Option<&'static str> {
    NO_SAMPLE.iter().find(|(c, _)| *c == code).map(|(_, r)| *r)
}

/// How many codes have a compiled sample.
#[must_use]
pub fn sample_count(registries: &[(&'static str, &'static [ErrorInfo])]) -> usize {
    entries(registries)
        .iter()
        .filter(|e| sample_of(&e.info.code.to_string()).is_some())
        .count()
}

/// The page of every code as `(file name, text)`: the entry of the reference plus, when there is
/// one, the compiled sample with the message it really produces. Deterministic.
#[must_use]
pub fn pages(registries: &[(&'static str, &'static [ErrorInfo])]) -> Vec<(String, String)> {
    entries(registries)
        .iter()
        .map(|entry| {
            let code = entry.info.code.to_string();
            let mut page = format!(
                "# {code}\n\nGenerated by `atlas-explain --pages`; do not edit by hand.\n\n{}\n\n- Severity: {}\n- Kind: {}\n- Defined in: `{}`\n",
                entry.info.message,
                severity_name(entry.info.severity),
                kind_name(entry.info.kind),
                entry.krate
            );
            if !entry.info.hint.is_empty() {
                let _ = writeln!(page, "- What to do: {}", entry.info.hint);
            }
            if let Some(sample) = sample_of(&code) {
                let source = sample_source(sample.function).unwrap_or_default();
                let produced = sample.execute().to_diagnostic().message;
                let _ = write!(
                    page,
                    "\n## Example: {}\n\n```rust\n{source}\n```\n\n`.err().unwrap_or_else(unexpected)` takes the error the call is meant to return; `unexpected` is a helper of the test suite that makes the test fail if there was none.\n\nThe program ends with this error (the test suite runs it, so this text is what the engine really says):\n\n> {produced}\n",
                    sample.title
                );
            } else {
                let reason = exemption_of(&code).unwrap_or("no reason was recorded");
                let _ = write!(page, "\n## Example\n\nNo compiled example: {reason}.\n");
            }
            (format!("{code}.md"), page)
        })
        .collect()
}

/// The settings reference: the project's catalogue ([`atlas_project::settings_catalogue`], where
/// a system is added when it gets its settings) and the Studio's own settings, which belong to
/// the person, as Markdown. CI compares the result with `docs/reference/settings.md`.
///
/// # Errors
/// If two systems declare the same key or a default is invalid (the tests of this crate catch
/// both).
pub fn settings_reference() -> atlas_core::Result<String> {
    let mut config = atlas_project::settings_catalogue()?;
    config.register_system::<atlas_studio::history::settings::AutosaveSettings>()?;
    config.register_system::<atlas_studio::viewport::snap::Snap>()?;
    config.register_system::<atlas_studio::history::settings::GizmoSize>()?;
    config.register_system::<atlas_studio::history::settings::Sections>()?;
    Ok(atlas_project::settings_markdown(&config))
}

/// The reference page of every code, generated from the registries. Deterministic: the same
/// registries give the same bytes.
#[must_use]
pub fn markdown(registries: &[(&'static str, &'static [ErrorInfo])]) -> String {
    let all = entries(registries);
    let mut out = String::from(
        "# Error codes\n\n\
         Generated by `cargo run -p atlas-explain -- --markdown`; do not edit by hand. The source of\n\
         truth is the `define_errors!` list of each crate. `atlas-explain <code>` prints one entry\n\
         offline, and `atlas-explain --check` runs the cross-crate rules.\n\n",
    );
    let _ = write!(
        out,
        "{} codes in {} crates; {} have a compiled example on their own page in `docs/errors/codes`.\n\n",
        all.len(),
        registries.len(),
        sample_count(registries)
    );
    for entry in &all {
        let _ = write!(
            out,
            "## {}\n\n{}\n\n- Severity: {}\n- Kind: {}\n- Defined in: `{}`\n",
            entry.info.code,
            entry.info.message,
            severity_name(entry.info.severity),
            kind_name(entry.info.kind),
            entry.krate
        );
        if !entry.info.hint.is_empty() {
            let _ = writeln!(out, "- What to do: {}", entry.info.hint);
        }
        let _ = writeln!(
            out,
            "- Page: [{0}](../errors/codes/{0}.md)",
            entry.info.code
        );
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod split_tests;
#[cfg(test)]
mod tests;
