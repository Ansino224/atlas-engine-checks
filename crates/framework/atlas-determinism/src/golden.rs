// fixed-constants: version of the golden file format
//! Golden hashes: a run recorded in a text file so that a later run, in another process or on
//! another machine, can be compared with it.
//!
//! The harness ([`check`](crate::check)) compares runs made in one process. That cannot see a
//! change that moves every run the same way (a new rounding in a math function, a different
//! default) nor a difference between two machines. A **golden** keeps the state hash of one
//! run at regular ticks, plus the hash of the schedule, in a `.atl` document that is committed
//! and reviewed like code; verifying a run against it fails when the simulation drifted, and
//! updating it (an explicit act, `ATLAS_UPDATE_GOLDEN=1`) is how a deliberate change is accepted.

use std::path::Path;

use atlas_core::{err, AtlasError, Result};
use atlas_format::{parse, to_text, Document, Limits};
use atlas_reflect::{TypeRegistry, Value};
use atlas_sim::Simulation;

use crate::errors::{GOLDEN_IO, INVALID_GOLDEN, MISSING_GOLDEN};
use crate::trace::{trace, Granularity};
use crate::Perturbation;

/// The recorded hashes of one run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Golden {
    /// What was run (for the person reading the file).
    pub name: String,
    /// Hash of the resolved order of the systems.
    pub schedule_hash: u64,
    /// `(tick, hash of the world after that tick)`, in increasing tick order.
    pub checkpoints: Vec<(u64, u64)>,
}

/// Where a run stopped matching its golden.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GoldenMismatch {
    /// The systems run in another order than when the golden was recorded.
    Schedule {
        /// Hash in the golden.
        expected: u64,
        /// Hash now.
        actual: u64,
    },
    /// The first checkpoint that differs, or that only one of the two has.
    Checkpoint {
        /// The tick.
        tick: u64,
        /// Hash in the golden (`None` if the golden has no checkpoint there).
        expected: Option<u64>,
        /// Hash now (`None` if this run has none there).
        actual: Option<u64>,
    },
}

/// Whether a golden is checked or rewritten.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GoldenMode {
    /// Compare with the file; never write it.
    Verify,
    /// Write the file (a deliberate act: review the change before committing it).
    Update,
}

impl GoldenMode {
    /// `Update` for a flag that says yes (`1` or `true`), `Verify` otherwise.
    #[must_use]
    pub fn from_flag(flag: Option<&str>) -> Self {
        match flag {
            Some("1" | "true") => Self::Update,
            _ => Self::Verify,
        }
    }

    /// The mode the environment asks for: `Update` when `ATLAS_UPDATE_GOLDEN` is `1` or `true`.
    #[must_use]
    pub fn from_env() -> Self {
        Self::from_flag(std::env::var("ATLAS_UPDATE_GOLDEN").ok().as_deref())
    }
}

/// What [`check_golden`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GoldenOutcome {
    /// The run matches the file.
    Matches,
    /// The file did not exist and was written.
    Created,
    /// The file differed and was rewritten.
    Updated,
    /// The run does not match the file (and the file was left alone).
    Mismatch(GoldenMismatch),
}

fn invalid(reason: &str) -> AtlasError {
    err!(INVALID_GOLDEN, reason = reason)
}

fn hex(value: u64) -> Value {
    Value::Str(format!("{value:016x}"))
}

fn unhex(value: Option<&Value>, what: &str) -> Result<u64> {
    let Some(Value::Str(text)) = value else {
        return Err(invalid(&format!("`{what}` is missing or not text")));
    };
    if text.len() != 16 || !text.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(invalid(&format!("`{what}` is not 16 hexadecimal digits")));
    }
    u64::from_str_radix(text, 16).map_err(|_| invalid(&format!("`{what}` is not a hash")))
}

impl Golden {
    /// The version of the file format.
    pub const VERSION: u32 = 1;

    /// Runs `ticks` ticks of the simulation `build(threads)` makes and records the hash after
    /// every `stride`-th tick and after the last one. The golden does not depend on the thread
    /// count of a deterministic simulation, so any count may be used.
    ///
    /// # Errors
    /// `InvalidArgument` if `stride` is 0, and any error of the simulation.
    pub fn record(
        name: &str,
        build: &dyn Fn(usize) -> Result<Simulation>,
        registry: &TypeRegistry,
        threads: usize,
        ticks: u64,
        stride: u64,
        script: &dyn Fn(u64, &mut Simulation) -> Result<()>,
    ) -> Result<Self> {
        if stride == 0 {
            return Err(AtlasError::InvalidArgument(
                "the stride of a golden must be at least 1".into(),
            ));
        }
        let schedule_hash = build(threads)?.schedule()?.hash();
        let points = trace(
            build,
            registry,
            threads,
            Perturbation::None,
            ticks,
            script,
            Granularity::Tick,
        )?;
        let last = points.len().checked_sub(1);
        let checkpoints = points
            .iter()
            .enumerate()
            .filter(|(at, point)| (point.tick + 1) % stride == 0 || Some(*at) == last)
            .map(|(_, point)| (point.tick, point.hash))
            .collect();
        Ok(Self {
            name: name.to_owned(),
            schedule_hash,
            checkpoints,
        })
    }

    fn to_value(&self) -> Value {
        let checkpoints = self
            .checkpoints
            .iter()
            .map(|(tick, hash)| {
                Value::Struct(vec![
                    ("tick".to_owned(), Value::UInt(*tick)),
                    ("hash".to_owned(), hex(*hash)),
                ])
            })
            .collect();
        Value::Struct(vec![
            ("name".to_owned(), Value::Str(self.name.clone())),
            ("schedule".to_owned(), hex(self.schedule_hash)),
            ("checkpoints".to_owned(), Value::List(checkpoints)),
        ])
    }

    /// The golden as `.atl` text (a document of type `golden`).
    ///
    /// # Errors
    /// If the content cannot be written.
    pub fn to_atl(&self) -> Result<String> {
        to_text(&Document::new("golden", Self::VERSION, self.to_value()))
    }

    /// Reads a golden from `.atl` text.
    ///
    /// # Errors
    /// The errors of the `.atl` reader, and `ATL-DETERM-0001` for a document of another
    /// type or version, a missing or malformed field, or checkpoints out of order.
    pub fn from_atl(text: &str) -> Result<Self> {
        let document = parse("golden", text, &Limits::default())?;
        if document.header.doc_type != "golden" {
            return Err(invalid(&format!(
                "the document is a `{}`, not a golden",
                document.header.doc_type
            )));
        }
        if document.header.version != Self::VERSION {
            return Err(invalid(&format!(
                "version {} (this build reads {})",
                document.header.version,
                Self::VERSION
            )));
        }
        let value = &document.value;
        let Some(Value::Str(name)) = value.field("name") else {
            return Err(invalid("`name` is missing or not text"));
        };
        let schedule_hash = unhex(value.field("schedule"), "schedule")?;
        let Some(Value::List(items)) = value.field("checkpoints") else {
            return Err(invalid("`checkpoints` is missing or not a list"));
        };
        let mut checkpoints: Vec<(u64, u64)> = Vec::with_capacity(items.len());
        for item in items {
            let Some(Value::UInt(tick)) = item.field("tick") else {
                return Err(invalid("a checkpoint has no tick"));
            };
            let hash = unhex(item.field("hash"), "hash")?;
            if checkpoints.last().is_some_and(|last| *tick <= last.0) {
                return Err(invalid(
                    "checkpoints are not in strictly increasing tick order",
                ));
            }
            checkpoints.push((*tick, hash));
        }
        Ok(Self {
            name: name.clone(),
            schedule_hash,
            checkpoints,
        })
    }

    /// Compares a run (`now`) with this golden: the schedule first, then the checkpoints in
    /// tick order; `None` if they agree.
    #[must_use]
    pub fn compare(&self, now: &Self) -> Option<GoldenMismatch> {
        if self.schedule_hash != now.schedule_hash {
            return Some(GoldenMismatch::Schedule {
                expected: self.schedule_hash,
                actual: now.schedule_hash,
            });
        }
        let (mut a, mut b) = (self.checkpoints.iter(), now.checkpoints.iter());
        let (mut left, mut right) = (a.next(), b.next());
        loop {
            match (left, right) {
                (None, None) => return None,
                (Some(&(tick, hash)), None) => {
                    return Some(GoldenMismatch::Checkpoint {
                        tick,
                        expected: Some(hash),
                        actual: None,
                    });
                }
                (None, Some(&(tick, hash))) => {
                    return Some(GoldenMismatch::Checkpoint {
                        tick,
                        expected: None,
                        actual: Some(hash),
                    });
                }
                (Some(&(t1, h1)), Some(&(t2, h2))) if t1 == t2 => {
                    if h1 != h2 {
                        return Some(GoldenMismatch::Checkpoint {
                            tick: t1,
                            expected: Some(h1),
                            actual: Some(h2),
                        });
                    }
                    (left, right) = (a.next(), b.next());
                }
                (Some(&(t1, h1)), Some(&(t2, h2))) => {
                    // Different ticks: the earlier one is the first difference.
                    return Some(if t1 < t2 {
                        GoldenMismatch::Checkpoint {
                            tick: t1,
                            expected: Some(h1),
                            actual: None,
                        }
                    } else {
                        GoldenMismatch::Checkpoint {
                            tick: t2,
                            expected: None,
                            actual: Some(h2),
                        }
                    });
                }
            }
        }
    }
}

/// Checks a run against the golden file at `path`, or rewrites the file.
///
/// In [`GoldenMode::Verify`] a missing file is an error (`ATL-DETERM-0003`: a check that
/// quietly creates its own reference would never fail) and a difference is returned as
/// [`GoldenOutcome::Mismatch`] with the file untouched. In [`GoldenMode::Update`] the file is
/// written when it is missing (`Created`) or differs (`Updated`).
///
/// # Errors
/// `ATL-DETERM-0002` if the file cannot be read or written, `0003` if it is missing in
/// verify mode, and the errors of [`Golden::from_atl`] for a file that is not a golden.
pub fn check_golden(path: &Path, now: &Golden, mode: GoldenMode) -> Result<GoldenOutcome> {
    let io = |e: std::io::Error| err!(GOLDEN_IO, path = path.display(), reason = e);
    let existing = match std::fs::read_to_string(path) {
        Ok(text) => Some(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(io(e)),
    };
    let write = |golden: &Golden| -> Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(io)?;
        }
        std::fs::write(path, golden.to_atl()?).map_err(io)
    };
    match (existing, mode) {
        (None, GoldenMode::Verify) => Err(err!(MISSING_GOLDEN, path = path.display())),
        (None, GoldenMode::Update) => {
            write(now)?;
            Ok(GoldenOutcome::Created)
        }
        (Some(text), mode) => {
            let golden = Golden::from_atl(&text)?;
            match (golden.compare(now), mode) {
                (None, _) => Ok(GoldenOutcome::Matches),
                (Some(mismatch), GoldenMode::Verify) => Ok(GoldenOutcome::Mismatch(mismatch)),
                (Some(_), GoldenMode::Update) => {
                    write(now)?;
                    Ok(GoldenOutcome::Updated)
                }
            }
        }
    }
}
