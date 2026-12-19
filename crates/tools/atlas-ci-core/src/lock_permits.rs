//! Permits of the build lock: up to four builds may hold it at once when the machine has room.
//!
//! The protocol (the GitHub bot implements the same, so it stays exactly this):
//!
//! - The permit count is the integer (1 to 4) in `<lock file>.permits`; a missing or unreadable
//!   file means 1. `ATLAS_LOCK_PERMITS` overrides it. `atlas-ci lock --owner away|here` writes it
//!   ([`Presence`]), and `--permits N` by hand.
//! - Permit 0 is the lock file itself (`atlas-build.lock`), permit k >= 1 is `<lock file>.p<k>`.
//!   Each permit file holds the owner record of [`crate::lock::Owner`]; a stale permit is taken
//!   over on its own, as the single lock was.
//! - The queue (`<lock file>.wait-<pid>`) is unchanged. A waiter takes a permit when the live
//!   seats ahead of it are fewer than the free permits, and it takes the lowest free index.

use std::fs;
use std::path::{Path, PathBuf};

use crate::lock::{state, Owner, State};

/// The most permits the protocol knows (indices 0 to 3).
pub const MAX_PERMITS: usize = 4; // fixed: the protocol shared with the GitHub bot

/// The file name of `path`, as text.
fn name_of(path: &Path) -> String {
    path.file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
}

/// The lock file a permit file belongs to: `x.p2` gives `x`; any other path is its own base.
pub fn base_of(path: &Path) -> PathBuf {
    let name = name_of(path);
    let index = name
        .rsplit_once(".p")
        .and_then(|(stem, digits)| Some((stem, digits.parse::<usize>().ok()?)));
    match index {
        Some((stem, k)) if (1..MAX_PERMITS).contains(&k) && !stem.is_empty() => {
            path.with_file_name(stem)
        }
        _ => path.to_path_buf(),
    }
}

/// The file of permit `index` of the lock `base`.
pub fn permit_path(base: &Path, index: usize) -> PathBuf {
    if index == 0 {
        return base.to_path_buf();
    }
    base.with_file_name(format!("{}.p{index}", name_of(base)))
}

/// The file that holds the permit count of the lock `base`.
pub fn count_path(base: &Path) -> PathBuf {
    base.with_file_name(format!("{}.permits", name_of(base)))
}

/// A permit count from text: one integer from 1 to [`MAX_PERMITS`], else `None`.
pub fn parse_count(text: &str) -> Option<usize> {
    text.trim()
        .parse::<usize>()
        .ok()
        .filter(|n| (1..=MAX_PERMITS).contains(n))
}

/// The permit count of `base`: the override when given, else its count file, else 1.
pub fn permit_count(base: &Path, overridden: Option<usize>) -> usize {
    overridden
        .or_else(|| {
            fs::read_to_string(count_path(base))
                .ok()
                .and_then(|text| parse_count(&text))
        })
        .unwrap_or(1)
}

/// Writes the permit count of `base` (`atlas-ci lock --permits N`).
///
/// # Errors
/// A message when `count` is outside 1 to [`MAX_PERMITS`] or the file cannot be written.
pub fn write_count(base: &Path, count: usize) -> Result<(), String> {
    if !(1..=MAX_PERMITS).contains(&count) {
        return Err(format!(
            "the permit count must be 1 to {MAX_PERMITS}, not {count}"
        ));
    }
    let path = count_path(base);
    fs::write(&path, format!("{count}\n"))
        .map_err(|e| format!("cannot write {}: {e}", path.display()))
}

/// Where the owner of the machine is: the one switch that chooses the permit count. It is said
/// (`atlas-ci lock --owner away`), never guessed, and holds until the other word is given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Presence {
    /// Nobody uses the machine: two builds at once.
    Away,
    /// The owner is at the machine: one build.
    Here,
}

impl Presence {
    /// Reads the word of the switch.
    ///
    /// # Errors
    /// A message for any other word.
    pub fn parse(word: &str) -> Result<Self, String> {
        match word {
            "away" => Ok(Self::Away),
            "here" => Ok(Self::Here),
            _ => Err(format!("--owner takes away or here, not '{word}'")),
        }
    }

    /// The permit count: two builds at once finish 1.7 times the work of one after another, and
    /// a third adds nothing (passing T2 runs, measured 2026-12-19).
    pub fn permits(self) -> usize {
        match self {
            Self::Away => 2, // fixed: the measured best
            Self::Here => 1, // fixed: the owner's programs come first
        }
    }

    /// Writes the permit count of the lock `base`.
    ///
    /// # Errors
    /// A message when the file cannot be written.
    pub fn write(self, base: &Path) -> Result<(), String> {
        write_count(base, self.permits())
    }
}

/// The state of every permit file of `base`, by index.
pub fn permits(base: &Path) -> Vec<(PathBuf, State)> {
    (0..MAX_PERMITS)
        .map(|index| {
            let path = permit_path(base, index);
            let seen = state(&path);
            (path, seen)
        })
        .collect()
}

/// How many of the first `count` permits may still be taken: `count` minus every permit file that
/// is held or unreadable (a permit above the count still occupies the machine).
pub fn free_count(slots: &[(PathBuf, State)], count: usize) -> usize {
    let taken = slots.iter().filter(|(_, s)| *s != State::Free).count();
    count.saturating_sub(taken)
}

/// How many permits someone other than the owner of `mine` holds (an unreadable permit counts:
/// something occupies it). With no token of our own, every held permit is someone else's.
pub fn others_holding(slots: &[(PathBuf, State)], mine: Option<u128>) -> usize {
    slots
        .iter()
        .filter(|(_, s)| match s {
            State::Free => false,
            State::Held(owner) => Some(owner.token) != mine,
            State::Unreadable(_) => true,
        })
        .count()
}

/// The lowest free permit index below `count`.
pub fn lowest_free(slots: &[(PathBuf, State)], count: usize) -> Option<usize> {
    slots
        .iter()
        .take(count)
        .position(|(_, s)| *s == State::Free)
}

/// The permit of `base` whose record carries `token`, with that record.
pub fn find_token(base: &Path, token: u128) -> Option<(PathBuf, Owner)> {
    permits(base)
        .into_iter()
        .find_map(|(path, seen)| match seen {
            State::Held(owner) if owner.token == token => Some((path, owner)),
            _ => None,
        })
}
