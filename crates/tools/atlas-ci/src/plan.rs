//! What a step is and whether a tier runs it ([ci-pipeline] section 4). Every step has the lowest
//! tier that contains it and a rule for how the affected-crate selection applies to it:
//!
//! - `Always`: the step looks at the whole repository (the T0 checks) or is only worth running
//!   whole (the determinism and windowed runs); it runs at its tier.
//! - `Scoped`: clippy and tests of packages. T2 and T3 run the whole workspace; T1 runs the
//!   affected packages only (`-p`), or nothing when no package is affected.
//! - `Tied(packages)`: a run tied to specific packages (a feature run, the generated
//!   references). T1 runs it only when one of them is affected; T2 and T3 always run it.
//! - `Changed(packages)`: T1 runs it only when the change itself touches one of them, not when it
//!   only reaches one through a dependency; T2 and T3 always run it (the nested native builds).
//! - `Affected(packages)`: a run that runs only when one of the packages is affected, at every
//!   tier that contains it (the window feature from T2, the runtime legs from T1). A full
//!   selection runs it.
//! - `Scripts`: the Python tests of `scripts/`: at T1 those of the changed scripts (an empty
//!   package scope), every one when the selection is full, `atlas-ci` is affected, or above T1.
//! - `Built`: the affected packages at every tier (cross-compilation from T2): nothing when no
//!   package is affected, the whole workspace when the build configuration changed (a full
//!   selection, or a root manifest or lock change that `narrow` placed on packages).
//!
//! A selection that is `Full` makes every rule behave as at T2: it never runs less.
//!
//! [ci-pipeline]: ../../../../docs/design/foundations/ci-pipeline.md

use std::cell::Cell;
use std::io::Write;
use std::path::PathBuf;

use crate::exec::{Cmd, Runner};
use crate::layers::Package;
use crate::repo::Repo;
use crate::select::Selection;
use crate::tier::Tier;

/// Which packages a cargo command covers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scope {
    /// The whole workspace.
    Full,
    /// Only these packages.
    Packages(Vec<String>),
    /// The whole workspace except these packages (the second half of a selection audit).
    Complement(Vec<String>),
}

impl Scope {
    /// The cargo arguments that select the packages.
    pub fn package_args(&self) -> Vec<String> {
        match self {
            Scope::Full => vec!["--workspace".to_string()],
            Scope::Packages(names) => names
                .iter()
                .flat_map(|n| ["-p".to_string(), n.clone()])
                .collect(),
            Scope::Complement(names) => {
                let mut args = vec!["--workspace".to_string()];
                args.extend(
                    names
                        .iter()
                        .flat_map(|n| ["--exclude".to_string(), n.clone()]),
                );
                args
            }
        }
    }

    /// Of the packages a tied step names, those this scope covers (all of them for a full run).
    pub fn restrict<'a>(&self, tied: &[&'a str]) -> Vec<&'a str> {
        tied.iter()
            .copied()
            .filter(|name| match self {
                Scope::Full => true,
                Scope::Packages(names) => names.iter().any(|n| n == name),
                Scope::Complement(names) => !names.iter().any(|n| n == name),
            })
            .collect()
    }
}

/// How the selection applies in this pass of a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// The tier decides: T1 applies the selection, T2 and T3 run everything.
    Normal,
    /// The selection applies at every tier (first half of a selection audit).
    Selected,
    /// Only what the selection left out (second half of a selection audit).
    Rest,
    /// The check of a package that leaves its T1 to the train (`run --handoff`, WF-18): the T0
    /// steps, and the lints and tests of the packages the change itself touches.
    Handoff,
}

/// How the selection applies to a step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rule {
    /// Whole repository, no selection.
    Always,
    /// Packages: the selected ones at T1, the workspace above.
    Scoped,
    /// Tied to these packages: T1 runs it only when one is affected, T2 and T3 always.
    Tied(&'static [&'static str]),
    /// T1 runs it only when the change itself touches one of these packages, T2 and T3 always.
    Changed(&'static [&'static str]),
    /// Only when one of these packages is affected, at every tier that contains the step. A full
    /// selection runs it.
    Affected(&'static [&'static str]),
    /// The affected packages at every tier: the whole workspace when the selection is full or a
    /// root manifest or lock change placed packages ([`Selection::build_config_changed`]),
    /// nothing when no package is affected (the cross checks, ci-speed-3 audit G9).
    Built,
    /// The tests of the changed scripts at T1 (an empty package scope); every script test file
    /// when the selection is full or `atlas-ci` is affected, and at T2 and T3.
    Scripts,
}

/// What a step runs for the chosen scope.
pub struct Plan {
    /// The tier of the run.
    pub tier: Tier,
    /// The packages the step covers.
    pub scope: Scope,
    /// The cargo target folder (where built programs are).
    pub target_dir: PathBuf,
    /// The revision the changes are compared with (`--base`), the merge base with `main` when none.
    pub base: Option<String>,
    /// `--windows`: windows are shown and the stress step runs.
    pub windows: bool,
    /// The `CI` variable is set: nobody is at the keyboard, so the stress step runs.
    pub hosted_ci: bool,
    /// `--first`: the packages whose library tests run before every other test.
    pub first: Vec<String>,
    /// The features the tests turn on, as `<package>/<feature>`: in a handoff the ones the whole
    /// workspace turns on, else empty.
    pub features: Vec<String>,
}

/// Everything a custom step needs.
pub struct Ctx<'a> {
    /// The repository.
    pub repo: &'a Repo,
    /// What to run.
    pub plan: &'a Plan,
    /// Starts commands and counts what they compile.
    pub runner: &'a Runner<'a>,
    /// The workspace packages (one `cargo metadata` call per run).
    pub packages: &'a [Package],
    /// Set once `atlas-explain` has been built in this run, so two steps do not each build it.
    pub explain_built: &'a Cell<bool>,
}

/// What a step does.
#[derive(Debug, Clone, Copy)]
pub enum Action {
    /// A check of this crate, by command name, run inside the process.
    Check(&'static str),
    /// The layering check on the metadata the run already loaded.
    Layers,
    /// External commands for the plan, run in order; the first failure fails the step.
    Build(fn(&Plan) -> Vec<Cmd>),
    /// Custom logic that may start commands itself.
    Custom(fn(&Ctx<'_>, &mut dyn Write) -> Result<(), String>),
}

/// A named step of the run.
#[derive(Debug, Clone, Copy)]
pub struct Step {
    /// The name printed in `== <name>` and in the timing table.
    pub name: &'static str,
    /// The lowest tier that runs it.
    pub tier: Tier,
    /// How the selection applies.
    pub rule: Rule,
    /// What it does.
    pub action: Action,
}

impl Step {
    /// True when the step needs the machine lock: it may compile. T0 steps and the Python
    /// script tests (which compile nothing) are free of it, so a T1 that reaches no package never
    /// queues for the lock.
    pub fn needs_lock(&self) -> bool {
        self.tier > Tier::T0 && !matches!(self.rule, Rule::Scripts)
    }
}

/// Whether a step runs in a pass, and for which packages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// Run it for this scope.
    Run(Scope),
    /// Leave it out, for this reason.
    Skip(String),
}

fn names_of(selection: &Selection) -> Option<Vec<String>> {
    selection.names()
}

/// Decides one step for a tier, a selection and a mode.
pub fn decide(step: &Step, tier: Tier, selection: &Selection, mode: Mode) -> Decision {
    if mode == Mode::Handoff {
        // At its own tier, so a clippy leg of T2 counts and the script tests stay narrow.
        return if crate::steps::in_handoff(step) {
            decide(step, step.tier, &selection.only_changed(), Mode::Selected)
        } else {
            Decision::Skip("left to the T2 of the train".to_string())
        };
    }
    if step.tier > tier {
        return Decision::Skip(format!("belongs to tier {}", step.tier));
    }
    if mode == Mode::Rest {
        return decide_rest(step, selection);
    }
    let applies = mode == Mode::Selected || tier == Tier::T1;
    match step.rule {
        Rule::Always => Decision::Run(Scope::Full),
        Rule::Scoped => match (applies, names_of(selection)) {
            (true, Some(names)) if names.is_empty() => {
                Decision::Skip("no package is affected".to_string())
            }
            (true, Some(names)) => Decision::Run(Scope::Packages(names)),
            _ => Decision::Run(Scope::Full),
        },
        Rule::Tied(linked) => match (applies, names_of(selection)) {
            (true, Some(names)) => {
                if names.iter().any(|n| linked.contains(&n.as_str())) {
                    Decision::Run(Scope::Packages(names))
                } else {
                    Decision::Skip(format!("{} not affected", linked.join(", ")))
                }
            }
            _ => Decision::Run(Scope::Full),
        },
        Rule::Changed(linked) => match (applies, names_of(selection)) {
            (true, Some(names)) => {
                if touches(selection, linked) {
                    Decision::Run(Scope::Packages(names))
                } else {
                    Decision::Skip(format!("{} not changed", linked.join(", ")))
                }
            }
            _ => Decision::Run(Scope::Full),
        },
        Rule::Affected(linked) => match names_of(selection) {
            Some(names) if !names.iter().any(|n| linked.contains(&n.as_str())) => {
                Decision::Skip(format!("{} not affected", linked.join(", ")))
            }
            _ => Decision::Run(Scope::Full),
        },
        Rule::Scripts => match names_of(selection) {
            Some(names) if tier == Tier::T1 && !names.iter().any(|n| n == "atlas-ci") => {
                Decision::Run(Scope::Packages(Vec::new()))
            }
            _ => Decision::Run(Scope::Full),
        },
        Rule::Built => match names_of(selection) {
            _ if selection.build_config_changed() => Decision::Run(Scope::Full),
            Some(names) if names.is_empty() => Decision::Skip("no package is affected".to_string()),
            Some(names) => Decision::Run(Scope::Packages(names)),
            None => Decision::Run(Scope::Full),
        },
    }
}

/// True when the change itself touches one of `linked`.
fn touches(selection: &Selection, linked: &[&str]) -> bool {
    selection
        .changed()
        .is_none_or(|names| names.iter().any(|n| linked.contains(&n.as_str())))
}

fn decide_rest(step: &Step, selection: &Selection) -> Decision {
    let Some(names) = names_of(selection) else {
        return Decision::Skip("the selection is the whole workspace".to_string());
    };
    match step.rule {
        Rule::Always | Rule::Scripts => Decision::Skip("not repeated".to_string()),
        Rule::Built if selection.build_config_changed() => {
            Decision::Skip("ran over the workspace in the selected pass".to_string())
        }
        Rule::Scoped | Rule::Built => Decision::Run(Scope::Complement(names)),
        Rule::Changed(linked) if !touches(selection, linked) => Decision::Run(Scope::Full),
        Rule::Changed(_) => Decision::Skip("ran in the selected pass".to_string()),
        Rule::Tied(linked) | Rule::Affected(linked) => {
            if names.iter().any(|n| linked.contains(&n.as_str())) {
                Decision::Skip("ran in the selected pass".to_string())
            } else {
                Decision::Run(Scope::Full)
            }
        }
    }
}
