//! Tests of the cross-crate registry rules, on small registries built for the purpose and on the
//! real one.

use atlas_core::{define_errors, ErrorInfo};

use crate::{check, entries, explain, markdown, registries, Entry};

mod alpha {
    use atlas_core::define_errors;
    define_errors! {
        ALPHA;
        BROKEN_FILE = "ALPHA", 1, Content, Error, "Broken file `{path}`", "Re-export it.";
        NOTE = "ALPHA", 2, Usage, Info, "Skipped `{what}`", "";
        INVARIANT = "ALPHA", 3, Bug, Error, "Invariant `{what}` broken", "";
    }
}

mod beta {
    use atlas_core::define_errors;
    define_errors! {
        BETA;
        OTHER = "BETA", 1, Usage, Error, "Bad `{x}`", "Fix `x`.";
        CLASH = "ALPHA", 1, Usage, Error, "Same number as BROKEN_FILE", "Pick a free number.";
        NO_HINT = "BETA", 2, Usage, Error, "Nothing to do here", "";
    }
}

define_errors! {
    OK_ONLY;
    FINE = "OKAY", 1, Usage, Error, "Fine `{x}`", "Do this.";
}

type Table = Vec<(&'static str, &'static [ErrorInfo])>;

fn good() -> Table {
    vec![("alpha", alpha::ALPHA), ("okay", OK_ONLY)]
}

#[test]
fn a_sound_registry_has_no_problems() {
    assert_eq!(check(&good(), ""), Vec::<String>::new());
}

#[test]
fn a_code_defined_in_two_crates_is_reported_naming_both() {
    let mut table = good();
    table.push(("beta", beta::BETA));
    let problems = check(&table, "");
    assert!(
        problems
            .iter()
            .any(|p| p.contains("ATL-ALPHA-0001") && p.contains("alpha") && p.contains("beta")),
        "{problems:?}"
    );
}

#[test]
fn a_user_facing_code_without_a_hint_is_reported_but_bugs_and_notes_are_not() {
    let problems = check(&[("beta", beta::BETA)], "");
    let hintless: Vec<&String> = problems.iter().filter(|p| p.contains("no hint")).collect();
    assert_eq!(hintless.len(), 1, "{problems:?}");
    assert!(hintless[0].contains("ATL-BETA-0002"));
    assert!(
        check(&good(), "").is_empty(),
        "a bug and an info note without hints are fine"
    );
}

#[test]
fn a_retired_code_cannot_come_back() {
    let retired = "# retired\nATL-ALPHA-0001  # was the old importer\n\nATL-GONE-0009\n";
    let problems = check(&good(), retired);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("ATL-ALPHA-0001") && problems[0].contains("retired"));
    let malformed = check(&good(), "not a code\n");
    assert!(malformed
        .iter()
        .any(|p| p.contains("line 1") && p.contains("not a code")));
}

#[test]
fn an_invalid_registry_is_reported_with_its_crate() {
    const BAD: &[ErrorInfo] = &[beta::OTHER, beta::OTHER];
    let problems = check(&[("dup", BAD)], "");
    assert!(
        problems.iter().any(|p| p.starts_with("dup:")),
        "{problems:?}"
    );
}

#[test]
fn explain_prints_the_message_the_kind_and_what_to_do() {
    let text = explain(&good(), "ATL-ALPHA-0001").unwrap();
    assert!(text.contains("ATL-ALPHA-0001"));
    assert!(text.contains("error, problem in content"));
    assert!(text.contains("Broken file `{path}`"));
    assert!(text.contains("defined in alpha"));
    assert!(text.contains("What to do: Re-export it."));
    let bug = explain(&good(), "ATL-ALPHA-0003").unwrap();
    assert!(bug.contains("bug in Atlas") && !bug.contains("What to do"));
    assert!(explain(&good(), "ATL-ALPHA-0099").is_none());
    assert!(explain(&good(), "garbage").is_none());
}

#[test]
fn entries_are_sorted_by_domain_then_number() {
    let table = vec![("okay", OK_ONLY), ("alpha", alpha::ALPHA)];
    let codes: Vec<String> = entries(&table)
        .iter()
        .map(|e: &Entry| e.info.code.to_string())
        .collect();
    assert_eq!(
        codes,
        [
            "ATL-ALPHA-0001",
            "ATL-ALPHA-0002",
            "ATL-ALPHA-0003",
            "ATL-OKAY-0001"
        ]
    );
}

#[test]
fn the_markdown_is_deterministic_and_lists_every_code() {
    let a = markdown(&good());
    assert_eq!(a, markdown(&good()));
    assert_eq!(
        markdown(&good()),
        markdown(&good().into_iter().rev().collect::<Table>())
    );
    assert!(a.contains("4 codes in 2 crates;"));
    assert!(a.contains("## ATL-ALPHA-0001"));
    assert!(a.contains("- What to do: Re-export it."));
    assert_eq!(a.matches("\n## ").count(), 4);
}

#[test]
fn the_real_registry_is_sound() {
    let problems = check(&registries(), "");
    assert!(problems.is_empty(), "{problems:#?}");
}

#[test]
fn every_code_of_the_workspace_makes_a_json_line_that_a_strict_parser_reads() {
    for entry in entries(&registries()) {
        let args: Vec<(&str, String)> = vec![("detail", "x\"y\n".into())];
        let line = atlas_core::Diagnostic::new(&entry.info, &args).to_json_line();
        let json = atlas_mcp::parse(&line)
            .unwrap_or_else(|e| panic!("{} gives invalid JSON: {e}\n{line}", entry.info.code));
        let atlas_mcp::Json::Object(fields) = json else {
            panic!("not an object");
        };
        assert_eq!(fields.len(), 18, "{}", entry.info.code);
    }
}

#[test]
fn every_crate_that_defines_codes_is_listed() {
    // A crate with `pub mod errors;` in its lib.rs defines codes; forgetting to list it here
    // would leave them out of the checks and of the reference page.
    let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let listed: Vec<&str> = registries().iter().map(|(name, _)| *name).collect();
    let mut found = 0;
    for tier in std::fs::read_dir(crates.join("..")).unwrap().flatten() {
        for krate in std::fs::read_dir(tier.path())
            .into_iter()
            .flatten()
            .flatten()
        {
            let Ok(lib) = std::fs::read_to_string(krate.path().join("src/lib.rs")) else {
                continue;
            };
            if lib.contains("pub mod errors;") {
                let name = krate.file_name().to_string_lossy().into_owned();
                assert!(
                    listed.contains(&name.as_str()),
                    "{name} defines codes but is not listed"
                );
                found += 1;
            }
        }
    }
    assert_eq!(
        found,
        listed.len(),
        "a listed crate no longer defines codes"
    );
}

#[test]
fn every_sample_fails_with_the_code_it_claims() {
    for sample in crate::samples() {
        let got = sample.execute().code().to_string();
        assert_eq!(got, sample.code, "{}", sample.function);
    }
}

#[test]
fn every_sample_belongs_to_a_defined_code_and_is_listed_once() {
    let all = registries();
    let known = entries(&all);
    let mut seen = std::collections::BTreeSet::new();
    for sample in crate::samples() {
        assert!(
            known.iter().any(|e| e.info.code.to_string() == sample.code),
            "{} is not a defined code",
            sample.code
        );
        assert!(seen.insert(sample.code), "{} has two samples", sample.code);
        assert!(
            crate::sample_source(sample.function).is_some_and(|s| !s.trim().is_empty()),
            "no body found for {}",
            sample.function
        );
    }
}

#[test]
fn a_page_shows_the_example_and_the_message_the_program_really_produces() {
    let all = registries();
    let pages = crate::pages(&all);
    let page_of = |name: &str| {
        pages
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, p)| p.clone())
    };
    let page = page_of("ATL-CORE-0003.md").unwrap_or_default();
    assert!(page.contains("```rust\nstruct Physics;"), "{page}");
    assert!(page.contains("> Duplicate module `physics`"), "{page}");
    assert!(page.contains("- What to do: Module names must be unique."));
    let plain = page_of("ATL-RHI-0001.md").unwrap_or_default();
    assert!(
        plain.contains("No compiled example: it needs a machine with no graphics adapter"),
        "{plain}"
    );
    assert_eq!(pages.len(), entries(&all).len(), "one page per code");
}

#[test]
fn the_body_of_a_sample_is_dedented_and_without_braces() {
    let body = crate::sample_source("core_0010").unwrap_or_default();
    assert!(body.starts_with("let args = ["), "{body}");
    assert!(!body.contains("fn core_0010"));
    assert!(crate::sample_source("no_such_function").is_none());
}

#[test]
fn every_code_has_a_sample_or_a_recorded_reason_for_having_none() {
    let all = registries();
    let known = entries(&all);
    for entry in &known {
        let code = entry.info.code.to_string();
        let sample = crate::sample_of(&code).is_some();
        let exempt = crate::exemption_of(&code).is_some();
        assert!(sample || exempt, "{code} has neither a sample nor a reason");
        assert!(!(sample && exempt), "{code} has a sample and an exemption");
    }
    for (code, reason) in crate::NO_SAMPLE {
        assert!(
            known.iter().any(|e| e.info.code.to_string() == *code),
            "{code} is exempt but does not exist"
        );
        assert!(!reason.is_empty());
    }
}

#[test]
fn a_sample_body_keeps_its_lines_and_the_markdown_counts_the_samples() {
    let body = crate::sample_source("core_0003").unwrap_or_default();
    assert!(body.lines().count() >= 8, "{body}");
    assert!(
        body.contains("\nimpl Module for Physics {\n    fn name"),
        "{body}"
    );
    let text = markdown(&registries());
    let expected = format!("{} have a compiled example", crate::samples().count());
    assert!(text.contains(&expected), "{expected}");
    assert_eq!(crate::sample_count(&registries()), crate::samples().count());
}

#[test]
fn the_settings_reference_lists_the_boot_and_the_collision_settings() {
    let text = crate::settings_reference().unwrap();
    for key in [
        "boot.rate_hz",
        "boot.seed",
        "collision.layer_names",
        "collision.response",
    ] {
        assert!(text.contains(&format!("`{key}`")), "{key} missing");
    }
    // The keys no run can obey are not documented as settings of a project (RN-2).
    for (key, _) in atlas_project::RETIRED_SETTINGS {
        assert!(!text.contains(&format!("`{key}`")), "{key} documented");
    }
    assert!(text.contains("## boot") && text.contains("## collision"));
    assert_eq!(
        text,
        crate::settings_reference().unwrap(),
        "the text is stable"
    );
}

/// Every setting a Studio system declares is in the reference (the snap settings were missing).
#[test]
fn the_settings_reference_lists_every_studio_setting() {
    use atlas_config::Configurable;
    let text = crate::settings_reference().unwrap();
    let specs = atlas_studio::history::settings::AutosaveSettings::specs()
        .into_iter()
        .chain(atlas_studio::viewport::snap::Snap::specs())
        .chain(atlas_studio::history::settings::GizmoSize::specs())
        .chain(atlas_studio::history::settings::Sections::specs());
    for spec in specs {
        let key = spec.key();
        assert!(text.contains(&format!("`{key}`")), "{key} missing");
    }
}

/// The reference is the project's catalogue and the Studio's own settings, nothing else; and the
/// `render.*` rows, which the catalogue declares next to their reader because `atlas-project`
/// cannot see the renderer, are to the letter the ones of `atlas-render`.
#[test]
fn settings_reference_comes_from_the_catalogue() {
    use atlas_config::{Config, Configurable};
    let rows = |text: &str, keep: &dyn Fn(&str) -> bool| -> Vec<String> {
        text.lines()
            .filter(|l| l.starts_with("| `") && keep(l))
            .map(str::to_owned)
            .collect()
    };
    let page = crate::settings_reference().unwrap();
    let catalogue = atlas_project::settings_catalogue().unwrap();
    let own = atlas_project::settings_markdown(&catalogue);
    assert_eq!(
        rows(&page, &|l| !l.starts_with("| `studio.")),
        rows(&own, &|_| true)
    );
    let renderer = Config::new(atlas_render::RenderSettings::specs()).unwrap();
    assert_eq!(
        rows(&own, &|l| l.starts_with("| `render.")),
        rows(&renderer.reference_markdown(), &|_| true)
    );
}

/// What on this machine would make a generated text differ on another one. Empty when the text is
/// portable.
fn machine_dependent(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let bytes = text.as_bytes();
    for at in 0..bytes.len().saturating_sub(2) {
        if bytes[at].is_ascii_alphabetic() && bytes[at + 1] == b':' && bytes[at + 2] == b'\\' {
            found.push("a Windows drive path".to_string());
        }
    }
    let mut needles: Vec<String> = ["\\Users\\", "/home/", "/tmp/", "/Users/"]
        .iter()
        .map(|s| (*s).to_string())
        .collect();
    needles.push(std::env::temp_dir().to_string_lossy().into_owned());
    for var in ["USERNAME", "USER"] {
        if let Ok(name) = std::env::var(var) {
            if name.len() >= 3 {
                needles.push(name);
            }
        }
    }
    for needle in needles {
        if text.contains(&needle) {
            found.push(format!("`{needle}`"));
        }
    }
    let mut rest = text;
    while let Some(at) = rest.find("os error") {
        rest = &rest[at + "os error".len()..];
        if rest.trim_start().starts_with(|c: char| c.is_ascii_digit()) {
            found.push("an `os error` number".to_string());
        }
    }
    if let Some(c) = text.chars().find(|c| !c.is_ascii()) {
        found.push(format!("the non-ASCII character {c:?}"));
    }
    found
}

#[test]
fn the_detector_finds_what_it_is_meant_to_find() {
    let temp = std::env::temp_dir().to_string_lossy().into_owned();
    for bad in [
        "Cannot write C:\\x: no",
        "under \\Users\\bob",
        "in /home/bob",
        "in /tmp/x",
        "in /Users/bob",
        "failed (os error 3)",
        "failed (os error  13)",
        "localized text: caf\u{e9}",
        &temp,
    ] {
        assert!(!machine_dependent(bad).is_empty(), "{bad} not detected");
    }
    assert!(machine_dependent("Cannot write `user.config.atl`: no folder").is_empty());
    assert!(machine_dependent("os error is a phrase, not a number").is_empty());
}

#[test]
fn generated_pages_and_reference_do_not_depend_on_the_machine() {
    let table = registries();
    let mut problems = Vec::new();
    for (name, text) in crate::pages(&table) {
        for found in machine_dependent(&text) {
            problems.push(format!("{name}: {found}"));
        }
    }
    for found in machine_dependent(&markdown(&table)) {
        problems.push(format!("error-codes.md: {found}"));
    }
    assert!(problems.is_empty(), "machine-dependent text: {problems:#?}");
}

#[test]
fn every_registry_template_is_a_valid_translatable_message() {
    let all: Vec<ErrorInfo> = registries()
        .into_iter()
        .flat_map(|(_, registry)| registry.iter().copied())
        .collect();
    let table = atlas_l10n::source_table(&all)
        .expect("every message and hint of every registry is a valid catalogue message");
    assert!(atlas_l10n::missing_codes(&table, &all).is_empty());
    assert!(all.len() > 100, "the registries were found");
}
