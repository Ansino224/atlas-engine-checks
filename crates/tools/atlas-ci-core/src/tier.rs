//! The four tiers of a CI run ([ci-pipeline](../../../../docs/design/foundations/ci-pipeline.md)
//! section 3). A tier contains the cheaper tiers: T1 is T0 plus the affected crates, T2 is
//! everything the CI did before tiers existed, T3 adds the slow legs of the nightly run.

use std::fmt;

/// A tier, ordered from the cheapest to the most complete.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Tier {
    /// Repository rules and formatting: seconds, no compilation, no lock.
    T0,
    /// T0 plus clippy and tests of the affected crates: the default per slice.
    T1,
    /// The full run before merging to `main`; what `atlas-ci run` means without a tier.
    T2,
    /// T2 plus the slow legs (nightly gates, single-feature runs, release determinism with fat
    /// LTO); nightly and at phase close.
    T3,
}

impl Tier {
    /// Reads `t0` to `t3` (case does not matter) or the bare digit.
    ///
    /// # Errors
    /// A message naming the valid values.
    pub fn parse(text: &str) -> Result<Self, String> {
        let lower = text.to_ascii_lowercase();
        match lower.strip_prefix('t').unwrap_or(&lower) {
            "0" => Ok(Tier::T0),
            "1" => Ok(Tier::T1),
            "2" => Ok(Tier::T2),
            "3" => Ok(Tier::T3),
            _ => Err(format!("unknown tier '{text}' (use t0, t1, t2 or t3)")),
        }
    }

    /// The lower-case name used on the command line and in the report.
    pub fn name(self) -> &'static str {
        match self {
            Tier::T0 => "t0",
            Tier::T1 => "t1",
            Tier::T2 => "t2",
            Tier::T3 => "t3",
        }
    }
}

impl fmt::Display for Tier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}
