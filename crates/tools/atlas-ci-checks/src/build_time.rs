//! `atlas-ci build-time`: the build-time budget (formerly `scripts/build_time.py`, audit action
//! Q10). It measures how long the engine takes to build, apart from third-party code, and compares
//! it with `scripts/build-budget.json`:
//!
//! - `first_party_rebuild`: remove the build output of the first-party packages, then build the
//!   workspace (third-party packages stay cached, so this is the time the engine's own code costs);
//! - `touch_base`: touch the base crate (`atlas-math`) and build: the worst incremental case;
//! - `touch_leaf`: touch a framework crate (`atlas-sim`) and build: a typical incremental case.
//!
//! ```text
//! atlas-ci build-time             compare with the budget (exit 1 over the limit)
//! atlas-ci build-time --update    write the budget from this run (on the reference machine)
//! ```
//!
//! A measurement may exceed its budget by 30 percent; incremental cases take the best of two runs.

use std::fs;
use std::io::Write;
use std::time::{Instant, SystemTime};

use atlas_mcp::Json;

use crate::console::say;
use crate::machine_load::machine;
use crate::pyjson::{dump_pretty, round_to};
use crate::repo::Repo;
use crate::report::Report;

/// Where the budget lives.
pub const BUDGET: &str = "scripts/build-budget.json";
/// A measurement may exceed its budget by this fraction.
const SLACK: f64 = 0.30; // fixed: the audit's gate
/// The base crate whose edit is the worst incremental case.
const BASE: &str = "crates/core/atlas-math/src/lib.rs"; // fixed: the base crate of the workspace
/// A framework crate whose edit is a typical incremental case.
const LEAF: &str = "crates/framework/atlas-sim/src/lib.rs"; // fixed: a typical upper-layer crate

/// The measured cases in a fixed order.
pub const CASES: [&str; 3] = ["first_party_rebuild", "touch_base", "touch_leaf"]; // fixed: the three cases of the budget

/// The cases over their budget: name, budget, measured. A case without a budget is not judged.
pub fn over_budget(measured: &[(&str, f64)], budget: &[(String, f64)]) -> Vec<(String, f64, f64)> {
    measured
        .iter()
        .filter_map(|(name, seconds)| {
            let (_, allowed) = budget.iter().find(|(k, _)| k == name)?;
            (*seconds > allowed * (1.0 + SLACK)).then(|| ((*name).to_string(), *allowed, *seconds))
        })
        .collect()
}

/// The budget file text for measured seconds (rounded to one decimal) on a machine.
pub fn render_budget(machine: &str, measured: &[(&str, f64)]) -> String {
    let seconds = measured
        .iter()
        .map(|(k, v)| ((*k).to_string(), Json::Float(round_to(*v, 1))))
        .collect();
    dump_pretty(&Json::Object(vec![
        ("machine".to_string(), Json::Str(machine.to_string())),
        ("seconds".to_string(), Json::Object(seconds)),
    ]))
}

/// A budget file: the machine and the seconds per case.
pub type Budget = (Option<String>, Vec<(String, f64)>);

/// Reads the budget file: the machine and the seconds per case.
///
/// # Errors
/// A message when the text is not a budget.
pub fn parse_budget(text: &str) -> Result<Budget, String> {
    let json = atlas_mcp::parse(text).map_err(|e| format!("cannot read the budget: {e:?}"))?;
    let Some(Json::Object(seconds)) = json.get("seconds") else {
        return Err("the budget has no 'seconds'".to_string());
    };
    let machine = match json.get("machine") {
        Some(Json::Str(s)) => Some(s.clone()),
        _ => None,
    };
    let numbers = seconds
        .iter()
        .filter_map(|(k, v)| match v {
            Json::Float(f) => Some((k.clone(), *f)),
            #[expect(clippy::cast_precision_loss, reason = "seconds are small")]
            Json::Int(n) => Some((k.clone(), *n as f64)),
            _ => None,
        })
        .collect();
    Ok((machine, numbers))
}

fn cargo_seconds(repo: &Repo, args: &[&str]) -> Result<f64, String> {
    let start = Instant::now();
    let output = crate::quiet::command("cargo")
        .args(args)
        .current_dir(repo.root())
        .output()
        .map_err(|e| format!("cannot start cargo: {e}"))?;
    if !output.status.success() {
        let show = |bytes: &[u8]| {
            let text = String::from_utf8_lossy(bytes).into_owned();
            let chars: Vec<char> = text.chars().collect();
            chars[chars.len().saturating_sub(1500)..]
                .iter()
                .collect::<String>() // fixed: the script showed 1500 characters
        };
        return Err(format!(
            "{} {}\ncargo {} failed",
            show(&output.stdout),
            show(&output.stderr),
            args.join(" ")
        ));
    }
    Ok(start.elapsed().as_secs_f64())
}

fn first_party(repo: &Repo) -> Result<Vec<String>, String> {
    let output = crate::quiet::command("cargo")
        .args(["metadata", "--format-version", "1", "--no-deps"])
        .current_dir(repo.root())
        .output()
        .map_err(|e| format!("cannot start cargo: {e}"))?;
    let json = atlas_mcp::parse(&String::from_utf8_lossy(&output.stdout))
        .map_err(|e| format!("cannot read cargo metadata: {e:?}"))?;
    let Some(Json::Array(packages)) = json.get("packages") else {
        return Err("cargo metadata has no packages".to_string());
    };
    let mut names: Vec<String> = packages
        .iter()
        .filter_map(|p| match p.get("name") {
            Some(Json::Str(s)) => Some(s.clone()),
            _ => None,
        })
        .collect();
    names.sort();
    Ok(names)
}

fn touch(path: &std::path::Path) -> Result<(), String> {
    fs::OpenOptions::new()
        .write(true)
        .open(path)
        .and_then(|file| file.set_modified(SystemTime::now()))
        .map_err(|e| format!("cannot touch {}: {e}", path.display()))
}

fn best_of(repo: &Repo, rel: &str) -> Result<f64, String> {
    let mut best = f64::MAX;
    for _ in 0..2 {
        // fixed: the best of two runs, as the script did
        touch(&repo.path(rel))?;
        best = best.min(cargo_seconds(repo, &["build", "--workspace", "-q"])?);
    }
    Ok(best)
}

/// The `build-time` command.
///
/// # Errors
/// A message for bad arguments, a failing cargo, or a missing or damaged budget.
pub fn run(repo: &Repo, rest: &[String]) -> Result<Report, String> {
    let update = match rest {
        [] => false,
        [one] if one == "--update" => true,
        _ => return Err("usage: atlas-ci build-time [--update]".to_string()),
    };
    let out: &mut dyn Write = &mut std::io::stdout();
    cargo_seconds(repo, &["build", "--workspace", "-q"])?; // warm
    let mut clean = vec!["clean".to_string()];
    for name in first_party(repo)? {
        clean.push("-p".to_string());
        clean.push(name);
    }
    let clean: Vec<&str> = clean.iter().map(String::as_str).collect();
    cargo_seconds(repo, &clean)?;
    let measured = [
        (
            CASES[0],
            cargo_seconds(repo, &["build", "--workspace", "-q"])?,
        ),
        (CASES[1], best_of(repo, BASE)?),
        (CASES[2], best_of(repo, LEAF)?),
    ];
    for (name, seconds) in &measured {
        say(out, &format!("{name}: {seconds:.1} s"));
    }
    let here = machine();
    if update {
        fs::write(repo.path(BUDGET), render_budget(&here, &measured))
            .map_err(|e| format!("cannot write {BUDGET}: {e}"))?;
        say(out, &format!("budget written on {here}"));
        return Ok(Report::new());
    }
    if !repo.is_file(BUDGET) {
        return Err("no budget: run with --update on the reference machine".to_string());
    }
    let (budget_machine, budget) = parse_budget(&repo.read_text(BUDGET)?)?;
    if budget_machine.as_deref() != Some(here.as_str()) {
        say(
            out,
            &format!(
                "warning: budget is from \"{}\", this machine is \"{here}\"",
                budget_machine.as_deref().unwrap_or("None")
            ),
        );
    }
    let over = over_budget(&measured, &budget);
    for (name, allowed, seconds) in &over {
        say(
            out,
            &format!(
                "OVER BUDGET {name}: {seconds:.1} s against {allowed:.1} s (+{:.0}% allowed)",
                SLACK * 100.0
            ),
        );
    }
    let mut report = Report::new();
    if !over.is_empty() {
        report.fail();
    }
    Ok(report)
}
