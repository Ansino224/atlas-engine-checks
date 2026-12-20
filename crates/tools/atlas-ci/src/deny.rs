//! The T2 step `dependency policy (cargo deny)`: the offline part of `cargo deny` (licences, bans,
//! sources) against the root `deny.toml`. `cargo-deny` is an adopted tool, the official release
//! pinned in `scripts/tools.toml` and installed into `.tools/` by `atlas-ci tools install`, never a
//! crate dependency. Advisories need the network and are not part of the step.
//!
//! A machine without the tool (a hosted runner, a fresh clone) skips the step, and the plan and
//! the report say why; an agent worktree uses the tool of the main checkout it belongs to.

use std::io::Write;
use std::path::{Path, PathBuf};

use crate::exec::Cmd;
use crate::plan::{Ctx, Decision, Step};

/// The name of the step.
pub const DENY_STEP: &str = "dependency policy (cargo deny)"; // fixed: the step name the docs cite

/// Where `atlas-ci tools install` puts the program, relative to a checkout.
const TOOL: &str = if cfg!(windows) {
    ".tools/cargo-deny/cargo-deny.exe"
} else {
    ".tools/cargo-deny/cargo-deny"
}; // fixed: the `path` of the `cargo-deny` entry of scripts/tools.toml, under .tools/

/// Why the step is skipped when the tool is missing.
pub const MISSING: &str = "cargo-deny is not installed (atlas-ci tools install)"; // fixed: the skip note

pub use crate::repo::main_checkout;

/// The program, in this checkout or in the main checkout of this worktree.
pub fn find_tool(root: &Path) -> Option<PathBuf> {
    std::iter::once(root.to_path_buf())
        .chain(main_checkout(root))
        .map(|checkout| checkout.join(TOOL))
        .find(|tool| tool.is_file())
}

/// The command the step runs.
pub fn command(tool: &Path) -> Cmd {
    Cmd::new(
        DENY_STEP,
        &tool.to_string_lossy(),
        &[
            "--offline",
            "--locked",
            "--log-level",
            "error",
            "check",
            "--hide-inclusion-graph",
            "licenses",
            "bans",
            "sources",
        ],
    )
}

/// Skips the deny step of a plan when the tool is not `found`.
pub fn skip_without_tool(plan: &mut [(&Step, Decision)], found: bool) {
    for (step, decision) in plan.iter_mut() {
        if !found && step.name == DENY_STEP && matches!(decision, Decision::Run(_)) {
            *decision = Decision::Skip(MISSING.to_string());
        }
    }
}

/// The step: finds the tool and runs the check.
///
/// # Errors
/// `failed: ...` when the check fails or the tool is gone.
pub fn step(ctx: &Ctx<'_>, _out: &mut dyn Write) -> Result<(), String> {
    let tool = find_tool(ctx.repo.root()).ok_or_else(|| MISSING.to_string())?;
    ctx.runner.run(&command(&tool))
}
